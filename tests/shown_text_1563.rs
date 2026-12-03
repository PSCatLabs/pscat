//! Shown text (#1563): `Interp::set_text_recording` and `Interp::shown_text`
//! give the strings a program drew, with font, size and device boxes, for a
//! raster render. The memory cap is in `tests/shown_text_memory_1563.rs` (a
//! binary of its own); the command-line flag is in `tests/text_json_1563.rs`.

mod common;

use pscat::host::{ShownText, Value};
use pscat::{Interp, Limits, PsError};

fn recording(w: u32, h: u32) -> Interp {
    let mut it = Interp::with_page(w, h).expect("valid page size");
    it.set_text_recording(true);
    it
}

fn texts(it: &Interp) -> Vec<String> {
    it.shown_text()
        .expect("read")
        .into_iter()
        .map(|t| t.text)
        .collect()
}

/// Whether the pixel at device column `x`, row `y` is not white.
fn inked(it: &Interp, width: u32, x: u32, y: u32) -> bool {
    let px = it.canvas_premultiplied_rgba8();
    let i = ((y * width + x) * 4) as usize;
    px[i] < 250 || px[i + 1] < 250 || px[i + 2] < 250
}

/// The issue's acceptance check, as a machine: every string's box covers its
/// ink, and no ink lies outside every box.
fn boxes_cover_ink(it: &Interp, width: u32, height: u32, slack: f64) {
    let shown: Vec<ShownText> = it.shown_text().expect("read");
    let mut covered = vec![0usize; shown.len()];
    for y in 0..height {
        for x in 0..width {
            if !inked(it, width, x, y) {
                continue;
            }
            let (cx, cy) = (f64::from(x) + 0.5, f64::from(y) + 0.5);
            let mut inside = false;
            for (i, t) in shown.iter().enumerate() {
                let b = t.bbox;
                if cx >= b[0] - slack
                    && cx <= b[2] + slack
                    && cy >= b[1] - slack
                    && cy <= b[3] + slack
                {
                    inside = true;
                    covered[i] += 1;
                }
            }
            assert!(inside, "ink at ({x}, {y}) is outside every box: {shown:#?}");
        }
    }
    for (t, n) in shown.iter().zip(&covered) {
        assert!(
            *n > 0 || t.text.trim().is_empty(),
            "no ink in the box of {t:?}"
        );
    }
}

/// Three `show`s at known positions, in three faces, one rotated, on a 1.5x
/// page: text, font, size and position as drawn, boxes over the ink.
#[test]
fn three_strings_come_back_with_boxes_that_cover_their_ink() {
    let mut it = Interp::with_page_scaled(200, 120, 1.5).expect("valid page size");
    it.set_text_recording(true);
    it.run_str(
        "/Helvetica 20 selectfont 10 90 moveto (Hello) show
         /Times-Italic 24 selectfont 80 90 moveto (Italic fj) show
         gsave 150 10 translate 60 rotate /Courier 14 selectfont 0 0 moveto (rotated) show grestore",
    )
    .expect("draw");
    let shown = it.shown_text().expect("read");
    assert_eq!(texts(&it), ["Hello", "Italic fj", "rotated"]);
    assert_eq!(shown[0].font, "Helvetica");
    assert_eq!(shown[1].font, "Times-Italic");
    assert_eq!(shown[2].font, "Courier");
    // The em in device pixels: 1.5 pixels to the point.
    assert_eq!(shown[0].size, 30.0);
    assert_eq!(shown[1].size, 36.0);
    assert_eq!(shown[2].size, 21.0);
    // Device y runs down: the baseline of "Hello" is at (120 - 90) * 1.5.
    let b = shown[0].bbox;
    assert_eq!(b[0], 15.0);
    assert!(b[1] < 45.0 && b[3] > 45.0, "{b:?}");
    // The rotated string's box is the box of its rotated glyph boxes: taller
    // than wide for text running up at 60 degrees.
    let r = shown[2].bbox;
    assert!(r[3] - r[1] > r[2] - r[0], "{r:?}");
    boxes_cover_ink(&it, 300, 180, 3.0);
}

/// Off is the default: nothing is kept and the accessor is empty.
#[test]
fn recording_is_off_by_default_and_turning_it_on_or_off_is_clean() {
    let mut it = Interp::with_page(100, 50).expect("valid page size");
    it.run_str("/Helvetica 12 selectfont 5 20 moveto (off) show")
        .expect("draw");
    assert!(it.shown_text().expect("read").is_empty());
    assert_eq!(it.shown_text_count(), 0);
    it.set_text_recording(true);
    it.run_str("5 40 moveto (on) show").expect("draw");
    assert_eq!(texts(&it), ["on"]);
    // Turning it on again keeps what is there; off drops it.
    it.set_text_recording(true);
    assert_eq!(it.shown_text_count(), 1);
    it.set_text_recording(false);
    assert!(it.shown_text().expect("read").is_empty());
    it.run_str("5 30 moveto (still off) show").expect("draw");
    assert_eq!(it.shown_text_count(), 0);
}

/// The raster, the SVG and the PDF are the same bytes with recording on as
/// off, in both of the text modes the vector writers have.
#[test]
fn recording_changes_no_output_byte() {
    let program = "/Helvetica 18 selectfont 10 80 moveto (Hello, world) show
         /Times-Bold 14 selectfont 10 50 moveto (a) show (b) show
         /Symbol 14 selectfont (abg) show
         /NotoSansKR-Regular findfont 16 scalefont setfont 10 20 moveto (\\355\\225\\234\\352\\270\\200) show
         showpage";
    let render = |on: bool, svg_text: bool| {
        let mut it = Interp::with_page(200, 100).expect("valid page size");
        it.set_text_recording(on);
        it.gfx_mut().enable_svg();
        it.gfx_mut().enable_pdf();
        if svg_text {
            it.gfx_mut().set_svg_text(pscat::SvgText::Text);
        }
        it.run_str(program).expect("draw");
        (
            it.canvas_premultiplied_rgba8().to_vec(),
            it.gfx().svg_pages().expect("svg on").concat(),
            it.gfx().pdf_document().expect("pdf on"),
            it.shown_text_count(),
        )
    };
    for svg_text in [false, true] {
        let off = render(false, svg_text);
        let on = render(true, svg_text);
        assert_eq!(off.3, 0);
        assert!(on.3 >= 4, "{} strings", on.3);
        assert_eq!((&off.0, &off.1, &off.2), (&on.0, &on.1, &on.2));
    }
}

/// The characters of each kind of font: a standard face by glyph name, a
/// Symbol face by its own table, a Unicode-mode face by scalar, a Type 3 font
/// by its Encoding, and an Encoding that has nothing at a code as U+FFFD.
#[test]
fn each_kind_of_font_gives_its_characters() {
    let mut it = recording(300, 100);
    it.run_str(
        "/Helvetica 12 selectfont 5 90 moveto (caf\\351 \\256 fi) show
         /Symbol 12 selectfont 5 70 moveto (abg) show
         /NotoSansKR-Regular findfont 14 scalefont setfont 5 50 moveto (\\355\\225\\234\\352\\270\\200 A) show",
    )
    .expect("draw");
    let t = texts(&it);
    // StandardEncoding: code 233 is Oslash, code 174 the fi ligature.
    assert_eq!(t[0], "caf\u{d8} \u{fb01} fi");
    assert_eq!(t[1], "\u{3b1}\u{3b2}\u{3b3}");
    assert_eq!(t[2], "\u{d55c}\u{ae00} A");
}

/// A Type 3 font reaches the same hook as an outline face: the string is its
/// Encoding's characters, the box uses its `FontBBox`, and a code the
/// Encoding has no glyph for is U+FFFD.
#[test]
fn a_type_3_font_is_recorded_too() {
    let mut it = Interp::with_page(200, 60).expect("valid page size");
    it.set_text_recording(true);
    it.run_str(
        "/Blocks 8 dict def Blocks begin
           /FontName /Blocks def /FontType 3 def /FontMatrix [0.001 0 0 0.001 0 0] def
           /FontBBox [0 -100 1000 900] def
           /Encoding 256 array def
           0 1 255 { Encoding exch /.notdef put } for
           Encoding 65 /A put Encoding 66 /B put
           /BuildGlyph { pop pop 1000 0 0 -100 1000 900 setcachedevice
                         0 0 800 800 rectfill } def
         end
         /Blocks Blocks definefont pop
         /Blocks 20 selectfont 10 20 moveto (AB?A) show",
    )
    .expect("draw");
    let shown = it.shown_text().expect("read");
    assert_eq!(shown.len(), 1);
    assert_eq!(shown[0].text, "AB\u{fffd}A");
    assert_eq!(shown[0].font, "Blocks");
    assert_eq!(shown[0].size, 20.0);
    // Four glyphs of 20 pixels, from the FontBBox: 100/1000 em below the
    // baseline (device y 40) and 900/1000 above.
    assert_eq!(shown[0].bbox, [10.0, 40.0 - 18.0, 90.0, 40.0 + 2.0]);
    boxes_cover_ink(&it, 200, 60, 0.5);
}

/// One entry per show, per font, per size: `kshow` that changes the font part
/// way, `ashow`, `xshow` and `glyphshow` all give their characters; two shows
/// on one baseline in one font stay two strings.
#[test]
fn entries_follow_the_show_the_font_and_the_orientation() {
    let mut it = recording(300, 120);
    it.run_str(
        "/Helvetica 12 selectfont 10 100 moveto (OK) show 40 100 moveto (Cancel) show
         10 80 moveto { pop pop /Times-Roman 12 selectfont } (abc) kshow
         /Helvetica 12 selectfont 10 60 moveto 2 0 (spaced) ashow
         10 40 moveto (xyz) [10 20 30] xshow
         10 20 moveto /eacute glyphshow",
    )
    .expect("draw");
    let shown = it.shown_text().expect("read");
    let names: Vec<(&str, &str)> = shown
        .iter()
        .map(|t| (t.text.as_str(), t.font.as_str()))
        .collect();
    assert_eq!(
        names,
        [
            ("OK", "Helvetica"),
            ("Cancel", "Helvetica"),
            ("a", "Helvetica"),
            ("bc", "Times-Roman"),
            ("spaced", "Helvetica"),
            ("xyz", "Helvetica"),
            ("\u{e9}", "Helvetica"),
        ]
    );
    // The xshow string's box spans its displaced glyphs: the last starts at
    // 10 + 10 + 20 and has its own width.
    let x = shown[5].bbox;
    assert!(x[0] == 10.0 && x[2] > 40.0 && x[2] < 60.0, "{x:?}");
}

/// Charpath, stringwidth, a null device and a pattern cell draw nothing on
/// the page, so they record nothing; an empty string records nothing either.
#[test]
fn only_text_that_reaches_the_page_is_recorded() {
    let mut it = recording(100, 100);
    it.run_str(
        "/Helvetica 12 selectfont 10 50 moveto
         (path) false charpath newpath
         (width) stringwidth pop pop
         10 50 moveto () show
         gsave nulldevice (null) show grestore
         <</PatternType 1 /PaintType 1 /TilingType 1 /BBox [0 0 20 20] /XStep 20 /YStep 20
           /PaintProc { pop /Helvetica 8 selectfont 0 4 moveto (tile) show }>>
         matrix makepattern pop",
    )
    .expect("draw");
    assert!(texts(&it).is_empty(), "{:?}", texts(&it));
    // The pattern is painted with, and its cell's text is a tile's.
    it.run_str(
        "<</PatternType 1 /PaintType 1 /TilingType 1 /BBox [0 0 20 20] /XStep 20 /YStep 20
           /PaintProc { pop /Helvetica 8 selectfont 0 4 moveto (tile) show }>>
         matrix makepattern /Pattern setcolorspace setcolor 0 0 40 40 rectfill
         /Helvetica 12 selectfont 10 80 moveto (page) show",
    )
    .expect("pattern");
    assert_eq!(texts(&it), ["page"]);
}

/// The page owns the text: an erase clears it, a `showpage` keeps it until
/// the next page starts, `restore` and `grestore` leave it, each `redraw`
/// starts with none, and a host that does not erase clears it itself.
#[test]
fn the_text_belongs_to_the_page() {
    let mut it = recording(100, 60);
    it.run_str("/Helvetica 12 selectfont 5 30 moveto (one) show")
        .expect("draw");
    it.run_str("save 5 10 moveto (two) show restore")
        .expect("draw");
    it.run_str("gsave 5 50 moveto (three) show grestore")
        .expect("draw");
    assert_eq!(texts(&it), ["one", "two", "three"]);
    it.run_str("erasepage").expect("erase");
    assert!(texts(&it).is_empty());

    // A finished page's text stays (as its picture does) ...
    it.run_str("5 30 moveto (old) show showpage").expect("draw");
    assert_eq!(texts(&it), ["old"]);
    // ... and is the old page's until a mark starts the next one.
    it.run_str("5 30 moveto (new) show").expect("draw");
    assert_eq!(texts(&it), ["new"]);

    it.clear_shown_text();
    assert_eq!(it.shown_text_count(), 0);
    it.run_str("5 30 moveto (again) show").expect("draw");
    assert_eq!(texts(&it), ["again"]);
    // Recording stays on after a clear; a new page device clears the text.
    it.run_str("<</PageSize [80 40]>> setpagedevice")
        .expect("device");
    assert!(texts(&it).is_empty());
}

/// A blank glyph that opens the page after a `showpage` paints nothing, so
/// the finished page's erase has not run and its text must not move to the
/// new page; the first inked glyph starts it.
#[test]
fn a_blank_glyph_does_not_start_the_next_page() {
    let mut it = recording(100, 60);
    it.run_str("/Helvetica 12 selectfont 5 30 moveto (old) show showpage")
        .expect("draw");
    let before = it.canvas_premultiplied_rgba8().to_vec();
    it.run_str("5 30 moveto ( ) show").expect("blank");
    assert_eq!(texts(&it), ["old"]);
    assert_eq!(it.canvas_premultiplied_rgba8(), &before[..]);
    it.run_str("( x) show").expect("ink");
    assert_eq!(texts(&it), ["x"]);
}

/// The `/redraw` convention: each call's text is that call's picture's.
#[test]
fn each_redraw_call_has_its_own_text() {
    let mut it = recording(120, 40);
    it.run_str(
        "/redraw { /Helvetica 12 selectfont 5 20 moveto label show } def
         /label (start) def",
    )
    .expect("setup");
    it.redraw(&[("label", Value::String("first".into()))])
        .expect("call");
    assert_eq!(texts(&it), ["first"]);
    it.redraw(&[("label", Value::String("second".into()))])
        .expect("call");
    assert_eq!(texts(&it), ["second"]);
}

/// What is kept is charged against the step limit, in proportion to its size.
#[test]
fn text_is_charged_as_work_and_the_charge_is_proportional() {
    // Many shows, each its own entry: the bytes kept are charged a step per
    // KiB, on top of the show's own steps.
    let program = "/Helvetica 8 selectfont 0 1 4999 { pop 2 20 moveto (x) show } for";
    let steps = |on: bool| {
        let mut it = Interp::with_page(50, 50).expect("valid page size");
        it.set_text_recording(on);
        it.set_limits(Limits::none().with_max_steps(10_000_000))
            .expect("limits");
        it.run_str(program).expect("draw");
        assert_eq!(it.shown_text_count(), if on { 5000 } else { 0 });
        it.steps_used()
    };
    let (off, on) = (steps(false), steps(true));
    // 5000 entries of well over 100 bytes: at least 400 KiB, so 400 steps.
    assert!(on >= off + 400, "off {off}, on {on}");
    // ... and not much more: about 280 bytes an entry.
    assert!(on <= off + 2000, "off {off}, on {on}");
    // A string of many glyphs in one entry is charged by its bytes only.
    let long = |on: bool| {
        let mut it = Interp::with_page(50, 50).expect("valid page size");
        it.set_text_recording(on);
        it.set_limits(Limits::none().with_max_steps(10_000_000))
            .expect("limits");
        it.run_str(
            "/Helvetica 4 selectfont /s 3000 string def s 0 1 2999 { s exch 120 put } for
             2 20 moveto s show",
        )
        .expect("draw");
        it.steps_used()
    };
    let (off, on) = (long(false), long(true));
    assert!(on <= off + 8, "one entry, off {off}, on {on}");
}

/// A step limit stops the run through the ordinary error and leaves what was
/// recorded readable.
#[test]
fn a_step_limit_stops_a_recording_run_like_any_other() {
    let mut it = recording(50, 50);
    it.set_limits(Limits::none().with_max_steps(3000))
        .expect("limits");
    let err = it
        .run_str("/Helvetica 8 selectfont 0 1 99999 { pop 2 20 moveto (x) show } for")
        .unwrap_err();
    assert!(matches!(err, PsError::StepsExceeded), "{err:?}");
    assert!(it.shown_text_count() > 0);
    assert!(it.steps_used() > 3000);
}

/// A glyph the font lacks, an emoji ligature's parts and an invalid UTF-8
/// byte are all part of the string that was shown.
#[test]
fn unicode_mode_text_is_the_scalars_shown() {
    let mut it = recording(200, 50);
    it.run_str(
        "/NotoSansKR-Regular findfont 14 scalefont setfont 5 30 moveto
         (a\\317\\200\\377 b) show",
    )
    .expect("draw");
    assert_eq!(texts(&it), ["a\u{3c0}\u{fffd} b"]);
}

/// A font's name is cut at the length the lint's findings cut it, and a font
/// with none is `?`.
#[test]
fn a_font_name_is_cut_and_a_missing_one_is_a_question_mark() {
    let mut it = recording(100, 40);
    let long = "N".repeat(300);
    it.run_str(&format!(
        "/Helvetica findfont dup length dict copy dup /FontName /{long} put
         /Long exch definefont 14 scalefont setfont 5 20 moveto (a) show
         /Helvetica findfont dup length dict copy dup /FontName undef
         /Anon exch definefont 14 scalefont setfont 5 30 moveto (b) show"
    ))
    .expect("draw");
    let shown = it.shown_text().expect("read");
    assert!(shown[0].font.ends_with("..."), "{}", shown[0].font);
    assert!(shown[0].font.len() <= 131, "{}", shown[0].font.len());
    assert_eq!(shown[1].font, "?");
}

/// A real Type 3 face with a FontMatrix of 0.2 (five LED rows to the em): the
/// size is its `FontBBox` height and the box covers the ink.
#[test]
fn a_library_type_3_face_with_a_coarse_font_matrix() {
    let mut it = Interp::with_page(200, 60).expect("valid page size");
    it.set_text_recording(true);
    it.run_str("(lib/fonts/diode5.ps) run /Diode5 10 selectfont 10 20 moveto (HELLO 42) show")
        .expect("draw");
    let shown = it.shown_text().expect("read");
    assert_eq!(shown.len(), 1);
    assert_eq!(shown[0].text, "HELLO 42");
    assert_eq!(shown[0].font, "Diode5");
    // FontBBox [0 0 6 5] at 2 pixels a unit: 10 pixels tall.
    assert_eq!(shown[0].size, 10.0);
    let b = shown[0].bbox;
    assert!((b[3] - b[1] - 10.0).abs() < 1e-9, "{b:?}");
    boxes_cover_ink(&it, 200, 60, 1.0);
}

/// A Type 3 glyph procedure that itself shows text is one glyph of the outer
/// string: the outer string stays one entry, and the nested text is not a
/// string of the page. An error inside such a procedure does not leave
/// recording off.
#[test]
fn text_shown_inside_a_glyph_procedure_is_part_of_the_glyph() {
    let mut it = Interp::with_page(200, 60).expect("valid page size");
    it.set_text_recording(true);
    let font = |name: &str, body: &str| {
        format!(
            "/{name} 8 dict def {name} begin
               /FontName /{name} def /FontType 3 def /FontMatrix [0.001 0 0 0.001 0 0] def
               /FontBBox [0 -100 1000 900] def /Encoding 256 array def
               0 1 255 {{ Encoding exch /.notdef put }} for Encoding 65 /A put
               /BuildGlyph {{ pop pop 1000 0 0 -100 1000 900 setcachedevice {body} }} def
             end /{name} {name} definefont pop "
        )
    };
    it.run_str(&font(
        "Labelled",
        "gsave 0 0 moveto /Helvetica 600 selectfont (x) show grestore",
    ))
    .expect("define");
    it.run_str("/Labelled 20 selectfont 10 20 moveto (AAA) show")
        .expect("draw");
    let shown = it.shown_text().expect("read");
    assert_eq!(shown.len(), 1, "{shown:?}");
    assert_eq!(shown[0].text, "AAA");
    // A glyph procedure that fails, caught by `stopped`, leaves recording on.
    it.run_str(&font("Failing", "1 0 div")).expect("define");
    it.run_str("{ /Failing 20 selectfont 10 40 moveto (A) show } stopped pop clear")
        .expect("stopped");
    it.run_str("/Helvetica 12 selectfont 100 20 moveto (after) show")
        .expect("draw");
    assert_eq!(texts(&it).last().map(String::as_str), Some("after"));
}

/// A form's `show` is recorded each time the form is run.
#[test]
fn a_form_that_shows_text_is_recorded_each_time_it_runs() {
    let mut it = recording(100, 60);
    it.run_str(
        "/F <</FormType 1 /BBox [0 0 100 60] /Matrix [1 0 0 1 0 0]
              /PaintProc { pop /Helvetica 12 selectfont 5 30 moveto (form) show }>> def
         F execform 0 -20 translate F execform",
    )
    .expect("draw");
    assert_eq!(texts(&it), ["form", "form"]);
}

/// Codex review, PR #1645, round 2: two copies of one face under different
/// `FontName`s are two fonts to a reader, so a `kshow` that switches between
/// them splits the string, while re-selecting the same name does not.
#[test]
fn a_copy_of_a_face_under_another_font_name_is_another_font() {
    let mut it = recording(200, 60);
    it.run_str(
        "/Helvetica findfont dup length dict copy dup /FontName /Twin put /Twin exch definefont pop
         /Helvetica 12 selectfont 10 30 moveto
         { pop pop /Twin 12 selectfont } (abcd) kshow
         /Helvetica 12 selectfont 10 10 moveto
         { pop pop /Helvetica 12 selectfont } (wxyz) kshow",
    )
    .expect("draw");
    let shown = it.shown_text().expect("read");
    let got: Vec<(&str, &str)> = shown
        .iter()
        .map(|t| (t.text.as_str(), t.font.as_str()))
        .collect();
    assert_eq!(
        got,
        [("a", "Helvetica"), ("bcd", "Twin"), ("wxyz", "Helvetica")]
    );
}

/// A Type 3 glyph procedure runs between the look at the memory and the push:
/// the room is reserved at the look, so the show records its glyphs the same.
#[test]
fn a_type_3_glyph_is_recorded_after_its_procedure_ran() {
    let mut it = recording(100, 40);
    it.run_str(
        "/Mem 8 dict def Mem begin
           /FontName /Mem def /FontType 3 def /FontMatrix [0.001 0 0 0.001 0 0] def
           /FontBBox [0 0 1000 1000] def /Encoding 256 array def
           0 1 255 { Encoding exch /.notdef put } for Encoding 65 /A put
           /BuildGlyph { pop pop 1000 0 0 0 1000 1000 setcachedevice
                         /scratch 100000 array def 0 0 500 500 rectfill } def
         end /Mem Mem definefont pop
         /Mem 10 selectfont 5 10 moveto (AAAA) show",
    )
    .expect("draw");
    let shown = it.shown_text().expect("read");
    assert_eq!(shown.len(), 1);
    assert_eq!(shown[0].text, "AAAA");
}

/// Codex review, PR #1645, confirmation round: telling fonts apart reads only
/// the bytes of the name an entry keeps, so a program-sized `FontName` costs a
/// glyph nothing extra: 2 000 glyphs over a 4 MB name must not scan 8 GB.
/// (Names that agree in their first 129 bytes are one font here, as they are
/// one name in `ShownText::font`.) The guard is the cut: with the whole name
/// hashed the show takes seconds of CPU (about 2 s here), which the budget refuses.
#[test]
fn a_huge_font_name_does_not_make_a_glyph_dearer() {
    let mut it = Interp::with_page(100, 40).expect("valid page size");
    it.set_text_recording(true);
    it.run_str(
        "/big 4000000 string def big 0 1 3999999 { big exch 78 put } for
         /Helvetica findfont dup length dict copy dup /FontName big put
         /Huge exch definefont 12 scalefont setfont 5 20 moveto",
    )
    .expect("define");
    let program = format!("({}) show", "x".repeat(2000));
    common::within_cpu_budget(
        "2000 glyphs over a 4 MB FontName",
        std::time::Duration::from_millis(500),
        1,
        || {
            it.run_str(&program).expect("draw");
        },
    );
    let shown = it.shown_text().expect("read");
    assert_eq!(shown.len(), 1);
    assert_eq!(shown[0].text.len(), 2000);
    assert!(shown[0].font.ends_with("..."));
}
