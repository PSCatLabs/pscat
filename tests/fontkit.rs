//! Font functors (`lib/fontkit.ps`, #1773): derived fonts keep the base's
//! advance widths, stages compose in any order, seeds are deterministic,
//! and each functor renders as pinned. Guard errors are in the library's
//! `%%SelfTest` block.
mod common;

use pscat::{Interp, PsError};

const FUNCTIONAL: &str = include_str!("../lib/functional.ps");
const FONTKIT: &str = include_str!("../lib/fontkit.ps");

fn interp(w: u32, h: u32, paint: bool) -> Interp {
    let mut it = Interp::with_page(w, h).expect("test page");
    it.capture_stdout();
    if paint {
        for path in ["lib/artkit.ps", "lib/paintkit.ps"] {
            let src = std::fs::read(path).unwrap_or_else(|e| panic!("{path}: {e}"));
            it.run_source(&src)
                .unwrap_or_else(|e| panic!("{path}: {}", it.error_report(&e)));
        }
    }
    it.run_str(FUNCTIONAL).expect("functional library");
    it.run_str(FONTKIT)
        .unwrap_or_else(|e| panic!("fontkit: {}", it.error_report(&e)));
    it
}

fn run(it: &mut Interp, src: &str) {
    it.run_str(src)
        .unwrap_or_else(|e| panic!("{src}: {}", it.error_report(&e)));
}

fn stack(it: &Interp) -> Vec<String> {
    it.operand_stack().iter().map(|o| o.repr()).collect()
}

fn fnv1a(data: &[u8]) -> u64 {
    data.iter().fold(0xcbf29ce484222325u64, |h, &b| {
        (h ^ b as u64).wrapping_mul(0x100000001b3)
    })
}

/// Renders `word` at `size` with the font the pipeline makes from `base`,
/// on a white page, and returns the pixels.
fn render(base: &str, stages: &str, word: &str, size: u32, w: u32, h: u32) -> Vec<u8> {
    let paint = stages.contains("ff-watercolor");
    let mut it = interp(w, h, paint);
    run(
        &mut it,
        &format!(
            "1 1 1 setrgbcolor clippath fill \
             /{base} findfont {stages} ff-pipe /Probe exch definefont pop \
             0.15 0.2 0.45 setrgbcolor /Probe findfont {size} scalefont setfont \
             6 {y} moveto ({word}) show",
            y = h / 4
        ),
    );
    it.gfx().pixmap.data().to_vec()
}

fn ink(px: &[u8]) -> usize {
    px.chunks(4)
        .filter(|p| p[0] < 200 || p[1] < 200 || p[2] < 200)
        .count()
}

/// Bounding box of the pixels that are not white: (x0, y0, x1, y1).
fn ink_box(px: &[u8], w: usize) -> (usize, usize, usize, usize) {
    let mut b = (usize::MAX, usize::MAX, 0, 0);
    for (i, p) in px.chunks(4).enumerate() {
        if p[0] < 245 || p[1] < 245 || p[2] < 245 {
            let (x, y) = (i % w, i / w);
            b = (b.0.min(x), b.1.min(y), b.2.max(x), b.3.max(y));
        }
    }
    b
}

/// One stage array per functor, as ff-pipe takes it.
const FUNCTORS: &[(&str, &str)] = &[
    ("geom-only", "[ [ << >> /ff-geom-only ] ]"),
    ("balloon", "[ [ << /Metal /Silver >> /ff-balloon ] ]"),
    ("inflate", "[ [ << /Inflation 0.5 >> /ff-inflate ] ]"),
    ("material", "[ [ << /Metal /Gold >> /ff-material ] ]"),
    ("outline", "[ [ << /Inline true >> /ff-outline ] ]"),
    (
        "shadow",
        "[ [ << /Offset [60 -60] /Blur 20 >> /ff-shadow ] ]",
    ),
    ("extrude", "[ [ << /Depth 90 >> /ff-extrude ] ]"),
    ("distress", "[ [ << /Amount 0.4 /Seed 3 >> /ff-distress ] ]"),
    ("inkbleed", "[ [ << /Amount 0.8 >> /ff-inkbleed ] ]"),
    ("warp", "[ [ << /Mode /wave /Amount 0.6 >> /ff-warp ] ]"),
    (
        "handwritten",
        "[ [ << /Jitter 0.7 /Seed 2 >> /ff-handwritten ] ]",
    ),
    ("typewriter", "[ [ << /Wear 0.6 >> /ff-typewriter ] ]"),
    ("carved", "[ [ << /Material /wood >> /ff-carved ] ]"),
    ("glass", "[ [ << >> /ff-glass ] ]"),
    ("watercolor", "[ [ << /Seed 4 >> /ff-watercolor ] ]"),
    (
        "embroidered",
        "[ [ << /Thread [0.7 0.1 0.2] >> /ff-embroidered ] ]",
    ),
    (
        "animate",
        "[ [ << >> { pop << /Time 0.5 /Stages [ [ { << /Mode /bulge /Amount 5 -1 roll >> } /ff-warp ] ] >> ff-animate } ] ]",
    ),
];

#[test]
fn derived_fonts_keep_the_base_advance_widths() {
    let text = "HELLO world, Ag! 0.5";
    for base in ["Times-Roman", "Helvetica-Bold", "Courier"] {
        for (name, stages) in FUNCTORS.iter().filter(|(n, _)| *n != "watercolor") {
            let mut it = interp(10, 10, false);
            run(
                &mut it,
                &format!(
                    "/{base} findfont {stages} ff-pipe /P exch definefont pop \
                     /P findfont 37 scalefont setfont ({text}) stringwidth \
                     /{base} findfont 37 scalefont setfont ({text}) stringwidth \
                     3 -1 roll sub abs 3 1 roll sub abs"
                ),
            );
            let s = stack(&it);
            // the stack holds |dy| then |dx|
            let dy: f64 = s[0].parse().expect("number");
            let dx: f64 = s[1].parse().expect("number");
            assert!(
                dx < 1e-3 && dy < 1e-3,
                "{base} {name}: width differs by {dx} {dy}"
            );
        }
    }
}

#[test]
fn a_prescaled_or_derived_base_gives_the_same_widths() {
    let mut it = interp(10, 10, false);
    run(
        &mut it,
        "/Times-Roman findfont 12 scalefont << >> ff-outline /A exch definefont pop \
         /Times-Roman findfont << >> ff-outline /B exch definefont pop \
         /B findfont << /Offset [20 -20] >> ff-shadow /C exch definefont pop \
         /A findfont 30 scalefont setfont (Waxy) stringwidth pop \
         /C findfont 30 scalefont setfont (Waxy) stringwidth pop \
         /Times-Roman findfont 30 scalefont setfont (Waxy) stringwidth pop",
    );
    let s = stack(&it);
    let w: Vec<f64> = s.iter().map(|v| v.parse().expect("number")).collect();
    assert!((w[0] - w[2]).abs() < 1e-3, "pre-scaled base: {s:?}");
    assert!((w[1] - w[2]).abs() < 1e-3, "derived-of-defined: {s:?}");
}

#[test]
fn a_three_stage_pipe_composes_in_any_order() {
    // Every stage of each pipe must show: dropping any one of them changes
    // the pixels, whatever its kind and place (a wrapper before a paint, a
    // geometry stage between two paints, a paint last).
    let pipes: [[&str; 3]; 3] = [
        [
            "[ << /Amount 0.3 /Seed 2 >> /ff-distress ]",
            "[ << /Metal /Gold >> /ff-balloon ]",
            "[ << /Offset [120 -120] >> /ff-shadow ]",
        ],
        [
            "[ << /Offset [60 -60] >> /ff-shadow ]",
            "[ << /Mode /arc /Amount 0.6 >> /ff-warp ]",
            "[ << /Metal /Rose >> /ff-material ]",
        ],
        [
            "[ << /Mode /shear >> /ff-warp ]",
            "[ << /Depth 60 >> /ff-extrude ]",
            "[ << /Jitter 0.5 >> /ff-handwritten ]",
        ],
    ];
    let mut hashes = Vec::new();
    for stages in pipes {
        let full = format!("[ {} ]", stages.join(" "));
        let px = render("Times-Roman", &full, "Hg", 60, 180, 100);
        assert!(ink(&px) > 400, "{full}: too little ink ({})", ink(&px));
        let h = fnv1a(&px);
        for k in 0..3 {
            let rest: Vec<&str> = (0..3).filter(|&j| j != k).map(|j| stages[j]).collect();
            let less = format!("[ {} ]", rest.join(" "));
            let q = fnv1a(&render("Times-Roman", &less, "Hg", 60, 180, 100));
            assert_ne!(h, q, "{full}: stage {} changed nothing", stages[k]);
        }
        hashes.push(h);
    }
    hashes.dedup();
    assert_eq!(hashes.len(), 3, "different pipelines drew the same pixels");
    // A geometry stage applied before or after a paint stage reaches the
    // glyph the same way: the paint always sees the final outline.
    let a = render(
        "Times-Roman",
        "[ [ << /Mode /wave >> /ff-warp ] [ << /Width 20 >> /ff-outline ] ]",
        "Hg",
        60,
        160,
        90,
    );
    let b = render(
        "Times-Roman",
        "[ [ << /Width 20 >> /ff-outline ] [ << /Mode /wave >> /ff-warp ] ]",
        "Hg",
        60,
        160,
        90,
    );
    assert_eq!(
        fnv1a(&a),
        fnv1a(&b),
        "warp then outline != outline then warp"
    );
}

#[test]
fn material_and_inflation_compose_in_either_order() {
    let a = render(
        "Times-Roman",
        "[ [ << /Metal /Copper >> /ff-material ] [ << >> /ff-inflate ] ]",
        "HO",
        50,
        150,
        80,
    );
    let b = render(
        "Times-Roman",
        "[ [ << >> /ff-inflate ] [ << /Metal /Copper >> /ff-material ] ]",
        "HO",
        50,
        150,
        80,
    );
    assert_eq!(fnv1a(&a), fnv1a(&b));
    // a flat paint after inflate clears the shading flag, so a later
    // material replaces that paint instead of re-shading the inflation
    let c = render(
        "Times-Roman",
        "[ [ << >> /ff-inflate ] [ << >> /ff-outline ] [ << /Metal /Gold >> /ff-material ] ]",
        "HO",
        50,
        150,
        80,
    );
    let d = render(
        "Times-Roman",
        "[ [ << /Metal /Gold >> /ff-material ] ]",
        "HO",
        50,
        150,
        80,
    );
    assert_eq!(
        fnv1a(&c),
        fnv1a(&d),
        "a material after a flat paint should replace it"
    );
}

#[test]
fn the_same_seed_gives_the_same_pixels_and_a_new_seed_changes_only_texture() {
    for (seeded, other) in [
        (
            "[ [ << /Amount 0.4 /Seed 5 >> /ff-distress ] ]",
            "[ [ << /Amount 0.4 /Seed 6 >> /ff-distress ] ]",
        ),
        (
            "[ [ << /Material /stone /Seed 5 >> /ff-carved ] ]",
            "[ [ << /Material /stone /Seed 6 >> /ff-carved ] ]",
        ),
        (
            "[ [ << /Seed 5 >> /ff-embroidered ] ]",
            "[ [ << /Seed 6 >> /ff-embroidered ] ]",
        ),
    ] {
        let a = render("Times-Bold", seeded, "Mo", 70, 160, 100);
        let b = render("Times-Bold", seeded, "Mo", 70, 160, 100);
        let c = render("Times-Bold", other, "Mo", 70, 160, 100);
        assert_eq!(fnv1a(&a), fnv1a(&b), "{seeded}: not deterministic");
        assert_ne!(fnv1a(&a), fnv1a(&c), "{seeded}: the seed changed nothing");
        // the letters stay where they were: only the texture inside moved
        let (ba, bc) = (ink_box(&a, 160), ink_box(&c, 160));
        let near = |p: usize, q: usize| p.abs_diff(q) <= 2;
        assert!(
            near(ba.0, bc.0) && near(ba.1, bc.1) && near(ba.2, bc.2) && near(ba.3, bc.3),
            "{seeded}: the seed moved the letters: {ba:?} vs {bc:?}"
        );
    }
}

#[test]
fn rand_is_restored_around_every_glyph() {
    let mut it = interp(80, 40, false);
    run(
        &mut it,
        "/Times-Roman findfont << /Seed 9 >> ff-distress /D exch definefont pop \
         42 srand rand \
         42 srand /D findfont 20 scalefont setfont 2 10 moveto (abc) show rand eq",
    );
    assert_eq!(stack(&it), ["true"]);
}

#[test]
fn repeated_letters_repeat_unless_vary_is_set() {
    // Two H's, each its own show at a whole-pixel origin 100 px apart, so
    // identical glyphs give identical halves.
    let halves = |opts: &str| {
        let mut it = interp(200, 100, false);
        run(
            &mut it,
            &format!(
                "1 1 1 setrgbcolor clippath fill \
                 /Helvetica findfont << /Jitter 0.8 /Seed 3 {opts} >> ff-handwritten \
                 /J exch definefont pop /J findfont 60 scalefont setfont 0 setgray \
                 20 25 moveto (H) show 120 25 moveto (H) show"
            ),
        );
        let px = it.gfx().pixmap.data();
        let half = |x0: usize| -> Vec<u8> {
            (0..100)
                .flat_map(|y| px[(y * 200 + x0) * 4..(y * 200 + x0 + 100) * 4].to_vec())
                .collect()
        };
        // largest channel difference, and how many pixels differ by more than 8
        let (l, r) = (half(0), half(100));
        let max = l
            .iter()
            .zip(&r)
            .map(|(a, b)| a.abs_diff(*b))
            .max()
            .unwrap_or(0);
        let far = l
            .chunks(4)
            .zip(r.chunks(4))
            .filter(|(a, b)| a.iter().zip(b.iter()).any(|(p, q)| p.abs_diff(*q) > 8))
            .count();
        (max, far)
    };
    // the rasteriser's float rounding differs by a unit at another device x
    let same = halves("");
    assert!(same.0 <= 2, "without /Vary the two H's differ: {same:?}");
    let vary = halves("/Vary true");
    assert!(
        vary.1 > 40,
        "/Vary true drew near-identical letters: {vary:?}"
    );
}

#[test]
fn measuring_first_does_not_change_the_show() {
    let show = |pre: &str| {
        let mut it = interp(160, 80, false);
        run(
            &mut it,
            &format!(
                "1 1 1 setrgbcolor clippath fill \
                 /Times-Roman findfont << /Jitter 0.6 /Seed 2 /Vary true >> ff-handwritten \
                 /J exch definefont pop /J findfont 50 scalefont setfont \
                 {pre} /J findfont ff-reset 0 setgray 5 20 moveto (Hello) show"
            ),
        );
        fnv1a(it.gfx().pixmap.data())
    };
    assert_eq!(show(""), show("(Hello) stringwidth pop pop"));
}

#[test]
fn a_wrapper_survives_a_later_paint() {
    // distress then balloon keeps the holes; shadow then material keeps the shadow
    for (with, without) in [
        (
            "[ [ << /Amount 0.4 /Seed 2 >> /ff-distress ] [ << >> /ff-balloon ] ]",
            "[ [ << >> /ff-balloon ] ]",
        ),
        (
            "[ [ << /Offset [80 -80] >> /ff-shadow ] [ << /Metal /Gold >> /ff-material ] ]",
            "[ [ << /Metal /Gold >> /ff-material ] ]",
        ),
    ] {
        let a = render("Times-Bold", with, "Ho", 60, 160, 90);
        let b = render("Times-Bold", without, "Ho", 60, 160, 90);
        assert_ne!(fnv1a(&a), fnv1a(&b), "{with}: the wrapper was dropped");
    }
    // ff-geom-only takes an optional settings dict
    let mut it = interp(10, 10, false);
    run(
        &mut it,
        "/Times-Roman findfont ff-geom-only /FontType get \
         /Times-Roman findfont << >> ff-geom-only /FontType get",
    );
    assert_eq!(stack(&it), ["3", "3"]);
    // a user's geometry functor that passes ff-paint on unchanged keeps the
    // wrappers too, and a wrapper's settings do not refer back to its font
    let mut it = interp(10, 10, false);
    run(
        &mut it,
        "/Times-Roman findfont << /Offset [120 -120] >> ff-shadow \
         dup << >> exch dup ff-geom exch ff-paint ff-derive \
         << /Width 20 >> ff-outline /FFWraps get length \
         /Times-Roman findfont << >> ff-shadow /FFWraps get 0 get 0 get /FFWraps known",
    );
    assert_eq!(stack(&it), ["1", "false"]);
}

#[test]
fn a_type3_base_is_rejected_with_its_name() {
    let mut it = interp(10, 10, false);
    let src = "<< /FontType 3 /FontName /Probe3 /FontMatrix [0.001 0 0 0.001 0 0] \
               /FontBBox [0 0 1 1] /Encoding StandardEncoding /BuildChar { pop pop } >> \
               << >> ff-shadow";
    match it.run_str(src) {
        Err(PsError::Undefined(n)) => assert_eq!(n, "ff-base-must-be-an-outline-font"),
        other => panic!("expected the guard, got {other:?}"),
    }
}

#[test]
fn watercolor_needs_paintkit() {
    let mut it = interp(10, 10, false);
    match it.run_str("/Times-Roman findfont << >> ff-watercolor") {
        Err(PsError::Undefined(n)) => assert_eq!(n, "ff-watercolor-needs-paintkit"),
        other => panic!("expected the guard, got {other:?}"),
    }
}

/// One small render per functor, pinned by a hash of the pixels. Any change
/// to lib/fontkit.ps that moves a pixel moves these: look at the specimen
/// (`pscat --bbox --png s.png examples/fontkit_specimen.ps`), and if it is
/// right, re-pin from this test's failure message. Windows is not pinned:
/// its C runtime rounds sin and cos differently in the last place, which
/// moves antialiased edges (tests/chalk.rs saw the same); it still checks
/// that every functor draws.
#[test]
fn each_functor_renders_as_pinned() {
    let pinned: &[(&str, u64)] = &[
        ("geom-only", 0x1385c9e4e0a2c808),
        ("balloon", 0x3f49ba6c1dea8b42),
        ("inflate", 0x9185aa3a44e92129),
        ("material", 0x60246009efde9dba),
        ("outline", 0x4f7b6f25a48264e8),
        ("shadow", 0x63decf661740fc6b),
        ("extrude", 0x50e4be995f008af2),
        ("distress", 0xc03e7ac9adad798d),
        ("inkbleed", 0xc9dd95e50acd0c),
        ("warp", 0x5e1f98c7a63fc48c),
        ("handwritten", 0x57a02826d60a1c),
        ("typewriter", 0x9aa798a7fdacc30f),
        ("carved", 0xfcfd7f05f75f5409),
        ("glass", 0x7c02eae2c8175228),
        ("watercolor", 0xbc3e67efc879f927),
        ("embroidered", 0xda9bbe53b408b268),
        ("animate", 0x2af93e49c0a7d4bf),
    ];
    let mut got = Vec::new();
    for (name, stages) in FUNCTORS {
        let px = render("Times-Roman", stages, "Ag", 40, 90, 50);
        assert!(ink(&px) > 50, "{name}: drew too little ({})", ink(&px));
        got.push((*name, fnv1a(&px)));
    }
    if cfg!(windows) {
        return;
    }
    let want: Vec<(&str, u64)> = pinned.to_vec();
    assert_eq!(got, want, "a functor's render moved; pins: {:#x?}", got);
}
