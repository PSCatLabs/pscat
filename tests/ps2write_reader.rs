//! The PDF reader a Ghostscript `ps2write` file carries (#1697). `ps2write`
//! (`pdf2ps`) turns a PDF into PostScript by embedding a PDF reader written in
//! PostScript, and that reader builds a stream reader out of a procedure
//! (`MakeStreamReader`: `... ]cvx 0 () /SubFileDecode filter`) for an embedded
//! TrueType font's `sfnts`, a function's program and an image's data. pscat
//! stopped at the first `filter` with `typecheck`.
//!
//! The file is made here, with `gs`, from a PostScript page that sets text in
//! Liberation Sans (which the repo ships, under the SIL Open Font License) and
//! paints an image, and rendered by pscat and by gs: the same ink where the
//! text and the image are. Nothing is checked in: the reader is Ghostscript's
//! own PostScript (AGPL), so a `ps2write` file is not vendored (the corpus
//! sweep's licence rule, `notes/1280-corpus-sweep.md`); a test that makes one
//! runs the producer's real prolog, whichever `gs` is installed.
//!
//! Skipped when `gs` is missing, as every Ghostscript test is
//! (`common::gs_available`).

mod common;

use std::path::Path;
use std::process::Command;
use std::time::Duration;

use common::CommandDeadline as _;
use tiny_skia::Pixmap;

fn within(what: &str) -> Duration {
    let _ = what;
    common::scale_budget(Duration::from_secs(120))
}

/// Run `gs` on `args`; the panic names `what` and shows gs's stderr when it
/// fails.
fn gs(what: &str, args: &[&std::ffi::OsStr]) {
    let out = Command::new("gs")
        .args(["-q", "-dNOPAUSE", "-dBATCH", "-dNOSAFER"])
        .args(args)
        .output_within(within(what))
        .unwrap_or_else(|e| panic!("{what}: {e}"));
    assert!(
        out.status.success(),
        "{what}: gs failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
}

/// How many pixels of `png` are dark (any channel under 128) in rows `from` to
/// `to` (exclusive).
fn ink(png: &Path, from: u32, to: u32) -> usize {
    let pm = Pixmap::decode_png(&std::fs::read(png).expect("png")).expect("decode");
    let mut n = 0;
    for y in from..to.min(pm.height()) {
        for x in 0..pm.width() {
            let p = pm.pixel(x, y).expect("pixel");
            if p.red().min(p.green()).min(p.blue()) < 128 {
                n += 1;
            }
        }
    }
    n
}

#[test]
fn a_ps2write_file_with_an_embedded_font_and_an_image_renders() {
    if !common::gs_available() {
        return;
    }
    let dir = common::scratch_dir("ps2write-reader");
    let fonts = Path::new(env!("CARGO_MANIFEST_DIR")).join("fonts");
    let src = dir.join("page.ps");
    // Text in an embedded TrueType font, and a 16 x 16 gray gradient image.
    let mut gradient = String::new();
    for i in 0..256u32 {
        gradient.push_str(&format!("{:02x}", (i * 7 + i / 16 * 3) % 256));
    }
    std::fs::write(
        &src,
        format!(
            "%!PS\n/LiberationSans-Bold findfont 30 scalefont setfont 72 700 moveto \
             (ps2write reads a stream) show\n/LiberationSans-Bold findfont 20 scalefont \
             setfont 72 640 moveto (Second line of text) show\ngsave 72 300 translate \
             200 200 scale 16 16 8 [16 0 0 16 0 0] <{gradient}> image grestore\nshowpage\n"
        ),
    )
    .unwrap();
    let pdf = dir.join("page.pdf");
    let ps2 = dir.join("page_ps2write.ps");
    gs(
        "pdfwrite",
        &[
            "-sDEVICE=pdfwrite".as_ref(),
            "-dEmbedAllFonts=true".as_ref(),
            "-dSubsetFonts=true".as_ref(),
            format!("-sFONTPATH={}", fonts.display()).as_ref(),
            format!("-sOutputFile={}", pdf.display()).as_ref(),
            src.as_os_str(),
        ],
    );
    gs(
        "ps2write",
        &[
            "-sDEVICE=ps2write".as_ref(),
            format!("-sOutputFile={}", ps2.display()).as_ref(),
            pdf.as_os_str(),
        ],
    );
    // The file is run inside a wrapper that counts the filters made over a
    // procedure (an executable array among the operands `filter` was given,
    // wherever the name puts the source), and prints the count at the end.
    // A `ps2write` file whose reader never builds one would prove nothing.
    let wrapped = dir.join("wrapped.ps");
    let mut program = b"%!PS\n\
        userdict /ProcFilters 0 put\n\
        /OrigFilter systemdict /filter get def\n\
        /Chk { dup xcheck exch type /arraytype eq and \
          { userdict /ProcFilters userdict /ProcFilters get 1 add put } if } def\n\
        userdict /filter { count 2 ge { 1 index Chk } if count 3 ge { 2 index Chk } if \
          count 4 ge { 3 index Chk } if OrigFilter } put\n"
        .to_vec();
    program.extend_from_slice(&std::fs::read(&ps2).unwrap());
    program.extend_from_slice(b"\n(PROC_FILTERS ) print userdict /ProcFilters get = flush\n");
    std::fs::write(&wrapped, &program).unwrap();

    let ours = dir.join("ours.png");
    let run = Command::new(env!("CARGO_BIN_EXE_pscat"))
        .args(["--max-time", "60", "--png"])
        .arg(&ours)
        .arg(&wrapped)
        .output_within(within("pscat"))
        .expect("run pscat");
    let log = String::from_utf8_lossy(&run.stderr);
    assert!(
        run.status.success() && !log.contains("%%[ Error"),
        "pscat stopped on the ps2write file: {log}"
    );
    let out = String::from_utf8_lossy(&run.stdout);
    let made: u32 = out
        .lines()
        .find_map(|l| l.strip_prefix("PROC_FILTERS "))
        .and_then(|n| n.trim().parse().ok())
        .unwrap_or_else(|| panic!("the wrapper printed no count: {out}"));
    if made == 0 {
        // This gs's ps2write made no stream reader from a procedure for the
        // page (it embedded the font another way): nothing to prove here.
        let _ = std::io::Write::write_all(
            &mut std::io::stderr(),
            b"SKIPPED (this ps2write built no procedure source): ps2write_reader\n",
        );
        return;
    }
    let theirs = dir.join("theirs.png");
    gs(
        "render",
        &[
            "-sDEVICE=png16m".as_ref(),
            "-r72".as_ref(),
            "-sPAPERSIZE=letter".as_ref(),
            "-dGraphicsAlphaBits=4".as_ref(),
            "-dTextAlphaBits=4".as_ref(),
            format!("-sOutputFile={}", theirs.display()).as_ref(),
            ps2.as_os_str(),
        ],
    );
    // Text near the top of the page (y 700 and 640 from the bottom of 792),
    // the image in the middle (y 300 to 500 from the bottom).
    for (what, from, to) in [("text", 40, 160), ("image", 290, 500)] {
        let (a, b) = (ink(&ours, from, to), ink(&theirs, from, to));
        assert!(
            b > 200 && a * 10 >= b * 8 && a * 8 <= b * 10,
            "the {what} differs: pscat has {a} dark pixels, gs {b}"
        );
    }
    let _ = std::fs::remove_dir_all(&dir);
}
