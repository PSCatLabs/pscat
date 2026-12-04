//! `ImageType 4`, colour-key masking (#765). `/MaskColor` is `n` values (a pixel whose every
//! component equals its value is left unpainted) or `2n` values (`min max` ranges, inclusive),
//! compared with the RAW sample, before Decode, in every colour space an image can have. What
//! Ghostscript 10.07.1 does is in `notes/765-imagetype3-interleave-imagetype4-colour-key.md`.

use pscat::{Interp, Limits, PsError};

mod common;

/// The page behind the image, which a keyed pixel leaves showing.
const BG: (u8, u8, u8) = (255, 0, 255);

fn page() -> Interp {
    Interp::with_page(100, 100).expect("test page")
}

fn run(src: &str) -> Interp {
    let mut it = page();
    it.run_str(src)
        .unwrap_or_else(|e| panic!("run failed: {}\n{src}", it.error_report(&e)));
    it
}

fn pixel(it: &Interp, x: u32, y: u32) -> (u8, u8, u8) {
    let p = it.gfx().pixmap.pixel(x, y).expect("pixel in bounds");
    (p.red(), p.green(), p.blue())
}

/// The pixel at the middle of cell `i` of a `w`-cell row drawn 80 wide at x = 10, y = 40..60.
fn cell(it: &Interp, i: u32, w: u32) -> (u8, u8, u8) {
    pixel(it, 10 + 80 * (2 * i + 1) / (2 * w), 50)
}

/// A `w` x 1 image in the current space, 80 x 20 at (10, 40), over a magenta page.
fn row(space: &str, bits: u32, w: u32, decode: &str, data: &str, key: &str, extra: &str) -> String {
    format!(
        "1 0 1 setrgbcolor 0 0 100 100 rectfill 10 40 translate 80 20 scale {space} setcolorspace
         << /ImageType 4 /Width {w} /Height 1 /BitsPerComponent {bits} /Decode {decode}
            /ImageMatrix [{w} 0 0 -1 0 1] /DataSource {data} /MaskColor {key} {extra} >> image"
    )
}

fn gray(v: u8) -> (u8, u8, u8) {
    (v, v, v)
}

#[test]
fn an_exact_key_leaves_its_pixels_unpainted() {
    let it = run(&row(
        "/DeviceGray",
        8,
        3,
        "[0 1]",
        "<40 80 c0>",
        "[128]",
        "",
    ));
    assert_eq!(cell(&it, 0, 3), gray(0x40));
    assert_eq!(cell(&it, 1, 3), BG, "the key pixel shows the page");
    assert_eq!(cell(&it, 2, 3), gray(0xc0));
}

#[test]
fn a_range_is_inclusive_and_a_reversed_one_matches_nothing() {
    let key = |k: &str| run(&row("/DeviceGray", 8, 3, "[0 1]", "<40 80 c0>", k, ""));
    let it = key("[64 128]");
    assert_eq!(
        (cell(&it, 0, 3), cell(&it, 1, 3), cell(&it, 2, 3)),
        (BG, BG, gray(0xc0))
    );
    let it = key("[65 127]");
    assert_eq!(
        cell(&it, 0, 3),
        gray(0x40),
        "65..127 holds neither 64 nor 128"
    );
    assert_eq!(cell(&it, 1, 3), gray(0x80));
    // min above max holds no value.
    let it = key("[200 10]");
    assert_eq!(
        (cell(&it, 0, 3), cell(&it, 1, 3), cell(&it, 2, 3)),
        (gray(0x40), gray(0x80), gray(0xc0))
    );
    // A one-component space takes `[128 128]` as the exact key too.
    let it = key("[128 128]");
    assert_eq!(cell(&it, 1, 3), BG);
    assert_eq!(cell(&it, 0, 3), gray(0x40));
}

#[test]
fn every_component_must_be_in_its_range() {
    // Red, green, blue and white cells; the key is red = any of 200..255, green and blue 0..10.
    let data = "<ff0000 00ff00 0000ff ffffff ff0a0a ff0b00>";
    let it = run(&row(
        "/DeviceRGB",
        8,
        6,
        "[0 1 0 1 0 1]",
        data,
        "[200 255 0 10 0 10]",
        "",
    ));
    assert_eq!(cell(&it, 0, 6), BG);
    assert_eq!(cell(&it, 1, 6), (0, 255, 0));
    assert_eq!(cell(&it, 2, 6), (0, 0, 255));
    assert_eq!(cell(&it, 3, 6), (255, 255, 255));
    assert_eq!(cell(&it, 4, 6), BG, "10 is in 0..10");
    assert_eq!(cell(&it, 5, 6), (255, 11, 0), "11 is not");
    // `n` values: all three components equal.
    let it = run(&row(
        "/DeviceRGB",
        8,
        6,
        "[0 1 0 1 0 1]",
        data,
        "[0 255 0]",
        "",
    ));
    assert_eq!(cell(&it, 1, 6), BG);
    assert_eq!(cell(&it, 0, 6), (255, 0, 0));
}

#[test]
fn the_key_is_the_raw_sample_not_the_decoded_one() {
    // Decode [1 0] paints 0x40 as 0xbf; the key 128 still finds the cell holding 0x80.
    let it = run(&row(
        "/DeviceGray",
        8,
        3,
        "[1 0]",
        "<40 80 c0>",
        "[128]",
        "",
    ));
    assert_eq!(cell(&it, 0, 3), gray(0xbf));
    assert_eq!(cell(&it, 1, 3), BG);
    assert_eq!(cell(&it, 2, 3), gray(0x3f));
    // And 0xbf is not a key for the cell that paints as 0xbf.
    let it = run(&row(
        "/DeviceGray",
        8,
        3,
        "[1 0]",
        "<40 80 c0>",
        "[191]",
        "",
    ));
    assert_eq!(cell(&it, 0, 3), gray(0xbf));
}

#[test]
fn every_sample_depth_keys_its_own_range() {
    // 1 bit: a0 is 1 0 1; key [1] clears the 1s (cells 0 and 2) and leaves the 0.
    let it = run(&row("/DeviceGray", 1, 3, "[0 1]", "<a0>", "[1]", ""));
    assert_eq!(
        (cell(&it, 0, 3), cell(&it, 1, 3), cell(&it, 2, 3)),
        (BG, gray(0), BG)
    );
    // 2 bits: 6c is 1 2 3, painted 0x55, 0xaa, 0xff.
    let it = run(&row("/DeviceGray", 2, 3, "[0 1]", "<6c>", "[2]", ""));
    assert_eq!(
        (cell(&it, 0, 3), cell(&it, 1, 3), cell(&it, 2, 3)),
        (gray(0x55), BG, gray(0xff))
    );
    // 4 bits: 48c0 is 4 8 c, and 15 is the greatest key.
    let it = run(&row("/DeviceGray", 4, 3, "[0 1]", "<48c0>", "[8]", ""));
    assert_eq!(
        (cell(&it, 0, 3), cell(&it, 1, 3), cell(&it, 2, 3)),
        (gray(0x44), BG, gray(0xcc))
    );
    let it = run(&row("/DeviceGray", 4, 3, "[0 1]", "<0f80>", "[15]", ""));
    assert_eq!(
        (cell(&it, 0, 3), cell(&it, 1, 3), cell(&it, 2, 3)),
        (gray(0), BG, gray(0x88))
    );
    // 12 bits: the key is a 12-bit value (2048 = 0x800), not an 8-bit one.
    let it = run(&row(
        "/DeviceGray",
        12,
        3,
        "[0 1]",
        "<100800fff>",
        "[2048]",
        "",
    ));
    assert_eq!(
        (cell(&it, 0, 3), cell(&it, 1, 3), cell(&it, 2, 3)),
        (gray(16), BG, gray(255))
    );
    let it = run(&row(
        "/DeviceGray",
        12,
        3,
        "[0 1]",
        "<100800fff>",
        "[2048 4095]",
        "",
    ));
    assert_eq!(
        (cell(&it, 0, 3), cell(&it, 1, 3), cell(&it, 2, 3)),
        (gray(16), BG, BG)
    );
}

#[test]
fn indexed_images_key_the_index() {
    let space = "[/Indexed /DeviceRGB 3 <ff0000 00ff00 0000ff ffff00>]";
    let it = run(&row(space, 8, 4, "[0 255]", "<00 01 02 03>", "[1 2]", ""));
    assert_eq!(cell(&it, 0, 4), (255, 0, 0));
    assert_eq!(cell(&it, 1, 4), BG);
    assert_eq!(cell(&it, 2, 4), BG);
    assert_eq!(cell(&it, 3, 4), (255, 255, 0));
    // Under a Decode that reverses the table the key still names the stored index.
    let it = run(&row(space, 8, 4, "[3 0]", "<00 01 02 03>", "[1]", ""));
    assert_eq!(cell(&it, 0, 4), (255, 255, 0));
    assert_eq!(cell(&it, 1, 4), BG);
    // A key past `hival` is allowed (4-bit samples reach 15, the table 3), and keys nothing here.
    let it = run(&row(space, 4, 2, "[0 15]", "<01>", "[9]", ""));
    assert_eq!(
        (cell(&it, 0, 2), cell(&it, 1, 2)),
        ((255, 0, 0), (0, 255, 0))
    );
}

#[test]
fn other_spaces_key_their_components() {
    // Separation (one component), DeviceN (two), CIE (three), CMYK (four).
    let sep = "[/Separation /Spot /DeviceRGB {dup 1 exch sub exch 0.5 mul 0.2}]";
    let it = run(&row(sep, 8, 3, "[0 1]", "<00 80 ff>", "[128]", ""));
    assert_ne!(cell(&it, 0, 3), BG);
    assert_eq!(cell(&it, 1, 3), BG);
    assert_ne!(cell(&it, 2, 3), BG);
    let devn = "[/DeviceN [/A /B] /DeviceRGB {0 exch}]";
    let it = run(&row(
        devn,
        8,
        3,
        "[0 1 0 1]",
        "<ff00 00ff 8080>",
        "[255 0]",
        "",
    ));
    assert_eq!(cell(&it, 0, 3), BG);
    assert_ne!(cell(&it, 1, 3), BG);
    assert_ne!(cell(&it, 2, 3), BG);
    let it = run(&row(
        devn,
        8,
        3,
        "[0 1 0 1]",
        "<ff00 00ff 8080>",
        "[0 255 0 255]",
        "",
    ));
    assert_eq!(
        (cell(&it, 0, 3), cell(&it, 1, 3), cell(&it, 2, 3)),
        (BG, BG, BG),
        "2n values: every cell is in both components' full ranges"
    );
    // The second component's range stops at 100: only the first cell (0x00) stays keyed.
    let it = run(&row(
        devn,
        8,
        3,
        "[0 1 0 1]",
        "<ff00 00ff 8080>",
        "[0 255 0 100]",
        "",
    ));
    assert_eq!(cell(&it, 0, 3), BG);
    assert_ne!(cell(&it, 1, 3), BG, "0xff is past 100");
    assert_ne!(cell(&it, 2, 3), BG, "0x80 is past 100");
    let cie = "[/CIEBasedABC << /RangeABC [0 1 0 1 0 1] /WhitePoint [0.95 1 1.09] >>]";
    let it = run(&row(
        cie,
        8,
        3,
        "[0 1 0 1 0 1]",
        "<ff0000 00ff00 0000ff>",
        "[0 255 0]",
        "",
    ));
    assert_ne!(cell(&it, 0, 3), BG);
    assert_eq!(cell(&it, 1, 3), BG);
    assert_ne!(cell(&it, 2, 3), BG);
    let it = run(&row(
        "/DeviceCMYK",
        8,
        3,
        "[0 1 0 1 0 1 0 1]",
        // Cyan, yellow, black: the yellow cell is the key (a magenta one would paint as the page).
        "<ff000000 0000ff00 000000ff>",
        "[0 0 0 0 255 255 0 0]",
        "",
    ));
    assert_ne!(cell(&it, 0, 3), BG);
    assert_eq!(cell(&it, 1, 3), BG);
    assert_ne!(cell(&it, 2, 3), BG);
}

#[test]
fn separate_data_sources_key_by_component() {
    let it = run(&row(
        "/DeviceRGB",
        8,
        3,
        "[0 1 0 1 0 1]",
        "[<ff 00 00> <00 ff 00> <00 00 ff>]",
        "[0 255 0]",
        "/MultipleDataSources true",
    ));
    // Cells are (ff,00,00), (00,ff,00), (00,00,ff): the second is the key.
    assert_eq!(cell(&it, 0, 3), (255, 0, 0));
    assert_eq!(cell(&it, 1, 3), BG);
    assert_eq!(cell(&it, 2, 3), (0, 0, 255));
}

#[test]
fn procedure_and_file_sources_key_too() {
    let from_proc = run(&row(
        "/DeviceGray",
        8,
        3,
        "[0 1]",
        "{ /done where { pop () } { /done true def <40 80 c0> } ifelse }",
        "[128]",
        "",
    ));
    assert_eq!(cell(&from_proc, 1, 3), BG);
    assert_eq!(cell(&from_proc, 2, 3), gray(0xc0));
    let inline = run(&format!(
        "{}\n40 80 c0>\n",
        row(
            "/DeviceGray",
            8,
            3,
            "[0 1]",
            "currentfile /ASCIIHexDecode filter",
            "[128]",
            ""
        )
    ));
    assert_eq!(cell(&inline, 1, 3), BG);
    assert_eq!(cell(&inline, 0, 3), gray(0x40));
}

#[test]
fn a_cell_the_data_never_reached_reads_zero() {
    // Two of four cells arrive. The others have samples 0, so 0 is the key for them: under key [0]
    // they are unpainted, under key [255] they are painted black.
    let short = |key: &str| run(&row("/DeviceGray", 8, 4, "[0 1]", "<ff 80>", key, ""));
    let it = short("[255]");
    assert_eq!((cell(&it, 0, 4), cell(&it, 1, 4)), (BG, gray(0x80)));
    assert_eq!((cell(&it, 2, 4), cell(&it, 3, 4)), (gray(0), gray(0)));
    let it = short("[0]");
    assert_eq!((cell(&it, 0, 4), cell(&it, 1, 4)), (gray(255), gray(0x80)));
    assert_eq!((cell(&it, 2, 4), cell(&it, 3, 4)), (BG, BG));
    // No data at all.
    let it = run(&row("/DeviceGray", 8, 4, "[0 1]", "<>", "[0 0]", ""));
    assert_eq!(cell(&it, 0, 4), BG);
    let it = run(&row("/DeviceGray", 8, 4, "[0 1]", "<>", "[1 1]", ""));
    assert_eq!(cell(&it, 0, 4), gray(0));
}

#[test]
fn two_dimensions_and_other_geometry() {
    // 3 x 2 cells, drawn 60 x 60 at (20, 20); the key is the middle cell of each row.
    let it = run(
        "1 0 1 setrgbcolor 0 0 100 100 rectfill 20 20 translate 60 60 scale /DeviceGray setcolorspace
         << /ImageType 4 /Width 3 /Height 2 /BitsPerComponent 8 /Decode [0 1]
            /ImageMatrix [3 0 0 -2 0 2] /DataSource <10 80 30  40 80 60> /MaskColor [128] >> image",
    );
    // Cell (x, y) centre: x = 20 + 60 * (2x + 1) / 6, y (from the top) = 20 + 60 * (2y + 1) / 4.
    for (xi, yi, want) in [
        (0u32, 0u32, Some(0x10)),
        (1, 0, None),
        (2, 0, Some(0x30)),
        (0, 1, Some(0x40)),
        (1, 1, None),
        (2, 1, Some(0x60)),
    ] {
        let got = pixel(&it, 20 + 10 * (2 * xi + 1), 20 + 15 * (2 * yi + 1));
        assert_eq!(got, want.map_or(BG, gray), "cell ({xi}, {yi})");
    }
    // Rotated: the keyed middle cell shows the page at the centre of the picture.
    let it = run(
        "1 0 1 setrgbcolor 0 0 100 100 rectfill 50 50 translate 45 rotate -20 -20 translate 40 40 scale /DeviceGray setcolorspace
         << /ImageType 4 /Width 3 /Height 3 /BitsPerComponent 8 /Decode [0 1]
            /ImageMatrix [3 0 0 -3 0 3] /DataSource <10 20 30 40 80 60 70 80 90> /MaskColor [128] >> image",
    );
    assert_eq!(pixel(&it, 50, 50), BG, "the centre cell is the key");
    assert_ne!(pixel(&it, 50, 34), BG, "an unkeyed neighbour is painted");
    // Everything keyed paints nothing, and a zero-size image is no trouble.
    let it = run(&row(
        "/DeviceGray",
        8,
        3,
        "[0 1]",
        "<80 80 80>",
        "[128]",
        "",
    ));
    assert_eq!(
        (cell(&it, 0, 3), cell(&it, 1, 3), cell(&it, 2, 3)),
        (BG, BG, BG)
    );
    run(
        "/DeviceGray setcolorspace << /ImageType 4 /Width 0 /Height 0 /BitsPerComponent 8 /Decode [0 1] /ImageMatrix [1 0 0 1 0 0] /DataSource <> /MaskColor [0] >> image",
    );
}

#[test]
fn smoothing_is_not_applied() {
    // gs does not interpolate an ImageType 4 image: the nearest sample, at any scale.
    let plain = run(&row(
        "/DeviceGray",
        8,
        3,
        "[0 1]",
        "<00 80 ff>",
        "[255]",
        "",
    ));
    let smooth = run(&row(
        "/DeviceGray",
        8,
        3,
        "[0 1]",
        "<00 80 ff>",
        "[255]",
        "/Interpolate true",
    ));
    assert!(plain.gfx().pixmap.data() == smooth.gfx().pixmap.data());
}

#[test]
fn an_imagetype_1_dictionary_ignores_maskcolor() {
    let src = row("/DeviceGray", 8, 3, "[0 1]", "<40 80 c0>", "[128]", "")
        .replace("/ImageType 4", "/ImageType 1");
    let it = run(&src);
    assert_eq!(cell(&it, 1, 3), gray(0x80), "the key is not read");
    // Not even its errors.
    run(&src.replace("[128]", "(x)"));
}

fn run_err(src: &str) -> PsError {
    let mut it = page();
    it.run_str(src).expect_err("the image is refused")
}

#[test]
fn what_gs_refuses_is_refused() {
    let key = |k: &str| row("/DeviceGray", 8, 3, "[0 1]", "<40 80 c0>", k, "");
    let rc = PsError::Rangecheck;
    // The wrong number of values: gray takes 1 or 2.
    for bad in ["[]", "[1 2 3]", "[0 1 2 3]"] {
        assert_eq!(run_err(&key(bad)), rc, "{bad}");
    }
    // A value past the depth, a negative one, a fraction.
    for bad in ["[256]", "[-1]", "[0 256]", "[128.5]"] {
        assert_eq!(run_err(&key(bad)), rc, "{bad}");
    }
    // Not an array, or not numbers.
    assert_eq!(run_err(&key("(x)")), PsError::Typecheck);
    assert_eq!(run_err(&key("/n")), PsError::Typecheck);
    assert_eq!(run_err(&key("[/a]")), PsError::Typecheck);
    assert_eq!(run_err(&key("1")), PsError::Typecheck);
    // Missing: gs says rangecheck.
    assert_eq!(
        run_err(&key("[1]").replace("/MaskColor [1]", "")),
        rc,
        "no /MaskColor"
    );
    // A real with no fraction is a whole number; a procedure is an array of them.
    run(&key("[128.0]"));
    let it = run(&key("{128}"));
    assert_eq!(cell(&it, 1, 3), BG);
    // RGB takes 3 or 6, CMYK 4 or 8.
    for n in [1, 2, 4, 5, 7] {
        let k = format!("[{}]", "0 ".repeat(n));
        assert_eq!(
            run_err(&row(
                "/DeviceRGB",
                8,
                1,
                "[0 1 0 1 0 1]",
                "<000000>",
                &k,
                ""
            )),
            rc,
            "{n} values for RGB"
        );
    }
    assert_eq!(
        run_err(&row(
            "/DeviceCMYK",
            8,
            1,
            "[0 1 0 1 0 1 0 1]",
            "<00000000>",
            "[0 0 0]",
            ""
        )),
        rc
    );
    // 16-bit samples: gs refuses them for ImageType 4.
    assert_eq!(
        run_err(&row("/DeviceGray", 16, 1, "[0 1]", "<0080>", "[128]", "")),
        rc
    );
    // The key is bounded by the depth: 1 bit holds 0 and 1.
    assert_eq!(
        run_err(&row("/DeviceGray", 1, 1, "[0 1]", "<80>", "[2]", "")),
        rc
    );
}

#[test]
fn nulldevice_reads_the_data_and_paints_nothing() {
    let mut it = page();
    it.run_str(
        "/calls 0 def nulldevice /DeviceGray setcolorspace
         << /ImageType 4 /Width 2 /Height 1 /BitsPerComponent 8 /Decode [0 1]
            /ImageMatrix [2 0 0 -1 0 1] /MaskColor [0]
            /DataSource { /calls calls 1 add store calls 1 eq { <ff 00> } { () } ifelse } >> image
         calls 1 eq",
    )
    .expect("runs");
    assert_eq!(it.pop().expect("result").repr(), "true");
}

#[test]
fn the_key_applies_under_alpha() {
    // A keyed cell leaves the page; a painted one blends under `setalpha`.
    let it = run(
        "1 0 1 setrgbcolor 0 0 100 100 rectfill 0.5 setalpha 0 setgray 10 40 translate 80 20 scale
         /DeviceGray setcolorspace
         << /ImageType 4 /Width 2 /Height 1 /BitsPerComponent 8 /Decode [0 1]
            /ImageMatrix [2 0 0 -1 0 1] /DataSource <00 ff> /MaskColor [255] >> image",
    );
    assert_eq!(cell(&it, 1, 2), BG);
    let left = cell(&it, 0, 2);
    assert_ne!(left, BG, "the painted cell blends {left:?}");
}

// ---- backends and gs ---------------------------------------------------------------------

const BACKEND: &str = "0.9 0.9 0.6 setrgbcolor 0 0 100 100 rectfill 10 10 translate 80 80 scale
    /DeviceRGB setcolorspace
    << /ImageType 4 /Width 3 /Height 3 /BitsPerComponent 8 /Decode [0 1 0 1 0 1]
       /ImageMatrix [3 0 0 -3 0 3]
       /DataSource <ff0000 00ff00 0000ff ffff00 00ffff ff00ff 000000 808080 ffffff>
       /MaskColor [0 0 255 255 0 0] >> image";

#[test]
fn svg_and_pdf_carry_the_transparent_cells() {
    let mut it = page();
    it.gfx_mut().enable_svg();
    it.gfx_mut().enable_pdf();
    it.run_str(BACKEND).expect("runs");
    // The key is red 0, green 255, blue 0: the one green cell.
    let svg = &it.gfx().svg_pages().expect("svg")[0];
    assert_eq!(svg.matches("<image ").count(), 1, "{svg}");
    let pdf = it.gfx().pdf_document().expect("pdf");
    let text = String::from_utf8_lossy(&pdf);
    assert!(text.contains("/SMask "), "the PDF image has an alpha plane");
    // The same picture with a key no cell matches paints every cell: the three outputs differ.
    let mut open = page();
    open.gfx_mut().enable_svg();
    open.gfx_mut().enable_pdf();
    open.run_str(&BACKEND.replace("[0 0 255 255 0 0]", "[1 1 1 1 1 1]"))
        .expect("runs");
    assert!(
        open.gfx().pixmap.data() != it.gfx().pixmap.data(),
        "the canvas shows the key"
    );
    assert!(
        open.gfx().svg_pages().expect("svg")[0] != *svg,
        "the SVG shows the key"
    );
    assert!(
        open.gfx().pdf_document().expect("pdf") != pdf,
        "the PDF shows the key"
    );
    if !common::gs_available() {
        return;
    }
    // gs's raster of our PDF shows the page through the keyed cells, as the canvas does.
    use common::CommandDeadline;
    let dir = common::scratch_dir("pscat-it4-pdf");
    let (pdf_path, png_path) = (dir.join("t.pdf"), dir.join("t.png"));
    std::fs::write(&pdf_path, &pdf).expect("write pdf");
    let status = std::process::Command::new("gs")
        .args([
            "-q",
            "-dNOPAUSE",
            "-dBATCH",
            "-sDEVICE=png16m",
            "-g100x100",
            "-r72",
        ])
        .arg(format!("-o{}", png_path.display()))
        .arg(&pdf_path)
        .stdin(std::process::Stdio::null())
        .status_deadline()
        .expect("run gs");
    assert!(status.success(), "gs rejected our PDF");
    let theirs =
        tiny_skia::Pixmap::decode_png(&std::fs::read(&png_path).expect("png")).expect("decode");
    let _ = std::fs::remove_dir_all(&dir);
    let mut bad = 0;
    for y in 0..100 {
        for x in 0..100 {
            let (a, b) = (
                it.gfx().pixmap.pixel(x, y).expect("px"),
                theirs.pixel(x, y).expect("px"),
            );
            let d = |p: u8, q: u8| i32::from(p).abs_diff(i32::from(q));
            if d(a.red(), b.red()) + d(a.green(), b.green()) + d(a.blue(), b.blue()) > 60 {
                bad += 1;
            }
        }
    }
    assert!(
        bad < 40,
        "{bad} pixels differ between the canvas and gs's PDF render"
    );
}

/// Pixels of `program` on a 100 x 100 page from gs (`ppmraw`, 72 dpi), top row first.
fn gs_pixels(program: &str) -> Vec<u8> {
    use common::CommandDeadline;
    let dir = common::scratch_dir("pscat-it4-gs");
    let file = dir.join("t.ps");
    std::fs::write(&file, program).expect("write");
    let out = dir.join("t.ppm");
    let status = std::process::Command::new("gs")
        .args([
            "-q",
            "-dNOSAFER",
            "-dBATCH",
            "-dNOPAUSE",
            "-sDEVICE=ppmraw",
            "-r72",
            "-g100x100",
        ])
        .arg(format!("-sOutputFile={}", out.display()))
        .arg(&file)
        .stdin(std::process::Stdio::null())
        .status_deadline()
        .expect("run gs");
    assert!(status.success(), "gs rejected the program");
    let ppm = std::fs::read(&out).expect("gs output");
    let _ = std::fs::remove_dir_all(&dir);
    ppm[ppm.len() - 30000..].to_vec()
}

/// Ghostscript 10.07.1 paints these within 1 level (gray rounding); the tolerance leaves 2 more
/// for CI's gs 10.06.0. CMYK and CIE keep their own colour models, so those are compared by
/// which pixels are painted, not what colour. Only cases with a Decode and full data: gs paints
/// ImageType 4 black without a Decode, and reads stale buffer past short data.
#[test]
fn ghostscript_paints_the_same() {
    if !common::gs_available() {
        return;
    }
    const TOLERANCE: u8 = 3;
    let grid = |space: &str, bits: u32, decode: &str, data: &str, key: &str, extra: &str| {
        format!(
            "1 0 1 setrgbcolor 0 0 100 100 rectfill 10 10 translate 80 80 scale {space} setcolorspace
             << /ImageType 4 /Width 6 /Height 6 /BitsPerComponent {bits} /Decode {decode}
                /ImageMatrix [6 0 0 -6 0 6] /DataSource {data} /MaskColor {key} {extra} >> image"
        )
    };
    let pick = |seed: u64, choices: &[&str], n: usize| -> String {
        let mut x = seed;
        let mut out = String::from("<");
        for _ in 0..n {
            x = x
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            out.push_str(choices[((x >> 33) as usize) % choices.len()]);
        }
        out.push('>');
        out
    };
    let g = ["40", "80", "c0", "90"];
    let rgb = ["ff0000", "00ff00", "0000ff", "ffffff", "ff8000"];
    let idx_space = "[/Indexed /DeviceRGB 3 <ff0000 00ff00 0000ff ffff00>]";
    let cases: Vec<(&str, String, bool)> = vec![
        (
            "gray exact",
            grid("/DeviceGray", 8, "[0 1]", &pick(1, &g, 36), "[128]", ""),
            true,
        ),
        (
            "gray range",
            grid("/DeviceGray", 8, "[0 1]", &pick(2, &g, 36), "[100 200]", ""),
            true,
        ),
        (
            "gray inverted",
            grid("/DeviceGray", 8, "[1 0]", &pick(3, &g, 36), "[128]", ""),
            true,
        ),
        (
            "gray 1 bit",
            grid("/DeviceGray", 1, "[0 1]", "<a5 5a c3 3c f0 0f>", "[1]", ""),
            true,
        ),
        (
            "gray 4 bits",
            grid(
                "/DeviceGray",
                4,
                "[0 1]",
                &pick(4, &["12", "89", "c8", "9c"], 18),
                "[9 12]",
                "",
            ),
            true,
        ),
        (
            "rgb exact",
            grid(
                "/DeviceRGB",
                8,
                "[0 1 0 1 0 1]",
                &pick(5, &rgb, 36),
                "[0 255 0]",
                "",
            ),
            true,
        ),
        (
            "rgb ranges",
            grid(
                "/DeviceRGB",
                8,
                "[0 1 0 1 0 1]",
                &pick(6, &rgb, 36),
                "[200 255 0 255 0 10]",
                "",
            ),
            true,
        ),
        (
            "indexed",
            grid(
                idx_space,
                8,
                "[0 255]",
                &pick(7, &["00", "01", "02", "03"], 36),
                "[1 2]",
                "",
            ),
            true,
        ),
        (
            "separate sources",
            grid(
                "/DeviceRGB",
                8,
                "[0 1 0 1 0 1]",
                &format!(
                    "[{} {} {}]",
                    pick(8, &["00", "ff"], 36),
                    pick(9, &["00", "ff"], 36),
                    pick(10, &["00", "ff"], 36)
                ),
                "[0 255 0]",
                "/MultipleDataSources true",
            ),
            true,
        ),
        (
            "cmyk, painted or not",
            grid(
                "/DeviceCMYK",
                8,
                "[0 1 0 1 0 1 0 1]",
                // No magenta cell: pscat paints it as the magenta page behind the image.
                &pick(11, &["ff000000", "0000ff00", "000000ff", "00000000"], 36),
                "[0 0 255 0]",
                "",
            ),
            false,
        ),
        (
            "cie, painted or not",
            grid(
                "[/CIEBasedABC << /RangeABC [0 1 0 1 0 1] /WhitePoint [0.95 1 1.09] >>]",
                8,
                "[0 1 0 1 0 1]",
                &pick(12, &rgb, 36),
                "[0 255 0]",
                "",
            ),
            false,
        ),
    ];
    for (what, body, exact_colours) in cases {
        let gs = gs_pixels(&format!("%!PS\n{body}\nshowpage\n"));
        let mut it = page();
        it.run_str(&format!("{body}\nshowpage\n"))
            .unwrap_or_else(|e| panic!("{what}: pscat failed: {}", it.error_report(&e)));
        let shown = it.gfx().pages().last().expect("a page");
        let (mut worst, mut bad, mut keyed) = (0u8, 0, 0);
        for y in 0..100u32 {
            for x in 0..100u32 {
                let p = shown.pixel(x, y).expect("pixel");
                let at = ((y * 100 + x) * 3) as usize;
                let theirs = (gs[at], gs[at + 1], gs[at + 2]);
                let ours = (p.red(), p.green(), p.blue());
                // A keyed pixel shows the magenta page in both.
                let is_bg = |c: (u8, u8, u8)| c == BG;
                if is_bg(ours) {
                    keyed += 1;
                }
                if exact_colours {
                    for (a, b) in [(ours.0, theirs.0), (ours.1, theirs.1), (ours.2, theirs.2)] {
                        worst = worst.max(a.abs_diff(b));
                        if a.abs_diff(b) > TOLERANCE {
                            bad += 1;
                        }
                    }
                } else if is_bg(ours) != is_bg(theirs) {
                    bad += 1;
                }
            }
        }
        assert!(
            keyed > 0,
            "{what}: the key cleared nothing, the case proves nothing"
        );
        assert_eq!(
            bad, 0,
            "{what}: {bad} samples differ from gs (worst {worst})"
        );
    }
}

// ---- limits --------------------------------------------------------------------------------

/// A 1024-wide gray image of `rows` rows whose data is one `rows` KiB string.
fn big(rows: usize) -> String {
    format!(
        "/data {size} string def /DeviceGray setcolorspace 100 100 scale \
         << /ImageType 4 /Width 1024 /Height {rows} /BitsPerComponent 8 /Decode [0 1] \
         /ImageMatrix [1024 0 0 -{rows} 0 {rows}] /MaskColor [7] /DataSource data >> image",
        size = rows * 1024
    )
}

#[test]
fn keying_the_cells_is_charged_by_their_number() {
    // 4 MiB of samples is 4096 steps' worth (a step per KiB scanned) in the key alone; the
    // program itself takes a few dozen. Under a limit of 1500 the image stops inside `image`.
    let src = big(4096);
    let mut it = page();
    it.set_limits(Limits::none().with_max_steps(1500))
        .expect("limits");
    assert_eq!(it.run_str(&src), Err(PsError::StepsExceeded));
    let mut it = page();
    it.set_limits(Limits::none().with_max_steps(1_000_000))
        .expect("limits");
    it.run_str(&src).expect("fits a large limit");
    assert!(it.steps_used() >= 4096, "steps_used {}", it.steps_used());
}

// ---- a hostile size ---------------------------------------------------------------------

#[test]
fn a_declared_size_far_past_the_data_is_no_trouble() {
    // Width 2^61 with a few bytes of data: the stencil follows the data, and the recorders'
    // composite, which cannot be that size, is `limitcheck`, not a panic or a wrapped size.
    let src = row("/DeviceGray", 8, 1, "[0 1]", "<20 80>", "[128]", "")
        .replace("/Width 1 ", "/Width 2305843009213693952 ")
        .replace("[1 0 0 -1 0 1]", "[2305843009213693952 0 0 -1 0 1]");
    assert!(src.contains("2305843009213693952 0 0"), "{src}");
    let mut it = page();
    it.run_str(&src).expect("the canvas takes it");
    for (svg, pdf) in [(true, false), (false, true)] {
        let mut it = page();
        if svg {
            it.gfx_mut().enable_svg();
        }
        if pdf {
            it.gfx_mut().enable_pdf();
        }
        let r = it.run_str(&src);
        assert!(r.is_ok() || r == Err(PsError::Limitcheck), "{r:?}");
    }
}
