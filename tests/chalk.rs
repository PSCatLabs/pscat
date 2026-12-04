//! `pscat chalk` and `pscat::chalk` (issue #555): raw LaTeX to a chalk
//! board, deterministically.
//!
//! The pure parts (row splitting, escaping, the config schema) are unit
//! tests in `src/chalk.rs`. These run the boards: pinned renders of the
//! issue's five formulas, determinism across processes, the CLI writing
//! exactly what the library returns, a clean layout at `irregular: 0`, and
//! the one-line errors for TeX outside mathkit's subset.

use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

use pscat::Interp;
use pscat::chalk::{self, Config, Format};
use tiny_skia::Pixmap;

mod common;
use common::CommandDeadline as _;

const PSCAT: &str = env!("CARGO_BIN_EXE_pscat");

fn scratch(tag: &str) -> PathBuf {
    common::scratch_dir(&format!("pscat-chalk-{tag}"))
}

/// `pscat <args>` in `dir`, an empty directory outside the checkout, with
/// the environment that could point it at one removed (as
/// tests/subcommands.rs does): the libraries come from the binary.
fn pscat(dir: &Path, args: &[&str], stdin: Option<&[u8]>) -> Output {
    let mut cmd = Command::new(PSCAT);
    cmd.args(args)
        .current_dir(dir)
        .env_remove("PSCAT_HOME")
        .env_remove("PSCAT_ROOT")
        .env_remove("PSCAT_LIB")
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    match stdin {
        None => cmd
            .stdin(Stdio::null())
            .output_deadline()
            .expect("run pscat"),
        Some(bytes) => {
            let mut child = cmd.stdin(Stdio::piped()).spawn().expect("spawn pscat");
            common::feed_stdin(&mut child, bytes);
            common::wait_output(child)
        }
    }
}

fn stderr(out: &Output) -> String {
    String::from_utf8_lossy(&out.stderr).into_owned()
}

fn ok(out: &Output) {
    assert!(out.status.success(), "pscat failed: {}", stderr(out));
}

fn fnv1a(data: &[u8]) -> u64 {
    data.iter().fold(0xcbf2_9ce4_8422_2325u64, |h, &b| {
        (h ^ u64::from(b)).wrapping_mul(0x0000_0100_0000_01b3)
    })
}

/// A small board, cheap enough for five renders under `--profile ci`.
fn small() -> Config {
    Config::from_json(r#"{"layout": {"width": 400, "height": 200, "dpi": 72, "size": 40}}"#)
        .unwrap()
}

/// The issue's acceptance set, as a user types it: single backslashes.
const FORMULAS: [(&str, &str, i64); 5] = [
    ("quadratic", r"x = \frac{-b \pm \sqrt{b^2-4ac}}{2a}", 1),
    (
        "integral",
        r"\int_{-\infty}^{\infty} e^{-x^2}\,dx = \sqrt{\pi}",
        2,
    ),
    (
        "pmatrix",
        r"A^{-1} = \frac{1}{ad-bc}\begin{pmatrix} d & -b \\ -c & a \end{pmatrix}",
        3,
    ),
    (
        "cases",
        r"|x| = \begin{cases} x & x \ge 0 \\ -x & x < 0 \end{cases}",
        4,
    ),
    (
        "align",
        "\\begin{align*}\n  f(x) &= (x+1)^2 \\\\\n       &= x^2 + 2x + 1\n\\end{align*}",
        5,
    ),
];

/// Golden renders: each formula at its seed on the small board, pinned by
/// a hash of the pixels (not the PNG bytes, so an encoder change does not
/// move them). Any edit to mathkit, strokeglyphs, drychalk, drykit or the
/// driver generator that moves a pixel moves these: look at the boards
/// (`pscat chalk ... --width 400 --height 200 --dpi 72 --size 40 --seed N`),
/// and if they are right, re-pin from this test's failure message.
#[test]
fn the_five_formulas_render_as_pinned() {
    // All five re-pinned for #692 (exact-area fill coverage), then for #731
    // (tiny-skia f32 pipeline, then part 2's 16-bit fill compositing); the
    // Windows cases value is from #731's windows-latest CI run.
    // #1224 (a zero-length segment no longer aims a stroke's cap or join): 0 to 3
    // pixels of each board moved, by at most 10/255 (the cases board by 2). The
    // macOS and Linux pins are re-taken; the Windows cases value is from this
    // PR's windows-latest run.
    let pinned: [u64; 5] = [
        0x51599077cd625d9d,
        0xce8a3ed9f44a44ef,
        0x46541afe992234e7,
        // The cases board comes out a few pixels different on Windows
        // (macOS and Linux agree): its C runtime's transcendental functions
        // round differently in the last place for one glyph. Both are
        // pinned, so each platform still catches a change.
        if cfg!(windows) {
            0xf82e062d86e358b4
        } else {
            0x195a31c6e1a944b5
        },
        0xca392a75b7cc7176,
    ];
    let got: Vec<u64> = FORMULAS
        .iter()
        .map(|(name, tex, seed)| {
            let mut cfg = small();
            cfg.seed = *seed;
            let png =
                chalk::render(tex, &cfg, Format::Png).unwrap_or_else(|e| panic!("{name}: {e}"));
            let pm = Pixmap::decode_png(&png).expect("decode");
            assert_eq!((pm.width(), pm.height()), (400, 200), "{name}");
            fnv1a(pm.data())
        })
        .collect();
    assert_eq!(got, pinned, "a chalk board moved: {got:#x?}");
}

/// The no-board overlay (#713), pinned like the boards. It draws with
/// drychalk's /Firm, which the boards do not, so the boards' pins above are the
/// proof that /Firm touches nothing else. The quadratic's √ and its
/// superscript are the glyphs the pin was made to keep solid: look at the
/// overlay (`pscat chalk --no-board ... --width 400 --height 200 --dpi 72
/// --size 40 --seed 1`, over a dark page) before re-pinning.
#[test]
fn the_overlay_renders_as_pinned() {
    let mut cfg = small();
    cfg.board = None;
    cfg.seed = 1;
    let png = chalk::render(FORMULAS[0].1, &cfg, Format::Png).expect("overlay");
    let pm = Pixmap::decode_png(&png).expect("decode");
    assert_eq!((pm.width(), pm.height()), (400, 200));
    // Re-pinned for #692 (exact-area fill coverage) and #731 (f32 pipeline,
    // then 16-bit fill compositing):
    // the √ and the superscript checked over a dark page each time, as solid
    // as before or fuller.
    assert_eq!(
        fnv1a(pm.data()),
        0x9347e6038c90ccb7,
        "the overlay moved: {:#x}",
        fnv1a(pm.data())
    );
}

/// Same LaTeX, config and seed: the same bytes, from two separate
/// processes, and the CLI writes exactly what the library returns.
#[test]
fn boards_are_byte_identical_across_runs_and_callers() {
    let dir = scratch("determinism");
    let (_, tex, _) = FORMULAS[0];
    let args = |out: &str| {
        vec![
            "chalk", tex, "-o", out, "--width", "400", "--height", "200", "--dpi", "72", "--size",
            "40", "--seed", "1",
        ]
        .into_iter()
        .map(String::from)
        .collect::<Vec<_>>()
    };
    for out in ["a.png", "b.png"] {
        let a = args(out);
        let a: Vec<&str> = a.iter().map(String::as_str).collect();
        ok(&pscat(&dir, &a, None));
    }
    let a = std::fs::read(dir.join("a.png")).unwrap();
    let b = std::fs::read(dir.join("b.png")).unwrap();
    assert!(a == b, "two runs of the same board differ");
    let mut cfg = small();
    cfg.seed = 1;
    let lib = chalk::render(tex, &cfg, Format::Png).unwrap();
    assert!(a == lib, "the CLI's board is not the library's");

    // a different seed is a different board
    let mut other = cfg.clone();
    other.seed = 2;
    assert!(chalk::render(tex, &other, Format::Png).unwrap() != lib);
}

/// The measuring half of a driver (everything before the board), then the
/// line records mkalign returns for the same lines and options: each
/// line's angle and the x of its alignment point.
fn records(tex: &str, cfg: &Config) -> Vec<(f64, f64, f64)> {
    let d = chalk::driver(tex, cfg).unwrap();
    let cut = d.source.find("(lib/artkit.ps) run").expect("board half");
    let mut src = d.source[..cut].to_string();
    src.push_str(
        "ckdict begin newpath cklines ckox ckoy ckopts mkalign end
         { dup /Angle get = dup /Origin get 0 get exch /Align get add = 0 = } forall",
    );
    let mut it = Interp::new();
    it.capture_stdout();
    it.run_str(&src)
        .unwrap_or_else(|e| panic!("{}", it.error_report(&e)));
    let nums: Vec<f64> = String::from_utf8_lossy(it.captured_stdout())
        .split_whitespace()
        .map(|t| t.parse().unwrap())
        .collect();
    nums.chunks(3).map(|c| (c[0], c[1], c[2])).collect()
}

/// `irregular: 0` is TeX's clean layout: no line tilts, and the rows of an
/// align share one alignment column. The default hand tilts them.
#[test]
fn irregular_zero_is_a_clean_untilted_layout() {
    let (_, tex, _) = FORMULAS[4];
    let mut clean = small();
    clean.irregular = 0.0;
    let recs = records(tex, &clean);
    assert_eq!(recs.len(), 2);
    for (angle, _, _) in &recs {
        assert_eq!(*angle, 0.0, "a clean line tilts: {recs:?}");
    }
    assert!(
        (recs[0].1 - recs[1].1).abs() < 1e-6,
        "the = column wanders: {recs:?}"
    );
    let hand = records(tex, &small());
    assert!(
        hand.iter().any(|(a, _, _)| *a != 0.0),
        "the default hand never tilts: {hand:?}"
    );
}

/// Each row's width as `mkalign` lays it out, in points.
fn row_widths(tex: &str, cfg: &Config) -> Vec<f64> {
    let d = chalk::driver(tex, cfg).unwrap();
    let cut = d.source.find("(lib/artkit.ps) run").expect("board half");
    let mut src = d.source[..cut].to_string();
    src.push_str(
        "ckdict begin newpath cklines ckox ckoy ckopts mkalign end
         { /Width get = } forall",
    );
    let mut it = Interp::new();
    it.capture_stdout();
    it.run_str(&src)
        .unwrap_or_else(|e| panic!("{}", it.error_report(&e)));
    String::from_utf8_lossy(it.captured_stdout())
        .split_whitespace()
        .map(|t| t.parse().unwrap())
        .collect()
}

/// TeX's spaces (issue #1742) through the chalkboard path, which doubles the
/// backslash for the PostScript string: a user types `a\;b` and gets 5 mu of
/// space and no mark. mu is 1/18 of the writing size (a clean layout).
#[test]
fn math_spaces_are_tex_glue_and_draw_nothing_on_the_board() {
    let mut clean = small();
    clean.irregular = 0.0;
    let em = clean.size;
    let width = |tex: &str| row_widths(tex, &clean)[0];
    // pathforall elements in the row's path: a space adds none
    let marks = |tex: &str| {
        let d = chalk::driver(tex, &clean).unwrap();
        let cut = d.source.find("(lib/artkit.ps) run").expect("board half");
        let mut src = d.source[..cut].to_string();
        src.push_str(
            "ckdict begin newpath cklines ckox ckoy ckopts mkalign pop end
             /n 0 def { pop pop /n n 1 add def } { pop pop /n n 1 add def }
             { 6 { pop } repeat /n n 1 add def } { } pathforall n =",
        );
        let mut it = Interp::new();
        it.capture_stdout();
        it.run_str(&src)
            .unwrap_or_else(|e| panic!("{}", it.error_report(&e)));
        String::from_utf8_lossy(it.captured_stdout())
            .trim()
            .parse::<u32>()
            .unwrap()
    };
    let (w0, n0) = (width("ab"), marks("ab"));
    assert!(n0 > 0, "the reference row has no marks");
    for (tex, mu) in [
        (r"a\,b", 3.0),
        (r"a\:b", 4.0),
        (r"a\;b", 5.0),
        (r"a\!b", -3.0),
        (r"a\ b", 6.0),
        (r"a~b", 6.0),
        (r"a\quad b", 18.0),
        (r"a\qquad b", 36.0),
        (r"a\;\;b", 10.0),
    ] {
        let got = width(tex) - w0;
        let want = mu / 18.0 * em;
        assert!(
            (got - want).abs() < 1e-6,
            "{tex} is {got} wide, TeX's {mu} mu is {want}"
        );
        assert_eq!(marks(tex), n0, "{tex} drew something");
    }
}

/// A root's bar (issue #1741) through the chalkboard path: the radical's
/// stroke runs on from the hook's apex over the whole radicand, clearing it
/// by TeX's rule 11 (0.1475 em in display style). Read off the row's path,
/// with no jitter and no slope: subpath 0 is the radical, the rest is the
/// radicand (and an index, left of the hook).
#[test]
fn a_root_draws_its_bar_over_the_radicand_on_the_board() {
    let mut clean = small();
    clean.irregular = 0.0;
    let em = clean.size;
    for tex in [
        r"\sqrt{x}",
        r"\sqrt{ab+c}",
        r"\sqrt{x^2+y^2}",
        r"\sqrt[3]{x}",
        r"\sqrt[n]{ab+c}",
    ] {
        let d = chalk::driver(tex, &clean).unwrap();
        let cut = d.source.find("(lib/artkit.ps) run").expect("board half");
        let mut src = d.source[..cut].to_string();
        src.push_str(
            "ckdict begin
             /ckopts { << /Size cksize /Seed 1 /Irregular 0 /Jitter 0 /Slope 0 >> } def
             newpath cklines ckox ckoy ckopts mkalign pop end
             /pass { /vis exch def /n -1 def
               { /n n 1 add def vis } { vis }
               { 6 array astore /a exch def
                 0 2 4 { /i exch def a i 2 getinterval aload pop vis } for }
               { } pathforall } def
             /ty -1e9 def /bl 1e9 def /br -1e9 def
             /cl 1e9 def /cr -1e9 def /ct -1e9 def
             { /y exch def pop n 0 eq { y ty max /ty exch def } if } pass
             { /y exch def /x exch def
               n 0 eq y ty sub abs 1e-6 lt and {
                 x bl min /bl exch def x br max /br exch def } if } pass
             { /y exch def /x exch def
               n 0 gt x bl ge and {
                 x cl min /cl exch def x cr max /cr exch def y ct max /ct exch def
               } if } pass
             ty = bl = br = cl = cr = ct =",
        );
        let mut it = Interp::new();
        it.capture_stdout();
        it.run_str(&src)
            .unwrap_or_else(|e| panic!("{}", it.error_report(&e)));
        let v: Vec<f64> = String::from_utf8_lossy(it.captured_stdout())
            .split_whitespace()
            .map(|t| t.parse().unwrap())
            .collect();
        let (ty, bl, br, cl, cr, ct) = (v[0], v[1], v[2], v[3], v[4], v[5]);
        assert!(
            bl <= cl && br >= cr,
            "{tex}: the bar {bl}..{br} misses the radicand {cl}..{cr}"
        );
        assert!(
            br - bl > cr - cl,
            "{tex}: the bar is not longer than the radicand"
        );
        // TeX's psi in display style (0.1475 em) is the least; a little over
        // it is the hand's, and 0.4 em would be a gap
        let clearance = ty - ct;
        assert!(
            clearance >= 0.1475 * em && clearance <= 0.4 * em,
            "{tex}: the bar clears the radicand by {clearance} (em {em})"
        );
    }
}

/// A row that starts with a bracket after `\\` is written in full: the
/// bracket is TeX's row spacing only when it holds a length (issue #936).
/// Before the fix `[x,y]` was swallowed and the row read `= 0`.
#[test]
fn a_row_starting_with_a_bracket_keeps_it() {
    let mut clean = small();
    clean.irregular = 0.0;
    let full = row_widths(r"a \\ [x,y] = 0", &clean);
    let cut = row_widths(r"a \\ = 0", &clean);
    assert_eq!(full.len(), 2);
    assert!(
        full[1] > 1.8 * cut[1],
        "the bracket was swallowed: {full:?} vs {cut:?}"
    );
    // a real length is still spacing, never ink
    assert_eq!(row_widths(r"a \\[2pt] = 0", &clean), cut);
    // and the issue's commutator renders
    let png = chalk::render(
        r"i\hbar\partial_t\Psi = \hat{H}\Psi \\ [\hat{x},\hat{p}] = i\hbar",
        &small(),
        Format::Png,
    )
    .unwrap();
    assert!(Pixmap::decode_png(&png).is_ok());
}

/// Inside a matrix or `cases`, `\\[4pt]` is row spacing too, never ink
/// (issue #950): the board is the one without it, byte for byte. A bracket
/// that holds no length stays the row's content there as well.
#[test]
fn row_spacing_inside_a_matrix_draws_nothing() {
    let spaced = concat!(
        r"A = \begin{pmatrix} \frac{1}{2} & 0 \\[4pt] 0 & 1 \end{pmatrix}, \quad ",
        r"|x| = \begin{cases} x & x \ge 0 \\*[0.5\baselineskip] -x & x < 0 \end{cases}"
    );
    let plain = concat!(
        r"A = \begin{pmatrix} \frac{1}{2} & 0 \\ 0 & 1 \end{pmatrix}, \quad ",
        r"|x| = \begin{cases} x & x \ge 0 \\ -x & x < 0 \end{cases}"
    );
    let cfg = small();
    let (a, b) = (
        chalk::driver(spaced, &cfg).unwrap(),
        chalk::driver(plain, &cfg).unwrap(),
    );
    assert!(a.source == b.source, "the spacing changed the board");
    assert_eq!(
        chalk::render(spaced, &cfg, Format::Png).unwrap(),
        chalk::render(plain, &cfg, Format::Png).unwrap()
    );
    let mut clean = small();
    clean.irregular = 0.0;
    let full = row_widths(r"\begin{bmatrix} a & b \\ [x,y] & c \end{bmatrix}", &clean);
    let cut = row_widths(r"\begin{bmatrix} a & b \\ & c \end{bmatrix}", &clean);
    assert!(
        full[0] > cut[0],
        "the bracket was swallowed: {full:?} vs {cut:?}"
    );
}

/// LaTeX centres each `gather` row on its own width (issue #699); `align`
/// keeps its rows on one relation column, and its driver never asks for the
/// centring.
#[test]
fn gather_rows_are_centred_and_align_is_not() {
    let rows = r"a = b \\ ccc + dd = eeee \\ f";
    let gather = format!("\\begin{{gather*}} {rows} \\end{{gather*}}");
    let align = format!("\\begin{{align*}} {rows} \\end{{align*}}");
    let mut clean = small();
    clean.irregular = 0.0;

    let recs = records(&gather, &clean);
    assert_eq!(recs.len(), 3);
    for r in &recs {
        assert!(
            (r.1 - recs[0].1).abs() < 1e-6,
            "a gather row is off the centre line: {recs:?}"
        );
    }
    // the rows have different widths, so a shared centre means ragged edges
    let starts = records(&align, &clean);
    assert!(
        (starts[0].1 - starts[1].1).abs() < 1e-6,
        "align lost its relation column: {starts:?}"
    );

    let has = |tex: &str| {
        chalk::driver(tex, &clean)
            .unwrap()
            .source
            .contains("/LineAlign /center")
    };
    assert!(has(&gather));
    assert!(!has(&align));
    assert!(!has(rows));
    // one row is centred by the block already: its driver is the plain one
    assert!(!has(r"\begin{gather} a = b \end{gather}"));
}

/// The writing fits the board: a long formula is shrunk to stay inside
/// the margins, and a short one is centred.
#[test]
fn the_block_is_fitted_inside_the_margins() {
    let cfg = small();
    let long = r"f(x) = a_0 + a_1 x + a_2 x^2 + a_3 x^3 + a_4 x^4 + a_5 x^5 + a_6 x^6 + \cdots";
    let d = chalk::driver(long, &cfg).unwrap();
    let cut = d.source.find("(lib/artkit.ps) run").unwrap();
    let mut src = d.source[..cut].to_string();
    src.push_str("ckdict begin cksize = ckox ckx0 add = ckox ckx1 add = end");
    let mut it = Interp::new();
    it.capture_stdout();
    it.run_str(&src).unwrap();
    let v: Vec<f64> = String::from_utf8_lossy(it.captured_stdout())
        .split_whitespace()
        .map(|t| t.parse().unwrap())
        .collect();
    assert!(v[0] < 40.0, "not shrunk: size {}", v[0]);
    assert!(
        v[1] >= cfg.margin - 0.5,
        "left edge {} past the margin",
        v[1]
    );
    assert!(
        v[2] <= f64::from(cfg.width) - cfg.margin + 0.5,
        "right edge {} past the margin",
        v[2]
    );
}

/// The ghost writing never touches the formula (issue #698): the driver is
/// run up to the board, which is when the ghosts are placed, and each
/// placed ghost's real path box is compared with the formula's box. The
/// board keeps a margin of 0.6 of the writing size around the maths, so a
/// faint fragment can never pass for a superscript. Many seeds on formulas
/// that fill the board and ones that do not; no render.
#[test]
fn ghost_writing_keeps_clear_of_the_formula() {
    let cases: [(&str, &str, u32, u32, f64); 5] = [
        ("x = 1", "x = 1", 800, 400, 64.0),
        ("F = ma", "F = ma", 800, 400, 64.0),
        ("f(x)", r"f(x) = \int_0^1 g(t)\,dt", 800, 400, 64.0),
        (
            "quadratic",
            r"x = \frac{-b \pm \sqrt{b^2-4ac}}{2a}",
            600,
            300,
            64.0,
        ),
        ("small", r"e^{i\pi} + 1 = 0", 400, 200, 40.0),
    ];
    let mut placed_total = 0;
    for (name, tex, w, h, size) in cases {
        for seed in 1..=12 {
            let mut cfg = small();
            cfg.width = w;
            cfg.height = h;
            cfg.size = size;
            cfg.seed = seed;
            let d = chalk::driver(tex, &cfg).unwrap();
            let end = d.source.find("dcboard\n").expect("the board line");
            let cut = d.source[..end].rfind('\n').expect("a line before it") + 1;
            let mut src = d.source[..cut].to_string();
            src.push_str(
                "ckdict begin
                 cksize =
                 gsave newpath cklines ckox ckoy ckopts mkalign pop pathbbox grestore
                 4 { = } repeat
                 ckgplaced {
                   aload pop /ckgsd exch def /ckgsz exch def
                   gsave newpath << /Size ckgsz /Seed ckgsd /Irregular 1.3 >> mkpath
                   pathbbox grestore 4 { = } repeat
                 } forall end",
            );
            let mut it = Interp::new();
            it.capture_stdout();
            it.run_str(&src)
                .unwrap_or_else(|e| panic!("{name} {seed}: {}", it.error_report(&e)));
            let v: Vec<f64> = String::from_utf8_lossy(it.captured_stdout())
                .split_whitespace()
                .map(|t| t.parse().unwrap())
                .collect();
            // the writing's path box, printed from the top of the stack down
            let (cksize, f) = (v[0], [v[4], v[2], v[3], v[1]]);
            for g in v[5..].chunks(4) {
                // `=` printed the bbox from the top of the stack down
                let (ury, urx, lly, llx) = (g[0], g[1], g[2], g[3]);
                let gap_x = (f[0] - urx).max(llx - f[1]).max(0.0);
                let gap_y = (f[2] - ury).max(lly - f[3]).max(0.0);
                let gap = gap_x.max(gap_y);
                assert!(
                    gap >= 0.6 * cksize,
                    "{name} seed {seed}: a ghost at [{llx} {lly} {urx} {ury}] is {gap:.1} from \
                     the formula {f:?} (writing size {cksize})"
                );
                placed_total += 1;
            }
        }
    }
    // the board is still used: most boards keep some ghosts
    assert!(
        placed_total >= 40,
        "ghosts all but vanished: {placed_total}"
    );
}

/// Writing with no ink (a bare space) has no path to measure: the ghosts
/// fall back to the line boxes, and the board still renders (issue #698).
#[test]
fn a_formula_with_no_ink_still_gets_a_board() {
    for tex in [r"\quad", "~", r"\,"] {
        chalk::render(tex, &small(), Format::Png).unwrap_or_else(|e| panic!("{tex}: {e}"));
    }
}

/// TeX outside the subset fails with one line naming the command or
/// character, exits non-zero and writes no file.
#[test]
fn unsupported_input_fails_with_the_named_error() {
    let dir = scratch("errors");
    for (tex, says, code) in [
        (
            r"a \aleph b",
            r"unsupported LaTeX command \aleph",
            "unsupported_command",
        ),
        ("a @ b", "unsupported character: @", "unsupported_character"),
        (
            r"\(a\) + \(b",
            r"math delimiter \( is never closed: end it with \)",
            "unclosed_math_delimiter",
        ),
        (
            r"a \left\( b \right.",
            "unsupported delimiter: \\(",
            "unsupported_delimiter",
        ),
        (
            r"1 + 2\)",
            r"math delimiter \) closes nothing",
            "unmatched_math_delimiter",
        ),
        (
            r"\(x\) where \(y\)",
            "text outside the math delimiters (where...)",
            "text_outside_math",
        ),
        // issue #718: a lone `$` is LaTeX's "Missing $ inserted", and the
        // \big family fences a delimiter as \left and \right do
        (
            "a $ b",
            "math delimiter $ is never closed",
            "unclosed_math_delimiter",
        ),
        (
            "x = 5$",
            "math delimiter $ is never closed",
            "unclosed_math_delimiter",
        ),
        (
            r"\bigl\( b \bigr)",
            "unsupported delimiter: \\(",
            "unsupported_delimiter",
        ),
    ] {
        let out = pscat(&dir, &["chalk", tex, "-o", "bad.png"], None);
        assert!(!out.status.success(), "{tex} succeeded");
        let err = stderr(&out);
        assert!(err.contains(says), "{tex}: {err}");
        assert_eq!(err.trim().lines().count(), 1, "{tex}: not one line: {err}");
        assert!(
            !err.contains("%%[ Error"),
            "{tex}: a PostScript report: {err}"
        );
        assert!(!dir.join("bad.png").exists(), "{tex}: wrote a file");
        // the check pass's lines are internal: neither stream shows them
        assert!(
            !String::from_utf8_lossy(&out.stdout).contains("CKPROBLEM")
                && !err.contains("CKPROBLEM"),
            "{tex}: a check line leaked"
        );

        let e = chalk::render(tex, &small(), Format::Png).unwrap_err();
        assert_eq!(e.code(), code);
    }
}

/// `\$ \% \& \# \_` (issue #1160) are TeX's escaped literals: each draws
/// the character, in math and in `\text{}`, and the bare forms keep the
/// meaning they have in TeX (the delimiter, comment, column mark and
/// subscript mark), or are refused where TeX refuses them.
#[test]
fn the_escaped_literals_render_and_the_bare_ones_keep_their_meaning() {
    let dir = scratch("literals");
    for tex in [
        r"50\% of \$5",
        r"R\&D",
        r"a\_b \#1",
        r"\text{50\% of \$5, R\&D, a\_b, \#1}",
        r"\mathrm{\$\%\&\#\_}",
        r"\text{\{x\}} = \{x\}",
        r"$\$5$ \quad \(\% \)",
        "50\\% % a comment",
    ] {
        let out = pscat(&dir, &["chalk", tex, "-o", "lit.png"], None);
        assert!(out.status.success(), "{tex}: {}", stderr(&out));
        assert!(dir.join("lit.png").exists(), "{tex}: wrote nothing");
        let png = chalk::render(tex, &small(), Format::Png).unwrap();
        assert!(png.starts_with(b"\x89PNG"), "{tex}");
    }
    // a bare one inside \text is refused, as in TeX
    for (tex, says) in [
        (r"\text{a_b}", "unsupported character: _"),
        (r"\text{R&D}", "unsupported character: &"),
        (r"\text{#1}", "unsupported character: #"),
    ] {
        let out = pscat(&dir, &["chalk", tex, "-o", "bad.png"], None);
        assert!(!out.status.success(), "{tex} succeeded");
        assert!(stderr(&out).contains(says), "{tex}: {}", stderr(&out));
    }
}

/// Every unsupported character and command is reported in one pass, each
/// with its line and column in the input, and the command is named as the
/// user wrote it (issue #1080). The input is the issue's: three rounds of
/// retries in one file.
#[test]
fn every_problem_is_reported_at_once_with_its_place() {
    let dir = scratch("problems");
    let tex = "\\text{G\\\"odel's First Incompleteness Theorem}\n\
               \\text{G日del} \\\\\n\
               x ``quoted'' + \\aleph \\; ☃";
    std::fs::write(dir.join("in.tex"), tex).unwrap();
    let out = pscat(&dir, &["chalk", "--file", "in.tex", "-o", "bad.png"], None);
    assert!(!out.status.success());
    let err = stderr(&out);
    let want = [
        r#"1:8  unsupported LaTeX command \" ("#,
        "2:8  unsupported character: 日 (U+65E5)",
        "3:3  unsupported character: `` (",
        r"3:16  unsupported LaTeX command \aleph",
        "3:26  unsupported character: ☃ (U+2603)",
    ];
    assert!(
        err.starts_with("pscat chalk: 5 problems in the LaTeX (line:column):\n"),
        "{err}"
    );
    for w in want {
        assert!(err.contains(&format!("\n  {w}")), "{w:?} not in:\n{err}");
    }
    assert!(!err.contains("inside-text"), "{err}");
    assert!(!err.contains("%%[ Error"), "{err}");
    assert!(!dir.join("bad.png").exists(), "wrote a file");

    // the library: the same list, as data
    let e = chalk::render(tex, &small(), Format::Png).unwrap_err();
    let chalk::ChalkError::Problems(ps) = &e else {
        panic!("{e:?}");
    };
    let at: Vec<_> = ps
        .iter()
        .map(|p| (p.token.as_str(), p.line, p.column))
        .collect();
    assert_eq!(
        at,
        [
            ("\\\"", 1, 8),
            ("日", 2, 8),
            ("``", 3, 3),
            ("\\aleph", 3, 16),
            ("☃", 3, 26)
        ]
    );
    // byte offsets, for a caller that slices the input
    for p in ps {
        assert!(tex[p.offset..].starts_with(&p.token), "{p:?}");
    }
    assert_eq!(e.code(), "unsupported_command");

    // one problem stays one line, now with its place
    let e = chalk::render(r#"a \text{\"o}"#, &small(), Format::Png).unwrap_err();
    let one = e.to_string();
    assert!(
        one.starts_with(r#"unsupported LaTeX command \" at 1:9 (accents are not drawn"#),
        "{one}"
    );
    assert_eq!(one.lines().count(), 1, "{one}");
}

/// The supported library list (`pscat::chalkboard`, issue #1157) is the list
/// `pscat chalk` prints: same problems, same order, same places, same
/// messages. It names only documented items.
#[test]
fn the_library_problem_list_is_the_cli_list() {
    use pscat::chalkboard::BoardConfig;
    let dir = scratch("problems-lib");
    let tex = "\\text{G\\\"odel's First Incompleteness Theorem}\n\
               \\text{G日del} \\\\\n\
               x ``quoted'' + \\aleph \\; ☃";
    std::fs::write(dir.join("in.tex"), tex).unwrap();
    let out = pscat(&dir, &["chalk", "--file", "in.tex", "-o", "bad.png"], None);
    assert!(!out.status.success());
    let err = stderr(&out);
    // "  L:C  message" lines under the "N problems" header
    let cli: Vec<(usize, usize, String)> = err
        .lines()
        .skip(1)
        .filter_map(|l| {
            let (at, msg) = l.trim_start().split_once("  ")?;
            let (line, col) = at.split_once(':')?;
            Some((line.parse().ok()?, col.parse().ok()?, msg.to_string()))
        })
        .collect();
    assert_eq!(cli.len(), 5, "{err}");

    let board = BoardConfig::default();
    let driver = board.driver(tex).expect("the delimiters are balanced");
    let (w, h) = driver.page_size();
    let mut interp = pscat::Interp::with_page_scaled(w, h, 1.0).expect("valid page");
    interp.capture_stdout();
    let run_err = interp
        .run_str(driver.source())
        .expect_err("outside the subset");
    let e = driver
        .explain(interp.captured_stdout(), &run_err)
        .expect("a TeX error");
    let lib: Vec<(usize, usize, String)> = e
        .problems()
        .iter()
        .map(|p| (p.line, p.column, p.message().to_string()))
        .collect();
    assert_eq!(lib, cli);
    assert_eq!(e.code(), "unsupported_command");
    assert_eq!(e.problems()[0].code(), "unsupported_command");
    assert_eq!(e.problems()[1].code(), "unsupported_character");
    for p in e.problems() {
        assert!(tex[p.offset..].starts_with(&p.token), "{p:?}");
    }

    // the hidden list is the same one (pscat-mcp matches on it until 0.7.0)
    let hidden = chalk::render(tex, &small(), Format::Png).unwrap_err();
    let chalk::ChalkError::Problems(hs) = &hidden else {
        panic!("{hidden:?}");
    };
    assert_eq!(hs.len(), e.problems().len());
    for (h, p) in hs.iter().zip(e.problems()) {
        assert_eq!(
            (&h.token, h.line, h.column, h.offset, h.code(), h.message()),
            (
                &p.token,
                p.line,
                p.column,
                p.offset,
                p.code().to_string(),
                p.message().to_string()
            )
        );
    }

    // a delimiter problem is found before any run
    let Err(e) = board.driver(r"x = \(y") else {
        panic!("an unclosed \\( is an error")
    };
    assert_eq!(e.problems().len(), 1);
    assert_eq!((e.problems()[0].line, e.problems()[0].column), (1, 5));

    // not TeX problems: no list
    let bad = BoardConfig::from_json(r#"{"layout": {"width": 1}}"#)
        .and_then(|c| c.check().map(|()| c))
        .unwrap_err();
    assert!(bad.is_input_error() && bad.problems().is_empty(), "{bad}");
    let e = board.driver("").unwrap_err();
    assert!(e.problems().is_empty(), "{e}");
    // `explain` alone never sees the input: the code and token, no list
    let lone = pscat::chalkboard::explain(&pscat::PsError::Undefined(
        "mk-unsupported-command:\\aleph".into(),
    ))
    .unwrap();
    assert!(lone.problems().is_empty());
    assert_eq!(lone.token(), Some("\\aleph"));
    // nothing printed: the same, through the driver
    let e = driver.explain(b"", &run_err).unwrap();
    assert!(e.problems().is_empty());

    // partial or garbled output (a limit that fired mid-print, the program's
    // own lines first): whatever parses, never a panic, never None
    let printed = interp.captured_stdout().to_vec();
    assert!(
        printed
            .split(|&b| b == b'\n')
            .filter(|l| !l.is_empty())
            .all(|l| l.starts_with(pscat::chalkboard::PROBLEM_LINE_PREFIX.as_bytes())),
        "every check-pass line carries the prefix"
    );
    let cut = printed.len() / 2;
    let mut garbled = b"hello from the program\nCKPROBLEM\tx\ty\n\xff\xfe\n".to_vec();
    garbled.extend_from_slice(&printed[..cut]);
    garbled.extend_from_slice(b"CKPROBLEM\t99\t0\t1\tunsupported-command\t\\q\n");
    let e = driver
        .explain(&garbled, &run_err)
        .expect("still a TeX error");
    assert!(e.problems().len() <= cli.len(), "{e}");
    assert_eq!(e.code(), "unsupported_command");
    for junk in [
        &b"CKPROBLEM\t"[..],
        b"CKPROBLEM\t0\t99999\t1\tx\tq\n",
        b"\xff",
    ] {
        assert!(driver.explain(junk, &run_err).is_some());
    }
}

/// A failing formula's printed output has the program's own prints and no
/// check lines once it goes through `user_output` (issue #1252), while
/// `explain` still reads the raw bytes.
#[test]
fn user_output_leaves_the_programs_prints_without_the_check_lines() {
    use pscat::chalkboard::{BoardConfig, user_output};
    let driver = BoardConfig::default()
        .driver(r"x + \aleph + ☃")
        .expect("the delimiters are balanced");
    let (w, h) = driver.page_size();
    let mut interp = pscat::Interp::with_page_scaled(w, h, 1.0).expect("valid page");
    interp.capture_stdout();
    interp.run_str("(before\n) print").unwrap();
    let err = interp
        .run_str(driver.source())
        .expect_err("outside the subset");
    let printed = interp.captured_stdout().to_vec();
    assert!(
        String::from_utf8_lossy(&printed).contains("CKPROBLEM"),
        "the check pass printed its lines"
    );
    assert_eq!(user_output(&printed).as_ref(), b"before\n");
    let e = driver.explain(&printed, &err).expect("a TeX error");
    assert_eq!(e.problems().len(), 2, "{e}");
}

/// A structural error (a missing brace) is listed with the unsupported
/// characters before it, and a run of them is capped.
#[test]
fn structural_errors_join_the_list_and_a_long_list_is_cut() {
    let e = chalk::render("a @ \\frac{b}{c", &small(), Format::Png).unwrap_err();
    let chalk::ChalkError::Problems(ps) = &e else {
        panic!("{e:?}");
    };
    let kinds: Vec<_> = ps.iter().map(|p| p.kind.as_str()).collect();
    assert_eq!(
        kinds,
        ["unsupported-character", "missing-closing-brace"],
        "{e}"
    );
    assert_eq!(ps[0].column, 3);

    let many = "@ ".repeat(300);
    let e = chalk::render(&many, &small(), Format::Png).unwrap_err();
    let shown = e.to_string();
    assert!(shown.contains("problems in the LaTeX"), "{shown}");
    assert!(shown.contains("... and "), "{shown}");
    assert!(shown.lines().count() < 30, "{shown}");
}

/// A stepped-over one-token argument does not end the line, and a missing
/// argument is still reported when something else on the line was stepped
/// over (Codex batch 3, round 1).
#[test]
fn a_stepped_over_argument_neither_hides_nor_fakes_a_missing_one() {
    let kinds_tokens = |tex: &str| -> Vec<(String, String)> {
        let e = chalk::render(tex, &small(), Format::Png).unwrap_err();
        let chalk::ChalkError::Problems(ps) = &e else {
            panic!("{tex}: {e:?}");
        };
        ps.iter()
            .map(|p| (p.kind.clone(), p.token.clone()))
            .collect()
    };
    let cmd = |t: &str| ("unsupported-command".to_string(), t.to_string());
    let chr = |t: &str| ("unsupported-character".to_string(), t.to_string());
    // later problems on the line are still found
    assert_eq!(
        kinds_tokens(r"x^\aleph + \beth"),
        [cmd(r"\aleph"), cmd(r"\beth")]
    );
    assert_eq!(
        kinds_tokens(r"\sqrt\aleph + \beth"),
        [cmd(r"\aleph"), cmd(r"\beth")]
    );
    assert_eq!(
        kinds_tokens(r"\vec@ + \frac@\beth + ☃"),
        [chr("@"), chr("@"), cmd(r"\beth"), chr("☃")]
    );
    // a genuinely missing argument is not swallowed by an earlier step-over
    let got = kinds_tokens(r"@ + \frac{1}");
    assert_eq!(got.len(), 2, "{got:?}");
    assert_eq!(got[0], chr("@"));
    assert_eq!(got[1].0, "missing-argument", "{got:?}");
    // and a stepped-over argument alone is one problem, not two
    assert_eq!(kinds_tokens(r"x^\aleph"), [cmd(r"\aleph")]);
}

/// Separate inline pairs (the issue's `\(a\) + \(b\)`, in all four delimiter
/// forms) are one formula with the delimiters gone: the same board as the
/// bare formula, not a mathkit error about a stray `\)`.
#[test]
fn separate_inline_pairs_render_as_one_formula() {
    let bare = chalk::render("a + b", &small(), Format::Png).unwrap();
    for tex in [
        r"\(a\) + \(b\)",
        r"\[a\] + \[b\]",
        "$a$ + $b$",
        "$$a$$ + $$b$$",
    ] {
        let png = chalk::render(tex, &small(), Format::Png).unwrap();
        assert_eq!(png, bare, "{tex}: not the board of `a + b`");
    }
}

/// `pscat chalk --help` lists the LaTeX it knows (issue #934): every
/// control word it names is a command mathkit's table has, so the list
/// never promises one that fails.
#[test]
fn help_lists_only_supported_commands() {
    let dir = scratch("help");
    let out = pscat(&dir, &["chalk", "--help"], None);
    let text = String::from_utf8_lossy(&out.stdout).into_owned();
    let list = &text[text.find("Supported LaTeX").expect("the subset in --help")..];
    let mut words: Vec<&str> = list
        .split('\\')
        .skip(1)
        .map(|w| {
            w.split(|c: char| !c.is_ascii_alphabetic())
                .next()
                .unwrap_or("")
        })
        .filter(|w| !w.is_empty())
        .collect();
    words.sort_unstable();
    words.dedup();
    assert!(words.len() > 100, "too few commands listed: {words:?}");
    // handled by the parser itself, not the command table
    let parser = ["right", "end"];
    let src: String = words
        .iter()
        .filter(|w| !parser.contains(w))
        .map(|w| format!("mkcmds /{w} known not {{ ({w}) = }} if\n"))
        .collect();
    let mut it = Interp::new();
    it.capture_stdout();
    it.run_str(&format!(
        "(lib/handscript.ps) run (lib/strokeglyphs.ps) run (lib/mathkit.ps) run\n{src}"
    ))
    .unwrap_or_else(|e| panic!("{}", it.error_report(&e)));
    let missing = String::from_utf8_lossy(it.captured_stdout()).into_owned();
    assert!(
        missing.is_empty(),
        "--help lists unknown commands: {missing}"
    );
}

/// `--help` says which characters `\text{}` sets (issue #1080); that list is
/// what mathkit draws, so it never promises one that fails, or hides one that
/// works.
#[test]
fn help_says_which_characters_text_takes() {
    let dir = scratch("help-text");
    let out = pscat(&dir, &["chalk", "--help"], None);
    let text = String::from_utf8_lossy(&out.stdout).into_owned();
    let after = &text[text
        .find("digits and ")
        .expect("the \\text{} line in --help")
        + 11..];
    let said: String = after[..after.find(" and spaces").expect("end of the list")]
        .chars()
        .filter(|c| !c.is_whitespace())
        .collect();
    // every printable ASCII character but the three that shape a group
    let mut it = Interp::new();
    it.capture_stdout();
    it.run_str(
        "(lib/handscript.ps) run (lib/strokeglyphs.ps) run (lib/mathkit.ps) run
         33 1 126 {
           /c exch def
           c 92 eq c 123 eq or c 125 eq or not {
             newpath
             { (\\\\text{x}) dup 6 c put 0 0 << >> mkpath } stopped
               { clear } { (_) dup 0 c put print } ifelse
           } if
         } for",
    )
    .unwrap_or_else(|e| panic!("{}", it.error_report(&e)));
    let drawn = String::from_utf8_lossy(it.captured_stdout()).into_owned();
    let (letters, punct): (String, String) = drawn.chars().partition(char::is_ascii_alphanumeric);
    assert_eq!(letters.len(), 62, "letters and digits: {letters}");
    assert_eq!(
        punct, said,
        "--help and mathkit disagree on \\text{{}}'s punctuation"
    );
}

/// Single-backslash LaTeX works end to end: the commands whose first
/// letter a PostScript string would eat as an escape (\n \t \b \r \f)
/// reach mathkit whole.
#[test]
fn single_backslash_latex_works_end_to_end() {
    let dir = scratch("backslash");
    let tex = r"\nabla \theta + \beta \rho = \frac{1}{2}";
    let out = pscat(
        &dir,
        &[
            "chalk", tex, "-o", "ok.png", "--width", "400", "--height", "200", "--dpi", "72",
        ],
        None,
    );
    ok(&out);
    assert!(dir.join("ok.png").exists());
    let ps = pscat(&dir, &["chalk", tex, "--print-ps"], None);
    ok(&ps);
    let src = String::from_utf8_lossy(&ps.stdout);
    assert!(
        src.contains(r"(\\nabla \\theta + \\beta \\rho = \\frac{1}{2})"),
        "{src}"
    );
}

/// The LaTeX can come from stdin (`-`) or a file, comments and all, and
/// the config from a file, overridden by flags.
#[test]
fn input_and_config_come_from_files_and_stdin() {
    let dir = scratch("inputs");
    std::fs::write(dir.join("eq.tex"), "% the identity\ne^{i\\pi} + 1 = 0\n").unwrap();
    std::fs::write(
        dir.join("c.json"),
        r#"{"layout": {"width": 300, "height": 150, "dpi": 72}, "chalk": {"color": "pink"}}"#,
    )
    .unwrap();
    let from_file = pscat(
        &dir,
        &[
            "chalk",
            "--file",
            "eq.tex",
            "--config",
            "c.json",
            "--seed",
            "3",
            "--print-ps",
        ],
        None,
    );
    ok(&from_file);
    let from_stdin = pscat(
        &dir,
        &[
            "chalk",
            "-",
            "--config",
            "c.json",
            "--seed",
            "3",
            "--print-ps",
        ],
        Some(b"% the identity\ne^{i\\pi} + 1 = 0\n"),
    );
    ok(&from_stdin);
    assert_eq!(from_file.stdout, from_stdin.stdout);
    let src = String::from_utf8_lossy(&from_file.stdout);
    assert!(src.contains("%%BoundingBox: 0 0 300 150"), "{src}");
    assert!(src.contains("/pink dcchalkcolor"), "{src}");
    assert!(src.contains("/Seed 3 "), "{src}");

    let bad = pscat(
        &dir,
        &[
            "chalk",
            "x",
            "--json",
            r#"{"chalk": {"colour": 1}}"#,
            "-o",
            "x.png",
        ],
        None,
    );
    assert!(!bad.status.success());
    assert!(
        stderr(&bad).contains("unknown key chalk.colour"),
        "{}",
        stderr(&bad)
    );
    let none = pscat(&dir, &["chalk", "-o", "x.png"], None);
    assert!(!none.status.success());
    assert!(
        stderr(&none).contains("no LaTeX given"),
        "{}",
        stderr(&none)
    );
}

/// `board: false` is chalk alone: a transparent page with the marks in the
/// stick's colour.
#[test]
fn no_board_is_chalk_on_a_transparent_page() {
    let cfg = Config::from_json(
        r#"{"board": false, "layout": {"width": 300, "height": 150, "dpi": 72, "size": 40}}"#,
    )
    .unwrap();
    let png = chalk::render("x = 1", &cfg, Format::Png).unwrap();
    let pm = Pixmap::decode_png(&png).unwrap();
    assert_eq!(pm.pixel(0, 0).unwrap().alpha(), 0, "the corner is painted");
    let inked: Vec<_> = pm.pixels().iter().filter(|p| p.alpha() > 0).collect();
    assert!(inked.len() > 200, "no chalk: {} inked pixels", inked.len());
    // every mark is the stick's own colour (white chalk: grey-free once
    // the coverage is divided out), never a dark board tone
    for p in &inked {
        let c = p.demultiply();
        assert!(c.red() > 200 && c.green() > 200, "a dark mark: {c:?}");
    }
}

/// `--hand` is drychalk's `/Hand` (issue #1111): it adds the key to the
/// generated program only when asked, and what it draws is what the library
/// draws with `chalk.hand`. Without it the board is the plain board.
#[test]
fn hand_flags_set_chalk_hand_and_the_default_board_is_unchanged() {
    let dir = scratch("hand");
    let tex = r"\frac{a+b}{c} = \sqrt{x^2 + 1}";
    let ps = |extra: &[&str]| -> String {
        let mut args = vec!["chalk", tex, "--print-ps"];
        args.extend_from_slice(extra);
        let out = pscat(&dir, &args, None);
        ok(&out);
        String::from_utf8_lossy(&out.stdout).into_owned()
    };
    let plain = ps(&[]);
    assert!(!plain.contains("/Hand"), "the default program changed");
    assert_eq!(
        plain,
        ps(&["--hand-amount", "0"]),
        "an amount of 0 is no hand"
    );
    assert!(ps(&["--hand"]).contains(" /Dust 0.5 /Hand 1 >> dcchalk"));
    for (flags, amount) in [
        (vec!["--hand-amount", "0.4"], "0.4"),
        (vec!["--hand", "--hand-amount", "0.4"], "0.4"),
        (vec!["--hand-amount", "0.4", "--hand"], "0.4"),
    ] {
        let src = ps(&flags);
        assert!(
            src.contains(&format!(" /Hand {amount} >> dcchalk")),
            "{flags:?}: {src}"
        );
    }
    // the flag overrides the config, as every flag does
    let src = ps(&[
        "--json",
        r#"{"chalk": {"hand": 0.9}}"#,
        "--hand-amount",
        "0.2",
    ]);
    assert!(src.contains(" /Hand 0.2 >>"), "{src}");
    assert!(ps(&["--json", r#"{"chalk": {"hand": 0.9}}"#]).contains(" /Hand 0.9 >>"));
    let out = pscat(&dir, &["chalk", tex, "--hand-amount", "1.5"], None);
    assert!(!out.status.success());
    assert!(stderr(&out).contains("chalk.hand"), "{}", stderr(&out));

    // rendered: the flag draws what the library draws, and not the plain board
    let small = [
        "--width", "400", "--height", "200", "--dpi", "72", "--size", "40",
    ];
    let render = |name: &str, extra: &[&str]| -> Vec<u8> {
        let mut args = vec!["chalk", tex, "-o", name];
        args.extend_from_slice(&small);
        args.extend_from_slice(extra);
        ok(&pscat(&dir, &args, None));
        std::fs::read(dir.join(name)).unwrap()
    };
    let plain = render("plain.png", &[]);
    let by_hand = render("hand.png", &["--hand"]);
    assert_ne!(plain, by_hand, "the strokes did not move");
    let cfg = Config::from_json(
        r#"{"layout": {"width": 400, "height": 200, "dpi": 72, "size": 40},
            "chalk": {"hand": 1}}"#,
    )
    .unwrap();
    assert_eq!(by_hand, chalk::render(tex, &cfg, Format::Png).unwrap());
}
