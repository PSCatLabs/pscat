//! mathkit (issue #237, `lib/mathkit.ps`): TeX-subset math laid out as
//! strokeglyphs skeletons with board-writing irregularity.
//!
//! The library's own `%%SelfTest` blocks pin its guards (every
//! unsupported construct fails with a name that says what it was), its
//! TeX layout rules, determinism and the stacks after an error. These
//! tests cover what needs Rust or a second interpreter: the fixed test set
//! laid out in a headless pass with its ink inside its measured box, the
//! error text a user actually sees, the catalog examples, the specimen,
//! and Ghostscript building the same layout and path.

mod common;

use common::within_cpu_budget;
use pscat::Interp;
use std::time::Duration;

const LIBS: [&str; 3] = ["lib/handscript.ps", "lib/strokeglyphs.ps", "lib/mathkit.ps"];

/// The fixed test set (issue #237's acceptance), as the specimen draws it.
/// Each TeX backslash is doubled for the PostScript string.
const TEST_SET: [(&str, &str); 14] = [
    (
        "quadratic formula",
        r"x = \\frac{-b \\pm \\sqrt{b^2 - 4ac}}{2a}",
    ),
    ("Euler's identity", r"e^{i\\pi} + 1 = 0"),
    (
        "Gaussian integral",
        r"\\int_{-\\infty}^{\\infty} e^{-x^2}\\,dx = \\sqrt{\\pi}",
    ),
    (
        "Gauss's law",
        r"\\nabla \\cdot \\vec{E} = \\frac{\\rho}{\\varepsilon_0}",
    ),
    (
        "Faraday's law",
        r"\\nabla \\times \\vec{E} = -\\frac{\\partial \\vec{B}}{\\partial t}",
    ),
    (
        "Ampere-Maxwell law",
        r"\\nabla \\times \\vec{B} = \\mu_0 \\vec{J} + \\mu_0 \\varepsilon_0 \\frac{\\partial \\vec{E}}{\\partial t}",
    ),
    (
        "Taylor series",
        r"f(x) = \\sum_{n=0}^{\\infty} \\frac{f^{(n)}(a)}{n!}\\,(x-a)^n",
    ),
    (
        "2x2 inverse",
        r"\\begin{pmatrix} a & b \\\\ c & d \\end{pmatrix}^{-1} = \\frac{1}{ad - bc} \\begin{pmatrix} d & -b \\\\ -c & a \\end{pmatrix}",
    ),
    (
        "derivative",
        r"f'(x) = \\lim_{h \\to 0} \\frac{f(x+h) - f(x)}{h}",
    ),
    (
        "Wallis product",
        r"\\frac{\\pi}{2} = \\prod_{n=1}^{\\infty} \\frac{4n^2}{4n^2 - 1}",
    ),
    (
        "Cauchy-Schwarz",
        r"\\left( \\sum_{i=1}^n a_i b_i \\right)^2 \\le \\left( \\sum_{i=1}^n a_i^2 \\right) \\left( \\sum_{i=1}^n b_i^2 \\right)",
    ),
    (
        "Fourier transform",
        r"\\hat{f}(\\xi) = \\int_{-\\infty}^{\\infty} f(x)\\, e^{-2\\pi i x \\xi}\\,dx",
    ),
    (
        "roots and cases",
        r"\\sqrt[3]{x^3} = x \\qquad |x| = \\begin{cases} x & x \\ge 0 \\\\ -x & x < 0 \\end{cases}",
    ),
    (
        "Stirling",
        r"n! \\approx \\sqrt{2\\pi n} \\left( \\frac{n}{e} \\right)^n",
    ),
];

fn load(it: &mut Interp, files: &[&str]) {
    for f in files {
        let src = std::fs::read(f).unwrap_or_else(|_| panic!("{f} present"));
        it.run_source(&src)
            .unwrap_or_else(|e| panic!("{f} failed: {}", it.error_report(&e)));
    }
}

fn with_libs() -> Interp {
    let mut it = Interp::new();
    load(&mut it, &LIBS);
    it
}

fn run(it: &mut Interp, src: &str) {
    it.run_str(src)
        .unwrap_or_else(|e| panic!("eval of {src:?} failed: {}", it.error_report(&e)));
}

/// Pops the numbers `count array astore` left on the stack.
fn numbers(it: &mut Interp) -> Vec<f64> {
    let arr = it.pop().expect("an array");
    let repr = arr.repr();
    repr.trim_matches(|c| c == '[' || c == ']')
        .split_whitespace()
        .map(|t| {
            t.parse::<f64>()
                .unwrap_or_else(|_| panic!("not a number: {t}"))
        })
        .collect()
}

fn ink_count(it: &Interp) -> usize {
    it.gfx()
        .pixmap
        .pixels()
        .iter()
        .filter(|p| p.red() < 128)
        .count()
}

/// The acceptance's "layout boxes are computed in a headless pass": every
/// formula of the test set measures to a sane box with no page at all, and
/// the path mkpath builds at /Irregular 0 lies inside that box (to the
/// glyph jitter and the frame overshoot, a tenth of an em).
#[test]
fn the_fixed_test_set_lays_out_in_a_headless_pass() {
    let mut it = with_libs();
    for (name, tex) in TEST_SET {
        run(
            &mut it,
            &format!(
                "({tex}) << /Size 30 /Seed 1 /Irregular 0 >> mkmetrics \
                 dup /Width get exch dup /Height get exch /Depth get 3 array astore"
            ),
        );
        let m = numbers(&mut it);
        let (w, h, d) = (m[0], m[1], m[2]);
        assert!(w > 40.0 && w < 900.0, "{name}: width {w}");
        assert!(h > 10.0 && h < 120.0, "{name}: height {h}");
        assert!((0.0..120.0).contains(&d), "{name}: depth {d}");

        run(
            &mut it,
            &format!(
                "newpath ({tex}) 100 300 << /Size 30 /Seed 1 /Irregular 0 >> mkpath \
                 pathbbox 4 array astore newpath"
            ),
        );
        let b = numbers(&mut it);
        let tol = 3.0;
        assert!(
            b[0] >= 100.0 - tol,
            "{name}: ink starts left of the box: {b:?}"
        );
        assert!(
            b[2] <= 100.0 + w + tol,
            "{name}: ink ends past the box: {b:?} w={w}"
        );
        assert!(
            b[1] >= 300.0 - d - tol,
            "{name}: ink below the box: {b:?} d={d}"
        );
        assert!(
            b[3] <= 300.0 + h + tol,
            "{name}: ink above the box: {b:?} h={h}"
        );
    }
    assert!(
        it.operand_stack().is_empty(),
        "the test set leaked operands"
    );
}

/// A root's bar is on the page, not only in the path (issue #1741): stroke a
/// clean root and require ink along the bar's row, from the hook's apex to
/// the radicand's right edge, and none above the bar. The layout at size
/// 100 puts the bar at `y` 72 above the baseline (the radical's top), from
/// the apex to past the radicand's right edge (x 93.9 for `x`).
#[test]
fn a_root_bar_is_painted_over_the_radicand() {
    for (tex, apex, right) in [(r"\\sqrt{x}", 39.9, 93.9), (r"\\sqrt[3]{x}", 45.9, 99.9)] {
        let mut it = with_libs();
        run(
            &mut it,
            &format!(
                "0 setgray 3 setlinewidth 1 setlinecap 1 setlinejoin newpath ({tex}) 100 100 \
                 << /Size 100 /Irregular 0 /Jitter 0 /Slope 0 >> mkpath stroke"
            ),
        );
        let pm = &it.gfx().pixmap;
        let (w, h) = (pm.width() as usize, pm.height() as usize);
        let ink = |x: usize, y: usize| pm.pixels()[y * w + x].red() < 128;
        // device rows count down from the top: the bar's centre is at user y 172
        let bar_row = h - 172;
        let (x0, x1): (f64, f64) = (100.0 + apex, 100.0 + right);
        for x in (x0.ceil() as usize + 3)..=(x1.floor() as usize) {
            assert!(
                (bar_row - 2..=bar_row + 2).any(|y| ink(x, y)),
                "{tex}: no ink on the bar's row at x {x}"
            );
            assert!(
                !(bar_row - 12..bar_row - 3).any(|y| ink(x, y)),
                "{tex}: ink above the bar at x {x}"
            );
        }
    }
}

/// `mkatoms` (issue #1743) cuts a formula into its TeX atoms for a host
/// that moves them separately: stroking every record's `/Path`, appended in
/// order, paints the very pixels `mkpath` paints. Checked byte for byte on
/// the page, for the test set and for the constructs the test set lacks
/// (a root's index, `\binom`, accents and frames, braces, stacked limits,
/// `\overset`, `\not`, primes, `\text`, every spacing command), with no
/// `/Seed` (so the glyph jitter comes from the device position), the
/// default irregularity (slope and drift), and a scaled, turned CTM.
/// Stroking each record on its own is the same picture but for the
/// anti-aliased pixels where two records' inks touch.
#[test]
fn mkatoms_paints_the_same_pixels_as_mkpath() {
    let extra = [
        r"\\sqrt[3]{x+1} + \\binom{n}{k} - \\tfrac{1}{2} \\cdot \\dfrac{a}{b}",
        r"\\boxed{E = mc^2} \\hat{x} \\bar{y} \\tilde{z} \\dot{a} \\ddot{b} \\overline{xy} \\underline{z}",
        r"\\overbrace{a+b}^{n} \\underbrace{c+d}_{m} \\overset{*}{=} \\underset{k}{\\max} \\stackrel{?}{=}",
        r"\\sum_{\\substack{i<m \\\\ j<n}} a_{ij} \\not= c \\not\\in D, f'' \\ne {a+b}^2 \\big[ x \\Big]",
        r"\\text{if } \\sin^2 \\theta + \\cos^2\\theta = 1 \\pmod{n}, a \\bmod b",
        r"a\\,b\\:c\\;d\\!e\\ f~g\\quad h\\qquad i \\left\\{ \\frac{1}{x} \\right. \\left| y \\right\\|",
        r"\\int_0^1 \\iint_D \\oint_C \\prod_{k=1}^{\\infty} \\lim\\limits_{n} \\sum\\nolimits_i",
        r"f(x) = \\begin{cases} 1 & x > 0 \\\\ 0 & x \\le 0 \\end{cases} \\begin{bmatrix} 1 & 0 \\\\ 0 & 1 \\end{bmatrix}",
    ];
    let formulas = TEST_SET.iter().map(|(_, t)| *t).chain(extra);
    let paint = |body: &str| {
        let mut it = with_libs();
        run(
            &mut it,
            &format!(
                "1 setgray clippath fill 0 setgray 1.4 setlinewidth 1 setlinecap \
                 1 setlinejoin 0.8 0.75 scale 4 rotate newpath {body} stroke"
            ),
        );
        assert!(it.operand_stack().is_empty(), "{body}: leaked operands");
        it.gfx().pixmap.data().to_vec()
    };
    for (i, tex) in formulas.enumerate() {
        for opts in [
            "<< /Size 22 >>",
            "<< /Size 20 /Seed 4 /Irregular 0 /Jitter 0 >>",
        ] {
            let whole = paint(&format!(
                "({tex}) 30 {y} {opts} mkpath",
                y = 120 + 40 * (i % 4)
            ));
            let parts = paint(&format!(
                "({tex}) 30 {y} {opts} mkatoms {{ /Path get exec }} forall",
                y = 120 + 40 * (i % 4)
            ));
            assert!(
                whole.iter().any(|&b| b < 128),
                "{tex}: mkpath painted nothing"
            );
            assert!(whole == parts, "{tex} {opts}: mkatoms painted other pixels");
            let each = paint(&format!(
                "({tex}) 30 {y} {opts} mkatoms {{ newpath /Path get exec stroke }} forall newpath",
                y = 120 + 40 * (i % 4)
            ));
            // Stroked one record at a time, the anti-aliased edges where two
            // records' inks touch composite twice: a handful of pixels differ
            // (0 to 12 per formula on this set, notes/1743-mathkit-atoms.md).
            // Many more would mean a mark lost; the path-element comparison in
            // the mkatoms selftest is what catches a small mark lost or doubled.
            let diff = whole
                .chunks(4)
                .zip(each.chunks(4))
                .filter(|(a, b)| a != b)
                .count();
            assert!(
                diff <= 32,
                "{tex} {opts}: stroked record by record, {diff} pixels differ"
            );
        }
    }
}

#[test]
fn the_layout_is_deterministic_and_seeded() {
    let path = |seed: i64, irregular: f64| {
        let mut it = with_libs();
        run(
            &mut it,
            &format!(
                "newpath ({}) 50 200 << /Seed {seed} /Irregular {irregular} >> mkpath \
                 [ {{ }} {{ }} {{ }} {{ }} pathforall ]",
                TEST_SET[0].1
            ),
        );
        numbers(&mut it)
    };
    let a = path(5, 1.0);
    assert!(a.len() > 200, "the quadratic formula's path is too short");
    assert_eq!(a, path(5, 1.0), "the same seed must give the same path");
    assert_ne!(a, path(6, 1.0), "another seed must give another path");

    // At /Irregular 0 only the glyph jitter depends on the seed; the
    // layout (what mkmetrics measures) does not.
    let width = |seed: i64| {
        let mut it = with_libs();
        run(
            &mut it,
            &format!(
                "({}) << /Seed {seed} /Irregular 0 >> mkmetrics /Width get 1 array astore",
                TEST_SET[6].1
            ),
        );
        numbers(&mut it)[0]
    };
    assert_eq!(width(1), width(99));
}

/// What a user sees when the TeX is outside the subset: an error naming
/// the construct, never a silent gap.
#[test]
fn unsupported_tex_fails_with_an_error_that_names_it() {
    for (src, expect) in [
        (
            r"(\\hookrightarrow f) 0 0 << >> mkpath",
            r"mk-unsupported-command:\hookrightarrow",
        ),
        (
            r"(a \\aleph b) 0 0 << >> mkpath",
            r"mk-unsupported-command:\aleph",
        ),
        ("(a @ b) 0 0 << >> mkpath", "mk-unsupported-character:@"),
        (
            r"(\\begin{array} x \\end{array}) 0 0 << >> mkpath",
            "mk-unsupported-environment:array",
        ),
        // the commonest mistake: one backslash, eaten by the string
        (
            r"(\sqrt{2}) 0 0 << >> mkpath",
            "mk-bare-word-needs-a-backslash:sqrt",
        ),
        (r"(\nabla f) 0 0 << >> mkpath", "mk-control-character"),
        (
            r"(\\frac{1}) 0 0 << >> mkpath",
            r"mk-missing-argument:\frac",
        ),
    ] {
        let mut it = with_libs();
        let err = it
            .run_str(src)
            .expect_err(&format!("{src} should have failed"));
        let report = it.error_report(&err);
        assert!(
            report.contains(expect),
            "{src}: expected {expect:?} in the error, got {report}"
        );
    }
}

/// Issues #934 and #935: the logic, set and geometry symbols and the three
/// alphabets lay out; `\mathbb` and `\mathcal` name a lowercase letter
/// they cannot draw; an alphabet never outlives the formula that stopped
/// inside it; `top` and `bot` stay plain words in a subscript.
#[test]
fn logic_symbols_and_alphabets_lay_out() {
    let mut it = with_libs();
    for tex in [
        r"P \\wedge Q \\land R \\vee S \\lor T",
        r"\\Gamma \\vdash \\phi \\quad \\Gamma \\nvdash \\psi \\quad M \\models \\phi",
        r"\\top \\ne \\bot \\quad p \\leftrightarrow q \\quad \\nexists x",
        r"A \\oplus B \\otimes C \\quad A^\\dagger \\psi^\\ddagger",
        r"S = \\emptyset = \\varnothing \\quad \\angle ABC \\cong \\triangle DEF",
        r"\\Re z + i \\Im z",
        r"\\mathbf{v}_i \\cdot \\mathbf{A}^{-1} \\mathbf{x2} \\in \\mathbb{R}^n",
        r"\\mathbb{NZQRC} \\quad \\mathcal{ABCDEFGHIJKLMNOPQRSTUVWXYZ}",
        r"\\mathbf{\\alpha + max} \\quad \\mathcal{L} = T - V \\quad \\mathcal{H}\\psi",
        r"x_{top} + y_{bot}",
        "∧ ∨ ⊢ ⊬ ⊨ ⊤ ↔ ∄ ⊕ ⊗ † ‡ ∅ ∠ △ ≅ ℜ ℑ ℂ ℍ ℕ ℙ ℚ ℝ ℤ",
    ] {
        run(&mut it, &format!("({tex}) << >> mkmetrics /Width get"));
        let w = it.pop().expect("a width").repr();
        assert!(w.parse::<f64>().is_ok_and(|w| w > 0.0), "{tex}: width {w}");
    }
    // \mathbf is the letter re-traced: a little wider than the plain one
    let width = |it: &mut Interp, tex: &str| {
        run(
            it,
            &format!("({tex}) << /Irregular 0 >> mkmetrics /Width get"),
        );
        it.pop().expect("a width").repr().parse::<f64>().unwrap()
    };
    assert!(width(&mut it, r"\\mathbf{x}") > width(&mut it, r"\\mathrm{x}"));
    for (tex, expect) in [
        (r"\\mathbb{x}", "mk-mathbb-takes-capital-letters:x"),
        (r"\\mathcal{2}", "mk-mathcal-takes-capital-letters:2"),
    ] {
        let mut it = with_libs();
        let err = it
            .run_str(&format!("({tex}) 0 0 << >> mkpath"))
            .expect_err(tex);
        assert!(it.error_report(&err).contains(expect), "{tex}");
    }
    // a formula that stops inside \mathbb leaves no alphabet behind
    let mut fresh = with_libs();
    let plain = width(&mut fresh, "x + 1");
    run(&mut it, r"{ (\\mathbb{R x}) 0 0 << >> mkpath } stopped pop");
    assert_eq!(width(&mut it, "x + 1"), plain);
}

/// Issue #378: an ASCII `*` inside `\text{}`, `\mathrm{}` and
/// `\operatorname{}` is TeX's raised text asterisk, not a refusal and not
/// the centred math `\ast` that `*` is outside them (#364).
#[test]
fn a_star_in_text_runs_is_a_raised_asterisk() {
    let mut it = with_libs();
    for tex in [
        r"\\text{a*b}",
        r"\\mathrm{a*b}",
        r"\\operatorname{a*b}",
        r"\\text{*}",
    ] {
        run(
            &mut it,
            &format!(
                "newpath ({tex}) 100 300 << /Size 30 /Seed 1 /Irregular 0 >> mkpath \
                 pathbbox 4 array astore newpath"
            ),
        );
        let b = numbers(&mut it);
        assert!(b[2] > b[0] && b[3] > b[1], "{tex}: drew nothing: {b:?}");
        assert!(it.operand_stack().is_empty(), "{tex} leaked operands");
    }
    // the star's ink: a lone text star sits above a lone math star
    let lly = |it: &mut Interp, tex: &str| {
        run(
            it,
            &format!(
                "newpath ({tex}) 0 0 << /Size 100 /Irregular 0 >> mkpath \
                 pathbbox pop pop exch pop 1 array astore newpath"
            ),
        );
        numbers(it)[0]
    };
    let text = lly(&mut it, r"\\text{*}");
    let math = lly(&mut it, "*");
    assert!(text > math + 10.0, "text star {text} vs math star {math}");
    // and set as a plain letter it is narrower than the spaced math a \ast b
    run(
        &mut it,
        r"(\\text{a*b}) << /Size 100 /Irregular 0 >> mkmetrics /Width get
          (a*b) << /Size 100 /Irregular 0 >> mkmetrics /Width get 2 array astore",
    );
    let w = numbers(&mut it);
    assert!(
        w[0] < w[1],
        "text a*b {} not narrower than math {}",
        w[0],
        w[1]
    );
}

/// The `% @example:` lines are what `--capabilities` hands an agent to try
/// first; each must run clean.
#[test]
fn every_example_tag_runs_clean() {
    let src = std::fs::read_to_string("lib/mathkit.ps").expect("mathkit present");
    let examples: Vec<&str> = src
        .lines()
        .filter_map(|l| l.strip_prefix("% @example:"))
        .map(str::trim)
        .collect();
    assert_eq!(examples.len(), 9, "one example per public procedure");
    for example in examples {
        let mut it = Interp::with_page(300, 200).expect("page");
        it.run_str(example)
            .unwrap_or_else(|e| panic!("@example {example:?} failed: {}", it.error_report(&e)));
        assert!(
            ink_count(&it) > 0 || example.contains("mkmetrics"),
            "{example} drew nothing"
        );
    }
}

/// The specimen draws the whole test set, an /Irregular row and a chalk
/// board through mkalign's /Ink. A guard, not a benchmark: about 0.67 s of
/// CPU under `--profile ci` locally, and about 2.0 s on the GitHub runner
/// (the main push run 38551816510 read 2.03, 2.01, 2.23 s against the old
/// 2 s cap, issue #386). The render has not grown since mathkit landed;
/// the runner is simply about 3x slower. The 2 s CI cap in DRYMEDIA 6.2 is
/// for `tests/drykit*.rs`; that table budgets a specimen at 10 s as a
/// release render. 5 s (the paintkit hang guards' size) leaves 2.5x over
/// the runner's time, so a regression of about 2.5x on the runner (7x
/// locally) fails it (thread CPU time, best of 3, as AGENTS.md asks).
#[test]
fn the_specimen_renders_with_ink_and_a_clean_stack() {
    let src = std::fs::read("examples/mathkit_specimen.ps").expect("specimen present");
    let it = within_cpu_budget("mathkit specimen", Duration::from_secs(5), 3, || {
        let mut it = Interp::with_page(1000, 1960).expect("page");
        it.run_source(&src)
            .unwrap_or_else(|e| panic!("specimen failed: {}", it.error_report(&e)));
        it
    });
    assert!(it.operand_stack().is_empty(), "specimen leaked operands");
    assert!(ink_count(&it) > 30_000, "specimen drew too little ink");
}

/// mkalign aligns its lines on `&` (or before the first relation): with no
/// irregularity, the = signs of every line start at the same x.
#[test]
fn mkalign_lines_up_the_relations() {
    let mut it = with_libs();
    run(
        &mut it,
        r"newpath [ (y &= (x+1)^2) (&= x^2 + 2x + 1) (= (x + 1)(x + 1)) ] 200 400
          << /Size 30 /Irregular 0 /Seed 2 >> mkalign
          [ exch { dup /Origin get 0 get exch /Align get add } forall ] newpath",
    );
    let xs = numbers(&mut it);
    assert_eq!(xs.len(), 3);
    for x in &xs {
        assert!((x - 200.0).abs() < 1e-6, "an alignment point moved: {xs:?}");
    }
}

/// Ghostscript renders `file` on a `page` (WxH) without an error.
fn assert_gs_renders(file: &str, page: &str) {
    let status = std::process::Command::new("gs")
        .args([
            "-dNOSAFER",
            "-dNOPAUSE",
            "-dBATCH",
            "-q",
            "-sDEVICE=png16m",
            &format!("-g{page}"),
            "-r72",
            "-o/dev/null",
            file,
        ])
        .stdin(std::process::Stdio::null())
        .status()
        .expect("run gs");
    assert!(status.success(), "gs rejected {file}");
}

/// Ghostscript lays out `tex` to the same box and the same path as pscat,
/// from the same seed (gs computes in single precision, hence the
/// tolerance of 0.02 pt).
fn assert_gs_same_layout_and_path(tex: &str) {
    let body = format!(
        "({tex}) << /Size 30 /Seed 3 >> mkmetrics \
         dup /Width get exch dup /Height get exch /Depth get \
         newpath ({tex}) 40 200 << /Size 30 /Seed 3 >> mkpath \
         {{ }} {{ }} {{ }} {{ }} pathforall"
    );
    assert_gs_same_numbers(tex, &body);
}

/// Ghostscript and pscat run `body` (after loading mathkit) and leave the
/// same numbers on the operand stack, to 0.02 pt.
fn assert_gs_same_numbers(tex: &str, body: &str) {
    let probe = format!(
        "(lib/handscript.ps) run (lib/strokeglyphs.ps) run (lib/mathkit.ps) run {body} \
         count {{ 1000 mul round cvi = }} repeat"
    );
    let gs = std::process::Command::new("gs")
        .args([
            "-dNOSAFER",
            "-dNODISPLAY",
            "-dBATCH",
            "-dNOPAUSE",
            "-q",
            "-c",
        ])
        .arg(&probe)
        .stdin(std::process::Stdio::null())
        .output()
        .expect("run gs");
    assert!(
        gs.status.success(),
        "gs probe failed: {}",
        String::from_utf8_lossy(&gs.stdout)
    );
    let gs_nums: Vec<i64> = String::from_utf8_lossy(&gs.stdout)
        .lines()
        .map(|l| l.trim().parse().expect("an integer"))
        .collect();

    let mut it = with_libs();
    run(
        &mut it,
        &format!("{body} count array astore {{ 1000 mul round cvi }} forall"),
    );
    let mut ours: Vec<i64> = it
        .operand_stack()
        .iter()
        .map(|o| o.repr().parse().expect("an integer"))
        .collect();
    // gs printed top of stack first
    ours.reverse();
    assert!(ours.len() > 300, "the probe path is suspiciously short");
    assert_eq!(ours.len(), gs_nums.len(), "{tex}: path lengths differ");
    for (i, (a, b)) in ours.iter().zip(&gs_nums).enumerate() {
        assert!(
            (a - b).abs() <= 20,
            "{tex}: value {i} differs: pscat {a} vs gs {b} (thousandths of a point)"
        );
    }
}

/// #237's compatibility criterion: Ghostscript runs the specimen, and lays
/// out the same formula to the same box and the same path from the same
/// seed.
#[test]
fn ghostscript_builds_the_same_layout_and_path() {
    if !common::gs_available() {
        return;
    }
    assert_gs_renders("examples/mathkit_specimen.ps", "1000x1960");
    assert_gs_same_layout_and_path(TEST_SET[6].1);
}

/// Issue #340's structures in Ghostscript: the structures specimen renders,
/// and a brace drawn under a quarter-turned CTM, a struck relation, a
/// substack and \pmod lay out to the same box and path as in pscat.
#[test]
fn ghostscript_builds_the_same_structures() {
    if !common::gs_available() {
        return;
    }
    assert_gs_renders("examples/mathkit_structures.ps", "1000x1320");
    assert_gs_same_layout_and_path(
        r"\\overbrace{a + \\underbrace{b + c}_{k}}^{n} \\not< \\sum_{\\substack{i<m \\\\ j<n}} x \\pmod{p}",
    );
}

/// Issue #340's structures specimen: braces, stacked labels, \not, style
/// switches and mkalign's columns, with a pen and on a chalk board.
#[test]
fn the_structures_specimen_renders_with_ink_and_a_clean_stack() {
    let src = std::fs::read("examples/mathkit_structures.ps").expect("specimen present");
    let mut it = Interp::with_page(1000, 1320).expect("page");
    it.run_source(&src)
        .unwrap_or_else(|e| panic!("specimen failed: {}", it.error_report(&e)));
    assert!(it.operand_stack().is_empty(), "specimen leaked operands");
    assert!(ink_count(&it) > 20_000, "specimen drew too little ink");
}

/// Issue #439's additions in Ghostscript: the columns-and-braces specimen
/// renders, and \mod, \pod and a brace's side label lay out to the same box
/// and path as in pscat.
#[test]
fn ghostscript_builds_the_same_mod_pod_and_side_labels() {
    if !common::gs_available() {
        return;
    }
    assert_gs_renders("examples/mathkit_columns_braces.ps", "1000x1180");
    assert_gs_same_layout_and_path(
        r"a \\equiv b \\mod{n} \\pod{7} + \\underbrace{x + y}\\nolimits_{k} \\overbrace{z}\\nolimits^{2}",
    );
}

/// Issue #439's columns-and-braces specimen: \mod and \pod, side labels,
/// a column's wander, alignat and mkbrace on a chalk board.
#[test]
fn the_columns_and_braces_specimen_renders_with_ink_and_a_clean_stack() {
    let src = std::fs::read("examples/mathkit_columns_braces.ps").expect("specimen present");
    let mut it = Interp::with_page(1000, 1180).expect("page");
    it.run_source(&src)
        .unwrap_or_else(|e| panic!("specimen failed: {}", it.error_report(&e)));
    assert!(it.operand_stack().is_empty(), "specimen leaked operands");
    assert!(ink_count(&it) > 20_000, "specimen drew too little ink");
}

/// Issue #439's mkbrace in Ghostscript: braces turned to a diagonal and to
/// the three other directions give the same paths and the same returned
/// points as in pscat.
#[test]
fn ghostscript_builds_the_same_mkbrace() {
    if !common::gs_available() {
        return;
    }
    assert_gs_same_numbers(
        "mkbrace",
        "newpath 40 60 260 140 << /Size 30 /Seed 3 >> mkbrace \
         300 200 300 40 << /Size 30 /Seed 4 >> mkbrace \
         260 20 40 20 << /Size 30 /Seed 5 /Irregular 2 >> mkbrace \
         60 40 60 240 << /Size 30 /Seed 6 /Jitter 0 >> mkbrace \
         { } { } { } { } pathforall",
    );
}
