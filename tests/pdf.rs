//! PDF export — Stage 9 task 2. The strong test rasterizes our PDF
//! *with gs* and block-compares against our own canvas: the document
//! must mean what the raster meant. Skipped without gs, like golden.

use std::process::Command;

mod common;

use common::pdf_text;
use pscat::Interp;
use tiny_skia::Pixmap;

const SIZE: u32 = 500;
const BLOCK: u32 = 10;

fn pdf_and_canvas(src: &[u8]) -> (Vec<u8>, Pixmap) {
    let mut it = Interp::with_page(SIZE, SIZE).expect("page");
    it.gfx_mut().enable_pdf();
    it.run_source(src)
        .unwrap_or_else(|e| panic!("run failed: {}", it.error_report(&e)));
    (
        it.gfx().pdf_document().expect("recording on"),
        it.gfx().pixmap.clone(),
    )
}

#[test]
fn vector_only_page_declares_empty_resources() {
    let (pdf, _) = pdf_and_canvas(b"10 20 30 40 rectfill showpage");
    assert!(String::from_utf8_lossy(&pdf).contains("/Resources << >>"));
}

fn gs_rasterize(pdf: &[u8], name: &str) -> Pixmap {
    let dir = common::scratch_dir("pscat_pdftest");
    let pdf_path = dir.join(format!("pscat_pdftest_{name}.pdf"));
    let png_path = dir.join(format!("pscat_pdftest_{name}.png"));
    std::fs::write(&pdf_path, pdf).expect("write pdf");
    let status = Command::new("gs")
        .args([
            "-q",
            "-dNOPAUSE",
            "-dBATCH",
            "-sDEVICE=png16m",
            "-dGraphicsAlphaBits=4",
            "-dTextAlphaBits=4",
            &format!("-g{SIZE}x{SIZE}"),
            "-r72",
        ])
        .arg(format!("-o{}", png_path.display()))
        .arg(&pdf_path)
        .status()
        .expect("run gs");
    assert!(status.success(), "gs rejected our PDF");
    let data = std::fs::read(&png_path).expect("read gs png");
    let _ = std::fs::remove_file(&pdf_path);
    let _ = std::fs::remove_file(&png_path);
    Pixmap::decode_png(&data).expect("decode png")
}

fn mean_block_diff(a: &Pixmap, b: &Pixmap) -> f64 {
    let down = |pm: &Pixmap| {
        let (w, h) = (pm.width(), pm.height());
        let (bw, bh) = (w / BLOCK, h / BLOCK);
        let mut cells = vec![[0f64; 3]; (bw * bh) as usize];
        let data = pm.data();
        for y in 0..h {
            for x in 0..w {
                let i = ((y * w + x) * 4) as usize;
                let cell = &mut cells[((y / BLOCK) * bw + x / BLOCK) as usize];
                for ch in 0..3 {
                    cell[ch] += f64::from(data[i + ch]);
                }
            }
        }
        let n = f64::from(BLOCK * BLOCK);
        for c in &mut cells {
            for ch in c.iter_mut() {
                *ch /= n;
            }
        }
        cells
    };
    let (da, db) = (down(a), down(b));
    let total: f64 = da
        .iter()
        .zip(&db)
        .map(|(x, y)| (0..3).map(|c| (x[c] - y[c]).abs()).sum::<f64>())
        .sum();
    total / (da.len() * 3) as f64
}

#[test]
fn postcard_pdf_means_what_the_raster_meant() {
    if !common::gs_available() {
        return;
    }
    let src = std::fs::read("examples/postcard.ps").expect("example");
    let (pdf, canvas) = pdf_and_canvas(&src);
    let theirs = gs_rasterize(&pdf, "postcard");
    let mean = mean_block_diff(&canvas, &theirs);
    assert!(mean < 6.0, "gs render of our PDF diverges: mean {mean:.2}");
}

#[test]
fn specimen_text_survives_as_outlines() {
    if !common::gs_available() {
        return;
    }
    let src = std::fs::read("examples/specimen.ps").expect("example");
    let (pdf, canvas) = pdf_and_canvas(&src);
    let theirs = gs_rasterize(&pdf, "specimen");
    let mean = mean_block_diff(&canvas, &theirs);
    assert!(mean < 6.0, "outline text diverges: mean {mean:.2}");
}

#[test]
fn document_structure_is_sane() {
    let (pdf, _) = pdf_and_canvas(
        b"newpath 10 10 moveto 90 10 lineto 50 90 lineto closepath fill showpage
          newpath 20 20 moveto 80 20 lineto 80 80 lineto 20 80 lineto closepath fill showpage",
    );
    let text = pdf_text(&pdf);
    assert!(text.starts_with("%PDF-1.4"));
    assert!(text.contains("/Count 2"), "two pages");
    assert!(text.contains("startxref"));
    assert!(text.ends_with("%%EOF\n"));
}

/// Page content streams are Flate-compressed (issue #244: alpine_lake
/// was 258 MB of plain operators, ~74 MB deflated), and inflate to the
/// `cm` flip followed by the page's operators.
#[test]
fn page_content_is_flate_compressed() {
    let (pdf, _) = pdf_and_canvas(b"1 0 0 setrgbcolor 10 10 50 50 rectfill");
    let raw = String::from_utf8_lossy(&pdf);
    assert!(
        raw.contains("/Length ") && raw.contains("/Filter /FlateDecode >>\nstream\n"),
        "content stream dict declares FlateDecode"
    );
    assert!(
        !raw.contains(" rg "),
        "operators are not stored as plain text"
    );
    let text = pdf_text(&pdf);
    assert!(
        text.contains(&format!("stream\n1 0 0 -1 0 {SIZE} cm\n")),
        "inflated stream starts with the flip: {text}"
    );
    assert!(text.contains("1 0 0 rg"));
}

#[test]
fn images_become_xobjects() {
    let (pdf, _) = pdf_and_canvas(
        b"10 10 translate 80 80 scale
          2 2 8 [2 0 0 -2 0 2] {<00ff ff00>} image",
    );
    let text = pdf_text(&pdf);
    assert!(text.contains("/Subtype /Image"), "XObject present");
    assert!(
        text.contains("/Height 2 /ColorSpace /DeviceRGB /BitsPerComponent 8 /Filter /FlateDecode"),
        "the image dict itself is Flate-compressed"
    );
    assert!(text.contains("/Im0 Do"));
}

/// Regression guard: `stroke`'s PDF recording used to live inside
/// `if self.svg.is_some()`, so a `--pdf`-only export (the common case
/// -- no `--svg`) silently dropped every stroked line. `fill` and
/// `fill_path_direct` never had this bug; `pdf_and_canvas` here
/// deliberately enables *only* PDF recording, matching `--pdf` alone,
/// to catch a regression back to the svg-gated version.
#[test]
fn strokes_appear_in_pdf_only_export() {
    let (pdf, _) = pdf_and_canvas(
        b"0.7 0.7 0.75 setrgbcolor 2 setlinewidth
          newpath 10 50 moveto 90 50 lineto stroke",
    );
    let text = pdf_text(&pdf);
    assert!(text.contains(" S\n") || text.contains(" S\r"), "{text}");
    assert!(
        text.contains("0.7 0.7 0.75 RG"),
        "stroke color recorded: {text}"
    );
}

/// Issue #254: a `pkspray` speck is `moveto` + a zero-length `lineto` +
/// curves. The zero-length segment adds no area, so a fill and a clip
/// leave it out of the PDF; a stroke keeps it because it decides caps
/// and joins (until #1224: now a stroke leaves it out as well, unless it is
/// all there is of its subpath). A `lineto` that actually moves is always kept.
#[test]
fn zero_length_lineto_is_dropped_from_fills_and_clips_but_kept_in_strokes() {
    let speck = b"newpath 100 100 moveto 100 100 lineto
                  100 110 110 120 120 120 curveto closepath";
    let with = |tail: &[u8]| {
        let mut src = speck.to_vec();
        src.extend_from_slice(tail);
        let (pdf, _) = pdf_and_canvas(&src);
        pdf_text(&pdf)
    };
    let fill = with(b" fill");
    assert!(fill.contains(" c h f\n"), "speck still drawn: {fill}");
    assert!(!fill.contains(" l "), "no lineto in a fill: {fill}");
    let clip = with(b" clip newpath 0 0 10 10 rectfill");
    let prelude = clip
        .lines()
        .find(|l| l.contains(" W n "))
        .expect("clip group");
    assert!(prelude.contains(" c h W n "), "clip kept: {clip}");
    assert!(!prelude.contains(" l "), "no lineto in a clip: {clip}");
    // A stroke drops it too (#1224): gs ignores a zero-length segment of a
    // subpath that has length, so the caps follow the curve. Only a lone
    // zero-length subpath keeps its `l`, as a round dot (below).
    let stroke = with(b" 4 setlinewidth 1 setlinecap stroke");
    assert!(!stroke.contains(" l "), "stroke drops its lineto: {stroke}");
    assert!(stroke.contains(" c h S"), "speck still drawn: {stroke}");
    let (pdf, _) =
        pdf_and_canvas(b"newpath 10 10 moveto 10 10 lineto 4 setlinewidth 1 setlinecap stroke");
    assert!(
        pdf_text(&pdf).contains(" l "),
        "a lone dot keeps its lineto"
    );

    let (pdf, _) = pdf_and_canvas(b"newpath 10 10 moveto 50 10 lineto 50 50 lineto fill");
    assert_eq!(
        pdf_text(&pdf).matches(" l ").count(),
        2,
        "real segments stay"
    );
    // after closepath the current point is the subpath start, so a lineto
    // back to the last pre-close point is a real segment and stays
    let (pdf, _) = pdf_and_canvas(
        b"newpath 10 10 moveto 50 10 lineto 50 50 lineto closepath
          50 50 lineto 80 80 lineto fill",
    );
    assert_eq!(pdf_text(&pdf).matches(" l ").count(), 4, "all lines kept");
    // a lone zero-length line (nothing follows it) is left alone too
    let (pdf, _) = pdf_and_canvas(b"newpath 10 10 moveto 10 10 lineto fill");
    assert!(pdf_text(&pdf).contains(" l "));
}

/// Issue #320: path coordinates are written with two decimals, trailing
/// zeros trimmed, never `-0`. Colours, widths and dashes keep three.
#[test]
fn path_coordinates_use_two_decimals_and_other_numbers_keep_three() {
    let (pdf, _) = pdf_and_canvas(
        b"newpath 10.126 20.004 moveto 30.5 20.004 lineto 30.5 40 lineto
          closepath 0.125 setlinewidth 0.123 0.456 0.789 setrgbcolor
          [0.125 0.5] 0.25 setdash stroke",
    );
    let text = pdf_text(&pdf);
    assert!(text.contains("10.13 "), "two-decimal coordinate: {text}");
    assert!(!text.contains("10.126"), "no third decimal: {text}");
    assert!(text.contains(" l "), "{text}");
    assert!(
        text.contains("0.123 0.456 0.789 RG"),
        "colour keeps 3: {text}"
    );
    assert!(text.contains("0.125 w"), "width keeps 3: {text}");
    assert!(text.contains("[0.125 0.5] 0.25 d"), "dash keeps 3: {text}");
    // a tiny negative coordinate must not print as -0
    let (pdf, _) =
        pdf_and_canvas(b"newpath -0.004 500.004 moveto 50 0.001 lineto 50 50 lineto fill");
    let text = pdf_text(&pdf);
    assert!(
        !text.contains("-0 ") && !text.contains("-0."),
        "no -0: {text}"
    );
    // the page is 500 high, so user y 500.004 is device y -0.004 (-> 0)
    assert!(text.contains(" 0 0 m "), "{text}");
}

/// Issue #320: rounding can collapse a short real `l` onto the current
/// point. It is dropped in a stroke too, except as the whole subpath.
#[test]
fn rounding_collapsed_linetos_are_dropped_in_strokes_unless_alone() {
    let stroke = |ps: &[u8]| {
        let (pdf, _) = pdf_and_canvas(ps);
        pdf_text(&pdf)
    };
    // trailing collapsed l after real geometry, square caps
    let t = stroke(b"2 setlinecap 4 setlinewidth newpath 10 10 moveto 50 10 lineto 50.002 10.002 lineto stroke");
    assert_eq!(t.matches(" l ").count(), 1, "{t}");
    // collapsed in the middle
    let t = stroke(
        b"4 setlinewidth newpath 10 10 moveto 50 10 lineto 50.003 10 lineto 50 50 lineto stroke",
    );
    assert_eq!(t.matches(" l ").count(), 2, "{t}");
    // two collapsed in a row from the start: exactly one m + one l left
    let t = stroke(b"1 setlinecap 4 setlinewidth newpath 10 10 moveto 10.002 10 lineto 10.003 10.001 lineto stroke");
    assert_eq!(t.matches(" l ").count(), 1, "{t}");
    assert_eq!(t.matches(" m ").count(), 1, "{t}");
    // closed, collapsed, nothing else: kept as a dot
    let t = stroke(
        b"1 setlinecap 4 setlinewidth newpath 10 10 moveto 10.002 10 lineto closepath stroke",
    );
    assert_eq!(t.matches(" l ").count(), 1, "{t}");
    // a genuine zero-length segment in a stroke was kept (#254) and is
    // dropped since #1224: gs ignores it, so does the stroke
    let t = stroke(b"1 setlinecap 4 setlinewidth newpath 10 10 moveto 50 10 lineto 50 10 lineto 50 50 lineto stroke");
    assert_eq!(t.matches(" l ").count(), 2, "{t}");
    // alone in its subpath it stays, as the dot a round cap draws
    let t = stroke(b"1 setlinecap 4 setlinewidth newpath 10 10 moveto 10 10 lineto stroke");
    assert_eq!(t.matches(" l ").count(), 1, "{t}");
    // fill: a collapsed l before the curve goes, as in #254
    let t =
        stroke(b"newpath 10 10 moveto 10.002 10 lineto 10 20 20 30 30 30 curveto closepath fill");
    assert_eq!(t.matches(" l ").count(), 0, "{t}");
    // closepath resets the current point to the start: a collapsed line
    // back onto the start, after close, is dropped when more follows
    let t = stroke(b"newpath 10 10 moveto 50 10 lineto 50 50 lineto closepath 10.001 10 lineto 80 80 lineto fill");
    assert_eq!(t.matches(" l ").count(), 3, "{t}");
}

// --- shfill becomes a real PDF shading (issue #1028; before it, one flat
// fill in the ramp's average colour) ---

const AXIAL: &[u8] = b"<< /ShadingType 2 /ColorSpace /DeviceRGB /Coords [50 0 450 0]
     /Extend [true true]
     /Function << /FunctionType 2 /Domain [0 1] /C0 [1 0 0] /C1 [0 0 1] /N 1 >> >> shfill";

const RADIAL: &[u8] = b"<< /ShadingType 3 /ColorSpace /DeviceRGB /Coords [220 260 10 250 250 200]
     /Function << /FunctionType 2 /Domain [0 1] /C0 [1 1 0.6] /C1 [0.1 0.2 0.5] /N 1 >> >> shfill";

/// Three legs, the middle one a hard edge (constant red, then constant
/// blue), plus a gamma leg that the stop list samples densely.
const STITCHED: &[u8] = b"<< /ShadingType 2 /ColorSpace /DeviceRGB /Coords [0 0 0 500]
     /Function << /FunctionType 3 /Domain [0 1] /Bounds [0.3 0.6] /Encode [0 1 0 1 0 1]
       /Functions [
         << /FunctionType 2 /Domain [0 1] /C0 [0 0.6 0.2] /C1 [1 0 0] /N 1 >>
         << /FunctionType 2 /Domain [0 1] /C0 [1 0 0] /C1 [1 0 0] /N 1 >>
         << /FunctionType 2 /Domain [0 1] /C0 [0 0 1] /C1 [1 1 1] /N 2.2 >> ] >> >> shfill";

/// The page content streams, inflated.
fn page_content(pdf: &[u8]) -> String {
    let text = pdf_text(pdf);
    text.split("stream\n")
        .skip(1)
        .filter_map(|c| c.split("endstream").next())
        .filter(|b| b.starts_with("1 0 0 -1"))
        .collect()
}

/// A shading written as `sh` on a resource, with no flat-fill remnant.
fn assert_real_shading(pdf: &[u8], shading_type: u8) {
    let text = pdf_text(pdf);
    let content = page_content(pdf);
    assert!(
        text.contains(&format!("/ShadingType {shading_type} ")),
        "{text}"
    );
    assert!(text.contains("/Shading << /Sh0 "), "page resource: {text}");
    assert!(content.contains(" cm /Sh0 sh\n"), "{content}");
    assert!(!content.contains(" rg "), "a flat fill is left: {content}");
    assert_q_balanced(pdf);
}

fn assert_gs_matches(pdf: &[u8], canvas: &Pixmap, name: &str) {
    if !common::gs_available() {
        return;
    }
    let theirs = gs_rasterize(pdf, name);
    let mean = mean_block_diff(canvas, &theirs);
    eprintln!("{name}: mean block diff {mean:.3}");
    assert!(
        mean < 3.0,
        "{name}: gs render of the PDF diverges: mean {mean:.2}"
    );
}

#[test]
fn axial_shfill_is_a_real_pdf_shading() {
    let (pdf, canvas) = pdf_and_canvas(AXIAL);
    assert_real_shading(&pdf, 2);
    let text = pdf_text(&pdf);
    assert!(
        text.contains("/Coords [50 0 450 0] /Extend [true true]"),
        "{text}"
    );
    assert!(
        text.contains("<< /FunctionType 2 /Domain [0 1] /C0 [1 0 0] /C1 [0 0 1] /N 1 >>"),
        "{text}"
    );
    // The user-to-device CTM: y flipped onto the page's own flip `cm`.
    assert!(page_content(&pdf).contains("q 1 0 0 -1 0 500 cm /Sh0 sh\n"));
    assert_gs_matches(&pdf, &canvas, "sh_axial");
}

#[test]
fn radial_shfill_is_a_real_pdf_shading() {
    let (pdf, canvas) = pdf_and_canvas(RADIAL);
    assert_real_shading(&pdf, 3);
    assert!(pdf_text(&pdf).contains("/Coords [220 260 10 250 250 200]"));
    assert_gs_matches(&pdf, &canvas, "sh_radial");
}

#[test]
fn stitched_shfill_keeps_its_legs_and_hard_edge() {
    let (pdf, canvas) = pdf_and_canvas(STITCHED);
    assert_real_shading(&pdf, 2);
    let text = pdf_text(&pdf);
    assert!(
        text.contains("/FunctionType 3 /Domain [0 1] /Functions ["),
        "{text}"
    );
    let bounds = text
        .split("/Bounds [")
        .nth(1)
        .and_then(|r| r.split(']').next())
        .expect("a /Bounds array");
    let bounds: Vec<f64> = bounds
        .split_whitespace()
        .map(|b| b.parse().expect("number"))
        .collect();
    assert!(
        bounds.windows(2).all(|w| w[0] < w[1]),
        "strictly increasing: {bounds:?}"
    );
    assert!(bounds.iter().all(|&b| b > 0.0 && b < 1.0), "{bounds:?}");
    // The red-to-blue jump at 0.6 is a sliver leg straddling the bound, as
    // in the raster's stop list; the constant red leg is one leg.
    assert!(text.contains("/C0 [1 0 0] /C1 [0 0 1] /N 1"), "{text}");
    assert_eq!(text.matches("/C0 [1 0 0] /C1 [1 0 0]").count(), 1, "{text}");
    assert_gs_matches(&pdf, &canvas, "sh_stitched");
}

/// A hard edge at each end of the axis (a zero-width first and last leg,
/// in other colours than their neighbours): the raster pads with the
/// outermost stops' colours, so the PDF function must start red and end
/// blue, not green (a Codex review of #1028 found the end dropped).
#[test]
fn hard_edges_at_the_axis_ends_keep_the_padded_colours() {
    let src = b"<< /ShadingType 2 /ColorSpace /DeviceRGB /Coords [100 0 400 0] /Extend [true true]
       /Function << /FunctionType 3 /Domain [0 1] /Bounds [0 0.99999988 1] /Encode [0 1 0 1 0 1 0 1]
         /Functions [
           << /FunctionType 2 /Domain [0 1] /C0 [1 0 0] /C1 [1 0 0] /N 1 >>
           << /FunctionType 2 /Domain [0 1] /C0 [0 1 0] /C1 [0 1 0] /N 1 >>
           << /FunctionType 2 /Domain [0 1] /C0 [0 1 0] /C1 [0 1 0] /N 1 >>
           << /FunctionType 2 /Domain [0 1] /C0 [0 0 1] /C1 [0 0 1] /N 1 >> ] >> >> shfill";
    let (pdf, canvas) = pdf_and_canvas(src);
    assert_real_shading(&pdf, 2);
    let px = |x: u32| {
        let c = canvas.pixel(x, 250).expect("pixel");
        (c.red(), c.green(), c.blue())
    };
    let text = pdf_text(&pdf);
    let func = text
        .split("/FunctionType 3")
        .nth(1)
        .expect("a stitching function");
    let first_c0 = func.split("/C0 [").nth(1).and_then(|r| r.split(']').next());
    let last_c1 = func
        .rsplit("/C1 [")
        .next()
        .and_then(|r| r.split(']').next());
    let as_rgb = |(r, g, b): (u8, u8, u8)| format!("{} {} {}", r / 255, g / 255, b / 255);
    assert_eq!(first_c0, Some(as_rgb(px(20)).as_str()), "left pad: {func}");
    assert_eq!(last_c1, Some(as_rgb(px(480)).as_str()), "right pad: {func}");
    assert_gs_matches(&pdf, &canvas, "sh_end_edges");
}

/// A Type 1 (function-based) `shfill` is a real `/ShadingType 1` (#1039):
/// the shading's own Domain and Matrix, its function a FunctionType 0
/// table of RGB samples that gs interpolates as the raster evaluates.
#[test]
fn function_based_shfill_is_a_real_pdf_shading() {
    let src = b"<< /ShadingType 1 /ColorSpace /DeviceRGB /Matrix [300 0 0 300 100 100]
       /Function << /FunctionType 0 /Domain [0 1 0 1] /Range [0 1 0 1 0 1] /Size [3 2]
         /BitsPerSample 8 /DataSource <ff0000 00ff00 0000ff 000000 ffffff ff00ff> >> >> shfill";
    let (pdf, canvas) = pdf_and_canvas(src);
    assert_real_shading(&pdf, 1);
    let text = pdf_text(&pdf);
    assert!(
        text.contains("/Domain [0 1 0 1] /Matrix [300 0 0 300 100 100]"),
        "{text}"
    );
    // Size 3 across: 2 x 32 + 1 nodes hold its middle node exactly.
    assert!(
        text.contains("/FunctionType 0 /Domain [0 1 0 1] /Range [0 1 0 1 0 1] /Size [65 65]"),
        "{text}"
    );
    assert_gs_matches(&pdf, &canvas, "sh_function");
}

/// A sampled function with a nondefault `/Encode`: the PDF's table sits on
/// the source table's own nodes, so the narrow white stripe that Encode
/// puts near x = 1/128 survives (Codex round 1 on #1322: a uniform grid
/// over the Domain sampled only black).
#[test]
fn function_based_shfill_keeps_the_nodes_of_a_nondefault_encode() {
    let src = b"<< /ShadingType 1 /ColorSpace /DeviceGray /Matrix [300 0 0 300 100 100]
       /Function << /FunctionType 0 /Domain [0 1 0 1] /Range [0 1] /Size [3 2]
         /Encode [0 128 0 1] /BitsPerSample 8 /DataSource <00ff00 00ff00> >> >> shfill";
    let (pdf, canvas) = pdf_and_canvas(src);
    assert_real_shading(&pdf, 1);
    let text = pdf_text(&pdf);
    // Index 0..2 split 32 ways (65 nodes), the Domain mapped to 0..4096.
    assert!(
        text.contains("/Size [65 65] /Encode [0 4096 0 64]"),
        "{text}"
    );
    assert_gs_matches(&pdf, &canvas, "sh_function_encode");
}

/// Rotated, under a `/BBox` and a clip: the PDF clips to the BBox as the
/// raster cuts it, and gs's render matches.
#[test]
fn function_based_shfill_keeps_bbox_and_clip() {
    let src = b"0.5 setgray 0 0 500 500 rectfill 60 40 400 300 rectclip
       250 250 translate 30 rotate
       << /ShadingType 1 /ColorSpace /DeviceRGB /Domain [-1 1 -1 1] /Matrix [180 0 0 120 0 0]
          /BBox [-200 -60 150 200]
          /Function << /FunctionType 0 /Domain [-1 1 -1 1] /Range [0 1 0 1 0 1] /Size [2 2]
            /BitsPerSample 8 /DataSource <ff0000 00ff00 0000ff ffffff> >> >> shfill";
    let (pdf, canvas) = pdf_and_canvas(src);
    let content = page_content(&pdf);
    assert!(content.contains(" W n "), "the BBox clip: {content}");
    assert!(content.contains(" cm /Sh0 sh\n"), "{content}");
    assert_q_balanced(&pdf);
    assert_gs_matches(&pdf, &canvas, "sh_function_bbox");
}

/// Mesh shadings (#1325) are real mesh streams: triangles a Type 4, a
/// lattice a Type 5, Coons and tensor patches a Type 7, in RGB, and gs's
/// render of each PDF is the raster's.
#[test]
fn mesh_shfills_are_real_pdf_mesh_shadings() {
    let square = "50 50  50 183  50 317  50 450   183 480  317 480  450 450
        450 317  450 183  450 50   317 50  183 50";
    let corners = "1 0 0  0 1 0  0 0 1  1 1 0.5";
    for (src, ty, name) in [
        (
            "<< /ShadingType 4 /ColorSpace /DeviceRGB
                /DataSource [0 50 50 1 0 0  0 450 50 0 1 0  0 250 450 0 0 1  1 450 450 1 1 1] >> shfill"
                .to_string(),
            4,
            "sh_mesh4",
        ),
        (
            "<< /ShadingType 5 /ColorSpace /DeviceGray /VerticesPerRow 3
                /DataSource [50 50 0  250 80 0.5  450 50 1  50 450 1  250 420 0.5  450 450 0] >> shfill"
                .to_string(),
            5,
            "sh_mesh5",
        ),
        (
            format!("<< /ShadingType 6 /ColorSpace /DeviceRGB /DataSource [0 {square} {corners}] >> shfill"),
            7,
            "sh_mesh6",
        ),
        (
            format!(
                "30 rotate 100 -150 translate << /ShadingType 7 /ColorSpace /DeviceRGB
                   /DataSource [0 {square} 150 150  183 300  317 350  300 183 {corners}] >> shfill"
            ),
            7,
            "sh_mesh7",
        ),
    ] {
        let (pdf, canvas) = pdf_and_canvas(src.as_bytes());
        assert_real_shading(&pdf, ty);
        let text = pdf_text(&pdf);
        assert!(text.contains("/BitsPerCoordinate 32 /BitsPerComponent 16"), "{text}");
        assert_gs_matches(&pdf, &canvas, name);
    }
}

/// A mesh with a `/Function` carries `t` per vertex and the function's
/// ramp as a PDF function; under a `/BBox` the PDF clips as the raster cuts.
#[test]
fn mesh_shfill_keeps_its_function_and_bbox() {
    let src = b"0.5 setgray 0 0 500 500 rectfill
       << /ShadingType 4 /ColorSpace /DeviceRGB /BBox [0 0 300 300]
          /DataSource [0 50 50 0  0 450 50 1  0 250 450 0.5]
          /Function << /FunctionType 2 /Domain [0 1] /C0 [1 0 0] /C1 [0 0 1] /N 2 >> >> shfill";
    let (pdf, canvas) = pdf_and_canvas(src);
    let text = pdf_text(&pdf);
    assert!(text.contains("/ShadingType 4 "), "{text}");
    assert!(
        text.contains("/Decode [50 450 50 450 0 1] /Function "),
        "{text}"
    );
    assert_q_balanced(&pdf);
    assert!(page_content(&pdf).contains(" W n "), "the BBox clip");
    assert_gs_matches(&pdf, &canvas, "sh_mesh_function");
}

/// Two coincident circles of one radius: gs paints a disk of the first
/// colour if the start extends, nothing outside (#1040), and so does the
/// raster; written as is, CoreGraphics would paint nothing. The PDF records
/// the disk: a radial from the centre, one colour, extending neither end.
#[test]
fn equal_coincident_circles_export_the_rasters_disk() {
    let src = b"0.5 setgray 0 0 500 500 rectfill
      << /ShadingType 3 /ColorSpace /DeviceRGB /Coords [250 250 150 250 250 150]
         /Extend [true true]
         /Function << /FunctionType 2 /Domain [0 1] /C0 [1 0 0] /C1 [0 0 1] /N 1 >> >> shfill";
    let (pdf, canvas) = pdf_and_canvas(src);
    let px = |x: u32, y: u32| {
        let c = canvas.pixel(x, y).expect("pixel");
        (c.red(), c.green(), c.blue())
    };
    assert_eq!(px(250, 250), (255, 0, 0), "raster: first colour inside");
    assert_eq!(px(20, 20), (128, 128, 128), "raster: nothing outside");
    let text = pdf_text(&pdf);
    assert!(
        text.contains("/Coords [250 250 0 250 250 150] /Extend [false false]"),
        "{text}"
    );
    assert!(
        text.contains("/C0 [1 0 0] /C1 [1 0 0]"),
        "one colour: {text}"
    );
    assert_gs_matches(&pdf, &canvas, "sh_equal_circles");
}

/// The same disk for circles only nearly equal (tiny-skia's tolerance;
/// shrinking by a hair, so the end colour, as gs), and however far the
/// circle is magnified. With the start not extended there is nothing.
#[test]
fn nearly_equal_and_huge_equal_circles_export_the_disk() {
    for (name, src, colour) in [
        (
            "sh_near_equal",
            &b"<< /ShadingType 3 /ColorSpace /DeviceRGB /Coords [250 250 150.00001 250 250 150]
               /Extend [true true]
               /Function << /FunctionType 2 /Domain [0 1] /C0 [1 0 0] /C1 [0 0 1] /N 1 >> >> shfill"[..],
            "0 0 1",
        ),
        (
            "sh_max_equal",
            &b"<< /ShadingType 3 /ColorSpace /DeviceRGB /Coords [0 0 2e38 0 0 2e38]
               /Extend [true true]
               /Function << /FunctionType 2 /Domain [0 1] /C0 [1 0 0] /C1 [0 0 1] /N 1 >> >> shfill"[..],
            "1 0 0",
        ),
        (
            "sh_huge_equal",
            &b"-999800 0 translate
               << /ShadingType 3 /ColorSpace /DeviceRGB /Coords [0 250 1000000 0 250 1000000]
               /Extend [true true]
               /Function << /FunctionType 2 /Domain [0 1] /C0 [1 0 0] /C1 [0 0 1] /N 1 >> >> shfill"[..],
            "1 0 0",
        ),
    ] {
        let (pdf, canvas) = pdf_and_canvas(src);
        let text = pdf_text(&pdf);
        assert!(
            text.contains(&format!("/C0 [{colour}] /C1 [{colour}]")),
            "{name}: {text}"
        );
        assert!(text.contains("/Extend [false false]"), "{name}: {text}");
        assert!(!text.contains("inf") && !text.contains("NaN"), "{name}: {text}");
        assert_gs_matches(&pdf, &canvas, name);
    }
    let (pdf, canvas) = pdf_and_canvas(
        b"<< /ShadingType 3 /ColorSpace /DeviceRGB /Coords [250 250 150 250 250 150]
             /Function << /FunctionType 2 /Domain [0 1] /C0 [1 0 0] /C1 [0 0 1] /N 1 >> >> shfill",
    );
    assert!(
        !pdf_text(&pdf).contains("/ShadingType"),
        "nothing to record"
    );
    assert_eq!(canvas.pixel(250, 250).map(|c| c.red()), Some(255));
    assert_eq!(canvas.pixel(250, 250).map(|c| c.green()), Some(255));
}

/// Coords distinct in f64 but one point in f32 (#1041): gs 10.07.1 paints
/// nothing for them under every `/Extend`, and so do the raster and the PDF
/// (#1028 had recorded tiny-skia's solid last stop). The region on one side
/// of the axis only, as well as across it.
#[test]
fn an_axis_that_collapses_in_f32_paints_nothing() {
    for coords in ["250 0 250.000001 0", "1000 0 1000.00001 0"] {
        for ext in ["false false", "true false", "false true", "true true"] {
            let src = format!(
                "<< /ShadingType 2 /ColorSpace /DeviceRGB /Coords [{coords}] /Extend [{ext}]
                   /Function << /FunctionType 2 /Domain [0 1] /C0 [1 0 0] /C1 [0 0 1] /N 1 >> >> shfill"
            );
            let (pdf, canvas) = pdf_and_canvas(src.as_bytes());
            let c = canvas.pixel(100, 100).expect("pixel");
            assert_eq!(
                (c.red(), c.green(), c.blue()),
                (255, 255, 255),
                "[{coords}] [{ext}]: raster paints nothing"
            );
            let content = page_content(&pdf);
            assert!(
                !content.contains(" rg") && !content.contains(" sh"),
                "[{coords}] [{ext}]: {content}"
            );
            if !common::gs_available() {
                continue;
            }
            // gs on the PostScript itself (it reads it by its header), the
            // reference the raster follows.
            let ps = format!("%!PS\n{src}\nshowpage\n");
            let theirs = gs_rasterize(ps.as_bytes(), "sh_collapsed_axis_ps");
            let g = theirs.pixel(100, 100).expect("gs");
            assert_eq!(
                (g.red(), g.green(), g.blue()),
                (255, 255, 255),
                "[{coords}] [{ext}]: gs paints nothing"
            );
        }
    }
}

/// Each `/Extend` on an axial and on radials (nested; a cone, whose
/// second circle's centre takes its smaller t when the end does not
/// extend), on a gray page: the PDF carries the key, and gs's raster of
/// it agrees with ours, block by block and at points past each end
/// (#1040).
#[test]
fn extend_reaches_the_pdf_and_gs_paints_it_as_the_raster_does() {
    let page = b"0.5 setgray 0 0 500 500 rectfill ";
    // ShadingType, Coords, and pixels to compare: before the start, past
    // the end, and one in range.
    type Case<'a> = (&'a str, &'a str, [(u32, u32); 3]);
    let cases: [Case; 4] = [
        ("2", "150 0 350 0", [(50, 250), (450, 250), (250, 250)]),
        (
            "3",
            "250 250 50 250 250 175",
            [(250, 250), (20, 20), (250, 140)],
        ),
        (
            "3",
            "125 250 50 325 250 100",
            [(325, 250), (475, 250), (25, 250)],
        ),
        // The same cone run the other way, shrinking (#1370).
        (
            "3",
            "325 250 100 125 250 50",
            [(250, 250), (150, 250), (330, 250)],
        ),
    ];
    for (case, (ty, coords, points)) in cases.into_iter().enumerate() {
        for ext in [[false, false], [false, true], [true, false], [true, true]] {
            let name = format!("sh_extend_{case}_{}_{}", ext[0], ext[1]);
            let src = format!(
                "<< /ShadingType {ty} /ColorSpace /DeviceRGB /Coords [{coords}]
                   /Extend [{} {}]
                   /Function << /FunctionType 2 /Domain [0 1] /C0 [1 0 0] /C1 [0 0 1] /N 1 >> >> shfill",
                ext[0], ext[1]
            );
            let (pdf, canvas) = pdf_and_canvas(&[page.as_slice(), src.as_bytes()].concat());
            let text = pdf_text(&pdf);
            assert!(
                text.contains(&format!(
                    "/Coords [{coords}] /Extend [{} {}]",
                    ext[0], ext[1]
                )),
                "{name}: {text}"
            );
            if !common::gs_available() {
                continue;
            }
            assert_gs_matches(&pdf, &canvas, &name);
            let theirs = gs_rasterize(&pdf, &name);
            for (x, y) in points {
                let (a, b) = (
                    canvas.pixel(x, y).expect("ours"),
                    theirs.pixel(x, y).expect("gs"),
                );
                let (a, b) = (
                    [a.red(), a.green(), a.blue()],
                    [b.red(), b.green(), b.blue()],
                );
                assert!(
                    a.iter().zip(b).all(|(p, q)| p.abs_diff(q) <= 8),
                    "{name} at ({x},{y}): ours {a:?}, gs {b:?}"
                );
            }
        }
    }
}

#[test]
fn clipped_shfill_paints_inside_the_clip_group() {
    let src = [
        b"newpath 250 250 150 0 360 arc closepath gsave clip ".as_slice(),
        AXIAL,
        b" grestore 0 setgray 10 10 50 50 rectfill",
    ]
    .concat();
    let (pdf, canvas) = pdf_and_canvas(&src);
    assert_real_shading_with_fill(&pdf);
    let content = page_content(&pdf);
    let clip_at = content.find(" W n").expect("a clip");
    let sh_at = content.find("/Sh0 sh").expect("sh");
    assert!(clip_at < sh_at, "{content}");
    assert_gs_matches(&pdf, &canvas, "sh_clipped");
}

/// As `assert_real_shading`, for a page that also has ordinary fills.
fn assert_real_shading_with_fill(pdf: &[u8]) {
    let text = pdf_text(pdf);
    assert!(text.contains("/ShadingType 2 "), "{text}");
    assert!(page_content(pdf).contains(" cm /Sh0 sh\n"));
    assert_q_balanced(pdf);
}

/// `/BBox` bounds the painted region (user space, through the CTM): a clip
/// on the device-space parallelogram, inside the element's own `q`.
#[test]
fn bbox_becomes_a_clip_inside_the_shading_element() {
    let src = b"30 rotate << /ShadingType 2 /ColorSpace /DeviceRGB /Coords [0 0 300 0]
       /BBox [100 -50 300 100]
       /Function << /FunctionType 2 /Domain [0 1] /C0 [0 0 0] /C1 [1 1 0] /N 1 >> >> shfill";
    let (pdf, canvas) = pdf_and_canvas(src);
    assert_real_shading(&pdf, 2);
    let content = page_content(&pdf);
    let line = content
        .lines()
        .find(|l| l.contains("/Sh0 sh"))
        .expect("sh line");
    assert!(line.starts_with("q ") && line.contains(" h W n "), "{line}");
    assert!(
        line.find(" W n ") < line.find(" cm "),
        "clip before cm: {line}"
    );
    assert_gs_matches(&pdf, &canvas, "sh_bbox");
}

/// A ramp used twice is one Function object and one Shading object, and a
/// page without a `shfill` gets no `/Shading` resource.
#[test]
fn shared_ramps_are_written_once_and_only_where_used() {
    let src = [
        b"1 0 0 setrgbcolor 10 10 50 50 rectfill showpage ".as_slice(),
        AXIAL,
        b" 0 100 translate ",
        AXIAL,
        b" showpage",
    ]
    .concat();
    let (pdf, _) = pdf_and_canvas(&src);
    let text = pdf_text(&pdf);
    assert_eq!(text.matches("/FunctionType 2").count(), 1, "{text}");
    assert_eq!(text.matches("/ShadingType 2").count(), 1, "{text}");
    assert_eq!(
        text.matches("/Shading << ").count(),
        1,
        "page 1 has none: {text}"
    );
    assert_eq!(page_content(&pdf).matches("/Sh0 sh").count(), 2);
    assert_q_balanced(&pdf);
}

/// The shading's alpha goes through the ExtGState, like any paint.
#[test]
fn translucent_shfill_selects_the_alpha_extgstate() {
    let src = [b"0.5 setalpha ".as_slice(), AXIAL].concat();
    let (pdf, canvas) = pdf_and_canvas(&src);
    let content = page_content(&pdf);
    assert!(
        content.contains("q /GS0 gs 1 0 0 -1 0 500 cm /Sh0 sh"),
        "{content}"
    );
    assert_gs_matches(&pdf, &canvas, "sh_alpha");
}

/// Tiny geometry under a huge CTM (the raster's SAFE_LEN case): the PDF
/// carries rescaled numbers, not 1e-7, and still means the same picture.
#[test]
fn tiny_coords_under_a_huge_ctm_survive() {
    let src = b"1e8 1e8 scale << /ShadingType 2 /ColorSpace /DeviceRGB
       /Coords [5e-7 0 4.5e-6 0]
       /Function << /FunctionType 2 /Domain [0 1] /C0 [1 1 0] /C1 [0 0.5 1] /N 1 >> >> shfill";
    let (pdf, canvas) = pdf_and_canvas(src);
    assert_real_shading(&pdf, 2);
    assert!(
        !pdf_text(&pdf).contains("0.000000"),
        "unscaled tiny numbers"
    );
    assert_gs_matches(&pdf, &canvas, "sh_tiny");
}

/// The specimen sheet: raw and artkit-built axial, a burst and an
/// off-centre two-circle radial, through gs against our own canvas.
#[test]
fn gradient_specimen_sheet_round_trips_through_gs() {
    let src = std::fs::read("examples/gradients.ps").expect("example");
    let (pdf, canvas) = pdf_and_canvas(&src);
    let text = pdf_text(&pdf);
    assert!(text.contains("/ShadingType 2 ") && text.contains("/ShadingType 3 "));
    assert_q_balanced(&pdf);
    assert_gs_matches(&pdf, &canvas, "sh_specimen");
}

/// Programs that never call `shfill` carry no shading machinery.
#[test]
fn ordinary_programs_get_no_shading_resources() {
    let (pdf, _) = pdf_and_canvas(b"0 0 1 setrgbcolor 10 10 80 80 rectfill");
    let text = pdf_text(&pdf);
    assert!(
        !text.contains("/Shading") && !text.contains("/FunctionType"),
        "{text}"
    );
}

#[test]
fn imagemasks_are_stencils() {
    let (pdf, _) = pdf_and_canvas(
        b"1 0 0 setrgbcolor 10 40 translate 80 20 scale
          2 1 true [2 0 0 -1 0 1] {<80>} imagemask",
    );
    let text = pdf_text(&pdf);
    assert!(text.contains("/ImageMask true"), "{text}");
    assert!(text.contains("1 0 0 rg"), "painted in current color");
}

/// Issue #8: `%%Title:`/`%%For:` DSC header comments become the PDF's
/// `/Info` metadata, same convention `main.rs` wires via
/// `scan_document_info`. Exercised end to end here (not just the
/// pdf.rs unit tests) so a regression in the Gfx/PdfRecorder wiring
/// itself, not just the scanner, would fail a test.
#[test]
fn dsc_header_comments_become_pdf_info() {
    let src = b"%%Title: Moonlit Poem\n%%For: Jerome\n%%EndComments\n\
                newpath 10 10 moveto 90 10 lineto stroke showpage";
    let mut it = Interp::with_page(SIZE, SIZE).expect("page");
    it.gfx_mut().enable_pdf();
    let (title, author) = pscat::pdf::scan_document_info(src);
    it.gfx_mut().set_pdf_info(title, author);
    it.run_source(src)
        .unwrap_or_else(|e| panic!("run failed: {}", it.error_report(&e)));
    let pdf = it.gfx().pdf_document().expect("recording on");
    let text = pdf_text(&pdf);
    assert!(text.contains(&with_version("/Producer (pscat)")));
    assert!(text.contains("/Title (Moonlit Poem)"));
    assert!(text.contains("/Author (Jerome)"));
    assert!(text.contains("/Info "), "trailer references /Info");

    if common::gs_available() {
        // A broken object/xref layout (e.g. /Info shifting the page or
        // image object numbers) would make gs reject the file outright
        // -- this is a validity smoke test, not a pixel comparison.
        let _ = gs_rasterize(&pdf, "dsc_info");
    }
}

#[test]
fn no_dsc_comments_still_gets_producer_but_no_title() {
    let (pdf, _) = pdf_and_canvas(b"newpath 10 10 moveto 90 10 lineto stroke showpage");
    let text = pdf_text(&pdf);
    assert!(text.contains(&with_version("/Producer (pscat)")));
    assert!(!text.contains("/Title"));
    assert!(!text.contains("/Author"));
}

/// Issue #47's alpha/blend export, through the same
/// rasterize-with-gs-and-compare gate every other PDF feature here
/// goes through. This test is also the *answer* to the open question
/// issue #46's spike left for #47 (`docs/dev/design/WATERCOLOR.md`, "Public
/// contract"): whether PDF-path verification can substitute for the
/// `ghostscript_accepts_*` pattern for alpha-bearing content, given
/// gs has no PostScript-callable alpha operator at all. It can, and
/// it's strictly stronger — `ghostscript_accepts_*` only asserts gs
/// doesn't error, while this asserts gs's own transparency
/// implementation lands on the same pixels tiny-skia did.
#[test]
fn alpha_survives_the_round_trip_through_gs() {
    if !common::gs_available() {
        return;
    }
    // Three overlapping translucent washes plus a translucent stroke,
    // so both /ca (fill) and /CA (stroke) are exercised.
    let src = b"0.55 setalpha
        0.95 0.85 0.25 setrgbcolor newpath 200 300 120 0 360 arc closepath fill
        0.85 0.20 0.25 setrgbcolor newpath 300 300 120 0 360 arc closepath fill
        0.15 0.35 0.75 setrgbcolor newpath 250 220 120 0 360 arc closepath fill
        0 0 0 setrgbcolor 12 setlinewidth
        newpath 60 60 moveto 440 60 lineto stroke";
    let (pdf, canvas) = pdf_and_canvas(src);
    let text = pdf_text(&pdf);
    assert!(text.contains("/ExtGState"), "alpha needs an ExtGState");
    assert!(text.contains("/ca 0.55"), "fill alpha");
    assert!(text.contains("/CA 0.55"), "stroke alpha");
    let theirs = gs_rasterize(&pdf, "alpha");
    let mean = mean_block_diff(&canvas, &theirs);
    assert!(mean < 6.0, "alpha diverges through gs: mean {mean:.2}");
}

#[test]
fn multiply_blending_survives_the_round_trip_through_gs() {
    if !common::gs_available() {
        return;
    }
    let src = b"/Multiply setblendmode 0.7 setalpha
        0.95 0.85 0.25 setrgbcolor newpath 200 300 120 0 360 arc closepath fill
        0.15 0.35 0.75 setrgbcolor newpath 300 300 120 0 360 arc closepath fill";
    let (pdf, canvas) = pdf_and_canvas(src);
    let text = pdf_text(&pdf);
    assert!(
        text.contains("/BM /Multiply"),
        "blend mode in the ExtGState"
    );
    let theirs = gs_rasterize(&pdf, "multiply");
    let mean = mean_block_diff(&canvas, &theirs);
    assert!(mean < 6.0, "Multiply diverges through gs: mean {mean:.2}");
}

/// Images and stencils take the ExtGState too (#766); an opaque Normal one
/// emits none.
#[test]
fn images_and_masks_select_the_alpha_extgstate() {
    let (pdf, _) = pdf_and_canvas(
        b"/Multiply setblendmode 0.4 setalpha
          10 10 translate 80 80 scale
          2 2 8 [2 0 0 -2 0 2] {<00ff ff00>} image",
    );
    let text = pdf_text(&pdf);
    assert!(text.contains("/ca 0.4 /CA 0.4 /BM /Multiply"), "{text}");
    assert!(text.contains("/GS0 gs "), "{text}");
    let (pdf, _) = pdf_and_canvas(
        b"0.6 setalpha 1 0 0 setrgbcolor 10 40 translate 80 20 scale
          2 1 true [2 0 0 -1 0 1] {<80>} imagemask",
    );
    let text = pdf_text(&pdf);
    assert!(text.contains("/ca 0.6"), "{text}");
    let (pdf, _) = pdf_and_canvas(
        b"10 10 translate 80 80 scale
          2 2 8 [2 0 0 -2 0 2] {<00ff ff00>} image",
    );
    let text = pdf_text(&pdf);
    assert!(
        !text.contains("/ExtGState") && !text.contains(" gs "),
        "{text}"
    );
}

/// The other half of the contract: a program that never asks for
/// either one must produce a PDF with no transparency machinery in it
/// at all, so existing output is unchanged rather than merely
/// equivalent.
#[test]
fn ordinary_programs_get_no_extgstate() {
    let (pdf, _) = pdf_and_canvas(
        b"0 0 1 setrgbcolor newpath 10 10 moveto 90 10 lineto 50 90 lineto closepath fill
          1 0 0 setrgbcolor 4 setlinewidth newpath 10 95 moveto 90 95 lineto stroke",
    );
    let text = pdf_text(&pdf);
    assert!(!text.contains("/ExtGState"), "no alpha, no ExtGState");
    assert!(
        !text.contains(" gs\n") && !text.contains(" gs "),
        "no gs operator"
    );
}

// --- consecutive elements with one clip chain share a q/clip/Q group
// (issue #219, slice S0 of the canvas-surface design) ---

/// Every page content stream's `q`/`Q` operators must pair up: a
/// group left open (or closed twice) is the way this optimization would
/// break a document without any single element looking wrong.
fn assert_q_balanced(pdf: &[u8]) {
    let text = pdf_text(pdf);
    let mut streams = 0;
    for chunk in text.split("stream\n").skip(1) {
        let body = chunk.split("endstream").next().unwrap_or("");
        if !body.starts_with("1 0 0 -1") {
            continue; // an image XObject, not page content
        }
        streams += 1;
        let (mut depth, mut max) = (0i32, 0i32);
        for tok in body.split_whitespace() {
            match tok {
                "q" => {
                    depth += 1;
                    max = max.max(depth);
                }
                "Q" => depth -= 1,
                _ => {}
            }
            assert!(depth >= 0, "Q without a matching q");
        }
        assert_eq!(depth, 0, "page content leaves a q group open");
        assert!(max <= 2, "clip group nests deeper than group + element");
    }
    assert!(streams > 0, "no page content found");
}

/// The shape the real consumers produce: one `clip`, then many
/// `gsave ... grestore` marks. The clip path must be written once, not
/// once per mark, and the file must still pair its q/Q.
#[test]
fn a_run_of_elements_under_one_clip_writes_the_clip_once() {
    let (pdf, _) = pdf_and_canvas(
        b"newpath 250 250 200 0 360 arc closepath clip
          0 1 59 { /i exch def gsave
            i 60 div 0.4 0.7 setrgbcolor
            newpath i 6 mul 60 add 100 moveto 20 0 rlineto 0 20 rlineto closepath fill
            0.1 setgray 3 setlinewidth [4 2] 0 setdash
            newpath i 6 mul 60 add 300 moveto 30 30 rlineto stroke
          grestore } for",
    );
    let text = pdf_text(&pdf);
    assert_eq!(text.matches(" W n ").count(), 1, "clip path repeated");
    assert_eq!(text.matches(" f\n").count(), 60, "all fills kept");
    assert_eq!(text.matches(" S\n").count(), 60, "all strokes kept");
    assert_q_balanced(&pdf);
}

/// A program that never clips gets no outer group at all.
#[test]
fn unclipped_pages_get_no_outer_group() {
    let (pdf, _) = pdf_and_canvas(
        b"1 0 0 setrgbcolor 10 10 50 50 rectfill 0 0 1 setrgbcolor 70 10 50 50 rectfill",
    );
    let text = pdf_text(&pdf);
    assert!(!text.contains(" W n"), "no clip, no W");
    assert!(!text.contains("\nq \n"), "no group");
    assert_q_balanced(&pdf);
}

/// Same raster as the canvas through gs, across everything that has to
/// open, reuse or close a group: two different clips, a nested clip, an
/// unclipped element in between, and per-element state (alpha, dash,
/// line width, colour) that must not leak from one element in a group
/// to the next.
#[test]
fn shared_clip_groups_round_trip_through_gs() {
    if !common::gs_available() {
        return;
    }
    let src = b"
        gsave newpath 150 250 120 0 360 arc closepath clip
          0.5 setalpha 0.9 0.2 0.2 setrgbcolor 20 100 250 150 rectfill
          1 setalpha 0.1 0.5 0.9 setrgbcolor 100 220 250 80 rectfill
          12 setlinewidth [10 6] 0 setdash 0 setgray newpath 20 150 moveto 300 150 lineto stroke
          [] 0 setdash 0.2 0.7 0.3 setrgbcolor 3 setlinewidth newpath 20 200 moveto 300 200 lineto stroke
          gsave newpath 150 250 60 0 360 arc closepath clip
            0.95 0.8 0.1 setrgbcolor 0 0 500 500 rectfill
          grestore
          0.3 0.3 0.8 setrgbcolor 100 100 100 30 rectfill
        grestore
        0.8 0.4 0.1 setrgbcolor 400 40 60 60 rectfill
        gsave 300 300 150 150 rectclip
          0.2 0.2 0.2 setrgbcolor newpath 250 250 moveto 500 500 lineto 12 setlinewidth stroke
        grestore
        gsave newpath 150 250 120 0 360 arc closepath clip
          0.6 0.1 0.6 setrgbcolor 130 230 40 40 rectfill
        grestore";
    let (pdf, canvas) = pdf_and_canvas(src);
    assert_q_balanced(&pdf);
    let theirs = gs_rasterize(&pdf, "clipgroups");
    let mean = mean_block_diff(&canvas, &theirs);
    assert!(mean < 6.0, "clip groups diverge through gs: mean {mean:.2}");
}

/// `copypage` keeps painting into the same content after snapshotting
/// it, `showpage` snapshots then starts clean, and `erasepage` throws
/// the stream away: none of them may leave a group open or closed twice,
/// and the page after a snapshot must not inherit its group.
#[test]
fn clip_groups_survive_copypage_showpage_and_erasepage() {
    let (pdf, _) = pdf_and_canvas(
        b"newpath 250 250 200 0 360 arc closepath clip
          1 0 0 setrgbcolor 100 100 100 100 rectfill
          copypage
          0 1 0 setrgbcolor 200 200 100 100 rectfill
          showpage
          newpath 100 100 300 300 rectclip
          0 0 1 setrgbcolor 150 150 100 100 rectfill
          erasepage
          newpath 250 250 100 0 360 arc closepath clip
          0.5 setgray 200 200 50 50 rectfill
          copypage",
    );
    assert_q_balanced(&pdf);
    let text = pdf_text(&pdf);
    // copypage, showpage, the final copypage, and the art painted after
    // it (finish() emits that as a trailing page).
    assert!(text.contains("/Count 4"), "unexpected page count");
}

/// A Type 1 shading whose `/Domain` pair differs in f64 but is equal as f32
/// is zero-width to gs, which paints nothing for it, so the PNG and the PDF
/// paint nothing too, not a PDF with an empty Domain (#1333). An exactly
/// zero-width Domain already did. A pair distinct in f32 is still written.
#[test]
fn function_shading_with_a_zero_width_domain_is_not_exported() {
    let shading = |dom: &str, matrix: &str| {
        format!(
            "0.9 setgray 0 0 500 500 rectfill
             << /ShadingType 1 /ColorSpace /DeviceRGB /Domain {dom} /Matrix {matrix}
                /Function << /FunctionType 0 /Domain {dom} /Range [0 1 0 1 0 1] /Size [2 2]
                  /BitsPerSample 8 /DataSource <ff0000 00ff00 0000ff ffffff> >> >> shfill"
        )
    };
    for (name, dom, matrix) in [
        (
            "sh_f32_x",
            "[1000000 1000000.001 0 1]",
            "[100000 0 0 100 -99999999950 50]",
        ),
        (
            "sh_f32_y",
            "[0 1 1000000 1000000.001]",
            "[100 0 0 100000 50 -99999999950]",
        ),
        ("sh_exact_zero", "[0 0 0 1]", "[100 0 0 100 50 50]"),
    ] {
        let (pdf, canvas) = pdf_and_canvas(shading(dom, matrix).as_bytes());
        assert!(!pdf_text(&pdf).contains("/ShadingType"), "{name}");
        assert!(!page_content(&pdf).contains(" sh\n"), "{name}");
        assert_q_balanced(&pdf);
        let c = canvas.pixel(60, 444).expect("pixel");
        assert_eq!(
            (c.red(), c.green()),
            (230, 230),
            "{name}: the PNG paints nothing"
        );
        assert_gs_matches(&pdf, &canvas, name);
    }
    let (pdf, _) = pdf_and_canvas(
        shading("[1000000 1000000.125 0 1]", "[800 0 0 100 -800000000 50]").as_bytes(),
    );
    assert!(
        pdf_text(&pdf).contains("/ShadingType 1 "),
        "a distinct pair is kept"
    );
    assert!(page_content(&pdf).contains(" cm /Sh0 sh\n"));
}

/// A mesh whose vertex `t` lies outside the Function's Domain (Codex round
/// 1 on #1376): the raster interpolates `t`, then clips it, so near the
/// first vertex (t = -1) it is the ramp's first colour. The PDF carries the
/// unclamped positions and a function that clips after, so gs's render of
/// it matches.
#[test]
fn a_mesh_function_clips_after_interpolating_in_pdf_too() {
    let src = b"<< /ShadingType 4 /ColorSpace /DeviceRGB
          /DataSource [0 10 10 -1  0 490 10 1  0 250 490 1]
          /Function << /FunctionType 2 /Domain [0 1] /C0 [1 0 0] /C1 [0 0 1] /N 1 >> >> shfill";
    let (pdf, canvas) = pdf_and_canvas(src);
    let text = pdf_text(&pdf);
    assert!(text.contains("/Decode [10 490 10 490 -1 1]"), "{text}");
    assert!(text.contains("/FunctionType 3 /Domain [-1 1]"), "{text}");
    // Near the first vertex the raster is red, as gs paints the program.
    let px = canvas.pixel(40, SIZE - 1 - 30).expect("pixel");
    assert!(px.red() > 200 && px.blue() < 40, "{px:?}");
    assert_gs_matches(&pdf, &canvas, "sh_mesh_clip_after");
}

/// An expected Info dictionary with the version `/Producer` carries (#1071).
fn with_version(expected: &str) -> String {
    expected.replace(
        "(pscat)",
        concat!("(pscat ", env!("CARGO_PKG_VERSION"), ")"),
    )
}
