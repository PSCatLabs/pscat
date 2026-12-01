//! The DOS EPS binary header (#1572): a file that starts `C5 D0 D3 C6` runs its
//! PostScript section alone, at every entry point (the CLI, the library and the
//! `run` operator), and a header that is cut short or lies about its section is
//! a clear error, never a panic and never run as PostScript.

use std::process::{Command, Stdio};

use pscat::dos_eps::{HEADER_LEN, MAGIC};
use pscat::limits::Limits;
use pscat::{Interp, PsError};

mod common;
use common::CommandDeadline as _;

/// A page-size box of 100 x 60 and a green square filling it.
const PS: &[u8] = b"%!PS-Adobe-3.0 EPSF-3.0\n%%BoundingBox: 0 0 100 60\n%%EndComments\n\
    /marker 7 def\n0 1 0 setrgbcolor 0 0 100 60 rectfill\nshowpage\n";

/// A DOS EPS file: the header, `preview` bytes of stand-in TIFF, the PostScript
/// section, then `tail` bytes (a WMF, say). The header's PostScript fields are
/// `(ps_offset, ps_length)`, the real ones when `fields` is `None`.
fn dos_eps(preview: &[u8], ps: &[u8], tail: &[u8], fields: Option<(u32, u32)>) -> Vec<u8> {
    let (offset, length) = fields.unwrap_or(((HEADER_LEN + preview.len()) as u32, ps.len() as u32));
    let mut f = MAGIC.to_vec();
    f.extend_from_slice(&offset.to_le_bytes());
    f.extend_from_slice(&length.to_le_bytes());
    f.extend_from_slice(&[0; 16]);
    f.extend_from_slice(&[0xFF, 0xFF]);
    f.extend_from_slice(preview);
    f.extend_from_slice(ps);
    f.extend_from_slice(tail);
    f
}

/// A valid file with a preview before the PostScript and one after it. The
/// preview holds PostScript-looking text, so running the whole file would draw
/// something else.
fn good() -> Vec<u8> {
    dos_eps(
        b"II*\0 1 0 0 setrgbcolor 0 0 100 60 rectfill",
        PS,
        b"\x01\x00\x09\x00 trailing WMF",
        None,
    )
}

fn assert_ran_the_section(it: &mut Interp) {
    // The section's `/marker 7 def` ran; the program ended normally.
    it.run_str("marker 7 eq not { 1 0 div } if")
        .expect("the PostScript section ran");
}

#[test]
fn the_library_runs_only_the_postscript_section() {
    let mut it = Interp::new();
    it.run_source(&good()).expect("runs");
    assert_ran_the_section(&mut it);
    // The same bytes through `begin_source`/`step_n`, as a window or Wasm host does.
    let mut it = Interp::new();
    it.begin_source(&good());
    while it.step_n(1000).expect("steps") {}
    assert_ran_the_section(&mut it);
}

#[test]
fn a_bad_header_is_a_syntax_error_from_every_library_entry() {
    let cases: Vec<(&str, Vec<u8>, &str)> = vec![
        ("truncated", good()[..20].to_vec(), "truncated"),
        ("just the magic", MAGIC.to_vec(), "truncated"),
        (
            "length past the end",
            dos_eps(b"", PS, b"", Some((30, 100_000))),
            "which ends at 100030 but the file is",
        ),
        (
            "offset past the end",
            dos_eps(b"", PS, b"", Some((100_000, 10))),
            "at offset 100000",
        ),
        (
            "offset and length that wrap a u32",
            dos_eps(b"", PS, b"", Some((u32::MAX, u32::MAX))),
            "which ends at 8589934590",
        ),
        (
            "offset inside the header",
            dos_eps(b"", PS, b"", Some((4, 10))),
            "inside the 30-byte header",
        ),
        (
            "empty section",
            dos_eps(b"", PS, b"", Some((30, 0))),
            "empty PostScript section",
        ),
    ];
    for (what, bytes, wanted) in cases {
        let mut it = Interp::new();
        let err = it.run_source(&bytes).unwrap_err();
        let PsError::Syntax(msg) = &err else {
            panic!("{what}: {err:?}")
        };
        assert!(
            msg.contains("DOS EPS header") && msg.contains(wanted),
            "{what}: {msg}"
        );
        assert!(it.error_report(&err).contains("DOS EPS header"), "{what}");
        // Nothing of the header ran as PostScript, and the interpreter is still usable.
        assert!(it.run_str("1 2 add pop").is_ok(), "{what}");

        // Stepped, as a window or a Wasm host drives it.
        let mut it = Interp::new();
        it.begin_source(&bytes);
        let err = loop {
            match it.step_n(1000) {
                Ok(true) => {}
                Ok(false) => panic!("{what}: ran to the end"),
                Err(e) => break e,
            }
        };
        assert!(
            matches!(err, PsError::Syntax(ref m) if m.contains("DOS EPS header")),
            "{what}"
        );
    }
}

#[test]
fn a_bad_header_is_reported_under_limits_too() {
    let mut it = Interp::new();
    it.set_limits(Limits::none().with_max_steps(10_000))
        .unwrap();
    let err = it.run_source(&good()[..12]).unwrap_err();
    assert!(matches!(err, PsError::Syntax(_)), "{err:?}");
}

#[test]
fn the_run_operator_strips_the_header_and_file_does_not() {
    let mut it = Interp::new();
    it.add_virtual_file("good.eps", &good()).unwrap();
    it.run_str("(good.eps) run").expect("run strips the header");
    assert_ran_the_section(&mut it);
    // `file` reads the bytes as they are: the first is the magic's 0xC5.
    it.run_str("(good.eps) (r) file read pop 197 eq not { 1 0 div } if")
        .expect("raw bytes");
    // A lying header makes `run` fail, and `stopped` catches it.
    let bad = dos_eps(b"", PS, b"", Some((30, 100_000)));
    it.add_virtual_file("bad.eps", &bad).unwrap();
    let err = it.run_str("(bad.eps) run").unwrap_err();
    assert!(
        matches!(err, PsError::Syntax(ref m) if m.contains("DOS EPS header")),
        "{err:?}"
    );
    it.run_str("{ (bad.eps) run } stopped not { 1 0 div } if clear")
        .expect("catchable");
}

#[test]
fn trimming_a_large_section_in_run_is_charged() {
    // 3 MiB of comment, so reading it (a step per KiB) and cutting the
    // section out (a step per KiB) are each about 3000 steps.
    let mut ps = b"%!PS\n%".to_vec();
    ps.extend(std::iter::repeat_n(b'x', 3 << 20));
    ps.extend_from_slice(b"\n/ok true def\n");
    let file = dos_eps(&[7; 64], &ps, b"", None);
    let steps = |max: u64| {
        let mut it = Interp::new();
        it.add_virtual_file("big.eps", &file).unwrap();
        it.set_limits(Limits::none().with_max_steps(max)).unwrap();
        let r = it.run_str("(big.eps) run ok { }");
        (r, it.steps_used())
    };
    let (r, used) = steps(1_000_000);
    r.expect("under a generous cap it runs");
    assert!(
        used >= 2 * 3000,
        "read and trim are both charged, used {used}"
    );
    // A cap between one charge and two stops the trim.
    let (r, _) = steps(4500);
    assert_eq!(r, Err(PsError::StepsExceeded), "{r:?}");
}

fn pscat_in(args: &[&str], stdin: Option<&[u8]>) -> (bool, String, Vec<u8>) {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_pscat"));
    cmd.args(args).current_dir(env!("CARGO_MANIFEST_DIR"));
    let out = match stdin {
        Some(bytes) => cmd.output_with_input(bytes),
        None => cmd.stdin(Stdio::null()).output_deadline(),
    }
    .expect("spawn pscat");
    (
        out.status.success(),
        String::from_utf8_lossy(&out.stderr).into_owned(),
        out.stdout,
    )
}

/// Render `bytes` (a file on disk, or stdin with `-`) to a PNG: the result of
/// `pscat --png`, with the page.
fn render(tag: &str, bytes: &[u8], stdin: bool) -> (bool, String, Option<tiny_skia::Pixmap>) {
    let dir = common::scratch_dir(tag);
    let png = dir.join("out.png");
    let png_s = png.to_str().unwrap().to_string();
    let (ok, err, _) = if stdin {
        pscat_in(&["--png", &png_s, "-"], Some(bytes))
    } else {
        let file = dir.join("in.eps");
        std::fs::write(&file, bytes).unwrap();
        pscat_in(&["--png", &png_s, file.to_str().unwrap()], None)
    };
    let page = std::fs::read(&png)
        .ok()
        .and_then(|b| tiny_skia::Pixmap::decode_png(&b).ok());
    let _ = std::fs::remove_dir_all(dir);
    (ok, err, page)
}

fn assert_green_100x60(page: &tiny_skia::Pixmap) {
    // The page is the section's bounding box, so the header's preview (or the
    // 30 header bytes) did not take part in choosing it, and the red square in
    // the preview text did not draw.
    assert_eq!((page.width(), page.height()), (100, 60));
    let p = page.pixel(50, 30).unwrap();
    assert_eq!((p.red(), p.green(), p.blue()), (0, 255, 0));
}

#[test]
fn the_cli_renders_a_dos_eps_file_and_stdin() {
    for stdin in [false, true] {
        let (ok, err, page) = render("dos-eps-ok", &good(), stdin);
        assert!(ok, "stdin={stdin}: {err}");
        assert_green_100x60(&page.expect("a page"));
    }
}

#[test]
fn the_cli_refuses_a_bad_header_with_a_message() {
    let bad = [
        good()[..25].to_vec(),
        dos_eps(b"", PS, b"", Some((30, 100_000))),
        dos_eps(b"", PS, b"", Some((u32::MAX, u32::MAX))),
    ];
    for bytes in bad {
        for stdin in [false, true] {
            let (ok, err, page) = render("dos-eps-bad", &bytes, stdin);
            assert!(!ok, "stdin={stdin}: should fail");
            assert!(page.is_none(), "no page is written");
            assert!(err.contains("DOS EPS header"), "{err}");
            assert!(!err.contains("panicked"), "{err}");
            assert!(err.starts_with("pscat: "), "{err}");
        }
    }
}

#[test]
fn the_comment_scanners_read_the_section() {
    let file = dos_eps(b"%%BoundingBox: 0 0 1 1\n", PS, b"", None);
    let b = pscat::bbox::page_box(&file, false).unwrap().expect("a box");
    assert_eq!((b.width, b.height), (100, 60));
    assert!(pscat::bbox::is_epsf(&file));
    let titled = dos_eps(b"%%Title: preview\n", b"%!PS\n%%Title: real\n", b"", None);
    assert_eq!(
        pscat::pdf::scan_document_info(&titled).0.as_deref(),
        Some("real")
    );
    // `check_syntax` checks the section, and a bad header is its first error.
    assert_eq!(pscat::syntax::check_syntax(&good()).unwrap().tokens, 13);
    let e = pscat::syntax::check_syntax(&good()[..12]).unwrap_err();
    assert!(e.message.contains("truncated"), "{e}");
}
