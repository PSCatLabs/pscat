//! drykit (issue #234, slice D1; design `docs/dev/design/DRYMEDIA.md`): `dksurface`
//! and the swept-band oriented catch `dkcatch`, driven directly the way
//! D2's `dkstroke` will call it -- a catch, then the stroke's ink through it.
//!
//! The numbered tests are DRYMEDIA.md section 8's: 1 (shared surface),
//! 2 (nesting) and 3 (reach). D2 extends test 3's matrix with the keys it
//! adds (`/Tilt`, `/Wear`, `/Pressure`, `/Fallout`) and adds tests 4-8.
//! Guards, the private generator, "no draws from the caller's stream" and
//! the paintkit contract are `%%SelfTest` blocks in `lib/drykit.ps`.

mod common;

use common::within_cpu_budget;
use pscat::Interp;
use std::time::Duration;

fn load(it: &mut Interp) {
    for path in ["lib/artkit.ps", "lib/paintkit.ps", "lib/drykit.ps"] {
        let src = std::fs::read(path).unwrap_or_else(|e| panic!("{path}: {e}"));
        it.run_source(&src)
            .unwrap_or_else(|e| panic!("{path} failed to load: {}", it.error_report(&e)));
    }
}

/// A `w` x `h` point page at `scale` device pixels per point, white, with
/// drykit loaded and `src` run on it.
fn render(w: u32, h: u32, scale: f32, src: &str) -> Interp {
    let mut it = Interp::with_page_scaled(w, h, scale).expect("page");
    load(&mut it);
    it.run_str(&format!(
        "1 1 1 setrgbcolor clippath fill 0 0 0 setrgbcolor {src}"
    ))
    .unwrap_or_else(|e| panic!("{src}: {}", it.error_report(&e)));
    it
}

fn luma(p: tiny_skia::PremultipliedColorU8) -> f32 {
    0.3 * p.red() as f32 + 0.59 * p.green() as f32 + 0.11 * p.blue() as f32
}

fn lumas(it: &Interp) -> Vec<f32> {
    it.gfx().pixmap.pixels().iter().map(|&p| luma(p)).collect()
}

fn inked(it: &Interp) -> Vec<bool> {
    lumas(it).into_iter().map(|l| l < 128.0).collect()
}

/// The phi (Matthews) coefficient between two binary images over `mask`.
fn phi(a: &[bool], b: &[bool], mask: &[bool]) -> f64 {
    let (mut n11, mut n10, mut n01, mut n00) = (0f64, 0f64, 0f64, 0f64);
    for i in 0..a.len() {
        if !mask[i] {
            continue;
        }
        match (a[i], b[i]) {
            (true, true) => n11 += 1.0,
            (true, false) => n10 += 1.0,
            (false, true) => n01 += 1.0,
            (false, false) => n00 += 1.0,
        }
    }
    let den = ((n11 + n10) * (n01 + n00) * (n11 + n01) * (n10 + n00)).sqrt();
    if den == 0.0 {
        0.0
    } else {
        (n11 * n00 - n10 * n01) / den
    }
}

/// A 12pt-wide, 60pt-long band through the middle of a 40pt page at
/// `angle`, filled through `dkcatch` at `touch` (1 = no catch) on the
/// surface `surface` (a `dksurface` dict body) at `streak`.
fn band(surface: &str, seed: u32, angle: u32, touch: &str, streak: &str) -> Interp {
    render(
        40,
        40,
        10.0,
        &format!(
            "<< {surface} /Seed {seed} >> dksurface \
             gsave 20 20 translate {angle} rotate \
             [ [ [-30 0 6] [30 0 6] ] ] {touch} {streak} dkcatch \
             -30 -6 60 12 rectfill grestore"
        ),
    )
}

/// Test 1 (DRYMEDIA.md 2.2, Q4): two crossing strokes break up on the same
/// tooth. Bands at 0 and 60 degrees, each rendered alone, compared over
/// their overlap, at 10 device pixels per point -- 4 or more per cell, so
/// the comparison sees knuckles rather than anti-aliasing. The control is
/// the second band on another seed's surface. Q4's bar: mean phi over five
/// seeds >= 0.4, and >= 0.25 above the control's mean.
///
/// Every shipped surface is checked at the streak its medium uses
/// (DRYMEDIA.md 3.4: chalk on the boards and newsprint, charcoal on drawing
/// paper at the default 1.4; crayon on construction paper at about 1.8),
/// plus the surface the design measured on (pkcanvas's Relief 0.7).
/// Measured means: boards and newsprint 0.42, drawing 0.44 (0.46 at its
/// old /Mottle 6; /Relief 0.35 gave 0.34), construction
/// 0.42, the design's surface 0.51; controls -0.16 to 0.03. Phi falls as
/// /Relief falls or /Streak rises: the boards at /Streak 1.8 give 0.38.
#[test]
fn crossing_strokes_share_the_tooth() {
    let mean = |v: &[f64]| v.iter().sum::<f64>() / v.len() as f64;
    for (surface, streak) in [
        ("/Surface /slate", "1.4"),
        ("/Surface /greenboard", "1.4"),
        ("/Surface /newsprint", "1.4"),
        ("/Surface /drawing", "1.4"),
        ("/Surface /construction", "1.8"),
        ("/Weave 0.4 /Mottle 3.2 /Relief 0.7", "1.8"),
    ] {
        let overlap: Vec<bool> = {
            let a = inked(&band(surface, 3, 0, "1", streak));
            let b = inked(&band(surface, 3, 60, "1", streak));
            a.iter().zip(&b).map(|(x, y)| *x && *y).collect()
        };
        assert!(
            overlap.iter().filter(|&&o| o).count() > 10_000,
            "the bands should overlap"
        );
        let mut shared = Vec::new();
        let mut control = Vec::new();
        for seed in [3, 7, 11, 19, 23] {
            let a = inked(&band(surface, seed, 0, "0.6", streak));
            let b = inked(&band(surface, seed, 60, "0.6", streak));
            let c = inked(&band(surface, seed + 100, 60, "0.6", streak));
            shared.push(phi(&a, &b, &overlap));
            control.push(phi(&a, &c, &overlap));
        }
        eprintln!("{surface} streak {streak}: phi {shared:.2?} control {control:.2?}");
        assert!(
            mean(&shared) >= 0.4,
            "{surface}: mean phi {:.3} < 0.4: {shared:.2?}",
            mean(&shared)
        );
        assert!(
            mean(&shared) >= mean(&control) + 0.25,
            "{surface}: shared mean {:.3} not 0.25 above the control's {:.3}",
            mean(&shared),
            mean(&control)
        );
    }
}

/// The spread of ink coverage across 3pt blocks of a 60pt square filled
/// through one `dkcatch` at touch 0.6 on `surface`, as a standard deviation
/// of per-block coverage (0..1).
fn block_spread(surface: &str, seed: u32) -> f64 {
    let it = render(
        60,
        60,
        6.0,
        &format!(
            "<< {surface} /Seed {seed} >> dksurface \
             [ [ [0 30 32] [60 30 32] ] ] 0.6 1.4 dkcatch 0 0 60 60 rectfill"
        ),
    );
    let ink = inked(&it);
    let (side, blocks) = (18, 20); // 3pt at 6 px/pt, over 360 px
    let mut cover = Vec::new();
    for by in 0..blocks {
        for bx in 0..blocks {
            let mut n = 0;
            for y in 0..side {
                for x in 0..side {
                    n += usize::from(ink[(by * side + y) * 360 + bx * side + x]);
                }
            }
            cover.push(n as f64 / (side * side) as f64);
        }
    }
    let mean = cover.iter().sum::<f64>() / cover.len() as f64;
    (cover.iter().map(|c| (c - mean).powi(2)).sum::<f64>() / cover.len() as f64).sqrt()
}

/// Issue #313: on drykit's default drawing paper, a flat mid-touch fill
/// breaks up as specks, not in patches several points across. At the old
/// `/Mottle 6` the slow mottle decided which tooth stood proud over whole
/// patches, and fine hatching showed white islands the references do not.
/// The patchiness is the spread of ink coverage between 3pt blocks: the
/// coarse mottle's is about 1.8 times the default's, over five seeds.
#[test]
fn drawing_paper_breaks_up_in_specks_not_patches() {
    let mean = |v: &[f64]| v.iter().sum::<f64>() / v.len() as f64;
    let seeds = [1, 3, 7, 11, 19];
    let fine: Vec<f64> = seeds
        .iter()
        .map(|&s| block_spread("/Surface /drawing", s))
        .collect();
    let coarse: Vec<f64> = seeds
        .iter()
        .map(|&s| block_spread("/Surface /drawing /Mottle 6", s))
        .collect();
    eprintln!("block spread: default {fine:.3?} /Mottle 6 {coarse:.3?}");
    assert!(
        mean(&fine) < 0.7 * mean(&coarse),
        "default drawing paper spread {:.3} is not well below /Mottle 6's {:.3}",
        mean(&fine),
        mean(&coarse)
    );
}

/// A bent four-segment centerline, as stops `[x y hw]`.
fn zigzag(hw: f64) -> String {
    format!("[ [10 30 {hw}] [40 70 {hw}] [70 25 {hw}] [100 65 {hw}] [130 35 {hw}] ]")
}

/// The same centerline as a round-capped, round-joined stroke `width` wide.
const ZIG_INK: &str = "newpath 10 30 moveto 40 70 lineto 70 25 lineto 100 65 lineto \
                       130 35 lineto 1 setlinecap 1 setlinejoin stroke";

/// Test 2: a catch at touch t1 is inside the catch at t2 > t1, including
/// when the second is cut for a wider stroke (D2's dim level is both higher
/// and wider). Each knuckle takes its orientation from its nearest segment,
/// whatever the reach, so the bent run's joints can't re-orient a knuckle
/// between the two. Compared under the narrow stroke's ink.
#[test]
fn a_lighter_touch_catches_inside_a_heavier_one() {
    let mark = |touch: &str, hw: f64| {
        render(
            140,
            100,
            4.0,
            &format!(
                "<< /Seed 4 /Weave 0.6 /Mottle 6 /Relief 0.65 >> pkcanvas \
                 gsave [ {} ] {touch} 1.8 dkcatch 4 setlinewidth {ZIG_INK} grestore",
                zigzag(hw)
            ),
        )
    };
    let pairs = [
        ("0.5", 2.0, "0.62", 2.0),
        ("0.6", 2.0, "0.72", 3.5),
        ("0.75", 2.0, "0.95", 3.0),
    ];
    for (t1, w1, t2, w2) in pairs {
        let lo = lumas(&mark(t1, w1));
        let hi = lumas(&mark(t2, w2));
        let ink_lo = lo.iter().filter(|&&l| l < 128.0).count();
        let ink_hi = hi.iter().filter(|&&l| l < 128.0).count();
        assert!(ink_lo > 500, "touch {t1} caught almost nothing");
        assert!(ink_hi > ink_lo, "touch {t2} caught no more than {t1}");
        // Coverage only grows: every pixel is at least as dark at t2.
        let outside = lo.iter().zip(&hi).filter(|(l, h)| **h > **l + 1.0).count();
        assert_eq!(
            outside, 0,
            "{outside} pixels inked at touch {t1} are lighter at touch {t2}"
        );
    }
}

/// Pixels whose luma differs by more than anti-aliasing noise. A whole-page
/// clip path has far larger bounds than the band's, and the rasterizer's
/// fixed-point precision follows the bounds, so the same edge pixel can
/// come out a few levels apart (measured up to 16 of 255 in both directions
/// on /drawing's old coarse mottle -- a pixel *lighter* with more clip, which
/// no missing knuckle can explain). The finer mottle of #313 adds a rarer
/// case: a knuckle grazing the ink's edge by under a pixel, which the band's
/// reach drops and the whole page keeps. It costs one pixel a fifth lighter
/// (50 of 255; it is gone at `dkslack` 3, which no case needs). A missed
/// knuckle at the ink leaves whole pixels uninked (a band one cell short
/// differs in hundreds of them, below), so the bar is 60.
fn missed(a: &Interp, b: &Interp) -> usize {
    lumas(a)
        .iter()
        .zip(lumas(b))
        .filter(|(p, q)| (**p - q).abs() > 60.0)
        .count()
}

/// Device pixels per point for the reach renders: 4.2 pixels per cell at
/// /Weave 0.6, so a knuckle covers whole pixels and a missed one can't hide
/// inside anti-aliasing noise (the design's 4-pixels-per-cell rule).
const REACH_SCALE: f32 = 7.0;

/// One case rendered with the band and with the whole page, with `slack`
/// device pixels of extra reach (`dkslack`).
fn reach_pair(
    slack: f64,
    pre: &str,
    post: &str,
    runs: &str,
    touch: &str,
    streak: &str,
    ink: &str,
) -> (Interp, Interp) {
    let src = |whole: bool| {
        format!(
            "/dkslack {slack} def {} {pre} \
             << /Seed 6 /Weave 0.6 /Mottle 6 /Relief 0.65 >> pkcanvas \
             initmatrix 0 15 140 70 rectclip {post} \
             gsave {runs} {touch} {streak} dkcatch {ink} grestore",
            if whole {
                "userdict /pjWholePage true put"
            } else {
                ""
            }
        )
    };
    (
        render(140, 100, REACH_SCALE, &src(false)),
        render(140, 100, REACH_SCALE, &src(true)),
    )
}

/// Test 3 (CS 6 test 7): the swept band misses no knuckle that touches the
/// ink. Each case renders once with the band and once with
/// `userdict /pjWholePage` set, where every other cell under the clip joins
/// as a disc as long as the longest knuckle (so it reaches as far as any
/// orientation could); the two must match pixel for pixel, up to
/// anti-aliasing noise (`missed`). `/dkslack 1.5` makes "touches" include
/// sharing an anti-aliased edge pixel.
#[test]
fn the_swept_band_misses_no_knuckle_that_touches_the_ink() {
    // (name, space set before the canvas, space set after it, runs, touch,
    // streak, ink). Ink is drawn per segment at the wider stop's width, the
    // reach dkcatch promises.
    let cases: [(&str, &str, &str, String, &str, &str, &str); 7] = [
        (
            "longest knuckles: streak 4 at the top of the touch range",
            "",
            "",
            format!("[ {} ]", zigzag(2.0)),
            "0.99",
            "4",
            &format!("4 setlinewidth {ZIG_INK}"),
        ),
        (
            "a sparse catch, where a missed knuckle shows",
            "",
            "",
            format!("[ {} ]", zigzag(2.0)),
            "0.6",
            "1.8",
            &format!("4 setlinewidth {ZIG_INK}"),
        ),
        (
            "a sheared, non-uniform space after the canvas",
            "",
            "20 10 translate 1.6 0.6 scale 25 rotate",
            format!("[ {} ]", zigzag(1.5)),
            "0.9",
            "3",
            &format!("3 setlinewidth {ZIG_INK}"),
        ),
        (
            "a canvas set up in a rotated, scaled space",
            "70 50 translate 30 rotate 1.5 1.5 scale -70 -50 translate",
            "",
            format!("[ {} ]", zigzag(2.0)),
            "0.9",
            "2.5",
            &format!("4 setlinewidth {ZIG_INK}"),
        ),
        (
            "a one-stop run (a dot) and a zero-length run",
            "",
            "",
            "[ [ [40 50 5] ] [ [100 50 3] [100 50 3] ] ]".to_string(),
            "0.95",
            "4",
            "newpath 40 50 5 0 360 arc fill newpath 100 50 3 0 360 arc fill",
        ),
        (
            "half-widths that change along the run",
            "",
            "",
            "[ [ [10 30 1] [40 70 6] [70 25 2] [100 65 0] [130 35 4] ] ]".to_string(),
            "0.9",
            "3",
            "1 setlinecap \
             12 setlinewidth newpath 10 30 moveto 40 70 lineto stroke \
             12 setlinewidth newpath 40 70 moveto 70 25 lineto stroke \
             4 setlinewidth newpath 70 25 moveto 100 65 lineto stroke \
             8 setlinewidth newpath 100 65 moveto 130 35 lineto stroke",
        ),
        (
            "two runs that cross",
            "",
            "",
            "[ [ [10 20 2] [130 80 2] ] [ [10 80 2] [130 20 2] ] ]".to_string(),
            "0.9",
            "4",
            "1 setlinecap 4 setlinewidth \
             newpath 10 20 moveto 130 80 lineto stroke \
             newpath 10 80 moveto 130 20 lineto stroke",
        ),
    ];
    for (name, pre, post, runs, touch, streak, ink) in &cases {
        let (band, whole) = reach_pair(1.5, pre, post, runs, touch, streak, ink);
        let ink = inked(&band).iter().filter(|&&i| i).count();
        assert!(ink > 2000, "{name}: the band caught almost nothing");
        let diff = missed(&band, &whole);
        assert_eq!(
            diff, 0,
            "{name}: {diff} pixels differ from the whole-page catch"
        );
    }
}

/// The reach test above must be able to fail on a near miss: with the
/// band's reach one cell short (a negative `dkslack` of one cell's worth of
/// pixels), the knuckles it drops at the ink's edge are seen. It needs a
/// broken catch (touch 0.6, measured 294 pixels on the current drawing paper, 486 before #313): near touch 1 the catch is
/// all but solid and a dropped edge knuckle covers ink that is already
/// covered (0 pixels at touch 0.99). So the matrix above has a sparse case.
#[test]
fn the_reach_test_detects_a_band_one_cell_short() {
    let cell = -0.6 * f64::from(REACH_SCALE);
    let (band, whole) = reach_pair(
        cell,
        "",
        "",
        &format!("[ {} ]", zigzag(2.0)),
        "0.6",
        "1.8",
        &format!("4 setlinewidth {ZIG_INK}"),
    );
    let diff = missed(&band, &whole);
    eprintln!("a band one cell short: {diff} pixels differ");
    assert!(
        diff > 100,
        "a band one cell short differs in only {diff} pixels: the reach test proves nothing"
    );
}

/// The catch is fixed in canvas space: the same stroke drawn after the
/// space moves catches on the same knuckles where it overlaps, and a run
/// drawn in a scaled space reaches as far as its ink in that space.
#[test]
fn the_catch_is_anchored_to_the_canvas() {
    let mark = |pre: &str, post: &str| {
        inked(&render(
            140,
            100,
            2.0,
            &format!(
                "{pre} << /Seed 2 /Weave 0.6 >> pkcanvas {post} \
                 gsave [ [ [0 50 6] [140 50 6] ] ] 0.6 1.8 dkcatch \
                 0 44 140 12 rectfill grestore"
            ),
        ))
    };
    let still = mark("", "");
    let moved = mark("", "6 0 translate");
    let shifted = mark("6 0 translate", "");
    let w = 280;
    let diff = |a: &[bool], b: &[bool]| {
        (0..a.len())
            .filter(|&i| {
                let x = i % w;
                (40..240).contains(&x) && a[i] != b[i]
            })
            .count()
    };
    assert_eq!(
        diff(&still, &moved),
        0,
        "a stroke moved after the canvas caught on a different tooth"
    );
    assert!(
        diff(&still, &shifted) > 500,
        "a canvas set up in a moved space should be a moved canvas"
    );
}

/// Every key `dksurface` advertises changes the surface (the pkbroad
/// pattern), and spelling out a surface's documented values changes nothing.
#[test]
fn dksurface_every_documented_parameter_changes_the_render() {
    let catch = |opts: &str| {
        render(
            100,
            60,
            4.0,
            &format!(
                "<< {opts} >> dksurface userdict /dkGround get aload pop setrgbcolor \
                 clippath fill 1 1 1 setrgbcolor \
                 gsave [ [ [5 30 15] [95 30 15] ] ] 0.6 1.4 dkcatch \
                 5 15 90 30 rectfill grestore"
            ),
        )
        .gfx()
        .pixmap
        .data()
        .to_vec()
    };
    let baseline = catch("");
    for (param, value) in [
        ("Surface", "/slate"),
        ("Seed", "2"),
        ("Weave", "0.9"),
        ("Mottle", "30"),
        ("Relief", "0.1"),
        ("Ground", "[0.2 0.3 0.4]"),
    ] {
        assert_ne!(
            catch(&format!("/{param} {value}")),
            baseline,
            "/{param} {value} rendered the same as the default: a no-op"
        );
    }
    assert_eq!(
        catch(
            "/Surface /drawing /Seed 1 /Weave 0.6 /Mottle 1.5 /Relief 0.65 /Ground [0.95 0.94 0.90]"
        ),
        baseline,
        "the documented defaults are not the defaults"
    );
}

#[test]
fn dksurface_advertises_exactly_the_parameters_it_implements() {
    let src = std::fs::read_to_string("lib/drykit.ps").expect("read drykit");
    let start = src
        .find("% @example: << /Surface /slate /Seed 3 >> dksurface")
        .expect("dksurface tags");
    let end = src[start..].find("\n/dksurface ").expect("dksurface def") + start;
    let mut advertised: Vec<&str> = src[start..end]
        .lines()
        .filter_map(|l| l.strip_prefix("% @param: /"))
        .map(|l| l.split_whitespace().next().unwrap_or(""))
        .collect();
    advertised.sort_unstable();
    assert_eq!(
        advertised,
        ["Ground", "Mottle", "Relief", "Seed", "Surface", "Weave"]
    );
}

/// The `dkcatch` path is built in first-seen order, never dict order, so
/// the same catch exported twice is the same file (#258 was an SVG that
/// changed between runs).
#[test]
fn the_catch_exports_the_same_svg_every_time() {
    let svg = || {
        let mut it = Interp::with_page(60, 40).expect("page");
        it.gfx_mut().enable_svg();
        load(&mut it);
        it.run_str(
            "<< /Seed 3 /Weave 0.9 >> pkcanvas 0 0 0 setrgbcolor \
             gsave [ [ [5 20 4] [30 30 4] [55 15 4] ] ] 0.6 1.8 dkcatch \
             5 10 50 25 rectfill grestore showpage",
        )
        .unwrap_or_else(|e| panic!("{}", it.error_report(&e)));
        it.gfx().svg_pages().expect("recording enabled").concat()
    };
    let first = svg();
    assert!(
        first.contains("clipPath"),
        "the catch should export as a clip"
    );
    for _ in 0..3 {
        assert_eq!(
            svg(),
            first,
            "the SVG of the same catch changed between runs"
        );
    }
}

/// Fraction of inked pixels inside the band, rendered by Ghostscript.
fn gs_band_ink(prelude: &str, body: &str, px: (usize, usize), dpi: u32) -> f64 {
    let mut src = String::new();
    for path in ["lib/artkit.ps", "lib/paintkit.ps", "lib/drykit.ps"] {
        src.push_str(&std::fs::read_to_string(path).expect("read lib"));
        src.push('\n');
    }
    let dir = common::scratch_dir("pscat-drykit");
    std::fs::create_dir_all(&dir).expect("temp dir");
    // One name per call: the gs tests run on parallel threads of one
    // process, and two of them pass the same (empty) prelude.
    static CALLS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let n = CALLS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let file = dir.join(format!("gs-{n}.ps"));
    let png = dir.join(format!("gs-{n}.png"));
    std::fs::write(
        &file,
        format!("{prelude}\n{src}\n1 setgray clippath fill 0 setgray {body}\nshowpage\n"),
    )
    .expect("write");
    let status = std::process::Command::new("gs")
        .args(["-dNOPAUSE", "-dBATCH", "-q", "-sDEVICE=pnggray"])
        .arg(format!("-g{}x{}", px.0, px.1))
        .arg(format!("-r{dpi}"))
        .arg(format!("-o{}", png.display()))
        .arg(&file)
        .status()
        .expect("run gs");
    assert!(status.success(), "gs rejected the drykit driver");
    let data = std::fs::read(&png).expect("read gs png");
    let _ = std::fs::remove_file(&file);
    let _ = std::fs::remove_file(&png);
    let img = tiny_skia::Pixmap::decode_png(&data).expect("decode gs png");
    let ink = img.pixels().iter().filter(|p| luma(**p) < 128.0).count();
    ink as f64 / img.pixels().len() as f64
}

/// DRYMEDIA.md 2.4 and test 6's first half: Ghostscript renders a fine
/// catch as texture, not as a solid stroke, because dkcatch switches its
/// fill adjust off. Ink coverage of a band filled through a /Weave 0.6
/// catch at 216 dpi must be close to pscat's; with the guard defeated
/// (a no-op `.setfilladjust2` found first) gs closes the gaps, which proves
/// the comparison can tell. Runs locally only: CI has no gs.
#[test]
fn ghostscript_keeps_the_tooth_open() {
    if !common::gs_available() {
        return;
    }
    let body = "<< /Seed 5 /Weave 0.6 >> pkcanvas \
                gsave [ [ [0 20 20] [100 20 20] ] ] 0.6 1.6 dkcatch 0 0 100 40 rectfill grestore";
    let pscat = {
        let it = render(100, 40, 3.0, body);
        let ink = inked(&it);
        ink.iter().filter(|&&i| i).count() as f64 / ink.len() as f64
    };
    let gs = gs_band_ink("", body, (300, 120), 216);
    let gs_unguarded = gs_band_ink(
        "userdict /.setfilladjust2 { pop pop } put",
        body,
        (300, 120),
        216,
    );
    eprintln!("ink: pscat {pscat:.3}, gs {gs:.3}, gs without the guard {gs_unguarded:.3}");
    assert!(
        pscat > 0.2 && pscat < 0.8,
        "pscat ink {pscat:.3}: not a broken catch"
    );
    assert!(
        (gs - pscat).abs() < 0.1,
        "gs ink {gs:.3} is far from pscat's {pscat:.3}"
    );
    assert!(
        gs_unguarded > gs + 0.1,
        "without the guard gs inked {gs_unguarded:.3}, no more than with it ({gs:.3}): \
         the check cannot see the fill adjust"
    );
}

// ---------------------------------------------------------------------
// Slice D2: `dkstroke` and `dkbatch` (DRYMEDIA.md 3.1, 3.3; tests 3-8).
// ---------------------------------------------------------------------

/// A greenboard page `w` x `h` at `scale`, chalk colour set, running `body`.
fn board(w: u32, h: u32, scale: f32, body: &str) -> Interp {
    render(
        w,
        h,
        scale,
        &format!(
            "<< /Surface /greenboard /Seed 3 >> dksurface \
             userdict /dkGround get aload pop setrgbcolor clippath fill \
             0.93 0.94 0.90 setrgbcolor {body}"
        ),
    )
}

fn data(it: &Interp) -> Vec<u8> {
    it.gfx().pixmap.data().to_vec()
}

/// Test 3, extended to `dkstroke`'s own reach: every key that moves ink away
/// from the centerline, at its extreme, against the whole-page catch. A
/// sparse touch keeps a missed knuckle visible. /Fallout is drawn on top,
/// not through a catch, so its row only shows that fallout and /Drift
/// leave the catch alone.
#[test]
fn dkstroke_reaches_every_knuckle_its_ink_touches() {
    const PATH: &str = "newpath 6 12 moveto 30 40 lineto 64 18 lineto";
    let cases = [
        ("streak 4", "/Width 3 /Touch 0.6 /Streak 4"),
        (
            "tilt 90 on a 10pt side",
            "/Width 3 /Touch 0.6 /Tilt 90 /Side 10",
        ),
        ("wear 1", "/Width 3 /Touch 0.6 /Wear 1"),
        (
            "pressure above 1",
            "/Width 3 /Touch 0.6 /Pressure { pop 1.8 }",
        ),
        (
            "lanes with dropout",
            "/Width 4 /Touch 0.6 /Lanes 4 /Dropout 0.5 /Load 0.5",
        ),
        (
            "a touch profile over bands",
            "/Width 3 /Touch { 0.4 mul 0.5 add } /Bands 3",
        ),
        (
            "fallout with drift",
            "/Width 3 /Touch 0.6 /Fallout 2 /Drift 4",
        ),
        // A budget this small splits the run into pieces that share an end
        // stop, each its own catch, and the pieces must still meet.
        (
            "a run split under a small budget",
            "/Width 3 /Touch 0.6 /SPLIT true",
        ),
    ];
    for (name, opts) in cases {
        let budget = if opts.contains("/SPLIT") {
            "/dkbudget 1500 def"
        } else {
            ""
        };
        let src = |whole: bool| {
            format!(
                "/dkslack 1.5 def {budget} {} {PATH} << {opts} >> dkstroke \
                 newpath 50 44 moveto << /Width 4 /Touch 0.6 >> dkstroke",
                if whole {
                    "userdict /pjWholePage true put"
                } else {
                    ""
                }
            )
        };
        let t0 = common::thread_cpu_time();
        let paper = |src: &str| {
            render(
                70,
                50,
                REACH_SCALE,
                &format!("<< /Surface /drawing /Seed 3 >> dksurface 0 0 0 setrgbcolor {src}"),
            )
        };
        let band = paper(&src(false));
        let whole = paper(&src(true));
        eprintln!(
            "{name}: {:.2}s cpu",
            (common::thread_cpu_time() - t0).as_secs_f64()
        );
        let diff = missed(&band, &whole);
        assert_eq!(
            diff, 0,
            "{name}: {diff} pixels differ from the whole-page catch"
        );
    }
}

/// Test 4: determinism. The tool-side randomness (lanes with a contact
/// chain, fallout) is on in every case, or identity would prove nothing.
#[test]
fn dkstroke_is_deterministic_and_leaves_the_callers_marks_alone() {
    const OPTS: &str = "/Width 5 /Touch 0.7 /Lanes 3 /Dropout 0.4 /Load 0.5 /Fallout 1 /Drift 3";
    const A: &str = "newpath 10 30 moveto 60 70 lineto 110 40 lineto";
    // Same input, same pixels.
    let one = data(&board(140, 100, 2.0, &format!("{A} << {OPTS} >> dkstroke")));
    let two = data(&board(140, 100, 2.0, &format!("{A} << {OPTS} >> dkstroke")));
    assert_eq!(one, two, "the same stroke rendered differently twice");

    // A mark placed from the caller's stream after the stroke lands in
    // the same place whatever drykit was asked to do.
    let dot = |opts: &str| {
        let it = board(
            140,
            100,
            2.0,
            &format!(
                "5 srand {A} << {opts} >> dkstroke \
                 1 0 0 setrgbcolor rand 120 mod 10 add rand 80 mod 10 add 3 0 360 arc fill"
            ),
        );
        it.gfx()
            .pixmap
            .pixels()
            .iter()
            .map(|p| p.red() > 200 && p.green() < 60)
            .collect::<Vec<bool>>()
    };
    let base = dot(OPTS);
    assert!(base.iter().any(|&r| r), "the caller's mark is missing");
    for opts in [
        "/Width 9 /Lanes 5 /Dropout 0.7 /Fallout 4",
        "/Tilt 60 /Levels 3 /Touch { 0.8 mul } /Bands 5",
        "/Seed 99 /Pressure { 1 add } /Wear 2",
    ] {
        assert_eq!(
            dot(opts),
            base,
            "{opts} moved a mark drawn after the stroke"
        );
    }

    // Adding a stroke elsewhere re-rolls nothing in this one: its seed is
    // its own first point's, not a count of strokes drawn before it.
    let alone = board(140, 100, 2.0, &format!("{A} << {OPTS} >> dkstroke"));
    let with = board(
        140,
        100,
        2.0,
        &format!(
            "newpath 10 92 moveto 130 92 lineto << {OPTS} >> dkstroke \
             {A} << {OPTS} >> dkstroke"
        ),
    );
    let w = 280;
    let rows = |it: &Interp| -> Vec<u8> {
        // Rows of the page below y = 75pt (pixels 50.. from the top) hold
        // only stroke A and its fallout.
        let d = it.gfx().pixmap.data();
        d[56 * w * 4..].to_vec()
    };
    assert_eq!(
        rows(&alone),
        rows(&with),
        "a stroke elsewhere re-rolled this one"
    );
}

/// Test 5: level-major order. Two crossing strokes drawn as two subpaths of
/// one call and as two calls inside a `dkbatch` are pixel-identical (each
/// subpath is seeded by its own first point), and at the crossing no pixel
/// of either stroke's bright core is covered by the other's dim level. Two
/// separate calls, the control, do cover it: that is what the batch is for.
#[test]
fn dkbatch_draws_level_major_like_one_call() {
    const OPTS: &str = "/Width 6 /Touch 0.75 /Halo 1.5 /Dropout 0.3 /Load 0.6 /Lanes 2";
    const A: &str = "newpath 10 20 moveto 130 80 lineto";
    const B: &str = "newpath 10 80 moveto 130 20 lineto";
    let one_call = data(&board(
        140,
        100,
        3.0,
        &format!("{A} 10 80 moveto 130 20 lineto << {OPTS} >> dkstroke"),
    ));
    let batch = data(&board(
        140,
        100,
        3.0,
        &format!("{{ {A} << {OPTS} >> dkstroke {B} << {OPTS} >> dkstroke }} dkbatch"),
    ));
    assert_eq!(
        one_call, batch,
        "a batch of two calls differs from one call"
    );

    // The bright level: the stroke alone at a touch of 1 for its core.
    let core_of = |path: &str| -> Vec<bool> {
        let it = board(140, 100, 3.0, &format!("{path} << {OPTS} >> dkstroke"));
        let bright = it
            .gfx()
            .pixmap
            .pixels()
            .iter()
            .map(|p| luma(*p))
            .collect::<Vec<f32>>();
        let max = bright.iter().cloned().fold(0f32, f32::max);
        bright.iter().map(|&l| l > max - 4.0).collect()
    };
    let core_a = core_of(A);
    let separate = board(
        140,
        100,
        3.0,
        &format!("{A} << {OPTS} >> dkstroke {B} << {OPTS} >> dkstroke"),
    );
    let batched = board(
        140,
        100,
        3.0,
        &format!("{{ {A} << {OPTS} >> dkstroke {B} << {OPTS} >> dkstroke }} dkbatch"),
    );
    let max = lumas(&batched).iter().cloned().fold(0f32, f32::max);
    let dimmed = |it: &Interp| {
        lumas(it)
            .iter()
            .zip(&core_a)
            .filter(|(l, c)| **c && **l < max - 30.0)
            .count()
    };
    assert_eq!(
        dimmed(&batched),
        0,
        "the batch let B's dim level cover A's core"
    );
    assert!(
        dimmed(&separate) > 20,
        "separate calls did not dim A's core ({} pixels): the check proves nothing",
        dimmed(&separate)
    );
}

/// A batch keeps each stroke in the space it was given in: strokes drawn
/// inside their own `gsave ... rotate ... grestore` land where the same
/// strokes land unbatched. They don't cross, so order can't matter.
#[test]
fn dkbatch_keeps_each_strokes_own_space() {
    const STROKES: &str = "gsave 70 50 translate 30 rotate 1.5 0.8 scale \
                           newpath -30 0 moveto 30 0 lineto << /Width 3 /Dropout 0.3 >> dkstroke grestore \
                           gsave 15 75 translate -40 rotate \
                           newpath 0 0 moveto 0 20 lineto << /Width 2 /Lanes 3 >> dkstroke grestore";
    let plain = data(&board(140, 100, 2.0, STROKES));
    let batched = data(&board(140, 100, 2.0, &format!("{{ {STROKES} }} dkbatch")));
    let diff = plain
        .chunks(4)
        .zip(batched.chunks(4))
        .filter(|(a, b)| a != b)
        .count();
    assert_eq!(
        diff, 0,
        "a batch moved or re-shaped its strokes: {diff} pixels differ"
    );
}

/// #312: a stroke made inside `dkclip` in a batch renders exactly as the
/// same stroke drawn at once under the same clip: the region, captured in
/// device space (here an ellipse, so curves, under a rotated and scaled
/// space), is replayed for its record and for its fallout. A stroke made
/// outside the dkclip, in the same batch, is not clipped. Two controls: the
/// region moved by half a point differs (the comparison can see the clip),
/// and a plain `clip` inside the batch is not kept (what dkclip is for).
#[test]
fn dkclip_keeps_a_strokes_region_in_a_batch() {
    const REGION: &str = "matrix currentmatrix 70 50 translate 20 rotate 1.4 1 scale \
                          newpath 0 0 25 0 360 arc closepath setmatrix";
    const MOVED: &str = "matrix currentmatrix 70.5 50 translate 20 rotate 1.4 1 scale \
                         newpath 0 0 25 0 360 arc closepath setmatrix";
    const CLIPPED: &str = "newpath 10 30 moveto 130 70 lineto 20 75 moveto 120 20 lineto \
                           << /Width 5 /Levels 2 /Halo 1 /Lanes 2 /Fallout 0.6 /Drift 3 >> dkstroke";
    const FREE: &str = "newpath 10 92 moveto 130 92 lineto << /Width 4 >> dkstroke";
    let at_once = |region: &str| {
        data(&board(
            140,
            100,
            2.0,
            &format!("gsave {region} clip newpath {CLIPPED} grestore {FREE}"),
        ))
    };
    let batched = data(&board(
        140,
        100,
        2.0,
        &format!("{{ {REGION} {{ {CLIPPED} }} dkclip {FREE} }} dkbatch"),
    ));
    let differ = |a: &[u8], b: &[u8]| a.chunks(4).zip(b.chunks(4)).filter(|(p, q)| p != q).count();
    assert_eq!(
        differ(&at_once(REGION), &batched),
        0,
        "a dkclip region in a batch did not render as the same clip at once"
    );
    let moved = differ(&at_once(MOVED), &batched);
    assert!(
        moved > 20,
        "moving the region half a point changed only {moved} pixels: the check cannot see the clip"
    );
    // A plain clip inside the batch is dropped when drykit cannot shadow
    // the clip operators (#444: here a caller's own `gsave` in userdict),
    // so the comparison can see a lost clip.
    let plain = data(&board(
        140,
        100,
        2.0,
        &format!(
            "userdict /gsave systemdict /gsave get put \
             {{ gsave {REGION} clip newpath {CLIPPED} grestore {FREE} }} dkbatch"
        ),
    ));
    assert!(
        differ(&at_once(REGION), &plain) > 200,
        "an unshadowed plain clip inside a batch was kept"
    );
}

/// #444: a plain clip made inside a batch is kept, exactly. Each case's
/// batch is byte-identical to the same program drawn at once: a nested
/// `eoclip` ring inside a rotated square, `rectclip` then `initclip`, a
/// clip the batch ends under (the stroke made before it stays whole), a
/// plain clip inside a `dkclip` and a `dkclip` inside a plain clip,
/// `setgstate`, a `save`/`restore` that takes a clip back, an /After
/// stroke under a plain clip, `initgraphics`, `grestoreall`, and a
/// `dkclip` inside a wrapper bound before the batch, and the two other
/// workarounds for a plain clip there, whose restore drykit cannot see
/// (`notes/459-bound-wrapper-grestore.md`): the bound wrapper called inside
/// a `gsave ... grestore` the batch sees, and a wrapper bound inside the
/// batch. Without either, a plain clip in a callback passed to a bound
/// wrapper leaks to `{FREE}` (2,488 pixels, #459). Control: with the shadows
/// blocked (a caller's userdict `gsave`), the nested ring is lost.
#[test]
fn a_plain_clip_in_a_batch_renders_as_at_once() {
    // ring nested in a rotated square: two clip links, one even-odd
    const RING: &str = "matrix currentmatrix 70 50 translate 20 rotate \
                        newpath -40 -30 moveto 40 -30 lineto 40 30 lineto -40 30 lineto closepath clip \
                        newpath 0 0 28 0 360 arc closepath 0 0 12 0 360 arc closepath eoclip \
                        setmatrix newpath";
    const OVAL: &str = "matrix currentmatrix 60 45 translate 1.4 1 scale \
                        newpath 0 0 30 0 360 arc closepath setmatrix";
    const CL: &str = "newpath 10 30 moveto 130 70 lineto 20 75 moveto 120 20 lineto \
                      << /Width 5 /Levels 2 /Halo 1 /Lanes 2 /Fallout 0.6 /Drift 3 >> dkstroke";
    const FREE: &str = "newpath 10 92 moveto 130 92 lineto << /Width 4 >> dkstroke";
    const LIFT: &str = "0.2 0.3 0.25 setrgbcolor newpath 10 50 moveto 130 50 lineto \
                        << /Width 6 /After true >> dkstroke";
    let cases: [(&str, String); 15] = [
        (
            "a nested eoclip",
            format!("gsave {RING} {CL} grestore {FREE}"),
        ),
        (
            "rectclip, then initclip",
            format!("gsave 30 20 70 50 rectclip {CL} initclip {FREE} grestore"),
        ),
        ("a clip the batch ends under", format!("{FREE} {RING} {CL}")),
        (
            "a plain clip inside a dkclip",
            format!("{OVAL} {{ gsave {RING} {CL} grestore }} dkclip {FREE}"),
        ),
        (
            "a dkclip inside a plain clip",
            format!("gsave {RING} {OVAL} {{ {CL} }} dkclip grestore {FREE}"),
        ),
        (
            "setgstate",
            format!("/dktg gstate def gsave {RING} {CL} dktg setgstate {FREE} grestore"),
        ),
        (
            "save and restore",
            format!("save {RING} restore {CL} {FREE}"),
        ),
        (
            "an /After stroke under a plain clip",
            format!("{FREE} gsave {RING} {LIFT} grestore"),
        ),
        (
            "initgraphics",
            format!("gsave {RING} {CL} initgraphics 0.93 0.94 0.90 setrgbcolor {FREE} grestore"),
        ),
        (
            "grestoreall",
            // With no save, grestoreall comes back to the job's initial
            // state (black), as in gs (#505), so the colour is set again.
            format!("gsave gsave {RING} {CL} grestoreall 0.93 0.94 0.90 setrgbcolor {FREE}"),
        ),
        (
            "a dkclip inside a bound wrapper (a workaround, notes/459)",
            format!("{{ {OVAL} {{ {CL} }} dkclip }} dktwrap {FREE}"),
        ),
        (
            "a bound wrapper inside a gsave the batch sees",
            format!("gsave {{ {RING} {CL} }} dktwrap grestore {FREE}"),
        ),
        (
            "a wrapper bound inside the batch",
            format!(
                "/dktwrap2 {{ gsave exec grestore }} bind def {{ {RING} {CL} }} dktwrap2 {FREE}"
            ),
        ),
        (
            "a bare bound wrapper (pscat's .sameclip sees its grestore, #488)",
            format!("{{ {RING} {CL} }} dktwrap {FREE}"),
        ),
        (
            // strokes apart from each other: overlapping strokes under
            // different clips layer differently in a batch whatever the clip
            "a bound clip after a seen one (.sameclip sees it, #488)",
            format!(
                "gsave {RING} newpath 45 40 moveto 48 60 lineto << /Width 4 >> dkstroke \
                 dktclip newpath 72 77 moveto 95 56 lineto << /Width 6 >> dkstroke \
                 grestore {FREE}"
            ),
        ),
    ];
    // a wrapper bound before any batch: its gsave/grestore are unseen
    // and a clip bound before any batch: unseen too
    const WRAP: &str = "/dktwrap { gsave exec grestore } bind def \
                        /dktclip { 30 20 70 50 rectclip } bind def ";
    let differ = |a: &[u8], b: &[u8]| a.chunks(4).zip(b.chunks(4)).filter(|(p, q)| p != q).count();
    let at_once = |body: &str| {
        // dkclip with no batch open is plain clip-and-run
        data(&board(140, 100, 2.0, &format!("{WRAP}{body}")))
    };
    for (what, body) in &cases {
        let batched = data(&board(
            140,
            100,
            2.0,
            &format!("{WRAP}{{ {body} }} dkbatch"),
        ));
        let d = differ(&at_once(body), &batched);
        assert_eq!(
            d, 0,
            "{what}: the batch differs from drawing at once in {d} pixels"
        );
    }
    let blocked = data(&board(
        140,
        100,
        2.0,
        &format!(
            "userdict /gsave systemdict /gsave get put {{ {} }} dkbatch",
            cases[0].1
        ),
    ));
    let lost = differ(&at_once(&cases[0].1), &blocked);
    assert!(
        lost > 200,
        "with the shadows blocked only {lost} pixels changed: the check cannot see the clip"
    );
    // Without .sameclip (drykit's Ghostscript path, forced here) the bound
    // wrapper's grestore and the bound clip go unseen: the bare wrapper's
    // clip leaks to FREE (the documented limit, #459), and the strokes after
    // the bound clip miss it. The control that the last two rows are live.
    for (what, body) in &cases[13..] {
        let stale = data(&board(
            140,
            100,
            2.0,
            &format!("{WRAP}/dkPsameok false def {{ {body} }} dkbatch"),
        ));
        let d = differ(&at_once(body), &stale);
        eprintln!("{what}, without .sameclip: {d} pixels differ");
        assert!(
            d > 200,
            "{what}: without .sameclip only {d} pixels changed: the row cannot see the change"
        );
    }
}

/// #444: strokes under one plain clip share one gstate, so they group in
/// the batch exactly as strokes inside one `dkclip` do: two overlapping
/// regions, each hatched under a plain `gsave ... clip ... grestore`, in
/// one batch, are byte-identical to the same regions as dkclip calls.
#[test]
fn plain_clips_in_a_batch_group_as_dkclip_regions_do() {
    const OPTS: &str = "/Width 3 /Touch 0.75 /Halo 1.5 /Levels 2";
    const RA: &str = "newpath 10 10 moveto 90 10 lineto 90 90 lineto 10 90 lineto closepath";
    const RB: &str = "newpath 50 10 moveto 130 10 lineto 130 90 lineto 50 90 lineto closepath";
    let hatch = |dx: i32| {
        format!("0 6 140 {{ newpath dup 0 moveto {dx} 100 rlineto pop << {OPTS} >> dkstroke }} for")
    };
    let (ha, hb) = (hatch(40), hatch(-40));
    let plain = data(&board(
        140,
        100,
        2.0,
        &format!("{{ gsave {RA} clip {ha} grestore gsave {RB} clip {hb} grestore }} dkbatch"),
    ));
    let dk = data(&board(
        140,
        100,
        2.0,
        &format!("{{ {RA} {{ {ha} }} dkclip {RB} {{ {hb} }} dkclip }} dkbatch"),
    ));
    let differ = |a: &[u8], b: &[u8]| a.chunks(4).zip(b.chunks(4)).filter(|(p, q)| p != q).count();
    let d = differ(&plain, &dk);
    assert_eq!(
        d, 0,
        "plain clips grouped differently from dkclip regions: {d} pixels"
    );
    // Grouping does not show in the pixels (a catch shared or not lands the
    // same ink), so count the catches: the plain clips take as many as the
    // dkclip regions, and a fresh gstate per stroke (each stroke under its
    // own clip of the same region) takes more, since none can share one.
    let per_stroke = |r: &str, dx: i32| {
        format!(
            "0 6 140 {{ gsave {r} clip newpath dup 0 moveto {dx} 100 rlineto pop \
             << {OPTS} >> dkstroke grestore }} for"
        )
    };
    let catches = |body: &str| {
        let mut it = board(
            140,
            100,
            2.0,
            &format!(
                "/dktn 0 def /dktcatch /dkcatch load def \
                 /dkcatch {{ /dktn dktn 1 add def dktcatch }} def {body} dktn"
            ),
        );
        it.pop_int().expect("catch count")
    };
    let n_plain = catches(&format!(
        "{{ gsave {RA} clip {ha} grestore gsave {RB} clip {hb} grestore }} dkbatch"
    ));
    let n_dk = catches(&format!(
        "{{ {RA} {{ {ha} }} dkclip {RB} {{ {hb} }} dkclip }} dkbatch"
    ));
    let n_fresh = catches(&format!(
        "{{ {} {} }} dkbatch",
        per_stroke(RA, 40),
        per_stroke(RB, -40)
    ));
    eprintln!("catches: plain {n_plain}, dkclip {n_dk}, a gstate per stroke {n_fresh}");
    assert_eq!(
        n_plain, n_dk,
        "plain clips took a different number of catches"
    );
    assert!(
        n_fresh > 2 * n_plain,
        "a gstate per stroke took {n_fresh} catches against {n_plain}: grouping is not seen"
    );
}

/// #312, the layering problem: two crossing strokes, each inside its own
/// dkclip region (the regions overlap where they cross), in one batch,
/// stay level-major: no pixel of A's bright core inside the overlap is
/// covered by B's dim level. The same regions in two batches, the
/// control, do cover it.
#[test]
fn dkclip_regions_in_one_batch_stay_level_major() {
    const OPTS: &str = "/Width 6 /Touch 0.75 /Halo 1.5 /Dropout 0.3 /Load 0.6 /Lanes 2";
    const A: &str = "newpath 10 20 moveto 130 80 lineto";
    const B: &str = "newpath 10 80 moveto 130 20 lineto";
    const RA: &str = "newpath 0 0 moveto 100 0 lineto 100 100 lineto 0 100 lineto closepath";
    const RB: &str = "newpath 40 0 moveto 140 0 lineto 140 100 lineto 40 100 lineto closepath";
    let core_a = {
        let it = board(140, 100, 3.0, &format!("{A} << {OPTS} >> dkstroke"));
        let l = lumas(&it);
        let max = l.iter().cloned().fold(0f32, f32::max);
        // A's core, inside the overlap (x 40..100 pt, 3 px per pt)
        l.iter()
            .enumerate()
            .map(|(i, &v)| {
                let x = i % 420;
                v > max - 4.0 && (126..294).contains(&x)
            })
            .collect::<Vec<bool>>()
    };
    let a = format!("{RA} {{ {A} << {OPTS} >> dkstroke }} dkclip");
    let b = format!("{RB} {{ {B} << {OPTS} >> dkstroke }} dkclip");
    let one = board(140, 100, 3.0, &format!("{{ {a} {b} }} dkbatch"));
    let two = board(
        140,
        100,
        3.0,
        &format!("{{ {a} }} dkbatch {{ {b} }} dkbatch"),
    );
    let max = lumas(&one).iter().cloned().fold(0f32, f32::max);
    let dimmed = |it: &Interp| {
        lumas(it)
            .iter()
            .zip(&core_a)
            .filter(|(l, c)| **c && **l < max - 30.0)
            .count()
    };
    assert_eq!(
        dimmed(&one),
        0,
        "one batch let B's dim level cover A's core across regions"
    );
    assert!(
        dimmed(&two) > 20,
        "two batches did not dim A's core ({} pixels): the check proves nothing",
        dimmed(&two)
    );
}

/// Test 2 for strokes, with half-widths that vary (/Pressure): a lighter
/// touch inside a heavier one. Not guaranteed by construction (a heavier
/// touch reaches further, which can bring a nearer, thinner segment into a
/// cell's reach and turn its knuckle), so this measures it: none at these
/// settings.
#[test]
fn dkstroke_nests_under_a_pressure_profile() {
    let mark = |touch: &str| {
        lumas(&render(
            140,
            100,
            4.0,
            &format!(
                "<< /Surface /drawing /Seed 4 >> dksurface 0 0 0 setrgbcolor \
                 newpath 10 30 moveto 40 70 lineto 70 25 lineto 100 65 lineto 130 35 lineto \
                 << /Width 4 /Levels 1 /Strength 1 /Under [1 1 1] /Touch {touch} \
                    /Pressure {{ 6.28 mul 3 mul sin 0.6 mul 1 add }} >> dkstroke"
            ),
        ))
    };
    for (t1, t2) in [("0.55", "0.65"), ("0.7", "0.9")] {
        let lo = mark(t1);
        let hi = mark(t2);
        let lighter = lo.iter().zip(&hi).filter(|(l, h)| **h > **l + 1.0).count();
        eprintln!("touch {t1} -> {t2}: {lighter} pixels lighter at the heavier touch");
        assert_eq!(
            lighter, 0,
            "touch {t1} inked {lighter} pixels that touch {t2} did not"
        );
    }
}

/// Test 7 for `dkstroke`: every parameter it advertises changes the
/// render. The baseline turns every feature on, so each key is live:
/// a contact chain (/Seed, /Load, /Dropout), fallout (/Drift), a tilt
/// (/Side), a touch profile (/Bands) and two levels (/Halo, /Under).
#[test]
fn dkstroke_every_documented_parameter_changes_the_render() {
    const BASE: &str = "/Width 4 /Touch { 0.3 mul 0.55 add } /Bands 4 /Levels 2 \
                        /Tilt 30 /Side 8 /Dropout 0.3 /Load 0.5 /Fallout 1 /Drift 3 /Seed 5";
    let stroke = |extra: &str| {
        data(&board(
            140,
            60,
            2.0,
            &format!(
                "newpath 10 30 moveto 70 45 lineto 130 25 lineto << {BASE} {extra} >> dkstroke"
            ),
        ))
    };
    let baseline = stroke("");
    let varied = [
        ("Width", "/Width 7"),
        ("Touch", "/Touch { 0.3 mul 0.4 add }"),
        ("Bands", "/Bands 2"),
        ("Pressure", "/Pressure { 1 add }"),
        ("Wear", "/Wear 1"),
        ("Tilt", "/Tilt 70"),
        ("Side", "/Side 14"),
        ("Streak", "/Streak 2.5"),
        ("Levels", "/Levels 3"),
        ("Strength", "/Strength 0.5"),
        ("Under", "/Under [0.5 0.1 0.1]"),
        ("Halo", "/Halo 1"),
        ("Load", "/Load 0.2"),
        ("Dropout", "/Dropout 0.7"),
        ("Lanes", "/Lanes 6"),
        ("Fallout", "/Fallout 4"),
        ("Drift", "/Drift 9"),
        ("Seed", "/Seed 6"),
        ("From", "/From 0.3"),
        ("To", "/To 0.7"),
    ];
    for (_, extra) in varied {
        assert_ne!(
            stroke(extra),
            baseline,
            "{extra} rendered the same as the baseline: a no-op"
        );
    }
    // /After (#393) acts only inside a batch: the stroke is drawn after a
    // crossing stroke made later in the batch, instead of level-major with it.
    let batched = |extra: &str| {
        data(&board(
            140,
            60,
            2.0,
            &format!(
                "{{ newpath 10 30 moveto 70 45 lineto 130 25 lineto << {BASE} {extra} >> dkstroke \
                   newpath 20 10 moveto 120 50 lineto << {BASE} /Width 6 >> dkstroke }} dkbatch"
            ),
        ))
    };
    assert_ne!(
        batched("/After true"),
        batched(""),
        "/After true rendered the same as the baseline in a batch: a no-op"
    );
    // Every advertised key is in the list above, and nothing else is.
    let src = std::fs::read_to_string("lib/drykit.ps").expect("read drykit");
    let start = src
        .find("% @summary: Draws the current path as a dry stick")
        .expect("dkstroke tags");
    let end = src[start..].find("\n/dkstroke ").expect("dkstroke def") + start;
    let mut advertised: Vec<&str> = src[start..end]
        .lines()
        .filter_map(|l| l.strip_prefix("% @param: /"))
        .map(|l| l.split_whitespace().next().unwrap_or(""))
        .collect();
    advertised.sort_unstable();
    let mut tested: Vec<&str> = varied.iter().map(|(k, _)| *k).collect();
    tested.push("After");
    tested.sort_unstable();
    assert_eq!(advertised, tested, "advertised and tested keys differ");
}

/// Test 8, the CI budget smoke test: a 100-stroke dkstroke render stays
/// under 5 s under `--profile ci` (DRYMEDIA.md 6.2). Thread CPU time,
/// best of 3 (issue #329), so load from other processes cannot fail it.
/// Printed so drift is visible before it fails. One level, so the bar has room on a slow CI
/// runner: two levels measured 1.2 s here with the rest of this file
/// running in parallel.
#[test]
fn a_hundred_strokes_render_within_the_ci_budget() {
    let it = within_cpu_budget("100 strokes", Duration::from_secs(5), 3, || {
        render(
            200,
            200,
            1.0,
            "<< /Surface /drawing /Seed 2 >> dksurface 0.1 0.1 0.12 setrgbcolor \
             { 0 1 99 { /i exch def newpath i 10 mod 18 mul 12 add i 10 idiv 18 mul 12 add moveto \
               12 6 rlineto << /Width 1.2 /Touch 0.7 /Levels 1 >> dkstroke } for } dkbatch",
        )
    });
    assert!(inked(&it).iter().any(|&i| i), "nothing drawn");
}

/// Test 6: Ghostscript agrees with pscat on a stroke, block for block (the
/// `tests/paintkit.rs` surface check's shape), with /Seed pinned (the
/// position seed can round differently, DRYMEDIA.md 3.2) and no fallout
/// (scatter draws from `rand`, which differs). A coarse weave puts the
/// pattern at block scale, and a different seed is the negative control.
#[test]
fn ghostscript_agrees_on_a_stroke() {
    if !common::gs_available() {
        return;
    }
    const SCALE: usize = 4;
    const PX: usize = 200 * SCALE;
    let body = |seed: u32| {
        format!(
            "<< /Surface /drawing /Seed {seed} /Weave 6 /Mottle 30 >> dksurface \
             0 0 0 setrgbcolor \
             newpath 10 40 moveto 100 170 lineto 190 60 lineto 20 120 moveto 180 130 lineto \
             << /Width 26 /Touch 0.6 /Seed 7 /Lanes 3 /Dropout 0.2 /Load 0.6 /Under [1 1 1] >> dkstroke"
        )
    };
    let blocks = |rgb: &[[u8; 3]]| {
        let b = 10 * SCALE;
        let bw = PX / b;
        let mut cells = vec![0f64; bw * bw];
        for (i, p) in rgb.iter().enumerate() {
            let (x, y) = (i % PX, i / PX);
            cells[(y / b) * bw + x / b] +=
                (f64::from(p[0]) + f64::from(p[1]) + f64::from(p[2])) / 3.0 / (b * b) as f64;
        }
        cells
    };
    let pscat = |seed: u32| {
        let it = render(200, 200, SCALE as f32, &body(seed));
        let rgb: Vec<[u8; 3]> = it
            .gfx()
            .pixmap
            .pixels()
            .iter()
            .map(|p| [p.red(), p.green(), p.blue()])
            .collect();
        blocks(&rgb)
    };
    let mut src = String::new();
    for path in ["lib/artkit.ps", "lib/paintkit.ps", "lib/drykit.ps"] {
        src.push_str(&std::fs::read_to_string(path).expect("read lib"));
        src.push('\n');
    }
    let dir = common::scratch_dir("pscat-drykit-stroke");
    std::fs::create_dir_all(&dir).expect("temp dir");
    let file = dir.join("stroke.ps");
    let png = dir.join("stroke.png");
    std::fs::write(
        &file,
        format!("{src}\n1 setgray clippath fill {}\nshowpage\n", body(11)),
    )
    .expect("write");
    let status = std::process::Command::new("gs")
        .args(["-dNOPAUSE", "-dBATCH", "-q", "-sDEVICE=png16m"])
        .arg(format!("-g{PX}x{PX}"))
        .arg(format!("-r{}", 72 * SCALE))
        .arg(format!("-o{}", png.display()))
        .arg(&file)
        .status()
        .expect("run gs");
    assert!(status.success(), "gs rejected the dkstroke driver");
    let img = tiny_skia::Pixmap::decode_png(&std::fs::read(&png).expect("png")).expect("decode");
    let _ = std::fs::remove_dir_all(&dir);
    let gs_rgb: Vec<[u8; 3]> = img
        .pixels()
        .iter()
        .map(|p| [p.red(), p.green(), p.blue()])
        .collect();
    let gs = blocks(&gs_rgb);
    let diff = |a: &[f64], b: &[f64]| {
        a.iter().zip(b).map(|(x, y)| (x - y).abs()).sum::<f64>() / a.len() as f64
    };
    let same = diff(&pscat(11), &gs);
    let other = diff(&pscat(12), &gs);
    eprintln!("pscat vs gs stroke: mean block diff {same:.2}, another seed {other:.2}");
    assert!(same < 6.0, "pscat and gs disagree on a stroke: {same:.2}");
    assert!(
        other > same * 2.0,
        "another seed is as close ({other:.2}): the check is too weak"
    );
}

/// #1419 under Ghostscript: a part owns the pixels between its cut lines (a
/// clip of device-pixel rectangles under an identity matrix, plain PostScript).
/// Three adjacent pieces on one page draw in gs without error and ink what the
/// whole stroke inks, to within a few percent (gs clips hard, so the pieces
/// meet cleanly). Runs locally only.
#[test]
fn ghostscript_draws_the_parts_of_a_stroke() {
    if !common::gs_available() {
        return;
    }
    const SCALE: usize = 4;
    const PX: usize = 100 * SCALE;
    let line = "newpath 8 20 moveto 50 42 lineto 92 24 lineto";
    let opts = "/Width 8 /Touch 0.5 /Seed 7 /Under [1 1 1]";
    let whole = format!("{line} << {opts} >> dkstroke");
    let parts = format!(
        "{line} << {opts} /To 0.3 >> dkstroke {line} << {opts} /From 0.3 /To 0.65 >> dkstroke \
         {line} << {opts} /From 0.65 >> dkstroke"
    );
    let mut src = String::new();
    for path in ["lib/artkit.ps", "lib/paintkit.ps", "lib/drykit.ps"] {
        src.push_str(&std::fs::read_to_string(path).expect("read lib"));
        src.push('\n');
    }
    let dir = common::scratch_dir("pscat-drykit-parts");
    std::fs::create_dir_all(&dir).expect("temp dir");
    let ink = |name: &str, body: &str| -> f64 {
        let file = dir.join(format!("{name}.ps"));
        let png = dir.join(format!("{name}.png"));
        std::fs::write(
            &file,
            format!(
                "{src}\n<< /Surface /drawing /Seed 3 >> dksurface 1 setgray clippath fill \
                 0 0 0 setrgbcolor {body}\nshowpage\n"
            ),
        )
        .expect("write");
        let status = std::process::Command::new("gs")
            .args(["-dNOPAUSE", "-dBATCH", "-q", "-sDEVICE=png16m"])
            .arg(format!("-g{PX}x{}", 100 * SCALE))
            .arg(format!("-r{}", 72 * SCALE))
            .arg(format!("-o{}", png.display()))
            .arg(&file)
            .status()
            .expect("run gs");
        assert!(status.success(), "gs rejected the {name} driver");
        let img =
            tiny_skia::Pixmap::decode_png(&std::fs::read(&png).expect("png")).expect("decode");
        img.pixels()
            .iter()
            .map(|p| 255.0 - f64::from(p.green()))
            .sum()
    };
    let (w, p) = (ink("whole", &whole), ink("parts", &parts));
    let _ = std::fs::remove_dir_all(&dir);
    assert!(w > 10_000.0, "gs inked almost nothing for the whole stroke");
    let ratio = p / w;
    eprintln!("gs: three parts ink {ratio:.3} of the whole stroke");
    assert!(
        (0.95..1.05).contains(&ratio),
        "gs: three parts ink {ratio:.3} of the whole stroke"
    );
}

/// #312 under Ghostscript: dkclip captures its region with `pathforall` in
/// device space and the batch replays it there. A stroke across the page,
/// made inside a dkclip of its middle third in a batch, inks about a third
/// of what it inks unclipped, in gs as in pscat. Runs locally only.
#[test]
fn ghostscript_keeps_a_dkclip_region_in_a_batch() {
    if !common::gs_available() {
        return;
    }
    const STROKE: &str = "newpath 0 20 moveto 120 20 lineto \
                          << /Width 16 /Touch 0.9 /Levels 1 /Seed 7 >> dkstroke";
    let clipped = format!(
        "{{ newpath 40 0 moveto 80 0 lineto 80 40 lineto 40 40 lineto closepath \
         {{ {STROKE} }} dkclip }} dkbatch"
    );
    let surface = "<< /Surface /drawing /Seed 2 >> dksurface ";
    let pscat = |body: &str| {
        let ink = inked(&render(120, 40, 2.0, &format!("{surface}{body}")));
        ink.iter().filter(|&&i| i).count() as f64 / ink.len() as f64
    };
    let gs_ink = |body: &str| gs_band_ink("", &format!("{surface}{body}"), (240, 80), 144);
    let (p_full, p_clip) = (pscat(&format!("{{ {STROKE} }} dkbatch")), pscat(&clipped));
    let (g_full, g_clip) = (gs_ink(&format!("{{ {STROKE} }} dkbatch")), gs_ink(&clipped));
    eprintln!("ink: pscat {p_clip:.3} of {p_full:.3}, gs {g_clip:.3} of {g_full:.3}");
    for (what, clip, full) in [("pscat", p_clip, p_full), ("gs", g_clip, g_full)] {
        let r = clip / full;
        assert!(
            r > 0.25 && r < 0.42,
            "{what}: the dkclip kept {r:.2} of the stroke's ink, not about a third"
        );
    }
}

/// Chunking estimates a run's cells before `dkZthin` grows the thinned
/// stops' reach by the chord deviation, so a curvy run's catch is larger
/// than estimated. On glyph-radius curves at the longest knuckles and a
/// small budget, the chunks fit (and since #324 a chunk that doesn't is
/// split and drawn again): the stroke renders without raising.
#[test]
fn a_curvy_run_at_long_knuckles_fits_its_chunks() {
    let it = render(
        240,
        110,
        2.0,
        "/dkbudget 800 def << /Surface /slate >> dksurface 0 0 0 setrgbcolor \
         newpath 20 50 moveto 20 90 120 90 120 50 curveto 120 10 220 10 220 50 curveto \
         220 70 200 80 190 70 curveto << /Width 3 /Touch 0.9 /Streak 4 /Under [1 1 1] >> dkstroke \
         newpath 30 20 15 0 350 arc << /Width 2 /Streak 4 /Touch 0.95 /Under [1 1 1] >> dkstroke",
    );
    assert!(
        inked(&it).iter().filter(|&&i| i).count() > 1000,
        "the curvy run drew almost nothing"
    );
}

/// The inked pixel count of a render.
fn ink_count(it: &Interp) -> usize {
    inked(it).iter().filter(|&&i| i).count()
}

/// #324: a chunk whose catch overflows `dkbudget` is split and drawn
/// again, rather than raising. Each row renders at the default budget and
/// at a small one; the small one must take the split (the `dkZsplit`
/// counter says so, or the render raises) and land about the same ink (a
/// split chunk orients the knuckles at its joints by its own pieces, so
/// it is close, not identical). Before #324 every small-budget row raised
/// `dkcatch-area-exceeds-safety-limit`.
#[test]
fn a_chunk_past_the_budget_is_split_and_drawn() {
    const COUNT: &str = "userdict /dktNS 0 put /dktsplit /dkZsplit load def \
         /dkZsplit { userdict /dktNS 2 copy get 1 add put dktsplit } def";
    const CHECK: &str = "userdict /dktNS get 0 gt not { dkt-the-split-was-not-taken } if";
    let rows = [
        // one curvy run: its pieces are cut in two, down to single segments
        (
            "/dkbudget 3000 def",
            "newpath 0 1 120 { /k exch def k 0.6 mul 10 add k 18 mul sin 4 mul 60 add \
             k 0 eq { moveto } { lineto } ifelse } for \
             << /Width 12 /Touch 0.95 /Streak 1 /Under [1 1 1] >> dkstroke",
        ),
        // many strokes in one chunk (dkZest made to see nothing): the
        // entries are halved
        (
            "/dkbudget 2000 def /dkZest { pop pop 0 } def",
            "{ newpath 0 1 5 { /i exch def 0 1 3 { /j exch def \
             i 14 mul 20 add j 14 mul 20 add 4 0 350 arc } for } for \
             << /Width 3 /Touch 0.95 /Streak 4 /Under [1 1 1] >> dkstroke } dkbatch",
        ),
    ];
    for (budget, body) in rows {
        let base = render(
            100,
            100,
            2.0,
            &format!("<< /Surface /slate >> dksurface 0 0 0 setrgbcolor {body}"),
        );
        let split = render(
            100,
            100,
            2.0,
            &format!(
                "<< /Surface /slate >> dksurface 0 0 0 setrgbcolor {COUNT} {budget} {body} {CHECK}"
            ),
        );
        let (a, b) = (ink_count(&base), ink_count(&split));
        assert!(
            a > 1000,
            "{budget}: the default budget drew almost nothing ({a})"
        );
        let rel = (a as f64 - b as f64).abs() / a as f64;
        assert!(
            rel < 0.03,
            "{budget}: the split render's ink {b} is not close to the whole one's {a}"
        );
    }
}

/// #324: a stroke with a stop too wide for any catch is refused when it
/// is recorded, so nothing is drawn: not the strokes before it in the
/// batch, and not the thin start of the stroke itself. Before #324 the
/// batch drew the first stroke, and the stroke drawn at once its thin
/// start, before the wide stop raised.
#[test]
fn a_stroke_too_wide_for_any_catch_is_refused_before_anything_draws() {
    let rows = [
        (
            "a batch",
            "{ newpath 10 20 moveto 100 20 lineto << /Width 2 /Under [1 1 1] >> dkstroke \
             newpath 20 40 moveto 100 100 lineto << /Width 30 /Touch 0.9 /Under [1 1 1] >> dkstroke } dkbatch",
        ),
        (
            "at once",
            "newpath 10 60 moveto 110 60 lineto \
             << /Width 2 /Pressure { 0.8 lt { 1 } { 15 } ifelse } /Under [1 1 1] >> dkstroke",
        ),
    ];
    for (label, body) in rows {
        let mut it = Interp::with_page_scaled(120, 120, 1.0).expect("page");
        load(&mut it);
        let err = it
            .run_str(&format!(
                "1 1 1 setrgbcolor clippath fill 0 0 0 setrgbcolor \
                 << /Surface /slate >> dksurface /dkbudget 3000 def {body}"
            ))
            .expect_err(label);
        let report = it.error_report(&err);
        assert!(
            report.contains("dkcatch-area-exceeds-safety-limit"),
            "{label}: raised something else: {report}"
        );
        // any mark at all, the faint first level included
        let marked = lumas(&it).iter().filter(|&&l| l < 250.0).count();
        assert_eq!(marked, 0, "{label}: drew before refusing");
    }
}

/// #444 under Ghostscript: the same middle third as above, but as a plain
/// `gsave ... clip ... grestore` inside the batch. gs has gstate objects
/// too, and drykit's shadows install there (every clip operator is in its
/// systemdict), so the stroke keeps about a third of its ink in both.
/// Runs locally only.
#[test]
fn ghostscript_keeps_a_plain_clip_in_a_batch() {
    if !common::gs_available() {
        return;
    }
    const STROKE: &str = "newpath 0 20 moveto 120 20 lineto \
                          << /Width 16 /Touch 0.9 /Levels 1 /Seed 7 >> dkstroke";
    let clipped = format!(
        "{{ gsave newpath 40 0 moveto 80 0 lineto 80 40 lineto 40 40 lineto closepath clip \
         {STROKE} grestore }} dkbatch"
    );
    let surface = "<< /Surface /drawing /Seed 2 >> dksurface ";
    let pscat = |body: &str| {
        let ink = inked(&render(120, 40, 2.0, &format!("{surface}{body}")));
        ink.iter().filter(|&&i| i).count() as f64 / ink.len() as f64
    };
    let gs_ink = |body: &str| gs_band_ink("", &format!("{surface}{body}"), (240, 80), 144);
    let (p_full, p_clip) = (pscat(&format!("{{ {STROKE} }} dkbatch")), pscat(&clipped));
    let (g_full, g_clip) = (gs_ink(&format!("{{ {STROKE} }} dkbatch")), gs_ink(&clipped));
    eprintln!("ink: pscat {p_clip:.3} of {p_full:.3}, gs {g_clip:.3} of {g_full:.3}");
    for (what, clip, full) in [("pscat", p_clip, p_full), ("gs", g_clip, g_full)] {
        let r = clip / full;
        assert!(
            r > 0.25 && r < 0.42,
            "{what}: the plain clip kept {r:.2} of the stroke's ink, not about a third"
        );
    }
}

// ---------------------------------------------------------------------
// #454: `cliprestore` inside a dkbatch, where the interpreter has it.
// ---------------------------------------------------------------------

/// The one line of `lib/drykit.ps` that adds `cliprestore` to the shadows,
/// removed for the control runs.
const CLIPRESTORE_SHADOW: &str =
    "systemdict /cliprestore known { /cliprestore /dkPcliprestore load } if";

/// drykit's source with the `cliprestore` shadow kept or taken out.
fn drykit_source(shadow: bool) -> String {
    let src = std::fs::read_to_string("lib/drykit.ps").expect("read drykit");
    assert!(src.contains(CLIPRESTORE_SHADOW), "the shadow line moved");
    if shadow {
        src
    } else {
        src.replace(CLIPRESTORE_SHADOW, "")
    }
}

/// Programs that clip, save the clip, clip more and give it back, then
/// stroke: after the `cliprestore` the clip is the one `clipsave` saw.
fn cliprestore_cases() -> [(&'static str, String); 3] {
    // ring nested in a rotated square: two clip links, one even-odd
    const RING: &str = "matrix currentmatrix 70 50 translate 20 rotate \
                        newpath -40 -30 moveto 40 -30 lineto 40 30 lineto -40 30 lineto closepath clip \
                        newpath 0 0 28 0 360 arc closepath 0 0 12 0 360 arc closepath eoclip \
                        setmatrix newpath";
    const CL: &str = "newpath 10 30 moveto 130 70 lineto 20 75 moveto 120 20 lineto \
                      << /Width 5 /Levels 2 /Halo 1 /Lanes 2 /Fallout 0.6 /Drift 3 >> dkstroke";
    const FREE: &str = "newpath 10 92 moveto 130 92 lineto << /Width 4 >> dkstroke";
    // clear of CL's crossing strokes, so batching cannot reorder their ink
    const LOW: &str = "newpath 32 22 moveto 55 24 lineto << /Width 4 >> dkstroke";
    const MID: &str = "newpath 10 84 moveto 130 84 lineto << /Width 4 >> dkstroke";
    [
        (
            "clip, stroke, cliprestore, stroke",
            format!("clipsave {RING} {CL} cliprestore {FREE}"),
        ),
        (
            "cliprestore back to an outer clip",
            format!(
                "gsave 30 20 70 50 rectclip clipsave {RING} {CL} cliprestore {LOW} grestore {FREE}"
            ),
        ),
        (
            "a stroke before the clip and one after the restore",
            format!("{FREE} clipsave {RING} {CL} cliprestore {MID}"),
        ),
    ]
}

fn pixel_diff(a: &[u8], b: &[u8]) -> usize {
    a.chunks(4).zip(b.chunks(4)).filter(|(p, q)| p != q).count()
}

/// drykit shadows `cliprestore` too, when the interpreter has one: a
/// `cliprestore` gives back a clip drykit never saw, so the next stroke must
/// take a fresh capture, or it stays under the inner clip (#454). pscat has
/// the real operators since #494, so drykit installs the shadow here as it
/// does under Ghostscript. Each program renders byte-identically in a batch and drawn at once. Control:
/// the same drykit with the shadow line taken out, and `.sameclip` turned
/// off (`dkPsameok false`, as under gs), leaves the strokes after the
/// restore under the ring. In pscat `.sameclip` alone sees the restore too
/// (#488): without the shadow but with it, the batch is still exact.
#[test]
fn a_cliprestore_in_a_batch_renders_as_at_once() {
    let run = |shadow: bool, sameclip: bool, batched: bool, body: &str| {
        let mut it = Interp::with_page_scaled(140, 100, 2.0).expect("page");
        for path in ["lib/artkit.ps", "lib/paintkit.ps"] {
            let src = std::fs::read(path).expect("read lib");
            it.run_source(&src).expect("load");
        }
        it.run_str(&drykit_source(shadow)).expect("load drykit");
        if !sameclip {
            it.run_str("/dkPsameok false def")
                .expect("turn .sameclip off");
        }
        let body = if batched {
            format!("{{ {body} }} dkbatch")
        } else {
            body.to_string()
        };
        it.run_str(&format!(
            "1 1 1 setrgbcolor clippath fill 0 0 0 setrgbcolor \
             << /Surface /greenboard /Seed 3 >> dksurface \
             userdict /dkGround get aload pop setrgbcolor clippath fill \
             0.93 0.94 0.90 setrgbcolor {body}"
        ))
        .unwrap_or_else(|e| panic!("{body}: {}", it.error_report(&e)));
        data(&it)
    };
    // The shadow is there while a batch runs, and taken back after it,
    // also after one that fails: a leftover userdict name would switch every
    // shadow off for the next batch.
    {
        let mut it = Interp::with_page_scaled(140, 100, 2.0).expect("page");
        load(&mut it);
        let mut probe = |src: &str| -> String {
            it.run_str(src).expect("probe");
            it.pop().expect("probe result").repr()
        };
        assert_eq!(
            probe(
                "<< /Surface /greenboard /Seed 3 >> dksurface \
                 { /cliprestore where { userdict eq } { false } ifelse /dtin exch def } dkbatch dtin"
            ),
            "true",
            "inside a batch, cliprestore is drykit's shadow"
        );
        probe("{ { clipsave 1 0 div } dkbatch } stopped pop true");
        assert_eq!(
            probe("userdict /cliprestore known userdict /clip known or userdict /gsave known or"),
            "false",
            "a shadow was left in userdict"
        );
    }
    for (what, body) in &cliprestore_cases() {
        let once = run(true, true, false, body);
        let d = pixel_diff(&once, &run(true, false, true, body));
        assert_eq!(
            d, 0,
            "{what}: the batch differs from drawing at once in {d} pixels"
        );
        let d = pixel_diff(&once, &run(false, true, true, body));
        assert_eq!(
            d, 0,
            "{what}: with .sameclip but no shadow the batch differs in {d} pixels"
        );
        let lost = pixel_diff(&once, &run(false, false, true, body));
        assert!(
            lost > 200,
            "{what}: without the shadow only {lost} pixels changed: the check cannot see the restore"
        );
    }
}

/// #454 under Ghostscript, which has the real `clipsave`/`cliprestore`:
/// the same programs, a batch against drawn at once, byte-identical at 144
/// dpi; with the shadow line taken out they differ. Runs locally only.
#[test]
fn ghostscript_follows_a_cliprestore_in_a_batch() {
    if !common::gs_available() {
        return;
    }
    let dir = common::scratch_dir("pscat-drykit-clipsave");
    let mut libs = String::new();
    for path in ["lib/artkit.ps", "lib/paintkit.ps"] {
        libs.push_str(&std::fs::read_to_string(path).expect("read lib"));
        libs.push('\n');
    }
    let gs = |n: usize, shadow: bool, batched: bool, body: &str| {
        let body = if batched {
            format!("{{ {body} }} dkbatch")
        } else {
            body.to_string()
        };
        let file = dir.join(format!("c{n}.ps"));
        let png = dir.join(format!("c{n}.png"));
        std::fs::write(
            &file,
            format!(
                "{libs}\n{}\n<< /Surface /greenboard /Seed 3 >> dksurface \
                 userdict /dkGround get aload pop setrgbcolor clippath fill \
                 0.93 0.94 0.90 setrgbcolor {body}\nshowpage\n",
                drykit_source(shadow)
            ),
        )
        .expect("write");
        let status = std::process::Command::new("gs")
            .args(["-dNOPAUSE", "-dBATCH", "-q", "-dNOSAFER", "-sDEVICE=png16m"])
            .arg("-g280x200")
            .arg("-r144")
            .arg(format!("-o{}", png.display()))
            .arg(&file)
            .stdin(std::process::Stdio::null())
            .status()
            .expect("run gs");
        assert!(status.success(), "gs rejected the cliprestore driver");
        let img =
            tiny_skia::Pixmap::decode_png(&std::fs::read(&png).expect("png")).expect("decode");
        let _ = std::fs::remove_file(&file);
        let _ = std::fs::remove_file(&png);
        img.data().to_vec()
    };
    for (i, (what, body)) in cliprestore_cases().iter().enumerate() {
        let once = gs(3 * i, true, false, body);
        let d = pixel_diff(&once, &gs(3 * i + 1, true, true, body));
        assert_eq!(
            d, 0,
            "gs, {what}: the batch differs from at once in {d} pixels"
        );
        let lost = pixel_diff(&once, &gs(3 * i + 2, false, true, body));
        assert!(
            lost > 200,
            "gs, {what}: without the shadow only {lost} pixels changed"
        );
    }
    let _ = std::fs::remove_dir_all(&dir);
}

// Issue #1418: /From and /To draw part of each subpath with the whole
// stroke's touch, widths, lanes, texture and fallout.

const PW: u32 = 200;
const PH: u32 = 60;

/// A `PW` x `PH` greenboard at 2x with `path` stroked with `opts` (and a
/// fixed /Width 3).
fn piece(path: &str, opts: &str) -> Interp {
    board(
        PW,
        PH,
        2.0,
        &format!("{path} << /Width 3 {opts} >> dkstroke"),
    )
}

/// Per pixel, the largest channel difference between two renders over the
/// device columns `x0..x1`.
fn col_diffs(a: &[u8], b: &[u8], x0: u32, x1: u32) -> Vec<u8> {
    let w = (PW * 2) as usize;
    assert_eq!(a.len(), b.len());
    (0..a.len() / 4)
        .filter(|i| (x0 as usize..x1 as usize).contains(&(i % w)))
        .map(|i| {
            (0..4)
                .map(|c| a[i * 4 + c].abs_diff(b[i * 4 + c]))
                .max()
                .unwrap()
        })
        .collect()
}

/// Pixels that differ from the bare board (the ink, fallout included).
fn ink_over(it: &Interp, bare: &[u8]) -> usize {
    data(it)
        .chunks(4)
        .zip(bare.chunks(4))
        .filter(|(p, q)| p != q)
        .count()
}

const CURVE: &str = "newpath 10 30 moveto 70 55 140 5 190 30 curveto";

/// A part with the whole range, or with neither key, is the whole stroke,
/// byte for byte, in every mode that draws a stroke (the match with the
/// library from before #1418 is `scripts/identity_check.sh --loader
/// lib/drykit.ps`, run on the PR).
#[test]
fn the_whole_range_is_the_default() {
    let shapes = [
        CURVE,
        "newpath 10 30 moveto 190 30 lineto 10 10 moveto 100 12 lineto",
        "newpath 20 10 moveto 180 10 lineto 180 50 lineto 20 50 lineto closepath",
        "newpath 100 30 moveto 100 30 lineto",
    ];
    for path in shapes {
        for opts in [
            "/Seed 4",
            "/Seed 4 /Touch { 0.4 mul 0.5 add } /Pressure { 1 exch sub 0.5 add } /Wear 1",
            "/Tilt 70 /Side 8 /Dropout 0.3 /Load 0.5",
            "/Lanes 4 /Dropout 0.3 /Load 0.5 /Fallout 2 /Drift 2 /Levels 3",
        ] {
            let plain = data(&piece(path, opts));
            for keys in ["/From 0", "/To 1", "/From 0 /To 1"] {
                assert_eq!(
                    data(&piece(path, &format!("{opts} {keys}"))),
                    plain,
                    "`{keys}` on `{opts}` changed the whole stroke"
                );
            }
        }
    }
}

/// `/From 0 /To t` for a growing t leaves the part already drawn alone:
/// every pixel behind the pen's last dozen points is the same in every
/// frame, whatever the stroke's profile, lanes and dropouts (they are the
/// whole stroke's, and so is each run's ink branch, #1419).
#[test]
fn a_growing_stroke_keeps_what_it_has_drawn() {
    let bare = data(&board(PW, PH, 2.0, ""));
    for opts in [
        "/Seed 4",
        "/Seed 4 /Touch { 0.4 mul 0.5 add } /Pressure { 1 exch sub 0.5 add } /Wear 1",
        "/Seed 2 /Tilt 70 /Side 8 /Dropout 0.3 /Load 0.5",
        "/Seed 2 /Lanes 4 /Dropout 0.3 /Load 0.5 /Fallout 2 /Drift 2",
    ] {
        let tos: Vec<f64> = (0..=14).map(|i| 0.3 + 0.05 * f64::from(i)).collect();
        let frames: Vec<Interp> = tos
            .iter()
            .map(|t| piece(CURVE, &format!("{opts} /From 0 /To {t}")))
            .collect();
        for k in 0..tos.len() - 1 {
            // the pen was at about 10 + 180 To: all but its last 12 points agree
            let behind = ((10.0 + 180.0 * tos[k] - 12.0) * 2.0) as u32;
            let d = col_diffs(&data(&frames[k]), &data(&frames[k + 1]), 0, behind);
            let worst = d.iter().copied().max().unwrap();
            assert!(
                worst == 0,
                "`{opts}`: frame {k} -> {} changed its drawn part by up to {worst}",
                k + 1
            );
            assert!(
                ink_over(&frames[k + 1], &bare) > ink_over(&frames[k], &bare),
                "`{opts}`: frame {} added no ink",
                k + 1
            );
        }
    }
}

/// Adjacent pieces on one canvas make the whole stroke, apart from the
/// seam (a round end overdrawn by the next piece, and a stroke's levels
/// drawn once per piece rather than once across it).
#[test]
fn adjacent_pieces_make_the_whole_stroke() {
    for opts in [
        "/Seed 4",
        "/Seed 4 /Touch { 0.4 mul 0.5 add } /Pressure { 1 exch sub 0.5 add }",
        "/Seed 2 /Tilt 70 /Side 8 /Dropout 0.3 /Load 0.5",
        "/Seed 2 /Lanes 4 /Dropout 0.3 /Load 0.5 /Fallout 2 /Drift 2",
    ] {
        let whole = piece(CURVE, opts);
        let drawn = |cuts: &[(f64, f64)]| {
            let calls: String = cuts
                .iter()
                .map(|(a, b)| format!("{CURVE} << /Width 3 {opts} /From {a} /To {b} >> dkstroke "))
                .collect();
            board(PW, PH, 2.0, &calls)
        };
        let ink = ink_over(&whole, &data(&board(PW, PH, 2.0, "")));
        for (name, pieces) in [
            ("halves", drawn(&[(0.0, 0.5), (0.5, 1.0)])),
            ("thirds", drawn(&[(0.0, 0.3), (0.3, 0.7), (0.7, 1.0)])),
        ] {
            let d = col_diffs(&data(&whole), &data(&pieces), 0, PW * 2);
            let worst = d.iter().copied().max().unwrap();
            let loud = d.iter().filter(|&&v| v > 32).count();
            assert!(worst <= 96, "`{opts}` {name}: differ by up to {worst}");
            assert!(
                loud * 50 < ink,
                "`{opts}` {name}: {loud} of {ink} inked pixels differ clearly"
            );
        }
    }
}

/// Issue #1419: a part is inked the way its whole run is. drykit fills a run
/// whose width varies (a disc per stop and a quadrilateral per segment) and
/// strokes one whose width does not, and the two anti-alias an edge
/// differently. A growing part that stopped short of the run's first change
/// of width used to be stroked, then filled from the frame that reached it,
/// so every edge pixel already drawn moved in that one frame (up to about
/// 30 levels on chalk, 80 on charcoal). Here the width steps up 60% of the
/// way along; the frames before and after the step agree exactly behind the
/// pen, through to the whole stroke. With a low `dkbudget`, drykit draws
/// the run in several chunks; the growing frames still agree, but the whole
/// stroke (not a part) thins and inks each chunk by its own stops, so its
/// frame may differ from the last part's (a run that long is thousands of
/// points at the shipped budget).
#[test]
fn a_part_is_inked_as_its_whole_run_is() {
    for (budget, tos) in [
        ("", &[0.35, 0.45, 0.55, 0.65, 0.8, 1.0][..]),
        (
            "/dkbudget 1500 def",
            &[0.35, 0.45, 0.55, 0.65, 0.8, 0.95][..],
        ),
    ] {
        let opts = "/Seed 4 /Pressure { 0.6 gt { 1.5 } { 1 } ifelse }";
        let frames: Vec<Vec<u8>> = tos
            .iter()
            .map(|t| {
                data(&board(
                    PW,
                    PH,
                    2.0,
                    &format!("{budget} {CURVE} << /Width 3 {opts} /From 0 /To {t} >> dkstroke"),
                ))
            })
            .collect();
        for k in 0..tos.len() - 1 {
            let behind = ((10.0 + 180.0 * tos[k] - 12.0) * 2.0) as u32;
            let d = col_diffs(&frames[k], &frames[k + 1], 0, behind);
            let moved = d.iter().filter(|&&v| v > 0).count();
            let worst = d.iter().copied().max().unwrap();
            assert!(
                moved == 0,
                "`{budget}`: /To {} -> {} moved {moved} pixels of the drawn part, by up to {worst}",
                tos[k],
                tos[k + 1]
            );
        }
    }
}

/// Issue #1419: a stroke drawn as many short pieces, each `/From` where the
/// last one stopped (an animation that adds only what the pen drew since
/// the last frame), keeps the whole stroke's weight. A piece cut at its
/// start begins flat there, so it does not paint its faint level and halo
/// back over the piece before it; its round end is painted over by the
/// next piece. Before, 300 pieces a fifth of a width long drew the stroke
/// about a quarter lighter.
#[test]
fn many_short_pieces_keep_the_strokes_weight() {
    let bare = data(&board(PW, PH, 2.0, ""));
    let line = "newpath 10 30 moveto 70 36 lineto 190 24 lineto";
    let opts = "/Seed 4 /Width 6";
    let whole = data(&board(
        PW,
        PH,
        2.0,
        &format!("{line} << {opts} >> dkstroke"),
    ));
    let mask: Vec<usize> = (0..whole.len() / 4)
        .filter(|&i| (0..3).any(|c| whole[i * 4 + c].abs_diff(bare[i * 4 + c]) > 2))
        .collect();
    let weight = |img: &[u8]| {
        mask.iter()
            .map(|&i| {
                (0..3)
                    .map(|c| f64::from(img[i * 4 + c].abs_diff(bare[i * 4 + c])))
                    .sum::<f64>()
            })
            .sum::<f64>()
    };
    let n = 300;
    let pieces = data(&board(
        PW,
        PH,
        2.0,
        &format!(
            "0 1 {} {{ /i exch def {line} << {opts} /From i {n} div /To i 1 add {n} div >> dkstroke }} for",
            n - 1
        ),
    ));
    let ratio = weight(&pieces) / weight(&whole);
    assert!(
        (0.99..1.01).contains(&ratio),
        "{n} pieces drew {ratio:.3} of the whole stroke's weight"
    );
}

/// Issue #1419: a part owns the pixels between its cut lines, with the
/// coverage and levels the whole stroke gives them, so pieces much shorter
/// than a device pixel (0.3 pt at 2x is 0.6 pixel) make the stroke as dark
/// and as textured as the whole one. Before, 1500 of them drew a charcoal or
/// dkstroke line 8 to 28% light, flat and without its texture (every pixel
/// straddled several cuts, and each piece painted its faint levels through
/// an anti-aliased edge over the last one's finished colour).
#[test]
fn pieces_under_a_device_pixel_make_the_whole_stroke() {
    let bare = data(&board(60, 30, 2.0, ""));
    let line = "newpath 8 15 moveto 30 18 lineto 52 12 lineto";
    for opts in [
        "/Width 3 /Seed 4",
        "/Width 4 /Seed 2 /Touch 0.5",
        "/Width 4 /Seed 2 /Touch { 1440 mul sin 0.3 mul 0.5 add }",
    ] {
        let whole = data(&board(
            60,
            30,
            2.0,
            &format!("{line} << {opts} >> dkstroke"),
        ));
        let n = 150;
        let pieces = data(&board(
            60,
            30,
            2.0,
            &format!(
                "0 1 {} {{ /i exch def {line} << {opts} /From i {n} div /To i 1 add {n} div >> dkstroke }} for",
                n - 1
            ),
        ));
        let ink = |img: &[u8]| -> f64 {
            img.chunks(4)
                .zip(bare.chunks(4))
                .map(|(p, q)| (0..3).map(|c| f64::from(p[c].abs_diff(q[c]))).sum::<f64>())
                .sum()
        };
        let ratio = ink(&pieces) / ink(&whole);
        assert!(
            (0.99..1.01).contains(&ratio),
            "`{opts}`: {n} pieces drew {ratio:.4} of the whole stroke's ink"
        );
        let off = pixels_over(&whole, &pieces, 24);
        assert!(
            off <= 8,
            "`{opts}`: {off} pixels of {n} pieces differ from the whole stroke by over 24"
        );
    }
}

/// Issue #1419: an interior piece draws only pixels the whole stroke has, as
/// the whole stroke has them: where the piece inks a pixel, the whole's is the
/// same, and the pixels between its cut lines are all there.
#[test]
fn an_interior_piece_draws_the_whole_strokes_pixels() {
    let bare = data(&board(PW, PH, 2.0, ""));
    for (path, opts) in [
        (CURVE, "/Width 6 /Seed 4"),
        (CURVE, "/Width 8 /Seed 3 /Touch { 0.4 mul 0.3 add }"),
        (
            "newpath 10 30 moveto 70 36 lineto 190 24 lineto",
            "/Width 6 /Seed 2 /Lanes 4 /Dropout 0.3 /Load 0.5",
        ),
    ] {
        let whole = data(&board(
            PW,
            PH,
            2.0,
            &format!("{path} << {opts} >> dkstroke"),
        ));
        let part = data(&board(
            PW,
            PH,
            2.0,
            &format!("{path} << {opts} /From 0.3 /To 0.55 >> dkstroke"),
        ));
        let (mut inked, mut off) = (0, 0);
        for i in 0..whole.len() / 4 {
            if (0..3).any(|c| part[i * 4 + c] != bare[i * 4 + c]) {
                inked += 1;
                let d = (0..3)
                    .map(|c| whole[i * 4 + c].abs_diff(part[i * 4 + c]))
                    .max()
                    .unwrap();
                // (a few pixels where lanes meet differ a little in how they
                // were painted, by up to 30 levels)
                assert!(
                    d <= 40,
                    "`{opts}`: pixel {i} of the piece differs from the whole stroke by {d}"
                );
                off += usize::from(d > 2);
            }
        }
        assert!(inked > 400, "`{opts}`: the piece inked only {inked} pixels");
        assert!(
            off <= 4,
            "`{opts}`: {off} of the piece's {inked} pixels differ from the whole stroke's"
        );
    }
}

/// Issue #1419: a growing stroke never takes back ink it has drawn, whatever
/// shape it has: the ownership of a cut takes out the pixels on the other
/// side of its line within a radius, which must not be where a far part of the
/// stroke has ink (a V that folds back, a closed loop near its start, a U), so
/// a cut with such a part near it is not owned. No pixel that one frame inks
/// is bare in the next.
#[test]
fn a_growing_stroke_never_loses_ink_it_has_drawn() {
    let bare = data(&board(100, 70, 2.0, ""));
    let shapes = [
        (
            "a 150 degree V",
            "newpath 10 10 moveto 60 10 lineto 16.7 35 lineto",
            "/Width 4 /Seed 2",
        ),
        (
            "a 105 degree V",
            "newpath 10 10 moveto 60 10 lineto 47 35 lineto",
            "/Width 4 /Seed 2",
        ),
        (
            "a closed loop",
            "newpath 40 35 18 0 360 arc closepath",
            "/Width 3 /Seed 2",
        ),
        (
            "a U",
            "newpath 10 10 moveto 70 10 lineto 70 20 lineto 10 20 lineto",
            "/Width 5 /Seed 2",
        ),
    ];
    for (what, path, opts) in shapes {
        let frames: Vec<Vec<u8>> = (3..=10)
            .map(|k| {
                data(&board(
                    100,
                    70,
                    2.0,
                    &format!(
                        "{path} << {opts} /From 0 /To {} >> dkstroke",
                        f64::from(k) / 10.0
                    ),
                ))
            })
            .collect();
        for k in 0..frames.len() - 1 {
            let lost = (0..bare.len() / 4)
                .filter(|&i| {
                    let d = |img: &[u8]| {
                        (0..3)
                            .map(|c| img[i * 4 + c].abs_diff(bare[i * 4 + c]))
                            .max()
                            .unwrap()
                    };
                    d(&frames[k]) > 20 && d(&frames[k + 1]) < 8
                })
                .count();
            assert_eq!(
                lost, 0,
                "{what}: {lost} inked pixels went bare in frame {k}"
            );
        }
    }
}

/// Issue #1419 (review finding): a growing stroke's round tip starts a pitch
/// before its window and must be taken out behind the pen as far as that, also
/// when the stroke is narrow at a fine resolution (a low pressure, no halo, 6x):
/// behind the pen every pixel is the whole stroke's, none inked twice.
#[test]
fn a_narrow_growing_stroke_is_the_whole_behind_the_pen() {
    let line = "newpath 10 20 moveto 90 20 lineto";
    let opts = "/Width 6 /Seed 2 /Pressure { pop 0.2 } /Halo 0";
    let whole = data(&board(
        100,
        40,
        6.0,
        &format!("{line} << {opts} >> dkstroke"),
    ));
    for t in [0.3, 0.52, 0.77] {
        let frame = data(&board(
            100,
            40,
            6.0,
            &format!("{line} << {opts} /From 0 /To {t} >> dkstroke"),
        ));
        let behind = ((10.0 + 80.0 * t - 2.0) * 6.0) as usize;
        let off = (0..whole.len() / 4)
            .filter(|i| i % 600 < behind)
            .filter(|&i| (0..3).any(|c| whole[i * 4 + c].abs_diff(frame[i * 4 + c]) > 2))
            .count();
        assert_eq!(
            off, 0,
            "/To {t}: {off} pixels behind the pen differ from the whole"
        );
    }
}

/// The flat start of a piece takes away only what the piece before it
/// already covers (its round end): a piece that starts just before a corner
/// keeps the ink of the leg after the corner, and pieces cut at a sharp
/// vertex leave no hole, nor does a piece whose width steps up just past
/// its start. Measured on the ink of the whole stroke: no pixel
/// the whole inks clearly is left bare by the pieces.
#[test]
fn a_flat_start_leaves_no_notch_at_a_corner() {
    let bare = data(&board(PW, PH, 2.0, ""));
    // a box (perimeter 2 * (160 + 40) = 400): the first corner is at 160
    let boxed = "newpath 20 10 moveto 180 10 lineto 180 50 lineto 20 50 lineto closepath";
    let zig = "newpath 10 10 moveto 40 50 lineto 70 10 lineto 100 50 lineto 130 10 lineto";
    // and a width that doubles just past the cut (review finding on #1441):
    // the wider stop must not take out more than the previous piece covers
    let line = "newpath 10 30 moveto 190 30 lineto";
    let step = "/Width 12 /Seed 2 /Pressure { 0.5 gt { 2 } { 1 } ifelse }";
    for (path, cut, opts) in [
        (boxed, "158.5 400 div", "/Width 6 /Seed 2"),
        (boxed, "159.5 400 div", "/Width 6 /Seed 2"),
        (boxed, "160.5 400 div", "/Width 6 /Seed 2"),
        (zig, "0.25", "/Width 6 /Seed 2"),
        (zig, "0.5", "/Width 6 /Seed 2"),
        (line, "0.499", step),
        (line, "0.4995", step),
    ] {
        let whole = data(&board(
            PW,
            PH,
            2.0,
            &format!("{path} << {opts} >> dkstroke"),
        ));
        let halves = data(&board(
            PW,
            PH,
            2.0,
            &format!(
                "{path} << {opts} /To {cut} >> dkstroke {path} << {opts} /From {cut} >> dkstroke"
            ),
        ));
        let holes = (0..whole.len() / 4)
            .filter(|&i| {
                let d = |img: &[u8]| {
                    (0..3)
                        .map(|c| img[i * 4 + c].abs_diff(bare[i * 4 + c]))
                        .max()
                        .unwrap()
                };
                d(&whole) > 96 && d(&halves) < 16
            })
            .count();
        assert_eq!(
            holes, 0,
            "`{path}` cut at {cut}: {holes} pixels of ink left bare"
        );
    }
}

/// Issue #1444: a /From cut at a touch band change, or within one reach
/// before it, joins two pieces without a ring. The run of the new band starts
/// round there, and drykit draws levels faint-first, so in the whole stroke
/// that round start's faint level lies under the earlier band's bright one;
/// the second piece used to paint it over the first piece's finished ink, a
/// darker arc (up to 82 levels on 21 to 90 pixels at 216 dpi). Touch rising,
/// falling, and coming back to a band the stroke has already drawn (which
/// dkrender draws first in each pass), with three levels, at the band change
/// (0.5 or 0.75), just before it and just after it: now no pixel differs by
/// more than an ordinary seam's.
#[test]
fn a_cut_at_a_touch_band_change_leaves_no_ring() {
    let line = "newpath 10 20 moveto 90 20 lineto";
    for (touch, cuts) in [
        ("{ 0.4 mul 0.3 add }", &["0.5", "0.47"][..]),
        ("{ 0.4 mul 0.3 add } /Levels 3", &["0.5", "0.47"][..]),
        ("{ 0.4 mul 0.7 exch sub }", &["0.5", "0.47", "0.53"][..]),
        ("{ 0.5 sub abs 0.8 mul 0.3 add }", &["0.75", "0.73"][..]),
    ] {
        let opts = format!("/Width 8 /Touch {touch} /Seed 3");
        let whole = data(&board(
            100,
            40,
            3.0,
            &format!("{line} << {opts} >> dkstroke"),
        ));
        for cut in cuts {
            let halves = data(&board(
                100,
                40,
                3.0,
                &format!(
                    "{line} << {opts} /To {cut} >> dkstroke {line} << {opts} /From {cut} >> dkstroke"
                ),
            ));
            let ring = (0..whole.len() / 4)
                .filter(|&i| {
                    (0..3)
                        .map(|c| whole[i * 4 + c].abs_diff(halves[i * 4 + c]))
                        .max()
                        .unwrap()
                        > 40
                })
                .count();
            assert_eq!(
                ring, 0,
                "/Touch {touch} cut at {cut}: {ring} pixels differ from the whole stroke by over 40"
            );
        }
    }
}

/// Pixels where two renders of one page differ by more than `over` levels in
/// any channel.
fn pixels_over(a: &[u8], b: &[u8], over: u8) -> usize {
    (0..a.len() / 4)
        .filter(|&i| {
            (0..3)
                .map(|c| a[i * 4 + c].abs_diff(b[i * 4 + c]))
                .max()
                .unwrap()
                > over
        })
        .count()
}

/// Issue #1483, first nitpick of #1478: the overlap run's catch is thinned
/// from the whole run's stops, not from the tail's own first stop. On a curve
/// the thinned catch's stops set the knuckles' direction, so a tail thinned
/// from another stop (an odd index of the earlier run, with the step at 2)
/// drew its knuckles a little differently from the whole stroke's, up to 46
/// levels on a pixel at the cut. Now the two pieces match the whole stroke
/// there.
#[test]
fn an_overlap_run_keeps_the_whole_runs_catch() {
    let path = "newpath 10 12 moveto 35 36 60 -8 91 28 curveto";
    let opts = "/Width 8 /Touch { 0.4 mul 0.3 add } /Seed 3";
    let whole = data(&board(
        100,
        40,
        6.0,
        &format!("{path} << {opts} >> dkstroke"),
    ));
    for cut in ["0.50", "0.52"] {
        let halves = data(&board(
            100,
            40,
            6.0,
            &format!(
                "{path} << {opts} /To {cut} >> dkstroke {path} << {opts} /From {cut} >> dkstroke"
            ),
        ));
        let off = pixels_over(&whole, &halves, 32);
        assert_eq!(
            off, 0,
            "cut at {cut}: {off} pixels differ from the whole stroke by over 32"
        );
    }
}

/// Issue #1483, second nitpick of #1478: "within one reach" of the cut is
/// measured in a straight line, not along the path. On a tight curl (a circle
/// of 2.5 pt radius under an 8 pt stroke) a band change half a turn further on
/// is inside one reach by the straight line and outside it along the path.
/// Measured: counting it as outside (the path test) leaves 37 to 44 pixels
/// over 32 against the whole stroke at 432 dpi where the straight line leaves
/// 28 to 33, so the straight line stays. This bounds the count between the two
/// (36), so the straight line passes it and the path test does not.
#[test]
fn an_overlap_on_a_tight_curl_does_not_make_the_join_worse() {
    let path = "newpath 40 25 2.5 0 540 arc";
    let opts = "/Width 8 /Touch { 0.4 mul 0.3 add } /Seed 3";
    let whole = data(&board(
        100,
        50,
        6.0,
        &format!("{path} << {opts} >> dkstroke"),
    ));
    for cut in ["0.20", "0.24"] {
        let halves = data(&board(
            100,
            50,
            6.0,
            &format!(
                "{path} << {opts} /To {cut} >> dkstroke {path} << {opts} /From {cut} >> dkstroke"
            ),
        ));
        let off = pixels_over(&whole, &halves, 32);
        assert!(
            off <= 36,
            "cut at {cut}: {off} pixels differ from the whole stroke by over 32"
        );
    }
}

/// Issue #1500: a part cut by /From keeps its whole run's catch lattice. The
/// part's catch was thinned from the cut, so whenever the cut fell after a
/// stop the whole run's catch drops (step 2 here), every kept stop of the part
/// was another one, and on a curve every knuckle of the part turned a little:
/// a constant-touch cubic in two pieces differed from the whole stroke by 77
/// levels on 72 to 197 pixels more than 10 pt past the cut (cuts 0.15 to 0.60,
/// at x = 21 to 60). Now the part keeps the whole run's stops, and only the seam
/// itself differs (it reaches under 9 pt).
#[test]
fn a_from_part_keeps_the_whole_runs_catch() {
    let path = "newpath 10 12 moveto 35 36 60 -8 90 28 curveto";
    let opts = "/Width 8 /Touch 0.5 /Seed 3";
    let (w, scale) = (100u32, 6.0f32);
    let whole = data(&board(
        w,
        40,
        scale,
        &format!("{path} << {opts} >> dkstroke"),
    ));
    let cols = (w as f32 * scale) as usize;
    // each cut, and an x about 10 pt past where it lies on the curve
    for (cut, past) in [
        ("0.15", 32.0),
        ("0.25", 40.0),
        ("0.35", 49.0),
        ("0.45", 57.0),
        ("0.60", 70.0),
    ] {
        let halves = data(&board(
            w,
            40,
            scale,
            &format!(
                "{path} << {opts} /To {cut} >> dkstroke {path} << {opts} /From {cut} >> dkstroke"
            ),
        ));
        let far = (0..whole.len() / 4)
            .filter(|&i| i % cols >= (past * scale) as usize)
            .filter(|&i| {
                (0..3)
                    .map(|c| whole[i * 4 + c].abs_diff(halves[i * 4 + c]))
                    .max()
                    .unwrap()
                    > 32
            })
            .count();
        assert_eq!(
            far, 0,
            "cut at {cut}: {far} pixels past x = {past} differ from the whole stroke by over 32"
        );
    }
}

/// Issue #1482: a part that reaches a stroke's end ends as the whole stroke
/// does. When the walk pitch divides a subpath (80 pt at /Width 8, pitch 4),
/// walkpath's guaranteed end stop repeats the last pitch stop; the whole run
/// inks that stop twice, and a part used to drop the segment of no length,
/// so the far end of a varying-width stroke differed by up to about 40
/// levels whatever the cut, even for `/From 1e-9`. Now `/From 1e-9` is the
/// whole stroke, and halves differ only near their seam (by a level or two
/// elsewhere, anti-aliasing noise), with lanes that are on at the end stop
/// too.
#[test]
fn a_part_ends_as_the_whole_stroke_does() {
    let line = "newpath 10 20 moveto 90 20 lineto";
    for opts in [
        "/Width 8 /Touch 0.5 /Pressure { 0.3 mul 0.85 add } /Seed 3",
        "/Width 8 /Seed 2 /Lanes 4 /Dropout 0.3 /Load 0.5 /Pressure { 0.3 mul 0.85 add }",
    ] {
        let whole = data(&board(
            100,
            40,
            2.0,
            &format!("{line} << {opts} >> dkstroke"),
        ));
        let tiny = data(&board(
            100,
            40,
            2.0,
            &format!("{line} << {opts} /From 1e-9 >> dkstroke"),
        ));
        assert!(tiny == whole, "`{opts}` /From 1e-9 is not the whole stroke");
        let halves = data(&board(
            100,
            40,
            2.0,
            &format!(
                "{line} << {opts} /To 0.537 >> dkstroke {line} << {opts} /From 0.537 >> dkstroke"
            ),
        ));
        // the seam is at 10 + 80 x 0.537 = 53 pt; a reach is under 8 pt
        let w = 200;
        let far = (0..whole.len() / 4)
            .filter(|&i| !(90..122).contains(&(i % w)))
            .filter(|&i| (0..3).any(|c| whole[i * 4 + c].abs_diff(halves[i * 4 + c]) > 2))
            .count();
        assert_eq!(
            far, 0,
            "`{opts}` halves: {far} pixels away from the seam differ"
        );
    }
}

/// A tilted piece past 0 draws each lane's chance dropouts as the whole
/// stroke does (the stops and the chain are the whole subpath's, cut
/// afterwards): the right half of a side stroke agrees with the whole
/// stroke beyond the seam to within edge anti-aliasing, for any seed.
#[test]
fn a_tilted_piece_keeps_the_whole_strokes_lane_dropouts() {
    for seed in 1..=4 {
        let opts = format!("/Seed {seed} /Tilt 70 /Side 8 /Dropout 0.4 /Load 0.4");
        let whole = data(&piece(CURVE, &opts));
        let right = data(&piece(CURVE, &format!("{opts} /From 0.5")));
        // the cut is near x = 100: from 8 points on, the two agree
        let d = col_diffs(&whole, &right, 216, PW * 2);
        let worst = d.iter().copied().max().unwrap();
        assert!(
            worst <= 24,
            "seed {seed}: the right half differs from the whole stroke by up to {worst}"
        );
    }
}

/// Fallout is placed as for the whole stroke and drawn only where a
/// particle's place along the stroke is within the range: nothing falls
/// ahead of the pen.
#[test]
fn fallout_follows_the_pen() {
    let bare = data(&board(PW, PH, 2.0, ""));
    let line = "newpath 10 30 moveto 190 30 lineto";
    let opts = "/Seed 3 /Fallout 6 /Width 2";
    let half = piece(line, &format!("{opts} /To 0.5"));
    // the pen is at x = 100 (device 200); its cap and halo reach about 3 points,
    // so from device 208 nothing is drawn, even a particle of the chunk the pen
    // is in (x 90 to 110)
    let ahead = col_diffs(&data(&half), &bare, 208, PW * 2);
    assert!(
        ahead.iter().all(|&v| v == 0),
        "something was drawn ahead of the pen"
    );
    assert!(
        ink_over(&half, &bare) > 400,
        "the part drew no ink behind the pen"
    );
    let whole = piece(line, opts);
    assert!(
        ink_over(&whole, &bare) > ink_over(&half, &bare) + 200,
        "the whole stroke has no more fallout than half of it"
    );
}

/// Every subpath is cut by its own length; a dot is whole or nothing and
/// belongs to the one piece that holds its middle; an empty range draws
/// nothing, and neither does a path with nothing to draw.
#[test]
fn from_and_to_cut_each_subpath_by_its_own_length() {
    let bare = data(&board(PW, PH, 2.0, ""));
    let two = "newpath 10 40 moveto 190 40 lineto 10 15 moveto 90 15 lineto";
    let it = piece(two, "/Seed 1 /To 0.5");
    let last_ink = |y0: u32, y1: u32| {
        let pm = &it.gfx().pixmap;
        let w = pm.width();
        let mut best = 0;
        for y in y0..y1 {
            for x in 0..w {
                let p = pm.pixels()[(y * w + x) as usize];
                if luma(p) > 110.0 {
                    best = best.max(x);
                }
            }
        }
        best as i32
    };
    // y = 40 is device row 40, y = 15 is row 90: the long line is half drawn
    // (to x = 100, device 200), the short one half drawn (to x = 50, device 100)
    assert!(
        (last_ink(36, 44) - 200).abs() <= 8,
        "long line to {}",
        last_ink(36, 44)
    );
    assert!(
        (last_ink(86, 94) - 100).abs() <= 8,
        "short line to {}",
        last_ink(86, 94)
    );
    // a dot is drawn whole by the piece with its middle, once
    let dot = "newpath 100 30 moveto 100 30 lineto";
    for opts in ["/Seed 1", "/Seed 1 /Tilt 70 /Side 6 /Lanes 3", "/Fallout 2"] {
        let whole = data(&piece(dot, opts));
        assert_ne!(whole, bare, "the dot is not drawn: {opts}");
        for (keys, drawn) in [
            ("/From 0.5", true),
            ("/From 0.2 /To 0.9", true),
            ("/From 0.5 /To 1", true),
            ("/To 0.5", false),
            ("/From 0.5 /To 0.5", false),
            ("/From 0.6", false),
        ] {
            assert_eq!(
                data(&piece(dot, &format!("{opts} {keys}"))) == whole,
                drawn,
                "`{opts}` dot with `{keys}`"
            );
        }
    }
    // an empty range, a bare moveto, an empty path, a range under any length
    for (path, keys) in [
        (CURVE, "/From 0.4 /To 0.4"),
        (CURVE, "/From 1 /To 1"),
        (CURVE, "/From 0 /To 0"),
        ("newpath 20 20 moveto", "/To 0.5"),
        ("newpath", "/From 0.2 /To 0.7"),
    ] {
        assert_eq!(
            data(&piece(path, keys)),
            bare,
            "`{path}` with `{keys}` drew something"
        );
    }
    // a sliver is drawn, not dropped, and never raises
    let sliver = piece(CURVE, "/From 0.5 /To 0.5000001 /Seed 1");
    let _ = data(&sliver);
}

/// An empty range inside a batch is a stroke like any other: it checks the
/// batch's pigment (the colour is the whole stroke's) and draws nothing.
#[test]
fn a_part_inside_a_batch_is_a_stroke_like_any_other() {
    let bare = data(&board(PW, PH, 2.0, ""));
    let it = board(
        PW,
        PH,
        2.0,
        &format!(
            "{{ {CURVE} << /Width 3 /Seed 1 /From 0.4 /To 0.4 >> dkstroke \
               {CURVE} << /Width 3 /Seed 2 /To 0.5 >> dkstroke }} dkbatch"
        ),
    );
    assert_ne!(data(&it), bare, "the batch drew nothing");
    let mixed = std::panic::catch_unwind(|| {
        board(
            PW,
            PH,
            2.0,
            &format!(
                "{{ {CURVE} << /From 0.4 /To 0.4 >> dkstroke 1 0 0 setrgbcolor \
                   {CURVE} << /To 0.5 >> dkstroke }} dkbatch"
            ),
        )
    });
    let msg = match mixed {
        Ok(_) => panic!("a second colour was accepted after an empty part in a batch"),
        Err(e) => e
            .downcast_ref::<String>()
            .cloned()
            .or_else(|| e.downcast_ref::<&str>().map(|s| s.to_string()))
            .unwrap_or_default(),
    };
    assert!(
        msg.contains("dkbatch-mixes-pigments"),
        "the second colour raised something else: {msg}"
    );
}

/// The point of the keys: drawing part of a long stroke costs less than the
/// whole of it. A tenth is drawn in well under half the time of the whole.
#[test]
fn a_short_piece_costs_less_than_the_whole_stroke() {
    let zigzag = "newpath 10 10 moveto 0 1 7 { pop 11 40 rlineto 11 -40 rlineto } for";
    let cost = |opts: &str| {
        common::best_cpu_time_of(2, || {
            piece(zigzag, opts);
        })
    };
    let whole = cost("/Seed 1");
    let tenth = cost("/Seed 1 /From 0 /To 0.1");
    eprintln!("whole {whole:?}, a tenth {tenth:?}");
    assert!(
        tenth.as_secs_f64() < whole.as_secs_f64() * 0.5,
        "a tenth of the stroke took {tenth:?}, the whole {whole:?}"
    );
}
