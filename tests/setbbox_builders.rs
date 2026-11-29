//! `setbbox` in the builders that are not `moveto`/`lineto`/`curveto`/`arc`
//! (issue #1264, third slice): `rectfill`, `rectstroke`, `charpath`,
//! `flattenpath`, `reversepath`, and `show` for the difference it leaves.
//!
//! `tests/data/setbbox_builders_cases.txt` holds one case per line: a
//! PostScript body, a tab, and what Ghostscript 10.07.1 printed for it under
//! the harness and prelude below (the operand stack left, bottom first, and
//! the error name, or `null`). Measured, not assumed: the issue asked for the
//! box to be enforced by `rectfill` and carried by `reversepath`, and gs does
//! neither in the plain case (`notes/1264-hit-testing-and-user-paths.md`).
//! `the_cases_give_what_gs_gives` runs each case in a fresh interpreter;
//! `the_cases_agree_with_ghostscript` re-measures the file with `gs`.
//!
//! `DEVIATIONS` are the cases where pscat answers differently on purpose.

mod common;

use std::collections::BTreeMap;

use pscat::Interp;

/// `T` runs a body under `stopped` with a `null` under it (so an operator that
/// wrongly empties the stack shows), prints what is left with the error name,
/// and puts the graphics state back. `B` is `pathbbox` in 256ths, `PT` the
/// current point cut to integers (glyph advances differ in the third decimal
/// between the two fonts), `F` sets Helvetica at a size, `T3` a Type 3 face of
/// 600-unit squares at 10 points (no outline in `charpath`, an advance of 6).
const PRELUDE: &str = r#"/T { initgraphics false setstrokeadjust null exch stopped { $error /errorname get } { null } ifelse
 count 1 sub array astore == cleardictstack grestoreall initgraphics clear } def
/B { pathbbox 4 { 256 mul round cvi 4 1 roll } repeat } def
/F { /Helvetica findfont exch scalefont setfont } def
/PT { currentpoint exch cvi exch cvi } def
/T3 { 9 dict begin /FontType 3 def /FontMatrix [0.001 0 0 0.001 0 0] def /FontBBox [0 0 600 600] def
  /Encoding 256 array def 0 1 255 { Encoding exch /.notdef put } for Encoding 97 /sq put
  /CharProcs 2 dict def CharProcs /.notdef { 600 0 setcharwidth } put
  CharProcs /sq { 600 0 0 0 600 600 setcachedevice 0 0 moveto 600 0 lineto 600 600 lineto 0 600 lineto closepath fill } put
  /BuildChar { exch begin Encoding exch get CharProcs exch get exec end } def
  currentdict end /T3F exch definefont 10 scalefont setfont } def
"#;

fn cases() -> Vec<(String, String)> {
    let path = format!(
        "{}/tests/data/setbbox_builders_cases.txt",
        env!("CARGO_MANIFEST_DIR")
    );
    std::fs::read_to_string(&path)
        .unwrap_or_else(|e| panic!("read {path}: {e}"))
        .lines()
        .filter(|l| !l.starts_with('#') && !l.is_empty())
        .map(|l| {
            let (src, want) = l.split_once('\t').expect("a tab between body and result");
            (src.to_string(), want.to_string())
        })
        .collect()
}

/// `(body, what gs prints, what pscat prints)`. Why they differ:
///
/// * gs tests the CTM for exact zeros. pscat's rotations are single precision
///   and leave noise of 4e-8 to 2e-7 in the two off-diagonals of a quarter turn
///   (`90 rotate`, `360 rotate`), so a pair that is nonzero in both and under
///   3e-7 of the largest entry counts as zero. That is the same as gs for every
///   quarter turn and for a shear that has one entry (5e-7, 1e-6, 1e-9: pinned),
///   and differs for a matrix whose two entries are both a rotation or shear
///   of 1e-9 (a rotation by 1e-8 degrees) and for `36000 rotate`, whose noise
///   is 1e-5 (gs reduces the angle modulo 360 exactly);
/// * `show` and the other painting show operators move the current point
///   past each glyph, and gs raises `rangecheck` when that moves it out of the
///   box (`ashow` and the others leave their operands where `show` does not).
///   pscat enforces the box for `charpath` only, the show that builds a path;
///   a box set by a program is for building user paths.
const DEVIATIONS: &[(&str, &str, &str)] = &[
    (
        r#"newpath 0 0 10 10 setbbox [0.000000001 1 -1 0.000000001 0 0] concat 20 20 1 1 rectfill 20 20 moveto"#,
        r#"[20 20 1 1 /rangecheck]"#,
        r#"[20 20 /rangecheck]"#,
    ),
    (
        r#"newpath 0 0 10 10 setbbox [1 0.000000001 -0.000000001 1 0 0] concat 20 20 1 1 rectfill 20 20 moveto"#,
        r#"[20 20 1 1 /rangecheck]"#,
        r#"[20 20 /rangecheck]"#,
    ),
    (
        r#"newpath 0 0 10 10 setbbox 0.00000001 rotate 20 20 1 1 rectfill 20 20 moveto"#,
        r#"[20 20 1 1 /rangecheck]"#,
        r#"[20 20 /rangecheck]"#,
    ),
    (
        r#"newpath 0 0 10 10 setbbox 36000 rotate 20 20 1 1 rectfill 20 20 moveto"#,
        r#"[20 20 /rangecheck]"#,
        r#"[20 20 1 1 /rangecheck]"#,
    ),
    (
        r#"newpath 0 0 10 10 setbbox 20 F 5 5 moveto (A) show"#,
        r#"[/rangecheck]"#,
        r#"[null]"#,
    ),
    (
        r#"newpath 0 0 30 30 setbbox 10 F 5 5 moveto (AAAAAAAA) show"#,
        r#"[/rangecheck]"#,
        r#"[null]"#,
    ),
    (
        r#"newpath 0 0 30 30 setbbox 10 F 5 5 moveto (AAAAAAAA) show 200 200 lineto"#,
        r#"[(AAAAAAAA) /rangecheck]"#,
        r#"[200 200 /rangecheck]"#,
    ),
    (
        r#"newpath 0 0 30 30 setbbox 10 F 5 5 moveto 3 0 (AAAAAAAA) ashow"#,
        r#"[3 0 (AAAAAAAA) /rangecheck]"#,
        r#"[null]"#,
    ),
    (
        r#"newpath 0 0 30 30 setbbox 10 F 5 5 moveto 3 0 32 (AAA AAAA) widthshow"#,
        r#"[/rangecheck]"#,
        r#"[null]"#,
    ),
    (
        r#"newpath 0 0 30 30 setbbox 10 F 5 5 moveto (AAAAAAAA) [10 10 10 10 10 10 10 10] xshow"#,
        r#"[/rangecheck]"#,
        r#"[null]"#,
    ),
];

fn pscat_line(src: &str) -> String {
    let mut it = Interp::new();
    it.capture_stdout();
    let program = format!("{PRELUDE}{{ {src} }} T\n");
    it.run_str(&program)
        .unwrap_or_else(|e| panic!("{src}: the harness itself failed: {e:?}"));
    String::from_utf8_lossy(it.captured_stdout())
        .trim_end()
        .to_string()
}

#[test]
fn the_cases_give_what_gs_gives() {
    let deviations: BTreeMap<&str, &str> = DEVIATIONS.iter().map(|(s, _, p)| (*s, *p)).collect();
    let mut failures = Vec::new();
    for (src, gs) in cases() {
        let want = deviations.get(src.as_str()).copied().unwrap_or(&gs);
        let got = pscat_line(&src);
        if got != want {
            failures.push(format!("{src}\n    want {want}\n    got  {got}"));
        }
    }
    assert!(
        failures.is_empty(),
        "{} of the cases differ:\n{}",
        failures.len(),
        failures.join("\n")
    );
}

#[test]
fn every_deviation_names_a_case_and_differs_from_gs() {
    let cases: BTreeMap<String, String> = cases().into_iter().collect();
    for (src, gs, pscat) in DEVIATIONS {
        assert_eq!(
            cases.get(*src).map(String::as_str),
            Some(*gs),
            "{src}: not a case, or gs's line is not the file's"
        );
        assert_ne!(gs, pscat, "{src}: not a deviation");
    }
}

fn gs_lines(program: &str) -> Vec<String> {
    use common::CommandDeadline as _;
    let dir = common::scratch_dir("setbbox-builders-gs");
    std::fs::write(dir.join("p.ps"), program).unwrap();
    let out = std::process::Command::new("gs")
        .args([
            "-q",
            "-dNODISPLAY",
            "-dNOSAFER",
            "-dBATCH",
            "-dNOPAUSE",
            "p.ps",
        ])
        .current_dir(&dir)
        .output_deadline()
        .unwrap();
    String::from_utf8_lossy(&out.stdout)
        .lines()
        .map(str::to_string)
        .collect()
}

#[test]
fn the_cases_agree_with_ghostscript() {
    if !common::gs_available() {
        return;
    }
    let version = std::process::Command::new("gs")
        .arg("--version")
        .output()
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
        .unwrap_or_default();
    if version != "10.07.1" {
        eprintln!("setbbox_builders: gs {version} is not 10.07.1; the file is not re-measured");
        return;
    }
    let all = cases();
    let mut program = String::from(PRELUDE);
    for (src, _) in &all {
        program.push_str(&format!("{{ {src} }} T\n"));
    }
    let lines = gs_lines(&program);
    assert_eq!(lines.len(), all.len(), "gs printed a line per case");
    for ((src, want), got) in all.iter().zip(&lines) {
        assert_eq!(got, want, "{src}");
    }
}
