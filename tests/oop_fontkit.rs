//! Font functors as classes (#1787): examples/oop_fontkit.ps rewrites the
//! effects of lib/fontkit.ps (#1773) as classes on lib/oop.ps, and every
//! effect it ports must draw the same pixels as its functor. The tests load
//! the committed example itself (its specimen switched off) and compare, per
//! case, the font a functor chain makes with the font the same chain makes
//! with effect objects, and with the two mixed. Design and the verdict on
//! which form reads better: notes/1787-oop-font-functors.md.
mod common;

use pscat::Interp;

const EXAMPLE: &str = include_str!("../examples/oop_fontkit.ps");

/// A fresh interpreter with the example's classes loaded and its specimen off.
/// `checked` turns on oop.ps's checked mode: every send must then leave the
/// operand stack as its declared stack effect says.
fn interp(w: u32, h: u32, checked: bool) -> Interp {
    let mut it = Interp::with_page(w, h).expect("test page");
    it.capture_stdout();
    run(&mut it, "/oopfk-nodraw true def");
    run(&mut it, EXAMPLE);
    if checked {
        run(&mut it, "true oop-checked");
    }
    it
}

fn run(it: &mut Interp, src: &str) {
    it.run_str(src)
        .unwrap_or_else(|e| panic!("{src}: {}", it.error_report(&e)));
}

/// The text of the error `src` raises in a fresh interpreter.
fn error_of(src: &str) -> String {
    let mut it = interp(100, 100, false);
    match it.run_str(src) {
        Ok(()) => panic!("{src} raised nothing"),
        Err(e) => it.error_report(&e),
    }
}

fn fnv1a(data: &[u8]) -> u64 {
    data.iter().fold(0xcbf29ce484222325u64, |h, &b| {
        (h ^ b as u64).wrapping_mul(0x100000001b3)
    })
}

fn ink(px: &[u8]) -> usize {
    px.chunks(4)
        .filter(|p| p[0] < 200 || p[1] < 200 || p[2] < 200)
        .count()
}

/// Renders `word` at `size` with the font `font_src` leaves on the stack, on a
/// white page, and returns the pixels.
fn render(font_src: &str, word: &str, size: u32, w: u32, h: u32, checked: bool) -> Vec<u8> {
    let mut it = interp(w, h, checked);
    run(
        &mut it,
        &format!(
            "1 1 1 setrgbcolor clippath fill \
             {font_src} /Probe exch definefont pop \
             0.15 0.2 0.45 setrgbcolor /Probe findfont {size} scalefont setfont \
             6 {y} moveto ({word}) show",
            y = h / 4
        ),
    );
    it.gfx().pixmap.data().to_vec()
}

const BASE: &str = "/Times-Roman findfont";

/// (name, the font through functors, the same through effect objects). A case
/// with a stage from each form is a mixed pipeline: it checks that a class's
/// font is valid input for a library functor and the other way round.
const CASES: &[(&str, &str, &str)] = &[
    (
        "outline",
        "<< /Width 24 >> ff-outline",
        "<< /Width 24 >> Outline fx fapply",
    ),
    (
        "outline inline",
        "<< /Inline true /Width 16 /Gap 22 >> ff-outline",
        "<< /Inline true /Width 16 /Gap 22 >> Outline fx fapply",
    ),
    (
        "shadow",
        "<< /Offset [60 -60] >> ff-shadow",
        "<< /Offset [60 -60] >> DropShadow fx fapply",
    ),
    (
        "shadow blur",
        "<< /Offset [60 -60] /Blur 20 >> ff-shadow",
        "<< /Offset [60 -60] /Blur 20 >> DropShadow fx fapply",
    ),
    (
        "extrude",
        "<< /Depth 90 >> ff-extrude",
        "<< /Depth 90 >> Extrude fx fapply",
    ),
    (
        "distress",
        "<< /Amount 0.4 /Seed 3 >> ff-distress",
        "<< /Amount 0.4 /Seed 3 >> Distress fx fapply",
    ),
    (
        "warp wave",
        "<< /Mode /wave /Amount 0.6 >> ff-warp",
        "<< /Mode /wave /Amount 0.6 >> Warp fx fapply",
    ),
    (
        "warp arc",
        "<< /Mode /arc /Amount 0.6 >> ff-warp",
        "<< /Mode /arc /Amount 0.6 >> Warp fx fapply",
    ),
    (
        "warp bulge",
        "<< /Mode /bulge /Amount 0.6 >> ff-warp",
        "<< /Mode /bulge /Amount 0.6 >> Warp fx fapply",
    ),
    (
        "warp shear",
        "<< /Mode /shear /Amount 0.6 >> ff-warp",
        "<< /Mode /shear /Amount 0.6 >> Warp fx fapply",
    ),
    (
        "handwritten",
        "<< /Jitter 0.7 /Seed 2 >> ff-handwritten",
        "<< /Jitter 0.7 /Seed 2 >> Handwritten fx fapply",
    ),
    (
        "material",
        "<< /Metal /Gold >> ff-material",
        "<< /Metal /Gold >> Material fx fapply",
    ),
    (
        "inflate",
        "<< /Inflation 0.5 >> ff-inflate",
        "<< /Inflation 0.5 >> Inflate fx fapply",
    ),
    (
        "inflate then material",
        "<< /Inflation 0.5 >> ff-inflate << /Metal /Copper >> ff-material",
        "<< /Inflation 0.5 >> Inflate fx fapply << /Metal /Copper >> Material fx fapply",
    ),
    (
        "material then inflate",
        "<< /Metal /Chrome >> ff-material << /Inflation 0.5 >> ff-inflate",
        "<< /Metal /Chrome >> Material fx fapply << /Inflation 0.5 >> Inflate fx fapply",
    ),
    (
        "balloon",
        "<< /Metal /Silver >> ff-balloon",
        "<< /Metal /Silver >> Balloon fx fapply",
    ),
    (
        "balloon gold, no seams",
        "<< /Metal /Gold /Seams false /Inflation 1 >> ff-balloon",
        "<< /Metal /Gold /Seams false /Inflation 1 >> Balloon fx fapply",
    ),
    (
        "geom-only after warp and distress",
        "<< /Mode /bulge >> ff-warp << /Amount 0.3 >> ff-distress << >> ff-geom-only",
        "<< /Mode /bulge >> Warp fx fapply << /Amount 0.3 >> Distress fx fapply << >> GeomOnly fx fapply",
    ),
    (
        // the guide's pipeline: a wrapper under a paint under a wrapper
        "distress, balloon, shadow",
        "<< /Amount 0.15 >> ff-distress << /Metal /Gold >> ff-balloon << /Offset [90 -90] >> ff-shadow",
        "[ << /Amount 0.15 >> Distress fx << /Metal /Gold >> Balloon fx << /Offset [90 -90] >> DropShadow fx ] chain fapply",
    ),
    (
        // a geometry stage after a wrapper keeps the wrapper
        "shadow then warp",
        "<< /Offset [50 -50] >> ff-shadow << /Mode /wave >> ff-warp",
        "<< /Offset [50 -50] >> DropShadow fx fapply << /Mode /wave >> Warp fx fapply",
    ),
    (
        "four kinds in one chain",
        "<< /Mode /arc >> ff-warp << /Jitter 0.5 >> ff-handwritten << /Width 20 >> ff-outline << /Amount 0.3 /Seed 5 >> ff-distress",
        "[ << /Mode /arc >> Warp fx << /Jitter 0.5 >> Handwritten fx << /Width 20 >> Outline fx << /Amount 0.3 /Seed 5 >> Distress fx ] chain fapply",
    ),
    (
        // library stages and effect objects alternating, both ways round
        "mixed: functor, class, functor",
        "<< /Amount 0.2 >> ff-distress << /Metal /Gold >> ff-balloon << /Offset [60 -60] >> ff-shadow",
        "<< /Amount 0.2 >> ff-distress << /Metal /Gold >> Balloon fx fapply << /Offset [60 -60] >> ff-shadow",
    ),
    (
        "mixed: class, functor, class",
        "<< /Amount 0.2 >> ff-distress << /Metal /Gold >> ff-balloon << /Offset [60 -60] >> ff-shadow",
        "<< /Amount 0.2 >> Distress fx fapply << /Metal /Gold >> ff-balloon << /Offset [60 -60] >> DropShadow fx fapply",
    ),
    (
        // a library material over a class's inflation: the shaded flag must carry
        "mixed: class inflate, functor material",
        "<< /Inflation 0.6 >> ff-inflate << /Metal /Gold >> ff-material",
        "<< /Inflation 0.6 >> Inflate fx fapply << /Metal /Gold >> ff-material",
    ),
    (
        "mixed: functor inflate, class material",
        "<< /Inflation 0.6 >> ff-inflate << /Metal /Rose >> ff-material",
        "<< /Inflation 0.6 >> ff-inflate << /Metal /Rose >> Material fx fapply",
    ),
    (
        // a later paint after a wrapper: the wrapper survives it
        "class wrapper, then a functor paint",
        "<< /Amount 0.3 /Seed 2 >> ff-distress << /Metal /Gold >> ff-material",
        "<< /Amount 0.3 /Seed 2 >> Distress fx fapply << /Metal /Gold >> ff-material",
    ),
    (
        "sequences nest",
        "<< /Amount 0.2 >> ff-distress << /Width 18 >> ff-outline << /Offset [50 -50] >> ff-shadow",
        "[ [ << /Amount 0.2 >> Distress fx << /Width 18 >> Outline fx ] chain << /Offset [50 -50] >> DropShadow fx ] chain fapply",
    ),
    (
        // an explicit /Vary false after /Vary true turns the variation off again
        "vary true then false",
        "<< /Vary true /Amount 0.3 >> ff-distress << /Vary false /Amount 0.3 /Seed 2 >> ff-distress",
        "<< /Vary true /Amount 0.3 >> Distress fx fapply << /Vary false /Amount 0.3 /Seed 2 >> Distress fx fapply",
    ),
    (
        // the balloon passes /Vary to both of its members
        "balloon with vary, then a seeded stage",
        "<< /Vary true /Metal /Gold /Inflation 0.4 >> ff-balloon << /Jitter 0.6 /Seed 3 >> ff-handwritten",
        "<< /Vary true /Metal /Gold /Inflation 0.4 >> Balloon fx fapply << /Jitter 0.6 /Seed 3 >> Handwritten fx fapply",
    ),
    (
        // /Vary adds a per-font glyph counter: repeated letters differ, the same way in both forms
        "vary",
        "<< /Amount 0.4 /Vary true >> ff-distress",
        "<< /Amount 0.4 /Vary true >> Distress fx fapply",
    ),
];

fn pixels(case: &(&str, &str, &str), checked: bool) -> (Vec<u8>, Vec<u8>) {
    let (_, functors, classes) = *case;
    let word = "Agll";
    (
        render(&format!("{BASE} {functors}"), word, 40, 150, 50, false),
        render(&format!("{BASE} {classes}"), word, 40, 150, 50, checked),
    )
}

#[test]
fn every_effect_draws_the_same_pixels_as_its_functor() {
    let mut hashes = Vec::new();
    for case in CASES {
        let (a, b) = pixels(case, false);
        assert!(
            ink(&a) > 50 && ink(&b) > 50,
            "{}: drew too little (functor {}, class {})",
            case.0,
            ink(&a),
            ink(&b)
        );
        assert!(a == b, "{}: the class version draws other pixels", case.0);
        hashes.push(fnv1a(&a));
    }
    // two equal blank pages would pass the loop above, and so would a table in
    // which most cases drew the same thing: the cases must be a varied set
    hashes.sort_unstable();
    hashes.dedup();
    assert!(
        hashes.len() >= CASES.len() - 2,
        "only {} distinct renders in {} cases",
        hashes.len(),
        CASES.len()
    );
}

/// The guide's example functor and the same effect written as a class.
#[test]
fn a_new_effect_written_as_a_class_matches_the_guides_functor() {
    let functor = "/ff-twotone { 1 index ff-geom \
        { gsave 25 -25 translate 0.8 0.6 0.2 setrgbcolor ff-glyphpath fill grestore \
          0.3 0.1 0.4 setrgbcolor ff-glyphpath fill } ff-derive } def \
        << >> ff-twotone";
    let a = render(&format!("{BASE} {functor}"), "Agll", 40, 150, 50, false);
    let b = render(
        &format!("{BASE} << >> TwoTone fx fapply"),
        "Agll",
        40,
        150,
        50,
        true,
    );
    assert!(ink(&a) > 50);
    assert!(a == b);
}

/// A wrapper paints around a paint it did not make. That inner paint may be a
/// plain procedure from `ff-derive` (or a library functor's), and it must see
/// the caller's names, not the wrapper's settings or method names: a global
/// called `Color` or `Offset` means the same under a class wrapper as under
/// `ff-shadow`.
#[test]
fn a_wrapped_paint_does_not_see_the_wrappers_names() {
    let user_paint = "/Color [0.9 0.1 0.1] def /Offset 3 def /Depth 7 def /Amount 1 def \
        << >> [ ] { Color aload pop setrgbcolor Offset Depth neg translate fill } ff-derive";
    for (functor, class) in [
        (
            "<< /Offset [50 -50] >> ff-shadow",
            "<< /Offset [50 -50] >> DropShadow fx fapply",
        ),
        (
            "<< /Depth 60 >> ff-extrude",
            "<< /Depth 60 >> Extrude fx fapply",
        ),
        (
            "<< /Amount 0.3 >> ff-distress",
            "<< /Amount 0.3 >> Distress fx fapply",
        ),
    ] {
        let a = render(
            &format!("{BASE} {user_paint} {functor}"),
            "Ag",
            40,
            90,
            50,
            false,
        );
        let b = render(
            &format!("{BASE} {user_paint} {class}"),
            "Ag",
            40,
            90,
            50,
            false,
        );
        assert!(ink(&a) > 50);
        assert!(a == b, "{class}: the wrapped paint saw the wrapper's names");
    }
}

/// A Balloon builds its two members from its fields, so a copy with a changed
/// setting (`/with`) must draw the changed balloon, not the original's.
#[test]
fn a_balloon_copy_with_a_changed_setting_draws_the_change() {
    let copy = render(
        &format!(
            "<< /Metal /Silver >> Balloon fx /b exch def \
             {BASE} << /Metal /Gold >> /with b send fapply"
        ),
        "Ag",
        40,
        90,
        50,
        false,
    );
    let gold = render(
        &format!("{BASE} << /Metal /Gold >> ff-balloon"),
        "Ag",
        40,
        90,
        50,
        false,
    );
    let silver = render(
        &format!("{BASE} << /Metal /Silver >> ff-balloon"),
        "Ag",
        40,
        90,
        50,
        false,
    );
    assert!(copy == gold && copy != silver);
}

/// What a font carries besides its pixels: the box it may paint in (so every
/// effect's margin), its stage and wrapper counts, its material and whether its
/// paint reads the material. Glyphs are not clipped to the box, so a wrong
/// margin would not show in the pixel comparison.
fn signature(font_src: &str) -> String {
    let mut it = interp(100, 100, false);
    run(
        &mut it,
        &format!(
            "{font_src} dup /FontBBox get == dup /FFPad get == dup /FFGeom get length == \
             dup /FFWraps get length == dup /FFMaterial known == \
             /FFParams get dup /FFShaded known {{ /FFShaded get }} {{ pop false }} ifelse =="
        ),
    );
    String::from_utf8_lossy(it.captured_stdout()).into_owned()
}

#[test]
fn every_effect_leaves_the_same_box_stages_and_wrappers_as_its_functor() {
    for (name, functors, classes) in CASES {
        let (a, b) = (
            signature(&format!("{BASE} {functors}")),
            signature(&format!("{BASE} {classes}")),
        );
        assert_eq!(a, b, "{name}");
    }
}

#[test]
fn checked_mode_accepts_every_declared_stack_effect() {
    // The classes declare their messages' stack effects with oop-doc; in
    // checked mode every send is held to its effect, so a wrong declaration or
    // a method that leaves the operand stack changed fails here.
    for case in CASES {
        let (a, b) = pixels(case, true);
        assert!(a == b, "{}: differs in checked mode", case.0);
    }
}

#[test]
fn a_changed_setting_changes_the_pixels() {
    // the control for the comparison above: the same class, one setting apart
    let thin = render(
        &format!("{BASE} << /Width 12 >> Outline fx fapply"),
        "Ag",
        40,
        90,
        50,
        false,
    );
    let thick = render(
        &format!("{BASE} << /Width 40 >> Outline fx fapply"),
        "Ag",
        40,
        90,
        50,
        false,
    );
    assert!(thin != thick);
    // and a different kind of effect, same word
    let ext = render(
        &format!("{BASE} << /Depth 90 >> Extrude fx fapply"),
        "Ag",
        40,
        90,
        50,
        false,
    );
    assert!(thin != ext && thick != ext);
}

#[test]
fn a_font_keeps_the_effect_it_was_made_with() {
    // A bound object stays live, so /apply works on a snapshot: changing the
    // effect afterwards must not change a font already made from it.
    let made_then_changed = render(
        &format!(
            "<< /Width 12 >> Outline fx /e exch def {BASE} e fapply \
             {{ /Width 60 def }} e send"
        ),
        "Ag",
        40,
        90,
        50,
        false,
    );
    let plain = render(
        &format!("{BASE} << /Width 12 >> ff-outline"),
        "Ag",
        40,
        90,
        50,
        false,
    );
    assert!(made_then_changed == plain);
}

#[test]
fn widths_stay_the_base_fonts() {
    let mut it = interp(100, 100, false);
    run(
        &mut it,
        &format!(
            "{BASE} /plain exch def \
             plain 40 scalefont setfont (Agll Hello) stringwidth pop /w0 exch def \
             plain [ << /Amount 0.3 >> Distress fx << /Mode /arc >> Warp fx \
               << /Metal /Gold >> Balloon fx << /Offset [60 -60] >> DropShadow fx ] chain fapply \
             /Wide exch definefont pop \
             /Wide findfont 40 scalefont setfont (Agll Hello) stringwidth pop w0 sub abs 0.001 lt =="
        ),
    );
    assert_eq!(it.captured_stdout(), b"true\n");
}

#[test]
fn settings_are_checked_when_the_effect_is_made() {
    // an undeclared setting is refused by /new (a functor ignores it silently)
    let e = error_of("<< /Widht 3 >> Outline fx");
    assert!(e.contains("undeclared field /Widht"), "{e}");
    // the functors' guards come out under the same names
    for (src, guard) in [
        (
            "<< /Mode /twist >> Warp fx",
            "ff-warp-mode-must-be-arc-wave-bulge-or-shear",
        ),
        (
            "<< /Metal /Tin >> Material fx",
            "ff-metal-must-be-silver-gold-chrome-rose-or-copper",
        ),
        (
            "<< /Inflation 2 >> Inflate fx",
            "ff-inflation-must-be-0-to-1.5",
        ),
        (
            "<< /Metal /Tin >> Balloon fx",
            "ff-metal-must-be-silver-gold-chrome-rose-or-copper",
        ),
    ] {
        let e = error_of(src);
        assert!(e.contains(guard), "{src}: {e}");
    }
    // a Type 3 base is refused by the library under both forms
    let e = error_of(
        "<< /FontType 3 /FontName /Probe3 /FontMatrix [0.001 0 0 0.001 0 0] \
           /FontBBox [0 0 1 1] /Encoding StandardEncoding /BuildChar { pop pop } >> \
         << >> Outline fx fapply",
    );
    assert!(e.contains("ff-base-must-be-an-outline-font"), "{e}");
}

#[test]
fn the_class_tree_and_its_protocols_say_what_each_kind_is() {
    let mut it = interp(100, 100, false);
    // every concrete class answers the Effect protocol, structurally
    run(
        &mut it,
        "[ Outline Material Inflate DropShadow Extrude Distress Warp Handwritten \
           Balloon GeomOnly Sequence TwoTone ] { << >> exch fx Effect oop-conforms? } fp-map ==",
    );
    let line = "[true true true true true true true true true true true true]\n";
    assert_eq!(it.captured_stdout(), line.as_bytes());
    // kinds are subclasses; the trait is shared across kinds, not inherited
    let mut it = interp(100, 100, false);
    run(
        &mut it,
        "<< >> Distress fx /d exch def << >> Handwritten fx /h exch def << >> Balloon fx /b exch def \
         [ FontEffect /instanceof? d send  WrapperEffect /instanceof? d send \
           GeometryEffect /instanceof? d send  /reseed /understands? d send \
           GeometryEffect /instanceof? h send  WrapperEffect /instanceof? h send \
           /reseed /understands? h send \
           Sequence /instanceof? b send  FontEffect /instanceof? b send \
           PaintEffect /instanceof? b send  /reseed /understands? b send ] ==",
    );
    let want = "[true true false true true false true true true false false]\n";
    assert_eq!(it.captured_stdout(), want.as_bytes());
}

/// The committed example draws its specimen, each effect as a functor and as a
/// class. Drawn once with both columns made by functors and once with both made
/// by classes, the two whole pages must be byte for byte the same: every row,
/// every effect, at the same places. (Drawn at two places on one page, the same
/// font differs by a few anti-aliased edge pixels, so the example's own two
/// columns are not compared with each other.)
#[test]
fn the_specimen_page_is_the_same_drawn_by_either_form() {
    let (w, h) = (900u32, 640u32);
    let page = |form: &str| {
        let mut it = Interp::with_page(w, h).expect("test page");
        it.capture_stdout();
        run(&mut it, &format!("/oopfk-form /{form} def"));
        run(&mut it, EXAMPLE);
        it.gfx().pixmap.data().to_vec()
    };
    let (functors, classes) = (page("functors"), page("classes"));
    assert!(ink(&functors) > 20000, "the specimen drew too little");
    assert!(functors == classes, "the two forms draw different pages");
}
