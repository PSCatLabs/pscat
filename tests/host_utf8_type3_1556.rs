//! `[utf8-in-byte-font]` for Type 3 fonts (#1556): UTF-8 text shown in a
//! pixel face (`/Phosphor` and the rest, ASCII only) draws `.notdef` for
//! each non-ASCII byte and used to say nothing. A Type 3 font is reported
//! only when its `Encoding` leaves every non-ASCII byte of the text at
//! `.notdef`, so one that draws high codes on purpose stays silent. Only
//! the findings are new: what the program draws does not change.

use pscat::host::Utf8TextReport;
use pscat::{Interp, Limits};

mod common;

/// A tiny Type 3 font in the pixel faces' shape: a 256-entry `Encoding`
/// that is `.notdef` but for ASCII `a`, and `EXTRA` mapped on top of it.
fn type3(name: &str, extra: &str, dict_extra: &str) -> String {
    format!(
        "/{name}-mk {{ 12 dict begin /FontType 3 def /FontName /{name} def \
         /FontMatrix [0.1 0 0 0.1 0 0] def /FontBBox [0 0 10 10] def {dict_extra} \
         /Encoding 256 array def 0 1 255 {{ Encoding exch /.notdef put }} for \
         Encoding 97 /a put {extra} \
         /BuildChar {{ pop pop 10 0 0 0 10 10 setcachedevice 1 1 8 8 rectfill }} def \
         currentdict end /{name} exch definefont pop }} def {name}-mk \
         /{name} findfont 12 scalefont setfont 5 40 moveto\n"
    )
}

fn interp() -> Interp {
    Interp::with_page(80, 80).expect("valid page size")
}

fn findings(src: &str) -> Utf8TextReport {
    let mut it = interp();
    it.set_utf8_text_check(true);
    it.run_str(src)
        .unwrap_or_else(|e| panic!("{src}: {}", it.error_report(&e)));
    it.utf8_text_findings()
}

/// The issue's repro on every pixel face: one finding each, naming the face
/// and the characters, with the line, and `no_glyph` set.
#[test]
fn every_pixel_face_reports_utf8_text() {
    for (file, face) in [
        ("lib/fonts/phosphor.ps", "Phosphor"),
        ("lib/fonts/phosphor.ps", "Phosphor-Scan"),
        ("lib/fonts/pinpoint.ps", "Pinpoint-Draft"),
        ("lib/fonts/pinpoint.ps", "Pinpoint-NLQ"),
        ("lib/fonts/pinpoint.ps", "Pinpoint-Sparse"),
        ("lib/fonts/diode7.ps", "Diode7"),
        ("lib/fonts/diode5.ps", "Diode5"),
    ] {
        let mut it = Interp::with_page(120, 60).expect("page");
        it.run_source(&std::fs::read(file).expect("font file"))
            .unwrap_or_else(|e| panic!("{file}: {}", it.error_report(&e)));
        it.set_utf8_text_check(true);
        it.run_str(&format!(
            "/{face} findfont 12 scalefont setfont 10 10 moveto\n(caf\u{e9}) show"
        ))
        .unwrap_or_else(|e| panic!("{face}: {}", it.error_report(&e)));
        let report = it.utf8_text_findings();
        assert_eq!(report.fonts.len(), 1, "{face}: {report:?}");
        let f = &report.fonts[0];
        assert_eq!(f.font, face);
        assert_eq!(f.characters, ['\u{e9}'], "{face}");
        assert_eq!((f.line, f.no_glyph), (Some(2), true), "{face}");
    }
}

/// The emoji from the issue, and a derived font (`scalefont` copy, and the
/// copy-and-`definefont` idiom, whose `Encoding` is the same array).
#[test]
fn emoji_and_derived_pixel_faces_report() {
    let mut it = Interp::with_page(120, 60).expect("page");
    it.run_source(&std::fs::read("lib/fonts/phosphor.ps").expect("font file"))
        .expect("loads");
    it.set_utf8_text_check(true);
    it.run_str(
        "/Phosphor findfont dup length dict copy /Mine exch definefont \
         16 scalefont setfont 10 10 moveto (\u{1f44d}\u{1f3fd}) show",
    )
    .expect("runs");
    let report = it.utf8_text_findings();
    assert_eq!(report.fonts.len(), 1, "{report:?}");
    // `FontName` is copied with the rest of the dict, not renamed.
    assert_eq!(report.fonts[0].font, "Phosphor");
    assert_eq!(report.fonts[0].characters, ['\u{1f44d}', '\u{1f3fd}']);
    assert!(report.fonts[0].no_glyph);
}

/// A byte font is still the other finding.
#[test]
fn an_outline_face_is_not_marked_no_glyph() {
    let report = findings("/Helvetica findfont 12 scalefont setfont 5 40 moveto (\u{3c0}) show");
    assert_eq!(report.fonts.len(), 1);
    assert!(!report.fonts[0].no_glyph);
}

/// A Type 3 font that names a glyph at the text's high bytes draws them on
/// purpose; one that names only some of them is left alone too, as is one
/// that opted into UTF-8, one with no `Encoding` array and one with a short
/// array.
#[test]
fn a_type3_font_with_glyphs_at_those_bytes_is_silent() {
    let text = "(caf\u{e9}) show";
    // é is 0xC3 0xA9.
    let both = type3("Both", "Encoding 195 /a put Encoding 169 /a put", "");
    assert!(findings(&format!("{both}{text}")).fonts.is_empty());
    let lead_only = type3("Lead", "Encoding 195 /a put", "");
    assert!(findings(&format!("{lead_only}{text}")).fonts.is_empty());
    let unicode = type3("Uni", "", "/UnicodeBuildChar true def");
    assert!(findings(&format!("{unicode}{text}")).fonts.is_empty());
    let none = type3("NoEnc", "", "").replace(
        "/Encoding 256 array def 0 1 255 { Encoding exch /.notdef put } for Encoding 97 /a put",
        "",
    );
    assert!(!none.contains("/Encoding"));
    assert!(findings(&format!("{none}{text}")).fonts.is_empty());
    let bytes = type3("Bytes", "", "/PSCatUnicode false def");
    assert!(findings(&format!("{bytes}{text}")).fonts.is_empty());
    let short = type3("Short", "", "")
        .replace("/Encoding 256 array", "/Encoding 200 array")
        .replace("0 1 255", "0 1 199");
    assert!(findings(&format!("{short}{text}")).fonts.is_empty());
    // The control: the same font with nothing at those bytes is reported.
    let plain = type3("Plain", "", "");
    assert_eq!(findings(&format!("{plain}{text}")).fonts.len(), 1);
}

/// Text that is not UTF-8 text, ASCII, a Type 1 dict and a `kshow` are
/// never reported for a Type 3 font.
#[test]
fn latin1_ascii_invalid_utf8_and_kshow_are_silent() {
    let plain = type3("Plain", "", "");
    for text in [
        "(caf\\351) show",
        "(cafe) show",
        "(\\303) show",
        "(\\303\\251\\251) show",
        "{pop pop} (caf\u{e9}) kshow",
    ] {
        let report = findings(&format!("{plain}{text}"));
        assert!(report.fonts.is_empty(), "{text}: {report:?}");
    }
    // A dict that is not a Type 3 font (FontType 1 here has no CharStrings,
    // so it draws nothing, but it is not this check's business).
    let one = type3("One", "", "").replace("/FontType 3", "/FontType 1");
    assert!(findings(&format!("{one}(caf\u{e9}) show")).fonts.is_empty());
}

/// The check adds findings only: the page is the same bytes with it on and
/// off.
#[test]
fn the_check_does_not_change_what_is_drawn() {
    let src = format!(
        "{}(caf\u{e9} a) show 5 20 moveto (\u{1f44d}) show",
        type3("Plain", "", "")
    );
    let render = |check: bool| {
        let mut it = interp();
        // A step limit makes `steps_used` count.
        it.set_limits(Limits::none().with_max_steps(1_000_000))
            .expect("limits");
        it.set_utf8_text_check(check);
        it.run_str(&src).expect("runs");
        (it.gfx().pixmap.data().to_vec(), it.steps_used())
    };
    let (on, on_steps) = render(true);
    let (off, off_steps) = render(false);
    assert!(on == off, "pixels differ");
    assert!(on_steps > 0);
    assert_eq!(on_steps, off_steps);
    // And the first one did find something.
    assert_eq!(findings(&src).fonts.len(), 1);
}

/// The lint: the message names the font and the characters, says the font
/// has no glyph (and does not send the program to `/PSCatUnicode`, which
/// does not help a Type 3 font), and `%lint: allow` silences it.
#[test]
fn lint_names_the_pixel_face_and_what_to_do() {
    let bin = env!("CARGO_BIN_EXE_pscat");
    let src = "(lib/fonts/phosphor.ps) run\n\
               /Phosphor findfont 12 scalefont setfont 10 10 moveto (caf\u{e9}) show showpage";
    let lint = |program: &str| {
        let mut cmd = std::process::Command::new(bin);
        cmd.args(["--lint", "-"])
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped());
        let mut child = cmd.spawn().expect("spawn pscat");
        common::feed_stdin(&mut child, program.as_bytes());
        let out = common::wait_output(child);
        String::from_utf8_lossy(&out.stderr).into_owned()
    };
    let stderr = lint(src);
    assert!(
        stderr.contains("[utf8-in-byte-font] a string holding UTF-8 text (\u{e9} U+00E9) was shown in the font /Phosphor when the program reached line 2"),
        "{stderr}"
    );
    assert!(stderr.contains("Type 3 font"), "{stderr}");
    assert!(stderr.contains("no glyph"), "{stderr}");
    assert!(!stderr.contains("/PSCatUnicode"), "{stderr}");
    let stderr = lint(&format!("%lint: allow utf8-in-byte-font\n{src}"));
    assert!(stderr.contains("lint: clean"), "{stderr}");
}
