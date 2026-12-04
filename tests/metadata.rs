//! Provenance metadata (#1071): a PNG, SVG or PDF pscat wrote says which
//! pscat made it, by default and with no timestamp or user name; `--meta`
//! adds entries and `--no-meta` writes none. The pixels never change.

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use tiny_skia::Pixmap;

mod common;
use common::CommandDeadline as _;

const BIN: &str = env!("CARGO_BIN_EXE_pscat");
const SOFTWARE: &str = concat!("pscat ", env!("CARGO_PKG_VERSION"));
const ALGORITHMIC: &str = "http://cv.iptc.org/newscodes/digitalsourcetype/algorithmicMedia";
const CARD: &str = "%!PS\n0.2 0.5 0.8 setrgbcolor 10 10 60 40 rectfill showpage\n";

fn pscat(args: &[&str]) -> (bool, String) {
    let out = Command::new(BIN)
        .args(args)
        .current_dir(env!("CARGO_MANIFEST_DIR"))
        .stdin(Stdio::null())
        .output_deadline()
        .expect("spawn pscat");
    (
        out.status.success(),
        String::from_utf8_lossy(&out.stderr).into_owned(),
    )
}

fn source(dir: &Path) -> PathBuf {
    let path = dir.join("card.ps");
    std::fs::write(&path, CARD).expect("write source");
    path
}

fn read(path: &Path) -> Vec<u8> {
    std::fs::read(path).unwrap_or_else(|e| panic!("read {}: {e}", path.display()))
}

fn has(haystack: &[u8], needle: &str) -> bool {
    haystack
        .windows(needle.len())
        .any(|w| w == needle.as_bytes())
}

/// Every `tEXt` and `iTXt` chunk as `(type, data)`, with each CRC checked.
fn png_text_chunks(png: &[u8]) -> Vec<(String, Vec<u8>)> {
    let mut out = Vec::new();
    let mut at = 8;
    while at < png.len() {
        let len = u32::from_be_bytes(png[at..at + 4].try_into().unwrap()) as usize;
        let kind = &png[at + 4..at + 8];
        let data = &png[at + 8..at + 8 + len];
        let mut crc = flate2::Crc::new();
        crc.update(kind);
        crc.update(data);
        let want = u32::from_be_bytes(png[at + 8 + len..at + 12 + len].try_into().unwrap());
        assert_eq!(crc.sum(), want, "CRC of {}", String::from_utf8_lossy(kind));
        if kind == b"tEXt" || kind == b"iTXt" {
            out.push((String::from_utf8(kind.to_vec()).unwrap(), data.to_vec()));
        }
        at += 12 + len;
    }
    out
}

/// The text of an `iTXt` chunk's data under the XMP keyword.
fn xmp_of(data: &[u8]) -> String {
    let rest = data
        .strip_prefix(b"XML:com.adobe.xmp\0\0\0\0\0".as_slice())
        .expect("the XMP keyword, uncompressed, no language tag");
    String::from_utf8(rest.to_vec()).expect("UTF-8")
}

fn run(dir: &Path, name: &str, extra: &[&str]) -> (PathBuf, PathBuf, PathBuf) {
    let png = dir.join(format!("{name}.png"));
    let svg = dir.join(format!("{name}.svg"));
    let pdf = dir.join(format!("{name}.pdf"));
    let mut args = vec![
        "--headless",
        "--page",
        "100x60",
        "--png",
        png.to_str().unwrap(),
        "--svg",
        svg.to_str().unwrap(),
        "--pdf",
        pdf.to_str().unwrap(),
    ];
    args.extend_from_slice(extra);
    let card = source(dir);
    args.push(card.to_str().unwrap());
    let (ok, err) = pscat(&args);
    assert!(ok, "{err}");
    (png, svg, pdf)
}

#[test]
fn every_format_says_which_pscat_by_default() {
    let dir = common::scratch_dir("meta-default");
    let (png, svg, pdf) = run(&dir, "a", &[]);
    let png = read(&png);
    let text = png_text_chunks(&png);
    assert_eq!(text.len(), 2);
    assert_eq!(text[0].0, "tEXt");
    assert_eq!(text[0].1, format!("Software\0{SOFTWARE}").into_bytes());
    // The XMP packet (#1708): who made it, and that an algorithm did.
    assert_eq!(text[1].0, "iTXt");
    let xmp = xmp_of(&text[1].1);
    assert!(xmp.contains(&format!("<xmp:CreatorTool>{SOFTWARE}</xmp:CreatorTool>")));
    assert!(xmp.contains(&format!(
        "<Iptc4xmpExt:DigitalSourceType>{ALGORITHMIC}</Iptc4xmpExt:DigitalSourceType>"
    )));
    // pHYs first, then the text, before the pixels.
    assert_eq!(
        common::png_chunk_types(&png),
        ["IHDR", "pHYs", "tEXt", "iTXt", "IDAT", "IEND"]
    );
    let svg = String::from_utf8(read(&svg)).unwrap();
    assert!(svg.starts_with("<svg "), "{svg}");
    assert!(svg.contains(&format!("<!-- Generator: {SOFTWARE} -->")));
    assert!(svg.contains(&format!(
        "<pscat:entry key=\"Software\">{SOFTWARE}</pscat:entry>"
    )));
    assert!(svg.contains(&format!("<xmp:CreatorTool>{SOFTWARE}</xmp:CreatorTool>")));
    assert!(svg.contains(ALGORITHMIC));
    let pdf = String::from_utf8_lossy(&read(&pdf)).into_owned();
    assert!(pdf.contains(&format!("/Producer ({SOFTWARE})")), "{pdf}");
    // Nothing that varies from run to run, or names a person or machine.
    for token in ["CreationDate", "ModDate", "Creation Time", "/Author"] {
        assert!(!pdf.contains(token) && !svg.contains(token), "{token}");
    }
}

#[test]
fn the_same_program_gives_the_same_bytes_twice() {
    let dir = common::scratch_dir("meta-determinism");
    let (p1, s1, d1) = run(&dir, "one", &["--meta", "Model=m"]);
    let (p2, s2, d2) = run(&dir, "two", &["--meta", "Model=m"]);
    assert_eq!(read(&p1), read(&p2));
    assert_eq!(read(&s1), read(&s2));
    assert_eq!(read(&d1), read(&d2));
}

#[test]
fn meta_adds_entries_escaped_for_each_format() {
    let dir = common::scratch_dir("meta-entries");
    let model = "caf\u{e9} \u{1f408} <&> \"q\" (p)\\";
    let (png, svg, pdf) = run(
        &dir,
        "a",
        &[
            "--meta",
            "Generator=Claude Code",
            "--meta",
            &format!("Model={model}"),
            "--meta",
            "Note=a=b",
        ],
    );
    let text = png_text_chunks(&read(&png));
    assert_eq!(text.len(), 5);
    assert_eq!(text[0].0, "tEXt");
    assert!(text[1].1.starts_with(b"XML:com.adobe.xmp\0"));
    for (i, (key, value)) in [
        ("Generator", "Claude Code"),
        ("Model", model),
        ("Note", "a=b"),
    ]
    .iter()
    .enumerate()
    {
        assert_eq!(text[i + 2].0, "iTXt");
        // keyword, NUL, flag, method, empty language + NUL, empty
        // translated keyword + NUL, then the text as UTF-8.
        assert_eq!(
            text[i + 2].1,
            [key.as_bytes(), &[0u8; 5], value.as_bytes()].concat()
        );
    }
    let svg = String::from_utf8(read(&svg)).unwrap();
    assert!(svg.contains("<pscat:entry key=\"Generator\">Claude Code</pscat:entry>"));
    assert!(svg.contains("café \u{1f408} &lt;&amp;&gt; \"q\" (p)\\</pscat:entry>"));
    assert!(svg.contains(">a=b<"));
    let pdf = read(&pdf);
    let pdf = String::from_utf8_lossy(&pdf);
    assert!(pdf.contains("/Generator (Claude Code)"), "{pdf}");
    // Non-ASCII is UTF-16BE; the parentheses and backslash are in it as data.
    assert!(
        pdf.contains("/Model <FEFF00630061006600E90020D83DDC08"),
        "{pdf}"
    );
    assert!(pdf.contains("/Note (a=b)"));
    assert!(pdf.contains(&format!("/Producer ({SOFTWARE})")));
}

#[test]
fn no_meta_writes_nothing_and_changes_no_pixel() {
    let dir = common::scratch_dir("meta-none");
    let (png, svg, pdf) = run(&dir, "bare", &["--no-meta"]);
    let (png_d, _, _) = run(&dir, "dflt", &[]);
    let bare = read(&png);
    assert_eq!(
        common::png_chunk_types(&bare),
        ["IHDR", "pHYs", "IDAT", "IEND"]
    );
    let svg = String::from_utf8(read(&svg)).unwrap();
    assert!(
        !svg.contains("pscat") && !svg.contains("<metadata") && !svg.contains("xmp"),
        "{svg}"
    );
    let pdf = String::from_utf8_lossy(&read(&pdf)).into_owned();
    assert!(
        !pdf.contains("pscat") && !pdf.contains("/Producer"),
        "{pdf}"
    );
    assert!(pdf.contains("<< >>"));
    // The file differs by exactly the two text chunks (the `Software` text
    // and the XMP packet); the pixels are the same.
    let dflt = read(&png_d);
    let added: usize = png_text_chunks(&dflt)
        .iter()
        .map(|(_, d)| 12 + d.len())
        .sum();
    assert_eq!(dflt.len(), bare.len() + added);
    assert_eq!(png_text_chunks(&dflt).len(), 2);
    assert_eq!(
        Pixmap::decode_png(&dflt).unwrap().data(),
        Pixmap::decode_png(&bare).unwrap().data()
    );
}

#[test]
fn a_host_key_replaces_the_default_for_its_format() {
    let dir = common::scratch_dir("meta-override");
    let (png, svg, pdf) = run(
        &dir,
        "a",
        &["--meta", "Software=mine", "--meta", "Producer=other"],
    );
    let text = png_text_chunks(&read(&png));
    assert!(text.iter().all(|(k, _)| k == "iTXt"), "no default tEXt");
    assert!(text.iter().any(|(_, d)| d.starts_with(b"Software\0")));
    // The XMP packet follows the host's tool name.
    let xmp = text
        .iter()
        .find(|(_, d)| d.starts_with(b"XML:com.adobe.xmp\0"))
        .expect("the XMP packet");
    assert!(xmp_of(&xmp.1).contains("<xmp:CreatorTool>mine</xmp:CreatorTool>"));
    let svg = String::from_utf8(read(&svg)).unwrap();
    assert!(svg.contains("key=\"Software\">mine<"));
    assert!(!svg.contains(&format!("key=\"Software\">{SOFTWARE}<")));
    let pdf = String::from_utf8_lossy(&read(&pdf)).into_owned();
    assert!(
        pdf.contains("/Producer (other)") && !pdf.contains(SOFTWARE),
        "{pdf}"
    );
}

#[test]
fn meta_wins_over_a_pdfmark_and_a_dsc_title() {
    let dir = common::scratch_dir("meta-docinfo");
    let ps = dir.join("t.ps");
    std::fs::write(
        &ps,
        "%!PS-Adobe-3.0\n%%Title: DSC Title\n%%EndComments\n\
         [ /Title (Mark Title) /Subject (S) /DOCINFO pdfmark showpage\n",
    )
    .unwrap();
    let pdf = dir.join("t.pdf");
    let (ok, err) = pscat(&[
        "--headless",
        "--pdf",
        pdf.to_str().unwrap(),
        "--meta",
        "Title=Mine",
        ps.to_str().unwrap(),
    ]);
    assert!(ok, "{err}");
    let pdf = String::from_utf8_lossy(&read(&pdf)).into_owned();
    assert!(
        pdf.contains("/Title (Mine)") && !pdf.contains("Mark Title"),
        "{pdf}"
    );
    assert!(pdf.contains("/Subject (S)"));
    // With --no-meta only pscat's own entry goes; the document's stay.
    let pdf2 = dir.join("u.pdf");
    let (ok, err) = pscat(&[
        "--headless",
        "--pdf",
        pdf2.to_str().unwrap(),
        "--no-meta",
        ps.to_str().unwrap(),
    ]);
    assert!(ok, "{err}");
    let pdf2 = String::from_utf8_lossy(&read(&pdf2)).into_owned();
    assert!(
        pdf2.contains("/Title (Mark Title)") && !pdf2.contains("/Producer"),
        "{pdf2}"
    );
}

#[test]
fn bad_flags_are_usage_errors() {
    let dir = common::scratch_dir("meta-bad");
    let card = source(&dir);
    let card = card.to_str().unwrap();
    let png = dir.join("x.png");
    let png = png.to_str().unwrap();
    for (args, want) in [
        (vec!["--meta", "novalue"], "expected KEY=VALUE"),
        (vec!["--meta", "=v"], "invalid metadata key"),
        (vec!["--meta", "k=a\u{1b}b"], "invalid metadata value"),
        (vec!["--meta", "k=v", "--no-meta"], "contradict"),
    ] {
        let mut all = vec!["--headless", "--png", png];
        all.extend(args);
        all.push(card);
        let (ok, err) = pscat(&all);
        assert!(!ok && err.contains(want), "{all:?}: {err}");
    }
    let (ok, err) = pscat(&["--headless", "--png", png, card, "--meta"]);
    assert!(!ok && err.contains("missing KEY=VALUE"), "{err}");
    let (ok, err) = pscat(&["--headless", "--meta", "k=v", card]);
    assert!(!ok && err.contains("need --png, --svg or --pdf"), "{err}");
}

#[test]
fn the_sweep_and_contact_sheet_files_carry_it_too() {
    let dir = common::scratch_dir("meta-sweep");
    let card = source(&dir);
    let frames = dir.join("f.png");
    let sheet = dir.join("sheet.png");
    let (ok, err) = pscat(&[
        "--headless",
        "--sweep-seed",
        "1:2",
        "--png",
        frames.to_str().unwrap(),
        "--contact-sheet",
        sheet.to_str().unwrap(),
        "--meta",
        "Model=m",
        card.to_str().unwrap(),
    ]);
    assert!(ok, "{err}");
    for path in [dir.join("f-001.png"), dir.join("f-002.png"), sheet] {
        let text = png_text_chunks(&read(&path));
        assert_eq!(text.len(), 3, "{}", path.display());
        assert!(has(&text[2].1, "Model"));
    }
}

#[test]
fn subcommands_take_the_flags() {
    let dir = common::scratch_dir("meta-subcmd");
    let out = dir.join("c.png");
    let (ok, err) = pscat(&[
        "chalk",
        "-o",
        out.to_str().unwrap(),
        "--meta",
        "Model=m",
        "x^2",
    ]);
    assert!(ok, "{err}");
    let text = png_text_chunks(&read(&out));
    assert_eq!(text.len(), 3);
    let out = dir.join("c2.png");
    let (ok, err) = pscat(&["chalk", "-o", out.to_str().unwrap(), "--no-meta", "x^2"]);
    assert!(ok, "{err}");
    assert!(png_text_chunks(&read(&out)).is_empty());
    let card = source(&dir);
    let out = dir.join("s.png");
    let (ok, err) = pscat(&[
        "sheet",
        "-o",
        out.to_str().unwrap(),
        "--meta",
        "Model=m",
        card.to_str().unwrap(),
    ]);
    assert!(ok, "{err}");
    assert_eq!(png_text_chunks(&read(&out)).len(), 3);
}

#[test]
fn the_library_sets_it_on_the_interpreter_and_the_page() {
    let mut interp = pscat::Interp::with_page(40, 30).expect("page");
    interp.enable_svg();
    interp.enable_pdf();
    let mut meta = pscat::Metadata::default();
    meta.set("Model", "m1").unwrap();
    // After the recorders exist, and after the program has run: it still applies.
    interp.run_str("0 0 10 10 rectfill showpage").unwrap();
    interp.set_metadata(meta.clone());
    assert!(interp.svg_pages().unwrap()[0].contains("key=\"Model\">m1<"));
    let pdf = interp.pdf_document().unwrap();
    assert!(has(&pdf, "/Model (m1)") && has(&pdf, &format!("/Producer ({SOFTWARE})")));
    let png = interp.pages()[0].to_png_with(interp.metadata()).unwrap();
    assert_eq!(png_text_chunks(&png).len(), 3);
    // A plain `to_png` is the default.
    assert_eq!(
        png_text_chunks(&interp.pages()[0].to_png().unwrap()).len(),
        2
    );
    interp.set_metadata(pscat::Metadata::none());
    assert!(!interp.svg_pages().unwrap()[0].contains("pscat"));
    assert!(!has(&interp.pdf_document().unwrap(), "/Producer"));
}

#[test]
fn handwrite_and_banded_renders_take_the_flags() {
    let dir = common::scratch_dir("meta-hand-bands");
    let out = dir.join("h.png");
    let (ok, err) = pscat(&[
        "handwrite",
        "-o",
        out.to_str().unwrap(),
        "--no-meta",
        "hello",
    ]);
    assert!(ok, "{err}");
    assert!(png_text_chunks(&read(&out)).is_empty());
    let out = dir.join("h2.png");
    let (ok, err) = pscat(&[
        "handwrite",
        "-o",
        out.to_str().unwrap(),
        "--meta",
        "Model=m",
        "hello",
    ]);
    assert!(ok, "{err}");
    assert_eq!(png_text_chunks(&read(&out)).len(), 3);
    let card = source(&dir);
    let out = dir.join("b.png");
    let (ok, err) = pscat(&[
        "--headless",
        "--bands",
        "2",
        "--png",
        out.to_str().unwrap(),
        "--meta",
        "Model=m",
        card.to_str().unwrap(),
    ]);
    assert!(ok, "{err}");
    assert_eq!(png_text_chunks(&read(&out)).len(), 3);
}

/// #1708: `--meta` can replace the whole packet or set just the source type.
#[test]
fn a_host_packet_or_source_type_replaces_the_default_packet() {
    let dir = common::scratch_dir("meta-xmp-override");
    let (png, svg, _) = run(&dir, "own", &["--meta", "XML:com.adobe.xmp=<mine/>"]);
    let text = png_text_chunks(&read(&png));
    assert_eq!(text.len(), 2, "the default tEXt and the host's packet");
    assert_eq!(xmp_of(&text[1].1), "<mine/>");
    let svg = String::from_utf8(read(&svg)).unwrap();
    assert!(!svg.contains("CreatorTool"), "{svg}");

    let kind =
        "http://cv.iptc.org/newscodes/digitalsourcetype/compositeWithTrainedAlgorithmicMedia";
    let (png, svg, _) = run(
        &dir,
        "kind",
        &["--meta", &format!("DigitalSourceType={kind}")],
    );
    let text = png_text_chunks(&read(&png));
    let xmp = xmp_of(&text[1].1);
    assert!(
        xmp.contains(&format!(">{kind}<")) && !xmp.contains(ALGORITHMIC),
        "{xmp}"
    );
    let svg = String::from_utf8(read(&svg)).unwrap();
    assert!(svg.contains(&format!(">{kind}</Iptc4xmpExt:DigitalSourceType>")));
}

/// #1708: the packet is well-formed XMP an independent reader accepts, and
/// Apple's ImageIO keeps `CreatorTool` through a PNG to JPEG conversion.
#[cfg(target_os = "macos")]
#[test]
fn the_creator_tool_survives_a_sips_jpeg_conversion() {
    let dir = common::scratch_dir("meta-xmp-sips");
    let (png, _, _) = run(&dir, "a", &[]);
    let jpg = dir.join("a.jpg");
    let out = Command::new("sips")
        .args(["-s", "format", "jpeg", "-s", "formatOptions", "75"])
        .arg(&png)
        .arg("--out")
        .arg(&jpg)
        .output();
    let Ok(out) = out else {
        eprintln!("SKIPPED (sips not found): the_creator_tool_survives_a_sips_jpeg_conversion");
        return;
    };
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let jpg = read(&jpg);
    // ImageIO re-writes the packet (it turns the elements into attributes),
    // so look for the name and its value close together, not an exact form.
    let at = jpg
        .windows(11)
        .position(|w| w == b"CreatorTool")
        .expect("CreatorTool survived the conversion");
    assert!(has(&jpg[at..(at + 40).min(jpg.len())], SOFTWARE));
    assert!(has(&jpg, ALGORITHMIC));
}
