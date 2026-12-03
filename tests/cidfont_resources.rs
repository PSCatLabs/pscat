//! CIDFont resources over the catalog's CJK faces (#1656, part 2 of
//! `composefont`, #1272). Every expected value was measured against
//! Ghostscript 10.07.1 (`gs -dNOSAFER -dNODISPLAY`), whose CJK substitute is
//! the CIDFont `CIDFallBack` over DroidSansFallback; pscat's is over Noto Sans
//! KR. Only the keys that do not depend on the face are compared. The
//! `*_agree_with_ghostscript` test runs the same cases through gs again when
//! it is installed and has `CIDFallBack` (a gs without its `CIDFSubst` font
//! has none). The `deviation_*` tests are pscat only, where it differs.

mod common;
use common::CommandDeadline as _;

use std::path::Path;
use std::process::Command;

use pscat::Interp;
use pscat::object::Value;

/// `source` -> the operand stack as `] ==` prints it, or the error name, as
/// gs 10.07.1 leaves it. In order: gs answers `resourcestatus` 1 once a
/// case has loaded `CIDFallBack`, so the status cases come first.
const PROBES: &[(&str, &str)] = &[
    ("/CIDFallBack /CIDFont resourcestatus", "[2 -1 true]"),
    ("(CIDFallBack) /CIDFont resourcestatus", "[2 -1 true]"),
    ("/NoSuchCIDFont1656 /CIDFont resourcestatus", "[false]"),
    (
        "/CIDFont /Category findresource /InstanceType get",
        "[/dicttype]",
    ),
    (
        "/CIDFont /Category findresource /Category get",
        "[/CIDFont]",
    ),
    ("/CIDFont /Category resourcestatus", "[0 -1 true]"),
    (
        "/NoSuchCIDFont1656 /CIDFont findresource",
        "/undefinedresource",
    ),
    ("1 /CIDFont findresource", "/undefinedresource"),
    ("/X1656 5 /CIDFont defineresource", "/typecheck"),
    ("/CIDFallBack /CIDFont findresource /CIDFontType get", "[2]"),
    ("/CIDFallBack /CIDFont findresource /FontType get", "[11]"),
    (
        "/CIDFallBack /CIDFont findresource /CIDCount get",
        "[65536]",
    ),
    ("/CIDFallBack /CIDFont findresource /GDBytes get", "[2]"),
    (
        "/CIDFallBack /CIDFont findresource /FontMatrix get",
        "[[1.0 0.0 0.0 1.0 0.0 0.0]]",
    ),
    ("/CIDFallBack /CIDFont findresource /PaintType get", "[0]"),
    (
        "/CIDFallBack /CIDFont findresource /CIDFontName get",
        "[/CIDFallBack]",
    ),
    (
        "(CIDFallBack) /CIDFont findresource /CIDFontName get",
        "[/CIDFallBack]",
    ),
    (
        "/CIDFallBack /CIDFont findresource /CIDSystemInfo get dup /Registry get exch /Ordering get",
        "[(Adobe) (Identity)]",
    ),
    (
        "/CIDFallBack /CIDFont findresource /CIDSystemInfo get /Supplement get",
        "[0]",
    ),
    ("/CIDFallBack /CIDFont findresource /Encoding get", "[[]]"),
    (
        "/CIDFallBack /CIDFont findresource /CharStrings get /.notdef get",
        "[0]",
    ),
    (
        "/CIDFallBack /CIDFont findresource /FontName get type",
        "[stringtype]",
    ),
    (
        "/CIDFallBack /CIDFont findresource /NumGlyphs get type",
        "[integertype]",
    ),
    (
        "/CIDFallBack /CIDFont findresource /FontBBox get length",
        "[4]",
    ),
    (
        "/CIDFallBack /CIDFont findresource /FontInfo get /isFixedPitch get",
        "[false]",
    ),
    (
        "/CIDFallBack /CIDFont findresource /FontInfo get /ItalicAngle get",
        "[0.0]",
    ),
    (
        "/CIDFallBack /CIDFont findresource /FontInfo get /FamilyName get type",
        "[stringtype]",
    ),
    ("/CIDFallBack /CIDFont findresource /CIDMap known", "[true]"),
    (
        "/CIDFallBack /CIDFont findresource dup /CIDFallBack /CIDFont findresource eq",
        "[-dict- true]",
    ),
    (
        "/CIDFallBack /CIDFont findresource 12 scalefont setfont currentfont /FontType get",
        "[11]",
    ),
    (
        "/CIDFallBack /CIDFont findresource 12 scalefont setfont rootfont /CIDFontName get",
        "[/CIDFallBack]",
    ),
    (
        "/CIDFallBack /CIDFont findresource 12 scalefont dup /FontMatrix get exch /CIDFontType get",
        "[[12.0 0.0 0.0 12.0 0.0 0.0] 2]",
    ),
    (
        "/CIDFallBack /CIDFont findresource [2 0 0 2 0 0] makefont /FontMatrix get",
        "[[2.0 0.0 0.0 2.0 0.0 0.0]]",
    ),
    (
        "/CIDFallBack /CIDFont findresource 12 scalefont setfont 0 0 moveto (a) show",
        "/typecheck",
    ),
    (
        "/CIDFallBack /CIDFont findresource 12 scalefont setfont 0 0 moveto () show",
        "/typecheck",
    ),
    (
        "/CIDFallBack /CIDFont findresource 12 scalefont setfont (a) stringwidth",
        "/typecheck",
    ),
    (
        "/CIDFallBack /CIDFont findresource 12 scalefont setfont () stringwidth",
        "/typecheck",
    ),
    (
        "/CIDFallBack /CIDFont findresource 12 scalefont setfont 0 0 moveto (a) true charpath",
        "/typecheck",
    ),
    (
        "/CIDFallBack /CIDFont findresource 12 scalefont setfont 0 0 moveto 1 1 (a) ashow",
        "/typecheck",
    ),
    (
        "/CIDFallBack /CIDFont findresource 12 scalefont setfont 0 0 moveto 1 1 32 (a) widthshow",
        "/typecheck",
    ),
    (
        "/CIDFallBack /CIDFont findresource 12 scalefont setfont 0 0 moveto 1 1 32 1 1 (a) awidthshow",
        "/typecheck",
    ),
    (
        "/CIDFallBack /CIDFont findresource 12 scalefont setfont 0 0 moveto {pop pop} (ab) kshow",
        "/typecheck",
    ),
    (
        "/CIDFallBack /CIDFont findresource 12 scalefont setfont 0 0 moveto (ab) [1 2] xshow",
        "/typecheck",
    ),
    (
        "/CIDFallBack /CIDFont findresource 12 scalefont setfont 0 0 moveto (ab) [1 2] yshow",
        "/typecheck",
    ),
    (
        "/CIDFallBack /CIDFont findresource 12 scalefont setfont 0 0 moveto (a) [1 2] xyshow",
        "/typecheck",
    ),
    (
        "/CIDFallBack /CIDFont findresource 12 scalefont setfont {pop pop pop} (ab) cshow",
        "/typecheck",
    ),
    (
        "/CIDFallBack /CIDFont findresource 12 scalefont setfont 0 0 moveto /a glyphshow",
        "/typecheck",
    ),
    (
        "/CIDFallBack /CIDFont findresource 12 scalefont setfont newpath (a) show",
        "/nocurrentpoint",
    ),
    (
        "/CIDFallBack /CIDFont findresource 12 scalefont setfont newpath (a) [1 2] xshow",
        "/nocurrentpoint",
    ),
    (
        "/CIDFallBack /CIDFont findresource 12 scalefont setfont 0 0 moveto (ab) [1] xshow",
        "/rangecheck",
    ),
    (
        "/CIDFallBack /CIDFont findresource 12 scalefont setfont 0 0 moveto <e38182> [1 2] xshow",
        "/rangecheck",
    ),
    (
        "/CIDFallBack /CIDFont findresource 12 scalefont setfont 0 0 moveto <e38182> [1 2 3] xshow",
        "/typecheck",
    ),
    (
        "/CIDFallBack /CIDFont findresource 12 scalefont setfont newpath /a glyphshow",
        "/typecheck",
    ),
    (
        "/Helvetica 12 selectfont 0 0 moveto (ab) { pop pop pop /CIDFallBack /CIDFont findresource 12 scalefont setfont } cshow currentfont /CIDFontName known",
        "[false]",
    ),
    (
        "/CIDFallBack /CIDFont findresource pop /CIDFallBack /CIDFont undefineresource /CIDFallBack /CIDFont resourcestatus",
        "[2 -1 true]",
    ),
    (
        "/CIDFallBack /CIDFont findresource pop /CIDFallBack /CIDFont undefineresource /CIDFallBack /CIDFont findresource /CIDFontType get",
        "[2]",
    ),
    (
        "save /CIDFallBack /CIDFont findresource pop restore /CIDFallBack /CIDFont findresource /CIDFontName get",
        "[/CIDFallBack]",
    ),
    (
        "true setglobal /CIDFallBack /CIDFont findresource /CIDFontName get false setglobal",
        "[/CIDFallBack]",
    ),
    (
        "/CIDFallBack /CIDFont findresource 12 scalefont setfont 0 0 moveto (ab) [1 (x)] xshow",
        "/typecheck",
    ),
    (
        "/CIDFallBack /CIDFont findresource 12 scalefont setfont newpath (a) stringwidth",
        "/typecheck",
    ),
    (
        "/CIDFallBack /CIDFont findresource 12 scalefont setfont newpath (a) true charpath",
        "/nocurrentpoint",
    ),
    (
        "/CIDFallBack /CIDFont findresource 12 scalefont setfont newpath {pop pop pop} (a) cshow",
        "/typecheck",
    ),
    (
        "/CIDFallBack /CIDFont findresource 12 scalefont setfont newpath 1 1 (a) ashow",
        "/nocurrentpoint",
    ),
];

/// One line a case: the stack as an array, or the error's name. Each case
/// runs in local VM and leaves the dictionary stack as it found it.
fn harness(cases: &[&str]) -> String {
    let mut src = String::from(
        "/T { countdictstack /DS1656 exch def mark exch stopped \
         { $error /errorname get == cleartomark } { ] == } ifelse \
         { countdictstack DS1656 gt { end } { exit } ifelse } loop } def\n",
    );
    for c in cases {
        src.push_str(&format!("{{ false setglobal {c} }} T\n"));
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
        .output()
        .unwrap();
    Run {
        stdout: String::from_utf8_lossy(&out.stdout).into_owned(),
        success: out.status.success(),
    }
}

/// The result line of each case, or why the run cannot be compared.
fn result_lines<'a>(who: &str, run: &'a Run, cases: usize) -> Result<Vec<&'a str>, String> {
    if !run.success {
        return Err(format!("{who} did not exit successfully"));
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

/// The Noto faces are in the checkout's catalog; a build without them has no
/// CIDFont to test.
fn have_catalog_faces() -> bool {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("fonts/catalog");
    root.join("NotoSansKR/NotoSansKR-Regular.ttf").is_file()
        && root.join("NotoSansJP/NotoSansJP-Regular.ttf").is_file()
}

#[test]
fn the_probes_give_the_values_gs_gives() {
    assert!(
        have_catalog_faces(),
        "the checkout's Noto faces are missing"
    );
    let cases: Vec<&str> = PROBES.iter().map(|(src, _)| *src).collect();
    let dir = common::scratch_dir("cidfont-resources");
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
    let dir = common::scratch_dir("cidfont-resources-gs");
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

/// `src` in a fresh interpreter -> the operand stack, each item as `==`
/// prints it.
fn stack(src: &str) -> Vec<String> {
    let mut it = Interp::with_page(50, 50).expect("test page");
    it.run_str(src).unwrap_or_else(|e| panic!("{src}: {e:?}"));
    let mut out = Vec::new();
    while let Ok(o) = it.pop() {
        out.push(o.repr());
    }
    out.reverse();
    out
}

fn err(src: &str) -> String {
    let mut it = Interp::with_page(50, 50).expect("test page");
    let e = it.run_str(src).expect_err(src);
    format!("{e:?}")
}

/// The CIDFont dict `name` names, for the Rust seam.
fn cidfont(name: &str) -> std::rc::Rc<std::cell::RefCell<pscat::object::Dict>> {
    let mut it = Interp::new();
    it.run_str(&format!("/{name} /CIDFont findresource"))
        .expect("findresource");
    match it.pop().expect("a dict").value {
        Value::Dict(d) => d,
        _ => panic!("not a dict"),
    }
}

/// The seam #1657 draws through: a CID of an `Identity` catalog CIDFont is
/// the face's own glyph index, so the glyph the face's `cmap` gives a
/// character is the CID that draws it.
#[test]
fn a_cid_is_the_glyph_index_of_the_backing_face() {
    assert!(
        have_catalog_faces(),
        "the checkout's Noto faces are missing"
    );
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("fonts/catalog/NotoSansKR/NotoSansKR-Regular.ttf");
    let data = std::fs::read(path).unwrap();
    let face = ttf_parser::Face::parse(&data, 0).unwrap();
    let ga = face
        .glyph_index('\u{AC00}')
        .expect("Noto Sans KR has U+AC00")
        .0;
    let glyphs = face.number_of_glyphs();

    let font = cidfont("CIDFallBack");
    let font = font.borrow();
    let fid = match font.get("FID").map(|o| o.value) {
        Some(Value::Integer(fid)) => fid,
        _ => panic!("FID is not an integer"),
    };
    let glyph = |cid| pscat::font::cidfont::glyph_for_cid(&font, cid);
    assert_eq!(glyph(u32::from(ga)), Some((fid, ga)));
    assert_eq!(glyph(0), Some((fid, 0)));
    assert_eq!(glyph(u32::from(glyphs) - 1), Some((fid, glyphs - 1)));
    // Past the face's glyphs, and past CIDCount: the caller draws CID 0.
    assert_eq!(glyph(u32::from(glyphs)), None);
    assert_eq!(glyph(65535), None);
    assert_eq!(glyph(65536), None);
    // The same face `findfont` gives the catalog name.
    assert_eq!(
        stack("/NotoSansKR-Regular findfont /FID get"),
        [fid.to_string()]
    );
    assert_eq!(
        stack("/CIDFallBack /CIDFont findresource /NumGlyphs get"),
        [glyphs.to_string()]
    );

    // A CIDFont of each face: the Japanese one draws through its own face.
    let jp = cidfont("NotoSansJP-Regular");
    let jp = jp.borrow();
    let (jp_fid, _) = pscat::font::cidfont::glyph_for_cid(&jp, 1).expect("CID 1");
    assert_eq!(
        stack("/NotoSansJP-Regular findfont /FID get"),
        [jp_fid.to_string()]
    );
    assert_ne!(jp_fid, fid);
}

/// Anything but a CIDFontType 2 dict with an integer `CIDMap` and a face
/// gives no glyph.
#[test]
fn the_seam_answers_only_for_a_cidfont_it_can_draw() {
    let font = cidfont("CIDFallBack");
    for (key, value) in [
        ("CIDFontType", "0"),
        ("CIDMap", "(\\000\\001)"),
        ("CIDCount", "1"),
    ] {
        let mut it = Interp::new();
        it.run_str(&format!(
            "/CIDFallBack /CIDFont findresource dup length dict copy dup /{key} {value} put"
        ))
        .expect("a copy");
        let Value::Dict(d) = it.pop().expect("a dict").value else {
            panic!("not a dict");
        };
        let got = pscat::font::cidfont::glyph_for_cid(&d.borrow(), 1);
        assert_eq!(got, None, "{key} {value}");
    }
    // A CIDMap offset moves every CID.
    let mut it = Interp::new();
    it.run_str("/CIDFallBack /CIDFont findresource dup length dict copy dup /CIDMap 2 put")
        .expect("a copy");
    let Value::Dict(d) = it.pop().expect("a dict").value else {
        panic!("not a dict");
    };
    let (fid, _) = pscat::font::cidfont::glyph_for_cid(&font.borrow(), 0).unwrap();
    assert_eq!(
        pscat::font::cidfont::glyph_for_cid(&d.borrow(), 5),
        Some((fid, 7))
    );
}

/// Deviation: pscat names each catalog CJK face as a CIDFont of its own
/// (gs has only the faces its `cidfmap` lists), and lists those, not gs's
/// `ArtifexBullet`.
#[test]
fn deviation_the_catalog_faces_are_cidfonts_of_their_own() {
    assert!(
        have_catalog_faces(),
        "the checkout's Noto faces are missing"
    );
    assert_eq!(
        stack("[ (*) { dup length string copy } 100 string /CIDFont resourceforall ]"),
        ["[(CIDFallBack) (NotoSansJP-Regular) (NotoSansKR-Regular)]"]
    );
    assert_eq!(
        stack("/NotoSansKR-Regular /CIDFont resourcestatus"),
        ["2", "-1", "true"]
    );
    assert_eq!(
        stack("/NotoSansJP-Regular /CIDFont findresource dup /CIDFontName get exch /FontName get"),
        ["/NotoSansJP-Regular", "(NotoSansJP-Regular)"]
    );
    // CIDFallBack is Noto Sans KR: Hangul, kana and ideographs.
    assert_eq!(
        stack("/CIDFallBack /CIDFont findresource /FontName get"),
        ["(NotoSansKR-Regular)"]
    );
    // A program's own CIDFont of the same name comes first.
    assert_eq!(
        stack(
            "/CIDFallBack << /Mine true >> /CIDFont defineresource pop \
               /CIDFallBack /CIDFont findresource /Mine known \
               /CIDFallBack /CIDFont resourcestatus"
        ),
        ["true", "0", "-1", "true"]
    );
}

/// Deviation: a loaded catalog CIDFont still answers status 2 (gs: 1 and its
/// size), as a loaded built-in CMap does.
#[test]
fn deviation_a_loaded_cidfont_still_answers_status_2() {
    assert_eq!(
        stack("/CIDFallBack /CIDFont findresource pop /CIDFallBack /CIDFont resourcestatus"),
        ["2", "-1", "true"]
    );
}

/// Deviation: `CIDMap` is the integer 0 (the PLRM's offset form) where gs
/// has three 44000-byte strings of identity entries, and `FID` an integer,
/// as every pscat font's is.
#[test]
fn deviation_cidmap_is_an_offset_and_fid_an_integer() {
    assert_eq!(
        stack("/CIDFallBack /CIDFont findresource dup /CIDMap get exch /FID get type"),
        ["0", "integertype"]
    );
}

/// Deviation in the show family: a `kshow` procedure that sets a CIDFont
/// stops the show with `typecheck` (gs carries on). A CID `glyphshow` draws
/// the glyph since #1657 (`tests/composefont.rs`).
#[test]
fn deviation_a_cidfont_set_mid_kshow() {
    let set = "/CIDFallBack /CIDFont findresource 12 scalefont setfont 0 0 moveto ";
    assert_eq!(
        stack(&format!("{set} 1 glyphshow currentpoint pop 0 gt")),
        ["true"]
    );
    assert!(
        err("/F /CIDFallBack /CIDFont findresource 12 scalefont def \
             /Helvetica 12 selectfont 0 0 moveto { pop pop F setfont } (abc) kshow")
        .starts_with("Typecheck")
    );
}

/// Deviation: gs's CIDFont dicts are read-only, so `definefont` of one is
/// `invalidaccess`; pscat models no dictionary access, so it is defined, and
/// the show family still refuses it.
#[test]
fn deviation_definefont_of_a_cidfont_is_allowed() {
    assert_eq!(
        stack("/X1656 /CIDFallBack /CIDFont findresource definefont /FontType get"),
        ["11"]
    );
    assert!(
        err("/X1656 /CIDFallBack /CIDFont findresource definefont pop \
             /X1656 12 selectfont 0 0 moveto (a) show")
        .starts_with("Typecheck")
    );
}
