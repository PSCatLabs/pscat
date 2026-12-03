//! `composefont` and Type 0 fonts shown through a CMap (#1657, part 3 of
//! `composefont`, #1272). Every expected value was measured against
//! Ghostscript 10.07.1 (`gs -dNOSAFER -dNODISPLAY`). gs's CJK CIDFont
//! `CIDFallBack` is over DroidSansFallback and pscat's over Noto Sans KR, so
//! the probes compare only what does not depend on the face (types, keys,
//! errors, codes, and widths as differences or equalities); the
//! `*_agree_with_ghostscript` test runs them through gs again when it is
//! installed and has `CIDFallBack`.
//!
//! The acceptance check of #1272 is the pixel test: a CJK line drawn through
//! `composefont` against gs 10.07.1's render of the same program over the same
//! face (`tests/data/composefont_cjk_gs10.07.1.png`; `notes/1657-composefont.md`
//! says how it was made). The `deviation_*` tests are pscat only, where it
//! differs.

mod common;
use common::CommandDeadline as _;

use std::path::Path;
use std::process::Command;

use pscat::{Interp, Limits, PsError};

/// Defined once, before the cases: a one-byte CMap (`A`-`C` are CIDs 36-38,
/// `a` is 100, anything else unmapped), the `CIDFallBack` dict `C`, the Type 0
/// fonts `F` (`Identity-H`) and `T` (the one-byte CMap), and `W`, a width.
const PRELUDE: &str = "\
/CIDInit /ProcSet findresource begin
12 dict begin begincmap
/CMapName /Test1657 def
/CIDSystemInfo << /Registry (Adobe) /Ordering (Identity) /Supplement 0 >> def
1 begincodespacerange <00> <ff> endcodespacerange
2 begincidrange <41> <43> 36 <61> <61> 100 endcidrange
endcmap CMapName currentdict /CMap defineresource pop end end
/C /CIDFallBack /CIDFont findresource def
/F /Identity-H [C] composefont pop
/T /Test1657 [C] composefont pop
/W { stringwidth pop } def
/F20 { /F findfont 20 scalefont setfont 0 0 moveto } def
/T20 { /T findfont 20 scalefont setfont 0 0 moveto } def
/C20 { C 20 scalefont setfont 0 0 moveto } def
";

/// `source` -> the operand stack as `] ==` prints it, or the error name, as
/// gs 10.07.1 leaves it.
const PROBES: &[(&str, &str)] = &[
    // The font `composefont` makes.
    ("/F findfont /FontType get", "[0]"),
    ("/F findfont /FMapType get", "[9]"),
    ("/F findfont /WMode get", "[0]"),
    ("/F findfont /FontMatrix get", "[[1.0 0.0 0.0 1.0 0.0 0.0]]"),
    ("/F findfont /Encoding get", "[[0]]"),
    ("/F findfont /PrefEnc get", "[null]"),
    ("/F findfont /FontInfo get length", "[0]"),
    ("/F findfont /FontName get", "[/F]"),
    ("/F findfont /CMap get /CMapName get", "[/Identity-H]"),
    (
        "/F findfont /FDepVector get dup length exch 0 get C eq",
        "[1 true]",
    ),
    ("/F findfont /FID known", "[true]"),
    ("/G1 /Identity-H [C] composefont /G1 findfont eq", "[true]"),
    ("(G2) /Identity-H [C] composefont /FontName get", "[(G2)]"),
    ("/G3 /Identity-V [C] composefont /WMode get", "[1]"),
    (
        "/G4 /Identity-H /CMap findresource [C] composefont /FMapType get",
        "[9]",
    ),
    (
        "/G5 /Identity-H [/CIDFallBack] composefont /FDepVector get 0 get C eq",
        "[true]",
    ),
    (
        "/G6 /Identity-H [] composefont /FDepVector get length",
        "[0]",
    ),
    (
        "/F findfont 20 scalefont dup /FontMatrix get exch /FDepVector get 0 get /FontMatrix get",
        "[[20.0 0.0 0.0 20.0 0.0 0.0] [1.0 0.0 0.0 1.0 0.0 0.0]]",
    ),
    (
        "/F findfont 20 scalefont /FDepVector get 0 get C eq",
        "[true]",
    ),
    ("F20 currentfont /FontType get", "[0]"),
    ("F20 rootfont /FontType get", "[0]"),
    // composefont's errors.
    ("/G /NoSuch-H [C] composefont", "/undefinedresource"),
    ("/G /Identity-H /CIDFallBack composefont", "/typecheck"),
    ("/G 5 [C] composefont", "/undefinedresource"),
    (
        "/CIDInit /ProcSet findresource begin 12 dict begin begincmap \
         /CIDSystemInfo << /Registry (Adobe) /Ordering (Identity) /Supplement 0 >> def \
         1 begincodespacerange <00> <ff> endcodespacerange endcmap \
         /G currentdict end end [C] composefont",
        "/invalidfont",
    ),
    // The show family through the CMap.
    ("F20 <0024> stringwidth exch pop", "[0.0]"),
    (
        "F20 <00240025> W <0024> W <0025> W add sub abs 0.001 lt",
        "[true]",
    ),
    (
        "F20 <00240025> show currentpoint pop <00240025> W sub abs 0.001 lt",
        "[true]",
    ),
    // A tail too short to be a code draws CID 0, as a code nothing maps does.
    (
        "F20 <002400> W <0024> W sub <0000> W sub abs 0.001 lt",
        "[true]",
    ),
    ("T20 (D) W <00> W sub abs 0.001 lt", "[true]"),
    (
        "T20 (D) W C20 0 glyphshow currentpoint pop sub abs 0.001 lt",
        "[true]",
    ),
    ("T20 (A) W F20 <0024> W sub abs 0.001 lt", "[true]"),
    ("T20 (a) W F20 <0064> W sub abs 0.001 lt", "[true]"),
    ("F20 {pop pop} <00240025> kshow", "/invalidfont"),
    ("F20 <00240025> [1] xshow", "/rangecheck"),
    ("F20 <00240025> [1 2] xshow currentpoint", "[3.0 0.0]"),
    ("T20 (ABa) [1 2] xshow", "/rangecheck"),
    ("T20 (ABa) [1 2 3] xyshow", "/rangecheck"),
    ("T20 {pop pop} (ABa) cshow", "[65 66 97]"),
    // gs hands `cshow` a code's last byte, and `widthshow` compares the
    // whole code.
    ("F20 {pop pop} <00245467ABCD> cshow", "[36 103 205]"),
    (
        "F20 5 0 16#ABCD <00245467ABCD> widthshow currentpoint pop <00245467ABCD> W sub round cvi",
        "[5]",
    ),
    (
        "F20 5 0 16#CD <00245467ABCD> widthshow currentpoint pop <00245467ABCD> W sub round cvi",
        "[0]",
    ),
    (
        "T20 {pop pop pop currentfont /FontType get rootfont /FontType get} (A) cshow",
        "[11 0]",
    ),
    (
        "T20 {pop pop pop currentfont /FontMatrix get} (A) cshow",
        "[[20.0 0.0 0.0 20.0 0.0 0.0]]",
    ),
    ("T20 {pop pop pop currentfont C eq} (A) cshow", "[false]"),
    (
        "T20 {pop pop pop currentfont /CIDFontName get} (A) cshow",
        "[/CIDFallBack]",
    ),
    (
        "T20 {pop pop pop} (AB) cshow currentfont /FontType get",
        "[0]",
    ),
    (
        "T20 {pop pop pop rootfont setfont (B) show} (A) cshow currentpoint pop (B) W sub abs 0.001 lt",
        "[true]",
    ),
    (
        "T20 5 0 66 (ABC) widthshow currentpoint pop (ABC) W sub round cvi",
        "[5]",
    ),
    (
        "F20 5 0 16#5467 <54670024> widthshow currentpoint pop <54670024> W sub round cvi",
        "[5]",
    ),
    (
        "F20 5 0 16#24 <54670024> widthshow currentpoint pop <54670024> W sub round cvi",
        "[5]",
    ),
    (
        "F20 5 0 -1 <54670024> widthshow currentpoint pop <54670024> W sub round cvi",
        "[0]",
    ),
    (
        "F20 5 0 65536 <54670024> widthshow currentpoint pop <54670024> W sub round cvi",
        "[0]",
    ),
    (
        "T20 1 0 66 2 0 (ABC) awidthshow currentpoint pop (ABC) W sub round cvi",
        "[7]",
    ),
    (
        "T20 2 0 (ABC) ashow currentpoint pop (ABC) W sub round cvi",
        "[6]",
    ),
    (
        "F20 newpath 0 0 moveto <0024> false charpath currentpoint pop <0024> W sub abs 0.001 lt",
        "[true]",
    ),
    ("F20 /a glyphshow", "/invalidfont"),
    ("F20 36 glyphshow", "/typecheck"),
    (
        "/G6 findfont 20 scalefont setfont 0 0 moveto <0024> show",
        "/rangecheck",
    ),
    (
        "/G6 findfont 20 scalefont setfont () stringwidth",
        "[0.0 0.0]",
    ),
    // `cid glyphshow` on a CIDFont draws the glyph, as gs does.
    (
        "C20 36 glyphshow currentpoint pop F20 <0024> W sub abs 0.001 lt",
        "[true]",
    ),
    ("C20 -1 glyphshow", "/rangecheck"),
    ("C20 newpath -1 glyphshow", "/rangecheck"),
    ("C20 1.5 glyphshow", "/typecheck"),
    ("C20 newpath 36 glyphshow", "/nocurrentpoint"),
    ("C20 /a glyphshow", "/typecheck"),
];

/// One line a case: the stack as an array, or the error's name. Each case
/// runs in local VM and leaves the dictionary stack as it found it.
fn harness(cases: &[&str]) -> String {
    let mut src = String::from(PRELUDE);
    src.push_str(
        "/T1657 { countdictstack /DS1657 exch def mark exch stopped \
         { $error /errorname get == cleartomark } { ] == } ifelse \
         { countdictstack DS1657 gt { end } { exit } ifelse } loop } def\n",
    );
    for c in cases {
        src.push_str(&format!("{{ false setglobal {c} }} T1657\n"));
    }
    src
}

/// What one interpreter printed, and whether it exited cleanly.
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
        .output_deadline()
        .unwrap();
    Run {
        stdout: String::from_utf8_lossy(&out.stdout).into_owned(),
        success: out.status.success(),
    }
}

/// The result line of each case, or why the run cannot be compared.
fn result_lines<'a>(who: &str, run: &'a Run, cases: usize) -> Result<Vec<&'a str>, String> {
    if !run.success {
        return Err(format!("{who} did not exit successfully:\n{}", run.stdout));
    }
    let lines: Vec<&str> = run.stdout.lines().collect();
    if lines.len() != cases {
        return Err(format!(
            "{who} printed {} lines for {cases} cases:\n{}",
            lines.len(),
            run.stdout
        ));
    }
    Ok(lines)
}

/// The checkout's catalog has the Noto faces the CIDFonts are over.
fn have_catalog_faces() -> bool {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("fonts/catalog/NotoSansKR/NotoSansKR-Regular.ttf")
        .is_file()
}

#[test]
fn the_probes_give_the_values_gs_gives() {
    assert!(
        have_catalog_faces(),
        "the checkout's Noto faces are missing"
    );
    let cases: Vec<&str> = PROBES.iter().map(|(src, _)| *src).collect();
    let dir = common::scratch_dir("composefont");
    let run = run_pscat(&dir, &harness(&cases));
    let lines = result_lines("pscat", &run, cases.len()).unwrap_or_else(|e| panic!("{e}"));
    for ((src, want), got) in PROBES.iter().zip(lines) {
        assert_eq!(got, *want, "{src}");
    }
}

#[test]
fn the_probes_agree_with_ghostscript() {
    if !common::gs_available() {
        return;
    }
    let dir = common::scratch_dir("composefont-gs");
    // gs inserts `CIDFallBack` only when its font file is installed.
    let has_fallback = run_gs(&dir, "/CIDFallBack /CIDFont resourcestatus == ");
    if !has_fallback.stdout.contains("true") {
        eprintln!("skipped: this Ghostscript has no CIDFallBack");
        return;
    }
    let cases: Vec<&str> = PROBES.iter().map(|(src, _)| *src).collect();
    let program = harness(&cases);
    let (ours, theirs) = (run_pscat(&dir, &program), run_gs(&dir, &program));
    let a = result_lines("pscat", &ours, cases.len()).unwrap_or_else(|e| panic!("{e}"));
    let b = result_lines("gs", &theirs, cases.len()).unwrap_or_else(|e| panic!("{e}"));
    for (i, (a, b)) in a.into_iter().zip(b).enumerate() {
        assert_eq!(a, b, "{}", cases[i]);
    }
}

/// The CJK line of the acceptance check: 한국어 テキスト 漢字 as glyph indices of
/// Noto Sans KR (an `Identity` CIDFont's CIDs), shown through `Identity-H`.
const CJK_LINE: &str = "\
/K /Identity-H [/NotoSansKR-Regular /CIDFont findresource] composefont pop
/K findfont 32 scalefont setfont
10 30 moveto <51A8 29B9 4200 0001 0637 061E 062A 0639 0001 5467 0F73> show
";

const PAGE: (u32, u32) = (400, 80);

fn render(src: &str) -> Interp {
    let mut it = Interp::with_page(PAGE.0, PAGE.1).expect("page");
    it.run_str(src)
        .unwrap_or_else(|e| panic!("run failed: {}", it.error_report(&e)));
    it
}

fn ink(pm: &tiny_skia::Pixmap) -> usize {
    pm.pixels().iter().filter(|p| p.green() < 200).count()
}

/// Pixels whose colours differ by more than `over` (summed over R, G, B,
/// so 765 is black against white).
fn differing(a: &tiny_skia::Pixmap, b: &tiny_skia::Pixmap, over: u32) -> usize {
    assert_eq!((a.width(), a.height()), (b.width(), b.height()));
    a.pixels()
        .iter()
        .zip(b.pixels())
        .filter(|(a, b)| {
            let d = |x: u8, y: u8| u32::from(x.abs_diff(y));
            d(a.red(), b.red()) + d(a.green(), b.green()) + d(a.blue(), b.blue()) > over
        })
        .count()
}

/// gs's 16-level antialiasing and ours differ by up to about 570 along the
/// glyphs' edges; a glyph a pixel out of place, or a wrong glyph, differs by
/// nearly black against white along its whole outline.
fn assert_matches_gs(gs: &tiny_skia::Pixmap, ours: &tiny_skia::Pixmap) {
    assert!(ink(ours) > 1500, "the glyphs are missing ({})", ink(ours));
    assert!(ink(gs) > 1500, "gs drew nothing ({})", ink(gs));
    let n = differing(gs, ours, 600);
    assert!(n < 5, "{n} pixels differ from gs");
}

/// #1272's acceptance check: the CJK line, drawn through `composefont`,
/// matches gs 10.07.1's render of the same program within pixel tolerance.
#[test]
fn a_cjk_line_through_composefont_matches_ghostscript() {
    assert!(
        have_catalog_faces(),
        "the checkout's Noto faces are missing"
    );
    let it = render(CJK_LINE);
    let path =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/composefont_cjk_gs10.07.1.png");
    let gs =
        tiny_skia::Pixmap::decode_png(&std::fs::read(path).expect("reference")).expect("decode");
    assert_matches_gs(&gs, &it.gfx().pixmap);
}

/// The same line shown as UTF-8 through the catalog face draws the same
/// pixels: the composite path takes the face's own glyphs and advances.
#[test]
fn the_cjk_line_draws_as_the_utf8_show_of_its_characters() {
    assert!(
        have_catalog_faces(),
        "the checkout's Noto faces are missing"
    );
    let a = render(CJK_LINE);
    let b = render(
        "/NotoSansKR-Regular findfont 32 scalefont setfont 10 30 moveto (한국어 テキスト 漢字) show",
    );
    assert_eq!(differing(&a.gfx().pixmap, &b.gfx().pixmap, 0), 0);
}

/// The reference again, from gs itself: when gs 10.07.1 and fontTools are
/// installed, the Noto face's Regular instance (gs draws a variable font at
/// its default, Thin) is made, mapped into gs as a CIDFont through a
/// `cidfmap`, and the line rendered.
#[test]
fn a_cjk_line_through_composefont_matches_a_fresh_ghostscript_render() {
    if !common::gs_available() {
        return;
    }
    let version = Command::new("gs").arg("--version").output_deadline();
    if !version.is_ok_and(|v| String::from_utf8_lossy(&v.stdout).trim() == "10.07.1") {
        eprintln!("skipped: the reference is pinned to gs 10.07.1");
        return;
    }
    let dir = common::scratch_dir("composefont-cjk-gs");
    let face = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("fonts/catalog/NotoSansKR/NotoSansKR-Regular.ttf");
    let regular = dir.join("NotoSansKR-Regular-static.ttf");
    let made = Command::new("python3")
        .args(["-m", "fontTools.varLib.instancer"])
        .arg(&face)
        .arg("wght=400")
        .arg("-o")
        .arg(&regular)
        .output_deadline();
    if !made.is_ok_and(|m| m.status.success()) {
        eprintln!("skipped: fontTools cannot make the Regular instance");
        return;
    }
    std::fs::write(
        dir.join("cidfmap"),
        format!(
            "/NotoSansKR-Regular << /FileType /TrueType /Path ({}) /SubfontID 0 /CSI [(Identity) 0] >> ;\n",
            common::ps_path(&regular)
        ),
    )
    .unwrap();
    std::fs::write(dir.join("line.ps"), format!("{CJK_LINE} showpage\n")).unwrap();
    let png = dir.join("out.png");
    let out = Command::new("gs")
        .args([
            "-q",
            "-dNOPAUSE",
            "-dBATCH",
            "-dNOSAFER",
            "-sDEVICE=png16m",
            "-dGraphicsAlphaBits=4",
            "-dTextAlphaBits=4",
            "-g400x80",
            "-r72",
        ])
        .arg(format!("-I{}", dir.display()))
        .arg(format!("-o{}", png.display()))
        .arg("line.ps")
        .current_dir(&dir)
        .output_deadline()
        .expect("run gs");
    assert!(
        out.status.success(),
        "gs failed: {}",
        String::from_utf8_lossy(&out.stdout)
    );
    let gs = tiny_skia::Pixmap::decode_png(&std::fs::read(&png).expect("png")).expect("decode");
    let _ = std::fs::remove_dir_all(&dir);
    assert_matches_gs(&gs, &render(CJK_LINE).gfx().pixmap);
}

/// PDF output embeds the glyphs as a subset of the face and carries the
/// characters they draw (read from the face's `cmap`), so the text copies.
#[test]
fn pdf_output_embeds_the_glyphs_and_copies_as_text() {
    let mut it = Interp::with_page(PAGE.0, PAGE.1).expect("page");
    it.gfx_mut().enable_pdf();
    it.gfx_mut().set_pdf_text(pscat::pdf::PdfText::Text);
    it.run_str(CJK_LINE).expect("draw");
    let pdf = it.gfx().pdf_document().expect("pdf on");
    let raw = String::from_utf8_lossy(&pdf);
    assert!(raw.contains("+NotoSansKR"), "no embedded subset");
    // The ToUnicode map has the line's characters (UTF-16BE hex): 한, 漢, テ.
    let doc = common::pdf_text(&pdf);
    for ch in ["D55C", "6F22", "30C6"] {
        assert!(doc.contains(&format!("> <{ch}>")), "{ch}: {doc}");
    }
}

/// SVG output draws the glyphs as outlines, as it draws every catalog face.
#[test]
fn svg_output_draws_the_glyphs() {
    let mut it = Interp::with_page(PAGE.0, PAGE.1).expect("page");
    it.gfx_mut().enable_svg();
    it.run_str(CJK_LINE).expect("draw");
    let svg = it.svg_pages().expect("svg on").concat();
    assert!(svg.matches("<path").count() >= 9, "{svg}");
}

/// The page's recorded text (#1563) has the line's characters, its font and
/// its size.
#[test]
fn the_recorded_text_has_the_line() {
    let mut it = Interp::with_page(PAGE.0, PAGE.1).expect("page");
    it.set_text_recording(true);
    it.run_str(CJK_LINE).expect("draw");
    let shown = it.shown_text().expect("read");
    assert_eq!(shown.len(), 1, "{shown:#?}");
    assert_eq!(shown[0].text, "한국어 テキスト 漢字");
    assert_eq!(shown[0].font, "NotoSansKR-Regular");
    assert!((shown[0].size - 32.0).abs() < 0.01, "{}", shown[0].size);
}

/// Where a face draws a unified ideograph and its Kangxi radical with one
/// glyph, the recorded text has the ideograph: 一 人 日, not U+2F00 U+2F08
/// U+2F47.
#[test]
fn a_shared_glyph_records_the_unified_ideograph() {
    let mut it = Interp::with_page(PAGE.0, PAGE.1).expect("page");
    it.set_text_recording(true);
    it.run_str(
        "/K /Identity-H [/NotoSansKR-Regular /CIDFont findresource] composefont \
         20 scalefont setfont 10 30 moveto <09E7 0A47 13EC> show",
    )
    .expect("draw");
    let shown = it.shown_text().expect("read");
    assert_eq!(shown[0].text, "一人日");
}

/// A character past the SIP (Codex review, round 3): Noto Sans KR maps
/// U+30EDE 𰻞 (CJK Extension G), and the recorded text has it, not U+FFFD.
#[test]
fn a_character_past_plane_2_is_recorded() {
    let mut it = Interp::with_page(PAGE.0, PAGE.1).expect("page");
    it.set_text_recording(true);
    it.run_str(
        "/K /Identity-H [/NotoSansKR-Regular /CIDFont findresource] composefont \
         20 scalefont setfont 10 30 moveto <56CE> show",
    )
    .expect("draw");
    let shown = it.shown_text().expect("read");
    assert_eq!(shown[0].text, "\u{30EDE}");
}

/// The pixel test tells a misplaced line from gs's: the same line a pixel to
/// the right fails it.
#[test]
fn the_pixel_test_sees_a_line_a_pixel_out_of_place() {
    let path =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/composefont_cjk_gs10.07.1.png");
    let gs =
        tiny_skia::Pixmap::decode_png(&std::fs::read(path).expect("reference")).expect("decode");
    let moved = render(&CJK_LINE.replace("10 30 moveto", "11 30 moveto"));
    assert!(differing(&gs, &moved.gfx().pixmap, 600) >= 5);
}

/// A CMap of `blocks` blocks of 100 two-byte codes each, `<0001>` to the
/// last, all CID 36, and a Type 0 font `K` over it. Each block is a record
/// of 100 entries, the last defined searched first, so `<0001>` is found
/// after every record and all 100 entries of its own.
fn deep_cmap(blocks: usize) -> String {
    let mut src = String::from(
        "/CIDInit /ProcSet findresource begin 12 dict begin begincmap \
         /CMapName /Deep1657 def \
         /CIDSystemInfo << /Registry (Adobe) /Ordering (Identity) /Supplement 0 >> def \
         1 begincodespacerange <0000> <ffff> endcodespacerange\n",
    );
    for b in 0..blocks {
        src.push_str("100 begincidchar\n");
        for i in 0..100 {
            let code = b * 100 + i + 1;
            src.push_str(&format!("<{code:04x}> 36\n"));
        }
        src.push_str("endcidchar\n");
    }
    src.push_str(
        "endcmap CMapName currentdict /CMap defineresource pop end end \
         /K /Deep1657 [/CIDFallBack /CIDFont findresource] composefont 12 scalefont setfont\n",
    );
    src
}

/// Steps a show of `n` copies of the deepest code takes, under a step limit.
fn steps_to_show(prelude: &str, show: &str) -> u64 {
    let mut it = Interp::with_page(50, 50).expect("page");
    it.run_str(prelude).expect("prelude");
    it.set_limits(Limits::none().with_max_steps(50_000_000))
        .unwrap();
    // Each run counts its own steps.
    it.run_str(show).expect("show");
    it.steps_used()
}

/// The CMap lookup's work is charged a step a record and entry visited
/// (`Decoded::work`): the last code costs about the whole map, per glyph,
/// in `show` and in `xshow`'s count alike.
#[test]
fn the_lookup_work_is_charged_per_glyph() {
    let deep = deep_cmap(50);
    let codes = format!("<{}>", "0001".repeat(200));
    let identity = "/I /Identity-H [/CIDFallBack /CIDFont findresource] composefont \
                    12 scalefont setfont";
    // `Identity-H` is 256 records, all visited for a code of the last.
    let identity = steps_to_show(identity, &format!("0 0 moveto {codes} show"));
    assert!(
        identity >= 200 * 256,
        "{identity} steps for 200 Identity-H codes"
    );
    // 50 records and the 100 entries of the last one.
    let costly = steps_to_show(&deep, &format!("0 0 moveto {codes} show"));
    assert!(costly >= 200 * 150, "{costly} steps for 200 deep codes");
    let numbers = vec!["1"; 200].join(" ");
    let counted = steps_to_show(&deep, &format!("0 0 moveto {codes} [{numbers}] xshow"));
    assert!(
        counted >= costly + 200 * 100,
        "{counted} steps for the xshow, {costly} for the show"
    );
}

/// A show under a step limit too small for its lookups stops with
/// `limitexceeded` partway.
#[test]
fn a_show_whose_lookups_pass_the_step_limit_stops() {
    let deep = deep_cmap(50);
    let mut it = Interp::with_page(50, 50).expect("page");
    it.run_str(&deep).expect("prelude");
    it.set_limits(Limits::none().with_max_steps(100_000))
        .unwrap();
    let e = it
        .run_str(&format!("0 0 moveto <{}> show", "0001".repeat(1000)))
        .expect_err("over the limit");
    assert_eq!(e, PsError::StepsExceeded);
    assert!(it.steps_used() > 0);
}

/// Deviation: gs's `composefont` dict has `OrigFont`, the font itself; pscat
/// leaves it out (a dict holding itself is never freed here).
#[test]
fn deviation_no_origfont() {
    let it = render(&format!("{PRELUDE} /F findfont /OrigFont known"));
    let mut it = it;
    assert_eq!(it.pop().unwrap().repr(), "false");
}

/// Deviation: gs takes a base font (a `Font` dict, or a key no CIDFont has,
/// which it looks up as a `Font`) as a descendant; pscat refuses it with
/// `invalidfont`.
#[test]
fn deviation_a_base_font_descendant_is_refused() {
    for src in [
        "/G /Identity-H [/Helvetica findfont] composefont",
        "/G /Identity-H [/Helvetica] composefont",
    ] {
        let mut it = Interp::with_page(50, 50).expect("page");
        assert_eq!(it.run_str(src), Err(PsError::InvalidFont), "{src}");
    }
}

/// Deviation: a CMap with `WMode` 1 (`Identity-V`) gives the font `WMode` 1,
/// as gs, but pscat sets its glyphs horizontally (gs sets them down the page
/// by their vertical metrics).
#[test]
fn deviation_vertical_writing_draws_horizontally() {
    let mut it = render(&format!(
        "{PRELUDE} /V /Identity-V [C] composefont 20 scalefont setfont \
         0 0 moveto <00240025> show currentpoint"
    ));
    let y = it.pop().unwrap().repr();
    let x = it.pop().unwrap().repr();
    assert_eq!(y, "0.0");
    assert!(x.parse::<f64>().unwrap() > 1.0, "{x}");
}

/// Deviation: a CID past the face's glyphs draws CID 0, as one past
/// `CIDCount` does; gs advances it by one em.
#[test]
fn deviation_a_cid_past_the_face_draws_cid_0() {
    let mut it = render(&format!(
        "{PRELUDE} C20 65535 glyphshow currentpoint pop C20 0 glyphshow currentpoint pop sub abs 0.001 lt"
    ));
    assert_eq!(it.pop().unwrap().repr(), "true");
}

/// Deviation: a `show` inside a Type 0 font's `cshow` procedure, where the
/// descendant CIDFont is the current font, is `typecheck`, as a CIDFont's
/// `show` is everywhere. gs's answer there depends on the string: a
/// one-byte string draws CID 36 for `(A)` under a one-byte CMap, `(AB)` is
/// `rangecheck`, and so is `(A)` under `Identity-H`.
#[test]
fn deviation_a_show_in_a_type0_cshow_procedure_is_refused() {
    for show in ["(A) show", "(AB) show", "(AB) stringwidth"] {
        let mut it = render(&format!(
            "{PRELUDE} T20 {{pop pop pop {{{show}}} stopped $error /errorname get}} (A) cshow"
        ));
        assert_eq!(it.pop().unwrap().repr(), "/typecheck", "{show}");
        assert_eq!(it.pop().unwrap().repr(), "true", "{show}");
    }
}

/// `composefont` charges its walk of the descendants (a step per 64, with
/// the memory cap asked for the `FDepVector` it makes).
#[test]
fn a_long_descendant_array_is_charged() {
    let mut it = Interp::with_page(50, 50).expect("page");
    it.run_str("/C /CIDFallBack /CIDFont findresource def /A [ 100000 { C } repeat ] def")
        .expect("setup");
    it.set_limits(Limits::none().with_max_steps(10_000_000))
        .unwrap();
    it.run_str("/G /Identity-H A composefont pop")
        .expect("compose");
    let used = it.steps_used();
    assert!(used >= 100_000 / 64, "{used} steps");
}

/// Deviation: a `kshow` procedure that sets a Type 0 font stops the show with
/// `invalidfont`, as `kshow` on a Type 0 font is; gs carries on, decoding the
/// rest of the string through the CMap.
#[test]
fn deviation_a_type0_font_set_mid_kshow_is_refused() {
    let mut it = Interp::with_page(50, 50).expect("page");
    it.run_str(PRELUDE).expect("prelude");
    assert_eq!(
        it.run_str(
            "/Helvetica 20 selectfont 0 0 moveto \
             {pop pop /F findfont 20 scalefont setfont} (ab) kshow"
        ),
        Err(PsError::InvalidFont)
    );
}

/// A `cshow` procedure's current font is a copy of the descendant (Codex
/// review, round 1): the copy of a CIDFont dict of many entries is charged
/// for every character.
#[test]
fn a_cshow_copy_of_a_large_descendant_is_charged() {
    let mut it = Interp::with_page(50, 50).expect("page");
    it.run_str(
        "/Big /CIDFallBack /CIDFont findresource dup length 100000 add dict copy def \
         0 1 99999 { Big exch 1 put } for \
         /G /Identity-H [Big] composefont 20 scalefont setfont",
    )
    .expect("setup");
    it.set_limits(Limits::none().with_max_steps(50_000_000))
        .unwrap();
    it.run_str(&format!("{{pop pop pop}} <{}> cshow", "0024".repeat(20)))
        .expect("cshow");
    let used = it.steps_used();
    assert!(used >= 20 * 100_000 / 64, "{used} steps");
}

/// `xshow`'s count of the codes looks at the limits as the lookups' work
/// builds up, not only every 1024 codes (Codex review, round 2): under a
/// step limit it stops soon after the limit, not after the whole string.
#[test]
fn xshow_counting_stops_soon_after_the_step_limit() {
    let deep = deep_cmap(50);
    let mut it = Interp::with_page(50, 50).expect("page");
    it.run_str(&deep).expect("prelude");
    it.set_limits(Limits::none().with_max_steps(20_000))
        .unwrap();
    let numbers = vec!["1"; 1000].join(" ");
    let e = it
        .run_str(&format!(
            "0 0 moveto <{}> [{numbers}] xshow",
            "0001".repeat(1000)
        ))
        .expect_err("over the limit");
    assert_eq!(e, PsError::StepsExceeded);
    let used = it.steps_used();
    // 1000 codes of about 150 records and entries each would be 150,000.
    assert!(used > 0 && used < 40_000, "{used} steps");
}
