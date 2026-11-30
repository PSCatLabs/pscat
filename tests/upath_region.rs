//! The region forms of the hit tests and encoded user paths (issue #1264,
//! the second slice after PR #1460): `userpath infill`, `userpath ineofill`,
//! `userpath instroke`, `x y userpath inufill` and its `userpath1 userpath2`
//! form (likewise `inueofill`, `inustroke`), and a user path given as a data
//! array or an encoded number string plus an operator string, wherever a user
//! path is taken (`uappend`, `ufill`, `ueofill`, `ustroke`, `ustrokepath`, the
//! hit tests).
//!
//! `tests/data/upath_region_cases.txt` holds one case per line: a PostScript
//! body, a tab, and what Ghostscript 10.07.1 (`gs -q -dNODISPLAY -dNOSAFER
//! -dBATCH -dNOPAUSE`) printed for it under the harness and prelude below: the
//! operand stack left (bottom first) and the error name, or `null`. A case
//! that errors shows the operands the error left on the stack.
//! `the_cases_give_what_gs_gives` runs each case in a fresh interpreter and
//! compares; `the_cases_agree_with_ghostscript` re-measures the file with `gs`
//! when it is installed.
//!
//! `DEVIATIONS` are the cases where pscat answers differently on purpose; each
//! carries gs's line and pscat's, and
//! `notes/1264-hit-testing-and-user-paths.md` says why.

mod common;

use std::collections::BTreeMap;

use pscat::Interp;

/// The harness and the user paths the cases name. A case runs under `T`: its
/// body is a procedure run under `stopped`; what is left on the stack (above a
/// `null` put under it, so that an operator that wrongly empties the stack
/// shows) is printed with the error name, and the graphics state is put back.
/// `R` makes the user path of a rectangle (x y w h); `E` pairs a data array or
/// string with an operator string, the form of an encoded user path. `SQ`,
/// `FAR`, `DOT`, `RING` (a hole, nonzero), `NEST` (a hole only for even-odd),
/// `LINE`, `BOX` (a bounding box and nothing else), `LONE` (and a lone
/// `moveto`), `BAD` (not a user path) and `RNG` (a point outside its box) are
/// user paths; `E` + the same name is the encoded form of the same shape. `C1`
/// makes the current path the square of `SQ`.
const PRELUDE: &str = r#"/T { initgraphics false setstrokeadjust null exch stopped { $error /errorname get } { null } ifelse
 count 1 sub array astore == cleardictstack grestoreall initgraphics clear } def
/R { 4 dict begin /h exch def /w exch def /y exch def /x exch def
 [ -1000 -1000 1000 1000 /setbbox cvx x y /moveto cvx x w add y /lineto cvx x w add y h add /lineto cvx
   x y h add /lineto cvx /closepath cvx ] end } def
/E { 2 array astore } def
/C1 { newpath 40 40 moveto 60 40 lineto 60 60 lineto 40 60 lineto closepath } def
/SQ { 0 0 100 100 setbbox 40 40 moveto 60 40 lineto 60 60 lineto 40 60 lineto closepath } cvlit def
/SQ2 { 0 0 100 100 setbbox 50 50 moveto 70 50 lineto 70 70 lineto 50 70 lineto closepath } cvlit def
/FAR { 0 0 100 100 setbbox 80 80 moveto 90 80 lineto 90 90 lineto 80 90 lineto closepath } cvlit def
/DOT { 0 0 100 100 setbbox 50 50 moveto 51 50 lineto 51 51 lineto 50 51 lineto closepath } cvlit def
/RING { 0 0 100 100 setbbox 0 0 moveto 100 0 lineto 100 100 lineto 0 100 lineto closepath
        30 30 moveto 30 70 lineto 70 70 lineto 70 30 lineto closepath } cvlit def
/NEST { 0 0 100 100 setbbox 0 0 moveto 100 0 lineto 100 100 lineto 0 100 lineto closepath
        30 30 moveto 70 30 lineto 70 70 lineto 30 70 lineto closepath } cvlit def
/LINE { 0 0 100 100 setbbox 10 50 moveto 90 50 lineto } cvlit def
/BOX { 0 0 100 100 setbbox } cvlit def
/LONE { 0 0 100 100 setbbox 5 5 moveto } cvlit def
/BAD { 1 2 3 } cvlit def
/RNG { 0 0 100 100 setbbox 500 1 moveto } cvlit def
/ESQ { [0 0 100 100 40 40 60 40 60 60 40 60] (\000\001\003\003\003\012) E } def
/ENEST { [0 0 100 100 0 0 100 0 100 100 0 100 30 30 70 30 70 70 30 70] (\000\001\003\003\003\012\001\003\003\003\012) E } def
/ELINE { [0 0 100 100 10 50 90 50] (\000\001\003) E } def
/EFAR { [0 0 100 100 80 80 90 80 90 90 80 90] (\000\001\003\003\003\012) E } def
/EBOX { [0 0 100 100] (\000) E } def
/EBAD { [0 0 100 100 10] (\000\001) E } def
"#;

fn cases() -> Vec<(String, String)> {
    let path = format!(
        "{}/tests/data/upath_region_cases.txt",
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

/// `(body, what gs prints, what pscat prints)`. Why they differ, grouped by
/// reason:
///
/// * a zero-area shape (an open line filled, a line as the aperture) is a
///   pixel row to gs and nothing to pscat's `fill`, which the hit tests follow
///   (as for `x y infill`, `notes/1264-hit-testing-and-user-paths.md`); a
///   hairline stroke covers the two rows on either side of its centre by half
///   each, where gs inks one;
/// * gs reads the matrix of `userpath1 userpath2 matrix inustroke` and does
///   not use it (the pen, the dash, even a singular matrix change nothing);
///   pscat shapes the pen with it, as the PLRM says and as the `x y` form of
///   both gs and pscat does;
/// * an operator code from 12 to 32, and a repeat count the numbers cannot
///   fill, make gs raise the error and empty the operand stack (even what lay
///   under the user path); pscat raises the same error with the operands put
///   back;
/// * a repeated `ucache` in an encoded header (`ucache` repeated 2 to 223
///   times) is taken by gs and a `typecheck` here, as two `ucache` codes in
///   a row are in both;
/// * a number past gs's fixed-point range is a `limitcheck` in gs; pscat's
///   path holds single-precision device coordinates and takes it.
const DEVIATIONS: &[(&str, &str, &str)] = &[
    (
        r#"newpath 50 50 moveto 55 55 lineto SQ infill"#,
        r#"[true null]"#,
        r#"[false null]"#,
    ),
    (
        r#"0 setlinewidth newpath LINE uappend 30 50 10 1 R instroke"#,
        r#"[false null]"#,
        r#"[true null]"#,
    ),
    (
        r#"2 setlinewidth LINE 30 48 10 4 R inustroke"#,
        r#"[true null]"#,
        r#"[false null]"#,
    ),
    (
        r#"2 setlinewidth 30 40 10 7 R LINE [1 0 0 5 0 0] inustroke"#,
        r#"[false null]"#,
        r#"[true null]"#,
    ),
    (
        r#"2 setlinewidth 30 40 10 8 R LINE [1 0 0 5 0 0] inustroke"#,
        r#"[false null]"#,
        r#"[true null]"#,
    ),
    (
        r#"2 setlinewidth 30 40 10 6 R LINE [1 0 0 5 0 0] inustroke"#,
        r#"[false null]"#,
        r#"[true null]"#,
    ),
    (
        r#"2 setlinewidth 30 40 10 10 R LINE [0 0 0 0 0 0] inustroke"#,
        r#"[true null]"#,
        r#"[false null]"#,
    ),
    (
        r#"2 setlinewidth 30 49 10 2 R LINE [1 0 0 0 0 0] inustroke"#,
        r#"[true null]"#,
        r#"[false null]"#,
    ),
    (
        r#"2 setlinewidth 5 LINE LINE inustroke"#,
        r#"[5 true null]"#,
        r#"[5 false null]"#,
    ),
    (
        r#"newpath [0 0 100 100 10 10 20 20 30 30] (\000\001\040\003) E uappend pathbbox"#,
        r#"[]"#,
        r#"[[[0 0 100 100 10 10 20 20 30 30] (\000\001 \003)] /rangecheck]"#,
    ),
    (
        r#"newpath [0 0 100 100 10 10 20 20 30 30] (\000\001\043\003) E uappend pathbbox"#,
        r#"[]"#,
        r#"[[[0 0 100 100 10 10 20 20 30 30] (\000\001#\003)] /typecheck]"#,
    ),
    (
        r#"newpath [0 0 100 100 10 10 1 1 1 1 1 1 1 1] (\000\001\047\004) E uappend pathbbox"#,
        r#"[]"#,
        r#"[[[0 0 100 100 10 10 1 1 1 1 1 1 1 1] (\000\001'\004)] /typecheck]"#,
    ),
    (
        r#"newpath [0 0 100 100 10 10 20 20] (\000\001\037\003) E uappend pathbbox"#,
        r#"[]"#,
        r#"[[[0 0 100 100 10 10 20 20] (\000\001\037\003)] /rangecheck]"#,
    ),
    (
        r#"newpath [0 0 100 100 10 10 20 20] (\000\001\014\003) E uappend pathbbox"#,
        r#"[]"#,
        r#"[[[0 0 100 100 10 10 20 20] (\000\001\f\003)] /rangecheck]"#,
    ),
    (
        r#"newpath [0 0 100 100 10 10 20 20] (\000\001\037) E uappend pathbbox"#,
        r#"[]"#,
        r#"[[[0 0 100 100 10 10 20 20] (\000\001\037)] /rangecheck]"#,
    ),
    (
        r#"newpath <95 00 0006 80000000 80000000 7fffffff 7fffffff 00000000 00000000> (\000\001) E uappend currentpoint"#,
        r#"[[(\225\000\000\006\200\000\000\000\200\000\000\000\177\377\377\377\177\377\377\377\000\000\000\000\000\000\000\000) (\000\001)] /limitcheck]"#,
        r#"[0.0 0.0 null]"#,
    ),
    (
        r#"newpath <95 30 0006 00000000 00000000 7f7fffff 7f7fffff 41200000 41200000> (\000\001) E uappend currentpoint"#,
        r#"[[(\2250\000\006\000\000\000\000\000\000\000\000\177\177\377\377\177\177\377\377A \000\000A \000\000) (\000\001)] /limitcheck]"#,
        r#"[10.0 10.0 null]"#,
    ),
    (
        r#"2 setlinewidth ELINE ESQ inustroke"#,
        r#"[true null]"#,
        r#"[false null]"#,
    ),
    (
        r#"newpath [0 0 100 100] (\377\013\000) E uappend currentpoint"#,
        r#"[/nocurrentpoint]"#,
        r#"[[[0 0 100 100] (\377\013\000)] /typecheck]"#,
    ),
    (
        r#"newpath [0 0 100 100] (\042\013\000) E uappend currentpoint"#,
        r#"[/nocurrentpoint]"#,
        r#"[[[0 0 100 100] ("\013\000)] /typecheck]"#,
    ),
    (
        r#"newpath [0 0 100 100 5 5] (\377\013\000\001) E uappend currentpoint"#,
        r#"[5.0 5.0 null]"#,
        r#"[[[0 0 100 100 5 5] (\377\013\000\001)] /typecheck]"#,
    ),
];

/// The line pscat prints for `src`, in a fresh interpreter.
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
    let dir = common::scratch_dir("upath-region-gs");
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
    // The file is gs 10.07.1's output; another release may print other
    // figures, so only that one can confirm or refute it.
    let version = std::process::Command::new("gs")
        .arg("--version")
        .output()
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
        .unwrap_or_default();
    if version != "10.07.1" {
        eprintln!("upath_region: gs {version} is not 10.07.1; the file is not re-measured");
        return;
    }
    let all = cases();
    let mut program = String::from(PRELUDE);
    for (src, _) in &all {
        program.push_str(&format!("{{ {src} }} T\n"));
    }
    // One result line per case, or the comparison below would pair the
    // wrong ones. Cases are independent (the harness puts the graphics state
    // back and clears the stack), including those where gs itself drops the
    // operands of a failed encoded path.
    let lines = gs_lines(&program);
    assert_eq!(lines.len(), all.len(), "gs printed a line per case");
    for ((src, want), got) in all.iter().zip(&lines) {
        assert_eq!(got, want, "{src}");
    }
}

// --- the region form is the point form over the aperture's pixels ----------

const SIDE: u32 = 80;

const STAR: &str = "newpath 40 70 moveto 52 14 lineto 8 50 lineto 72 50 lineto 28 14 lineto closepath \
                    20 20 moveto 30 20 40 35 25 40 curveto";

const DASHES: &str = "newpath 8 8 moveto 70 8 lineto 70 30 lineto 12 62 lineto \
                      20 40 moveto 60 70 lineto 10 70 moveto 30 75 50 60 70 72 curveto \
                      5 setlinewidth [7 3] 2 setdash 1 setlinejoin 1 setlinecap";

/// For each pixel of the page (row 0 the top) the answer of `point` (`infill`
/// and its kin) at its centre, after `path`.
fn pixel_hits(path: &str, point: &str) -> Vec<bool> {
    let mut it = Interp::with_page(SIDE, SIDE).expect("page");
    it.capture_stdout();
    let src = format!(
        "{path} 0 1 {} {{ /r exch def 0 1 {} {{ /c exch def \
         c .5 add r .5 add itransform {point} {{ (1) }} {{ (0) }} ifelse print }} for }} for",
        SIDE - 1,
        SIDE - 1,
    );
    it.run_str(&src)
        .unwrap_or_else(|e| panic!("run failed: {}", it.error_report(&e)));
    it.captured_stdout().iter().map(|b| *b == b'1').collect()
}

/// A whole-pixel rectangle of the page as a user path: `x y w h` from the
/// top left, under the page's own CTM.
fn block(x: u32, y: u32, w: u32, h: u32) -> String {
    let (y0, y1) = (SIDE - y - h, SIDE - y);
    format!(
        "{{ -1000 -1000 1000 1000 setbbox {x} {y0} moveto {} {y0} lineto {} {y1} lineto {x} {y1} lineto closepath }}",
        x + w,
        x + w,
    )
}

/// `userpath infill` over a grid of blocks answers what the OR of the point
/// test over the block's pixels does: the aperture is exactly those pixels.
fn region_is_the_union_of_pixels(what: &str, path: &str, point: &str, region: &str) {
    let pixels = pixel_hits(path, point);
    let mut blocks = Vec::new();
    for (size, stride, off) in [
        (7u32, 7u32, 0u32),
        (7, 7, 3),
        (13, 13, 5),
        (1, 9, 0),
        (2, 9, 1),
    ] {
        let mut y = off;
        while y + size <= SIDE {
            let mut x = off;
            while x + size <= SIDE {
                blocks.push((x, y, size, size));
                x += stride;
            }
            y += stride;
        }
    }
    let mut it = Interp::with_page(SIDE, SIDE).expect("page");
    it.capture_stdout();
    let mut src = String::from(path);
    src.push(' ');
    for (x, y, w, h) in &blocks {
        // The aperture is in device pixels: the page's own CTM, whatever the
        // path was made under. The path is in device space and stays.
        src.push_str(&format!(
            "gsave initmatrix {} {region} grestore {{ (1) }} {{ (0) }} ifelse print ",
            block(*x, *y, *w, *h)
        ));
    }
    it.run_str(&src)
        .unwrap_or_else(|e| panic!("{what}: run failed: {}", it.error_report(&e)));
    let got = it.captured_stdout().to_vec();
    assert_eq!(got.len(), blocks.len(), "{what}");
    let (mut yes, mut no) = (0, 0);
    for ((x, y, w, h), g) in blocks.iter().zip(&got) {
        let want = (*y..y + h).any(|r| (*x..x + w).any(|c| pixels[(r * SIDE + c) as usize]));
        assert_eq!(
            *g == b'1',
            want,
            "{what}: the {w}x{h} block at {x},{y}: region {} but its pixels say {want}",
            *g == b'1'
        );
        if want { yes += 1 } else { no += 1 }
    }
    assert!(
        yes > 20 && no > 20,
        "{what}: {yes} hit, {no} miss: not exercised"
    );
}

#[test]
fn a_region_test_is_the_union_of_the_point_tests_over_its_pixels() {
    region_is_the_union_of_pixels("infill", STAR, "infill", "infill");
    region_is_the_union_of_pixels("ineofill", STAR, "ineofill", "ineofill");
    region_is_the_union_of_pixels(
        "infill under a rotation",
        &format!("15 rotate 0.7 1.3 scale 10 -10 translate {STAR}"),
        "infill",
        "infill",
    );
    region_is_the_union_of_pixels("instroke", DASHES, "instroke", "instroke");
}
