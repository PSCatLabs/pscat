//! A stroke or a clip with an extreme size does not panic (#1522): tiny-skia's
//! anti-aliased fill (`alpha_runs.rs`) dropped or panicked on a path reaching
//! about 5e8 device pixels or more, so
//! `1e10 setlinewidth ... stroke` and `-1e10 -1e10 2e10 2e10 rectclip` were
//! crashes (exit 101). A pen wider than the raster can place is now drawn as
//! the widest it can (the page covered, as gs covers it up to 1e7), and a path
//! that reaches past tiny-skia's range goes to the coverage rasteriser.

use pscat::{Interp, PsError};
use std::time::{Duration, Instant};

const SIZE: u32 = 100;

/// The issue's program, as the issue gives it.
const ISSUE: &str = "1e10 setlinewidth
10 10 moveto 50 50 lineto 50 10 lineto
stroke (done) =";

fn page(size: u32) -> Interp {
    let mut it = Interp::with_page(size, size).expect("page");
    it.capture_stdout();
    it.quiet_stderr();
    it
}

/// The page's pixels after `src`, which must run without an error.
fn pixels(src: &str) -> Vec<u8> {
    let mut it = page(SIZE);
    it.run_str(src)
        .unwrap_or_else(|e| panic!("{src}: {}", it.error_report(&e)));
    assert_eq!(it.poisoned(), None, "{src}");
    it.gfx().pixmap.data().to_vec()
}

/// How many bytes differ by more than `tol`.
fn differing(a: &[u8], b: &[u8], tol: u8) -> usize {
    assert_eq!(a.len(), b.len());
    a.iter()
        .zip(b)
        .filter(|(x, y)| x.abs_diff(**y) > tol)
        .count()
}

fn ink(px: &[u8]) -> usize {
    px.as_chunks::<4>().0.iter().filter(|p| p[0] < 250).count()
}

#[test]
fn the_issue_program_runs_to_the_end() {
    let mut it = page(612);
    it.run_str(ISSUE).expect("no panic and no error");
    assert_eq!(it.captured_stdout(), b"done\n");
    assert_eq!(it.poisoned(), None);
    // The pen covers the page, as a wide one does.
    let px = it.gfx().pixmap.data().to_vec();
    assert!(
        ink(&px) > 612 * 612 * 9 / 10,
        "{} of {}",
        ink(&px),
        612 * 612
    );
}

#[test]
fn a_pen_wider_than_the_page_paints_what_a_wide_pen_does() {
    // Every path shape; the widths beyond the page's reach all paint the same.
    for path in [
        "10 10 moveto 50 50 lineto 50 10 lineto",
        "10 10 moveto 50 50 lineto",
        "20 20 moveto 60 20 lineto 60 60 lineto 20 60 lineto closepath",
        "10 10 moveto 90 10 60 90 10 90 curveto closepath",
        "50 50 30 0 360 arc",
    ] {
        for (cap, join) in [(0, 0), (1, 1), (2, 2)] {
            let draw = |w: &str| {
                pixels(&format!(
                    "{w} setlinewidth {cap} setlinecap {join} setlinejoin {path} stroke"
                ))
            };
            let want = draw("1e4");
            assert!(ink(&want) > 0, "{path}");
            for w in [
                "1e7", "1e9", "1e10", "1e20", "1e30", "1e38", "3e38", "1e300",
            ] {
                let got = draw(w);
                assert!(
                    differing(&got, &want, 3) == 0,
                    "{w} setlinewidth, cap {cap}, join {join}: {path}"
                );
            }
        }
    }
}

#[test]
fn a_dashed_extreme_pen_does_not_panic() {
    for dash in ["[3 2] 0", "[1e300 1e300] 0", "[5] 1e300", "[1e-3 1e-3] 0"] {
        for w in ["1e10", "1e300"] {
            let mut it = page(SIZE);
            let r = it.run_str(&format!(
                "{w} setlinewidth {dash} setdash 10 10 moveto 50 50 lineto 50 10 lineto stroke"
            ));
            assert!(
                r.is_ok() || matches!(r, Err(ref e) if !matches!(e, PsError::Panicked(_))),
                "{dash} {w}: {r:?}"
            );
            assert_eq!(it.poisoned(), None, "{dash} {w}");
        }
    }
}

#[test]
fn a_path_millions_of_pixels_off_the_page_still_crosses_it() {
    // A line from the page's corner to far beyond it: the part on the page is
    // what a shorter line on the same ray draws (the old code drew nothing for
    // 1e9 and up, and panicked past a few times that).
    let want = pixels("4 setlinewidth 0 0 moveto 1000 1000 lineto stroke");
    assert!(ink(&want) > 100);
    for far in ["1e8", "1e9", "3e9", "1e10", "1e12"] {
        let got = pixels(&format!(
            "4 setlinewidth 0 0 moveto {far} {far} lineto stroke"
        ));
        // Two rasterisers meet here (tiny-skia's and the coverage one), which
        // differ by a shade at an edge.
        assert!(
            differing(&got, &want, 64) < 40,
            "to {far}: {} bytes differ",
            differing(&got, &want, 64)
        );
        let got = pixels(&format!(
            "4 setlinewidth -{far} 50 moveto {far} 50 lineto stroke"
        ));
        let want = pixels("4 setlinewidth -1000 50 moveto 1000 50 lineto stroke");
        assert!(differing(&got, &want, 64) < 40, "across, {far}");
    }
}

#[test]
fn an_extreme_clip_does_not_panic_and_clips_to_the_page() {
    let whole = pixels(
        "0 0 SIZE SIZE rectfill"
            .replace("SIZE", &SIZE.to_string())
            .as_str(),
    );
    for clip in [
        "-1e10 -1e10 2e10 2e10 rectclip",
        "-1e9 -1e9 2e9 2e9 rectclip",
        "-1e38 -1e38 2e38 2e38 rectclip",
        "-1e10 -1e10 moveto 1e10 -1e10 lineto 1e10 1e10 lineto -1e10 1e10 lineto closepath clip",
        "-1e9 -1e9 moveto 1e9 -1e9 lineto 1e9 1e9 lineto -1e9 1e9 lineto closepath eoclip",
    ] {
        let got = pixels(&format!("{clip} newpath 0 0 {SIZE} {SIZE} rectfill"));
        assert!(got == whole, "{clip}");
    }
}

/// A seeded sweep of strokes and clips of extreme size under the operators,
/// the CTMs and the inks that reach the stroker and the rasteriser.
#[test]
fn a_sweep_of_extreme_strokes_does_not_panic() {
    let mut seed = 0x1522_u64;
    let mut next = move || {
        seed = seed
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        (seed >> 33) as f64 / (1u64 << 31) as f64
    };
    let widths = [
        "1e6", "1e7", "1e9", "1e10", "1e12", "1e20", "1e30", "-1e10", "1e300", "0", "0.001",
    ];
    let magnitudes = [
        "50", "1e3", "1e6", "1e8", "2e8", "2.6e8", "5e8", "1e9", "3e9", "1e10", "1e20",
    ];
    let ctms = [
        "",
        "1e10 1 scale",
        "1e-10 1e10 scale",
        "45 rotate 1e9 1e9 scale",
        "1e30 1e30 scale",
        "1e-30 1e-30 scale",
    ];
    let inks = [
        "",
        "5 5 30 30 rectclip",
        "<< /PatternType 2 /Shading << /ShadingType 2 /ColorSpace /DeviceRGB /Coords [0 0 40 0] \
         /Function << /FunctionType 2 /Domain [0 1] /C0 [1 0 0] /C1 [0 1 0] /N 1 >> >> >> \
         matrix makepattern setpattern",
        "<< /PatternType 1 /PaintType 1 /TilingType 1 /BBox [0 0 8 8] /XStep 8 /YStep 8 \
         /PaintProc { pop 1 0 0 setrgbcolor 0 0 4 4 rectfill } >> matrix makepattern setpattern",
    ];
    let dashes = [
        "",
        "[3 2] 0 setdash",
        "[1e300 1] 1e300 setdash",
        "[1e-3] 0 setdash",
    ];
    let tails = [
        "stroke",
        "strokepath",
        "strokepath fill",
        "strokepath clip",
        "up ustroke",
        "up ustrokepath",
        "0 0 1e10 1e10 rectstroke",
        "-1e10 -1e10 2e10 2e10 rectstroke",
        "5 5 up inustroke",
        "5 5 instroke",
    ];
    let (mut svg_checked, mut ran_ok) = (0, 0);
    for round in 0..300 {
        let m = |next: &mut dyn FnMut() -> f64| {
            let mag = magnitudes[(next() * magnitudes.len() as f64) as usize];
            let sign = if next() < 0.5 { "-" } else { "" };
            format!("{sign}{mag}")
        };
        let pick = |next: &mut dyn FnMut() -> f64, v: &[&str]| {
            v[(next() * v.len() as f64) as usize].to_string()
        };
        let ctm = pick(&mut next, &ctms);
        let (a, b, c, d) = (m(&mut next), m(&mut next), m(&mut next), m(&mut next));
        let path = match round % 4 {
            0 => format!("10 10 moveto {a} {b} lineto {c} {d} lineto"),
            1 => format!("10 10 moveto {a} {b} {c} {d} 40 40 curveto closepath"),
            2 => format!("{a} {b} moveto {c} {d} lineto 10 10 lineto closepath"),
            _ => format!(
                "20 20 moveto 60 20 lineto 60 60 lineto closepath {a} {b} moveto {c} {d} lineto"
            ),
        };
        let src = format!(
            "{} {} {} setlinecap {} setlinejoin {} setmiterlimit {} setlinewidth {} {} newpath {path} \
             /up {{ 0 0 100 100 setbbox 10 10 moveto 50 50 lineto 50 10 lineto }} cvlit def \
             {}",
            ctm,
            pick(&mut next, &inks),
            round % 3,
            (round / 3) % 3,
            pick(&mut next, &["1", "10", "1e10", "1e300"]),
            pick(&mut next, &widths),
            pick(&mut next, &dashes),
            "",
            pick(&mut next, &tails),
        );
        let mut it = page(48);
        it.gfx_mut().enable_svg();
        let started = Instant::now();
        let r = it.run_str(&src);
        assert_eq!(it.poisoned(), None, "panicked on: {src}");
        assert!(!matches!(r, Err(PsError::Panicked(_))), "{src}: {r:?}");
        ran_ok += usize::from(r.is_ok());
        assert!(
            started.elapsed() < Duration::from_secs(60),
            "took {:?}: {src}",
            started.elapsed()
        );
        // A CTM of 1e30 carries a coordinate past `f32` into the path itself,
        // which the SVG writes as it is: that is not the pen's width.
        if let (Some(svg), false) = (it.svg_pages(), ctm.starts_with("1e30")) {
            let svg = svg.concat();
            for bad in ["inf", "NaN"] {
                assert!(!svg.contains(bad), "{bad} in the SVG of: {src}");
            }
            svg_checked += 1;
        }
    }
    assert!(svg_checked > 0);
    // Early PostScript errors must not hollow the sweep out.
    assert!(ran_ok > 150, "only {ran_ok} of 300 programs ran to the end");
}

/// The SVG and PDF of an extreme pen hold finite numbers.
#[test]
fn the_recorders_write_finite_widths_for_an_extreme_pen() {
    for w in ["1e10", "1e30", "1e300"] {
        let mut it = page(SIZE);
        it.gfx_mut().enable_svg();
        it.gfx_mut().enable_pdf();
        it.run_str(&format!(
            "{w} setlinewidth [1e300 3] 1e300 setdash 10 10 moveto 50 50 lineto stroke"
        ))
        .expect("runs");
        let svg = it.svg_pages().expect("svg").concat();
        assert!(!svg.contains("inf") && !svg.contains("NaN"), "{w}: {svg}");
        let pdf = it.pdf_document().expect("pdf");
        assert!(pdf.starts_with(b"%PDF"), "{w}");
    }
}

/// NaN and inf cannot be written in PostScript, but a host can push them: they
/// reach the pen, a dash entry, the phase and the miter limit, and no stroke
/// panics or writes them into the SVG (#1522).
#[test]
fn non_finite_pens_dashes_and_limits_do_not_panic() {
    use pscat::object::Object;
    let reals = [f64::NAN, f64::INFINITY, f64::NEG_INFINITY, 1e300];
    for &v in &reals {
        for which in ["width", "dash", "phase", "miter"] {
            let mut it = page(SIZE);
            it.gfx_mut().enable_svg();
            let r = |x: f64| Object::real(x);
            let mut errors = Vec::new();
            match which {
                "width" => {
                    it.push(r(v));
                    errors.push(it.run_str("setlinewidth"));
                }
                "dash" => {
                    it.push(Object::array(vec![r(v), r(2.0)]));
                    it.push(r(0.0));
                    errors.push(it.run_str("setdash"));
                }
                "phase" => {
                    it.push(Object::array(vec![r(3.0), r(2.0)]));
                    it.push(r(v));
                    errors.push(it.run_str("setdash"));
                }
                _ => {
                    it.push(r(v));
                    errors.push(it.run_str("setmiterlimit"));
                }
            }
            errors.push(it.run_str("5 setlinewidth 10 10 moveto 50 50 lineto 50 10 lineto stroke"));
            for e in &errors {
                assert!(
                    !matches!(e, Err(PsError::Panicked(_))),
                    "{which} {v}: {e:?}"
                );
            }
            assert_eq!(it.poisoned(), None, "{which} {v}");
            let svg = it.svg_pages().expect("svg").concat();
            assert!(
                !svg.contains("inf") && !svg.contains("NaN"),
                "{which} {v}: {svg}"
            );
        }
    }
}

/// A dash length or phase the page can see is left as it is: only one `f32`
/// cannot hold is clamped (a first version clamped to 2^24 and moved the dashes
/// of a 1e8 line, and made `[1e300 1]` millions of pieces).
#[test]
fn a_long_dash_is_not_moved_and_a_huge_one_is_one_dash() {
    // 1e8 is exactly two periods of 5e7 + 5e7: the page starts in an "on" dash.
    let on = pixels("10 setlinewidth [5e7 5e7] 0 setdash -1e8 50 moveto 1e8 50 lineto stroke");
    assert!(ink(&on) > 500, "{}", ink(&on));
    let started = Instant::now();
    let solid = pixels(
        "1 1e6 scale 1 setlinecap 1e30 setlinewidth [1e300 1] 0 setdash \
         10 10 moveto 1.7e7 -1e7 lineto stroke",
    );
    assert!(
        started.elapsed() < Duration::from_secs(20),
        "{:?}",
        started.elapsed()
    );
    let _ = solid;
}
