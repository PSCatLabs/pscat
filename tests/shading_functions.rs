//! `shfill` with `FunctionType` 4 (PostScript calculator) functions, a
//! stitching leg's own `/Range`, and an Indexed `ColorSpace` on a mesh
//! shading (#1273). Expectations are Ghostscript 10.07.1's (`png16m` /
//! `ppmraw` at 72 dpi for pixels), pinned in this file and re-checked against
//! a real gs by `ghostscript_gives_the_same_answers` and
//! `ghostscript_paints_the_same` where it is installed. The limits on
//! calculator evaluation are here too; the sampled table's memory preflight
//! is in `tests/shading_functions_memory.rs`.

use pscat::{Interp, Limits, PsError};
use tiny_skia::Pixmap;

mod common;
use common::CommandDeadline as _;

/// The program's pixels on a `w` x `h` page, top row first, RGB.
fn our_pixels(program: &str, w: u32, h: u32) -> Vec<u8> {
    let mut it = Interp::with_page(w, h).expect("page");
    it.run_str(program)
        .unwrap_or_else(|e| panic!("run failed: {}", it.error_report(&e)));
    rgb_bytes(&it.gfx().pixmap)
}

fn rgb_bytes(p: &Pixmap) -> Vec<u8> {
    let mut out = Vec::with_capacity((p.width() * p.height() * 3) as usize);
    for y in 0..p.height() {
        for x in 0..p.width() {
            let c = p.pixel(x, y).expect("pixel").demultiply();
            out.extend([c.red(), c.green(), c.blue()]);
        }
    }
    out
}

/// Pixels of `program` from gs (`ppmraw`, 72 dpi), top row first.
fn gs_pixels(program: &str, w: u32, h: u32) -> Vec<u8> {
    let dir = common::scratch_dir("pscat-shfn-pixels");
    let file = dir.join("t.ps");
    std::fs::write(&file, format!("{program} showpage")).expect("write");
    let out = dir.join("t.ppm");
    let status = std::process::Command::new("gs")
        .args([
            "-q",
            "-dNOSAFER",
            "-dBATCH",
            "-dNOPAUSE",
            "-sDEVICE=ppmraw",
            "-r72",
            &format!("-g{w}x{h}"),
        ])
        .arg(format!("-sOutputFile={}", out.display()))
        .arg(&file)
        .stdin(std::process::Stdio::null())
        .status_deadline()
        .expect("run gs");
    assert!(status.success(), "gs rejected the program");
    let ppm = std::fs::read(&out).expect("gs output");
    let _ = std::fs::remove_dir_all(&dir);
    let len = (w * h * 3) as usize;
    ppm[ppm.len() - len..].to_vec()
}

/// Pixels further apart than `tol` in some channel, and the worst of them.
fn compare(a: &[u8], b: &[u8], w: u32, tol: u8) -> (usize, String) {
    let mut over = 0;
    let mut worst = (0u8, String::new());
    for (i, (pa, pb)) in a.chunks(3).zip(b.chunks(3)).enumerate() {
        let d = pa
            .iter()
            .zip(pb)
            .map(|(x, y)| x.abs_diff(*y))
            .max()
            .unwrap_or(0);
        if d > tol {
            over += 1;
        }
        if d > worst.0 {
            let (x, y) = (i as u32 % w, i as u32 / w);
            worst = (
                d,
                format!("off by {d} at ({x}, {y}): {pa:?} against {pb:?}"),
            );
        }
    }
    (over, worst.1)
}

fn axial(cs: &str, w: u32, function: &str) -> String {
    format!("<< /ShadingType 2 /ColorSpace {cs} /Coords [0 0 {w} 0] /Function {function} >> shfill")
}

/// A calculator function of one input to RGB.
fn calc_rgb(body: &str) -> String {
    format!("<< /FunctionType 4 /Domain [0 1] /Range [0 1 0 1 0 1] /Function {{ {body} }} >>")
}

/// (what, program, width, height, tolerance, pixels allowed past it).
/// Measured against gs 10.07.1: a smooth ramp is within 3 levels (gs takes
/// a pixel's colour a little off its centre, as for every axial shading;
/// the last column, where gs reaches the end colour, is the worst), a step
/// is exact, and a radial's hard edges differ on the pixels they cross, as
/// the same rings made by a stitching function do.
fn paint_cases() -> Vec<(&'static str, String, u32, u32, u8, usize)> {
    let sampled = "<< /FunctionType 0 /Domain [0 1] /Range [0 1 0 1 0 1] /Size [5] \
        /BitsPerSample 8 /DataSource <ff0000 ffff00 00ff00 00ffff 0000ff> >>";
    vec![
        (
            "calculator ramp",
            axial(
                "/DeviceRGB",
                400,
                &calc_rgb("dup dup mul exch 1 exch sub 0.5"),
            ),
            400,
            20,
            3,
            0,
        ),
        (
            "calculator step",
            axial(
                "/DeviceRGB",
                400,
                &calc_rgb("0.5 gt { 1 } { 0 } ifelse dup dup"),
            ),
            400,
            20,
            0,
            0,
        ),
        (
            "calculator wave",
            axial(
                "/DeviceGray",
                400,
                "<< /FunctionType 4 /Domain [0 1] /Range [0 1] \
                 /Function { 3600 mul sin 1 add 2 div } >>",
            ),
            400,
            20,
            3,
            20,
        ),
        (
            "calculator with repeat, past 1024 operations",
            axial(
                "/DeviceRGB",
                400,
                &calc_rgb("400 { 1 add 1 sub } repeat dup dup"),
            ),
            400,
            20,
            3,
            0,
        ),
        (
            "the top results are the outputs",
            axial("/DeviceRGB", 400, &calc_rgb("pop 0.3 0.6 0.9 1 1")),
            400,
            20,
            // 0.9 is 229.5 levels: gs truncates, pscat rounds.
            1,
            0,
        ),
        (
            "a stitching leg's own Range",
            axial(
                "/DeviceGray",
                400,
                "<< /FunctionType 3 /Domain [0 1] /Bounds [0.5] /Encode [0 1 0 1] /Functions [ \
                 << /FunctionType 2 /Domain [0 1] /C0 [0] /C1 [1] /N 1 /Range [0 0.5] >> \
                 << /FunctionType 2 /Domain [0 1] /C0 [0] /C1 [1] /N 1 /Range [0.25 0.75] >> ] >>",
            ),
            400,
            20,
            2,
            0,
        ),
        (
            "a calculator stitching leg",
            axial(
                "/DeviceGray",
                400,
                "<< /FunctionType 3 /Domain [0 1] /Bounds [0.5] /Encode [0 1 0 1] /Functions [ \
                 << /FunctionType 4 /Domain [0 1] /Range [0 1] /Function { dup mul } >> \
                 << /FunctionType 2 /Domain [0 1] /C0 [1] /C1 [0] /N 1 >> ] >>",
            ),
            400,
            20,
            3,
            0,
        ),
        (
            "an array of functions, one a calculator",
            axial(
                "/DeviceRGB",
                400,
                "[ << /FunctionType 4 /Domain [0 1] /Range [0 1] /Function { 0.3 gt { 1 } { 0 } ifelse } >> \
                   << /FunctionType 2 /Domain [0 1] /C0 [0] /C1 [1] /N 1 >> \
                   << /FunctionType 4 /Domain [0 1] /Range [0 1] /Function { 1 exch sub } >> ]",
            ),
            400,
            20,
            3,
            0,
        ),
        (
            "a sampled function's ramp",
            axial("/DeviceRGB", 400, sampled),
            400,
            20,
            // As before #1273: gs takes the colour a little off the centre.
            4,
            0,
        ),
        (
            "a calculator radial with hard rings",
            "<< /ShadingType 3 /ColorSpace /DeviceRGB /Coords [100 50 0 100 50 50] \
             /Extend [true true] /Function << /FunctionType 4 /Domain [0 1] \
             /Range [0 1 0 1 0 1] /Function { dup 0.25 gt { 0.75 lt { 1 } { 0.2 } ifelse } \
             { pop 0 } ifelse 0 0.5 } >> >> shfill"
                .to_string(),
            200,
            100,
            3,
            20,
        ),
        (
            "a calculator function-based shading",
            "<< /ShadingType 1 /ColorSpace /DeviceRGB /Matrix [200 0 0 100 0 0] \
             /Function << /FunctionType 4 /Domain [0 1 0 1] /Range [0 1 0 1 0 1] \
             /Function { 2 copy mul 3 1 roll 360 mul sin 1 add 2 div exch 1 exch sub exch } >> \
             >> shfill"
                .to_string(),
            200,
            100,
            6,
            0,
        ),
    ]
}

#[test]
fn ghostscript_paints_the_same() {
    if !common::gs_available() {
        return;
    }
    for (what, program, w, h, tol, allowed) in paint_cases() {
        let ours = our_pixels(&program, w, h);
        let theirs = gs_pixels(&program, w, h);
        // Headroom over the 10.07.1 measurements: CI runs Ubuntu's gs.
        let (tol, allowed) = (tol + CI_LEVELS, allowed + h as usize);
        let (over, worst) = compare(&ours, &theirs, w, tol);
        assert!(
            over <= allowed,
            "{what}: {over} pixels past {tol} levels (pscat against gs), worst {worst}"
        );
    }
}

/// Levels of headroom on every tolerance above (and a column of pixels on
/// every count): the cases were measured on gs 10.07.1, and CI runs the gs
/// Ubuntu packages (10.06.0 when #1731 measured it).
const CI_LEVELS: u8 = 2;

/// An Indexed mesh against gs: it differs from gs only where the same mesh
/// with its entries as DeviceRGB vertex colours does (gs paints a pixel's
/// width more along a mesh's edges), and inside, by a few levels.
#[test]
fn ghostscript_paints_indexed_meshes_as_their_rgb_twins() {
    if !common::gs_available() {
        return;
    }
    let table = "[/Indexed /DeviceRGB 3 <ff0000 00ff00 0000ff ffff00>]";
    let cases = [
        (
            format!(
                "<< /ShadingType 4 /ColorSpace {table} /DataSource [0 10 10 0  0 90 10 1  0 50 90 3] >> shfill"
            ),
            "<< /ShadingType 4 /ColorSpace /DeviceRGB \
             /DataSource [0 10 10 1 0 0  0 90 10 0 1 0  0 50 90 1 1 0] >> shfill"
                .to_string(),
        ),
        (
            format!(
                "<< /ShadingType 5 /ColorSpace {table} /VerticesPerRow 2 \
                 /DataSource [10 10 0 90 10 1 10 90 2 90 90 3] >> shfill"
            ),
            "<< /ShadingType 5 /ColorSpace /DeviceRGB /VerticesPerRow 2 \
             /DataSource [10 10 1 0 0 90 10 0 1 0 10 90 0 0 1 90 90 1 1 0] >> shfill"
                .to_string(),
        ),
        (
            format!(
                "<< /ShadingType 6 /ColorSpace {table} /DataSource [0 \
                 10 10 10 40 10 70 10 90 40 90 70 90 90 90 90 70 90 40 90 10 70 10 40 10 0 1 2 3] >> shfill"
            ),
            "<< /ShadingType 6 /ColorSpace /DeviceRGB /DataSource [0 \
             10 10 10 40 10 70 10 90 40 90 70 90 90 90 90 70 90 40 90 10 70 10 40 10 \
             1 0 0 0 1 0 0 0 1 1 1 0] >> shfill"
                .to_string(),
        ),
    ];
    for (indexed, twin) in cases {
        let tol = 3 + CI_LEVELS;
        let gs_indexed = gs_pixels(&indexed, 100, 100);
        let (over, worst) = compare(&our_pixels(&indexed, 100, 100), &gs_indexed, 100, tol);
        let (twin_over, _) = compare(
            &our_pixels(&twin, 100, 100),
            &gs_pixels(&twin, 100, 100),
            100,
            tol,
        );
        assert!(
            over <= twin_over + 10,
            "{indexed}: {over} pixels past {tol} (the twin: {twin_over}), worst {worst}"
        );
        // gs itself paints the Indexed mesh as its twin.
        let (gs_over, gs_worst) = compare(&gs_indexed, &gs_pixels(&twin, 100, 100), 100, 2);
        assert!(
            gs_over <= 10,
            "{indexed}: gs against its twin: {gs_over}, {gs_worst}"
        );
    }
}

/// A mesh with a calculator `/Function`: its ramp, sampled at the vertices'
/// values, against gs.
#[test]
fn ghostscript_paints_a_calculator_mesh() {
    if !common::gs_available() {
        return;
    }
    let program = "<< /ShadingType 4 /ColorSpace /DeviceRGB \
        /Function << /FunctionType 4 /Domain [0 1] /Range [0 1 0 1 0 1] \
        /Function { dup 0.5 gt { 1 } { 0 } ifelse exch dup mul 0.5 } >> \
        /DataSource [0 10 10 0  0 90 10 1  0 50 90 0.5] >> shfill";
    let tol = 3 + CI_LEVELS;
    let (over, worst) = compare(
        &our_pixels(program, 100, 100),
        &gs_pixels(program, 100, 100),
        100,
        tol,
    );
    // Only the 243 pixels along the triangle's edges that gs paints and
    // pscat leaves (as for any mesh), with a column to spare.
    assert!(over <= 243 + 100, "{over} pixels past {tol}, worst {worst}");
}

/// A failed evaluation (here an empty stack) paints 0 in every output, not
/// clamped into the Range. This is pscat's own rule and is not compared with
/// gs: gs leaves its colour buffer as it was, so what it paints is undefined.
/// gs 10.07.1 measured 0. gs 10.06.0 (CI's) paints the colour of the shading
/// before (`28 56 112` after one of `0.11 0.22 0.44`), and on its own varied
/// from run to run (3 of 100 runs differed).
#[test]
fn a_failed_evaluation_paints_0() {
    let program = format!(
        "0.5 setgray 0 0 400 20 rectfill \
         << /ShadingType 2 /ColorSpace /DeviceRGB /BBox [0 0 400 20] /Coords [0 0 400 0] /Function \
         << /FunctionType 4 /Domain [0 1] /Range [0 1 0 1 0 1] /Function {{ pop 0.11 0.22 0.44 }} >> >> shfill \
         {}",
        axial(
            "/DeviceRGB",
            400,
            "<< /FunctionType 4 /Domain [0 1] /Range [0.5 1 0.2 1 0 1] /Function { pop } >>"
        )
    );
    let px = our_pixels(&program, 400, 20);
    assert!(px.iter().all(|&v| v == 0), "not all black");
}

/// The step function's edge is a hard one in every output: the PNG, the
/// SVG's gradient (rasterised by resvg) and the PDF's `sh` (rasterised by
/// gs, where installed). The ramp is refined around the edge, not left at
/// its 64 uniform samples, which smeared it over 6 pixels.
#[test]
fn a_calculator_ramp_agrees_in_png_svg_and_pdf() {
    let (w, h) = (400u32, 20u32);
    let program = axial(
        "/DeviceRGB",
        w,
        &calc_rgb("0.5 gt { 1 } { 0 } ifelse dup 0.5"),
    );
    let mut it = Interp::with_page(w, h).expect("page");
    it.gfx_mut().enable_svg();
    it.gfx_mut().enable_pdf();
    it.run_str(&program)
        .unwrap_or_else(|e| panic!("run failed: {}", it.error_report(&e)));
    let png = rgb_bytes(&it.gfx().pixmap);
    // The PNG: black and blue-ish left of 200, white and blue-ish right.
    let px = |x: u32| &png[(x * 3) as usize..(x * 3 + 3) as usize];
    assert_eq!(px(199), [0, 0, 128]);
    assert_eq!(px(200), [255, 255, 128]);

    let svg = it.gfx().svg_pages().expect("svg").pop().expect("page");
    let options = resvg::usvg::Options {
        dpi: 72.0,
        ..Default::default()
    };
    let tree = resvg::usvg::Tree::from_str(&svg, &options).expect("parse SVG");
    let mut pixmap = resvg::tiny_skia::Pixmap::new(w, h).expect("pixmap");
    resvg::render(
        &tree,
        resvg::tiny_skia::Transform::identity(),
        &mut pixmap.as_mut(),
    );
    let svg_px = rgb_bytes(
        &Pixmap::from_vec(
            pixmap.take(),
            tiny_skia::IntSize::from_wh(w, h).expect("size"),
        )
        .expect("same size"),
    );
    let (over, worst) = compare(&png, &svg_px, w, 2);
    assert_eq!(over, 0, "SVG against PNG: {worst}");

    if common::gs_available() {
        let pdf = it.gfx().pdf_document().expect("pdf");
        let dir = common::scratch_dir("pscat-shfn-pdf");
        let file = dir.join("t.pdf");
        std::fs::write(&file, pdf).expect("write");
        let out = dir.join("t.ppm");
        let status = std::process::Command::new("gs")
            .args([
                "-q",
                "-dNOSAFER",
                "-dBATCH",
                "-dNOPAUSE",
                "-sDEVICE=ppmraw",
                "-r72",
            ])
            .arg(format!("-sOutputFile={}", out.display()))
            .arg(&file)
            .stdin(std::process::Stdio::null())
            .status_deadline()
            .expect("run gs");
        assert!(status.success());
        let ppm = std::fs::read(&out).expect("gs output");
        let _ = std::fs::remove_dir_all(&dir);
        let len = (w * h * 3) as usize;
        let (over, worst) = compare(&png, &ppm[ppm.len() - len..], w, 3);
        assert_eq!(over, 0, "PDF (gs) against PNG: {worst}");
    }
}

/// An Indexed mesh paints what the same mesh paints with its entries as
/// base-space vertex colours, in every mesh type and base, packed data with
/// a `/Decode` included: gs looks each vertex's index up and blends in the
/// base space (a CMYK one in CMYK, measured).
#[test]
fn indexed_meshes_paint_their_entries() {
    let table = "<ff0000 00ff00 0000ff ffff00>";
    let rgb = ["1 0 0", "0 1 0", "0 0 1", "1 1 0"];
    let cases: Vec<(String, String)> = vec![
        (
            format!(
                "<< /ShadingType 4 /ColorSpace [/Indexed /DeviceRGB 3 {table}] \
                 /DataSource [0 10 10 0  0 90 10 1  0 50 90 3] >> shfill"
            ),
            format!(
                "<< /ShadingType 4 /ColorSpace /DeviceRGB \
                 /DataSource [0 10 10 {}  0 90 10 {}  0 50 90 {}] >> shfill",
                rgb[0], rgb[1], rgb[3]
            ),
        ),
        (
            // Packed: 85 of 255 over [0 3] is 1, 255 is 3.
            format!(
                "<< /ShadingType 4 /ColorSpace [/Indexed /DeviceRGB 3 {table}] \
                 /BitsPerCoordinate 8 /BitsPerComponent 8 /BitsPerFlag 8 \
                 /Decode [0 255 0 255 0 3] /DataSource <000a0a00 005a0a55 00325aff> >> shfill"
            ),
            format!(
                "<< /ShadingType 4 /ColorSpace /DeviceRGB \
                 /DataSource [0 10 10 {}  0 90 10 {}  0 50 90 {}] >> shfill",
                rgb[0], rgb[1], rgb[3]
            ),
        ),
        (
            format!(
                "<< /ShadingType 5 /ColorSpace [/Indexed /DeviceRGB 3 {table}] \
                 /VerticesPerRow 2 /DataSource [10 10 0 90 10 1 10 90 2 90 90 3] >> shfill"
            ),
            format!(
                "<< /ShadingType 5 /ColorSpace /DeviceRGB /VerticesPerRow 2 \
                 /DataSource [10 10 {} 90 10 {} 10 90 {} 90 90 {}] >> shfill",
                rgb[0], rgb[1], rgb[2], rgb[3]
            ),
        ),
        (
            format!(
                "<< /ShadingType 6 /ColorSpace [/Indexed /DeviceRGB 3 {table}] /DataSource [0 \
                 10 10 10 40 10 70 10 90 40 90 70 90 90 90 90 70 90 40 90 10 70 10 40 10 0 1 2 3] >> shfill"
            ),
            format!(
                "<< /ShadingType 6 /ColorSpace /DeviceRGB /DataSource [0 \
                 10 10 10 40 10 70 10 90 40 90 70 90 90 90 90 70 90 40 90 10 70 10 40 10 {} {} {} {}] >> shfill",
                rgb[0], rgb[1], rgb[2], rgb[3]
            ),
        ),
        (
            "<< /ShadingType 4 /ColorSpace [/Indexed /DeviceCMYK 1 <ff000000 000000ff>] \
             /DataSource [0 10 10 0  0 90 10 1  0 50 90 1] >> shfill"
                .to_string(),
            "<< /ShadingType 4 /ColorSpace /DeviceCMYK \
             /DataSource [0 10 10 1 0 0 0  0 90 10 0 0 0 1  0 50 90 0 0 0 1] >> shfill"
                .to_string(),
        ),
        (
            "<< /ShadingType 4 /ColorSpace [/Indexed /DeviceGray 1 <33cc>] \
             /DataSource [0 10 10 0  0 90 10 1  0 50 90 0.99] >> shfill"
                .to_string(),
            "<< /ShadingType 4 /ColorSpace /DeviceGray \
             /DataSource [0 10 10 0.2  0 90 10 0.8  0 50 90 0.2] >> shfill"
                .to_string(),
        ),
    ];
    for (indexed, direct) in cases {
        assert_eq!(
            our_pixels(&indexed, 100, 100),
            our_pixels(&direct, 100, 100),
            "{indexed}"
        );
    }
}

/// A vertex's index is `floor`ed, as gs reads it: 0.6 is entry 0 and 3.99
/// entry 3; one whose floor is past the table, -1e-9 or 4.0 for a hival of
/// 3, is a rangecheck (gs 10.07.1, painting; gs's null device decodes no
/// colours and reports nothing).
#[test]
fn an_indexed_vertex_is_floored() {
    let mesh = |v: &str| {
        format!(
            "<< /ShadingType 4 /ColorSpace [/Indexed /DeviceRGB 3 <ff0000 00ff00 0000ff ffff00>] \
             /DataSource [0 0 0 {v}  0 100 0 {v}  0 0 100 {v}] >> shfill"
        )
    };
    let colour = |v: &str| {
        let px = our_pixels(&mesh(v), 100, 100);
        let at = ((80 * 100 + 20) * 3) as usize;
        [px[at], px[at + 1], px[at + 2]]
    };
    assert_eq!(colour("0.6"), [255, 0, 0]);
    assert_eq!(colour("1.5"), [0, 255, 0]);
    assert_eq!(colour("3.99"), [255, 255, 0]);
    for v in ["-1e-9", "-0.3", "4.0", "5"] {
        let mut it = Interp::with_page(100, 100).expect("page");
        assert_eq!(it.run_str(&mesh(v)), Err(PsError::Rangecheck), "{v}");
    }
}

// ------------------------------------------------------- verdicts

/// (shading type, colour space, function or `-`, gs 10.07.1's verdict).
const CHECKS: &[(u8, &str, &str, &str)] = &[
    (
        2,
        "/DeviceGray",
        "<< /FunctionType 4 /Domain [0 1] /Range [0 1] /Function { 2 mul } >>",
        "ok",
    ),
    (
        2,
        "/DeviceGray",
        "<< /FunctionType 4 /Domain [0 1] /Function { dup } >>",
        "rangecheck",
    ),
    (
        2,
        "/DeviceGray",
        "<< /FunctionType 4 /Range [0 1] /Function { } >>",
        "rangecheck",
    ),
    (
        2,
        "/DeviceGray",
        "<< /FunctionType 4 /Domain [0 1] /Range [0 1] >>",
        "rangecheck",
    ),
    (
        2,
        "/DeviceGray",
        "<< /FunctionType 4 /Domain [0 1 2] /Range [0 1] /Function { } >>",
        "rangecheck",
    ),
    (
        2,
        "/DeviceGray",
        "<< /FunctionType 4 /Domain [1 0] /Range [0 1] /Function { } >>",
        "rangecheck",
    ),
    (
        2,
        "/DeviceGray",
        "<< /FunctionType 4 /Domain [0 1] /Range [1 0] /Function { } >>",
        "rangecheck",
    ),
    (
        2,
        "/DeviceGray",
        "<< /FunctionType 4 /Domain [0 1] /Range [0 1 0 1] /Function { dup } >>",
        "rangecheck",
    ),
    (
        2,
        "/DeviceGray",
        "<< /FunctionType 4 /Domain [0 1] /Range [0 1] /Function [ 1 2 ] >>",
        "typecheck",
    ),
    (
        2,
        "/DeviceGray",
        "<< /FunctionType 4 /Domain [0 1] /Range [0 1] /Function 5 >>",
        "typecheck",
    ),
    (
        2,
        "/DeviceGray",
        "<< /FunctionType 4 /Domain [0 1] /Range [0 1] /Function { /x } >>",
        "rangecheck",
    ),
    (
        2,
        "/DeviceGray",
        "<< /FunctionType 4 /Domain [0 1] /Range [0 1] /Function { def } >>",
        "rangecheck",
    ),
    (
        2,
        "/DeviceGray",
        "<< /FunctionType 4 /Domain [0 1] /Range [0 1] /Function { (s) } >>",
        "typecheck",
    ),
    (
        2,
        "/DeviceGray",
        "<< /FunctionType 4 /Domain [0 1] /Range [0 1] /Function { null } >>",
        "typecheck",
    ),
    (
        2,
        "/DeviceGray",
        "<< /FunctionType 4 /Domain [0 1] /Range [0 1] /Function { 1 { 2 } } >>",
        "rangecheck",
    ),
    (
        2,
        "/DeviceGray",
        "<< /FunctionType 4 /Domain [0 1] /Range [0 1] /Function { { 1 } ifelse } >>",
        "rangecheck",
    ),
    (
        2,
        "/DeviceGray",
        "<< /FunctionType 4 /Domain [0 1] /Range [0 1] /Function { 0.5 gt { 1 } { 0 } ifelse } >>",
        "ok",
    ),
    (
        2,
        "/DeviceGray",
        "<< /FunctionType 4 /Domain [0 1] /Range [0 1] /Function { 0.5 lt { 0.2 add } if } bind >>",
        "ok",
    ),
    (
        2,
        "/DeviceGray",
        "<< /FunctionType 4 /Domain [0 1] /Range [0 1] /Function { 3 { 0.9 mul } repeat } >>",
        "ok",
    ),
    (
        2,
        "/DeviceGray",
        "<< /FunctionType 4 /Domain [0 1] /Range [0 1] /Function { pop } >>",
        "ok",
    ),
    (
        2,
        "/DeviceGray",
        "<< /FunctionType 4 /Domain [0 0.5] /Range [0 1] /Function { } >>",
        "rangecheck",
    ),
    (
        2,
        "/DeviceGray",
        "<< /FunctionType 4 /Domain [0 2] /Range [0 1] /Function { } >>",
        "ok",
    ),
    (
        2,
        "/DeviceRGB",
        "[ << /FunctionType 4 /Domain [0 1] /Range [0 1] /Function { } >> \
           << /FunctionType 4 /Domain [0 1] /Range [0 1] /Function { 1 exch sub } >> \
           << /FunctionType 2 /Domain [0 1] /C0 [0] /C1 [1] /N 2 >> ]",
        "ok",
    ),
    (
        2,
        "/DeviceGray",
        "<< /FunctionType 3 /Domain [0 1] /Bounds [0.5] /Encode [0 1 0 1] /Functions [ \
           << /FunctionType 4 /Domain [0 1] /Range [0 1] /Function { } >> \
           << /FunctionType 2 /Domain [0 1] /N 1 >> ] >>",
        "ok",
    ),
    (
        2,
        "/DeviceGray",
        "<< /FunctionType 3 /Domain [0 1] /Bounds [0.5] /Encode [0 1 0 1] /Functions [ \
           << /FunctionType 2 /Domain [0 1] /N 1 /Range [0 1 0 1] >> \
           << /FunctionType 2 /Domain [0 1] /N 1 >> ] >>",
        "rangecheck",
    ),
    (
        2,
        "/DeviceGray",
        "<< /FunctionType 3 /Domain [0 1] /Bounds [0.5] /Encode [0 1 0 1] /Functions [ \
           << /FunctionType 2 /Domain [0 1] /N 1 /Range [1 0] >> \
           << /FunctionType 2 /Domain [0 1] /N 1 >> ] >>",
        "rangecheck",
    ),
    (
        1,
        "/DeviceGray",
        "<< /FunctionType 4 /Domain [0 1 0 1] /Range [0 1] /Function { mul } >>",
        "ok",
    ),
    (
        1,
        "/DeviceGray",
        "<< /FunctionType 4 /Domain [0 1] /Range [0 1] /Function { } >>",
        "rangecheck",
    ),
    (
        1,
        "/DeviceGray",
        "<< /FunctionType 4 /Domain [0 0.5 0 1] /Range [0 1] /Function { mul } >>",
        "rangecheck",
    ),
    (
        2,
        "[/Indexed /DeviceRGB 1 <ff000000ff00>]",
        "<< /FunctionType 2 /Domain [0 1] /C0 [0] /C1 [1] /N 1 >>",
        "typecheck",
    ),
    (
        1,
        "[/Indexed /DeviceRGB 1 <ff000000ff00>]",
        "<< /FunctionType 4 /Domain [0 1 0 1] /Range [0 1] /Function { pop } >>",
        "typecheck",
    ),
    (
        4,
        "[/Indexed /DeviceRGB 1 <ff000000ff00>]",
        "<< /FunctionType 2 /Domain [0 1] /C0 [0] /C1 [1] /N 1 >>",
        "typecheck",
    ),
    (4, "[/Indexed /DeviceRGB 1 <ff000000ff00>]", "-", "ok"),
    (4, "[/Indexed /DeviceRGB 1 <ff0000>]", "-", "rangecheck"),
    (
        4,
        "[/Indexed /DeviceRGB 1.0 <ff000000ff00>]",
        "-",
        "typecheck",
    ),
    (
        4,
        "[/Indexed /DeviceRGB 4096 <ff000000ff00>]",
        "-",
        "rangecheck",
    ),
    (4, "[/Indexed /DeviceRGB 1 {}]", "-", "typecheck"),
    (4, "[/Indexed /DeviceRGB 1]", "-", "rangecheck"),
    (4, "[/Indexed /DeviceCMYK 1 <ff000000000000ff>]", "-", "ok"),
    (5, "[/Indexed /DeviceGray 1 <00ff>]", "-", "ok"),
    (6, "[/Indexed /DeviceRGB 1 <ff000000ff00>]", "-", "ok"),
];

/// The program that prints each case's verdict, a line each.
fn checks_program() -> String {
    let mut out = String::from(
        "/T { { exec } stopped { $error /errorname get 64 string cvs } { (ok) } ifelse = clear } def\n",
    );
    for (ty, cs, function) in CHECKS.iter().map(|c| (c.0, c.1, c.2)) {
        let geometry = match ty {
            1 => "",
            2 => "/Coords [0 0 100 0]",
            4 => "/DataSource [0 10 10 0 0 90 10 1 0 50 90 1]",
            5 => "/VerticesPerRow 2 /DataSource [0 0 0 100 0 1 0 100 1 100 100 0]",
            _ => {
                "/DataSource [0 0 0 0 30 0 60 0 100 30 100 60 100 100 100 100 60 100 30 100 0 60 0 30 0 0 1 1 0]"
            }
        };
        let f = if function == "-" {
            String::new()
        } else {
            format!("/Function {function}")
        };
        out.push_str(&format!(
            "{{ << /ShadingType {ty} /ColorSpace {cs} {geometry} {f} >> shfill }} T\n"
        ));
    }
    out
}

#[test]
fn shfill_checks_the_dictionary_as_gs_does() {
    let printed = run_and_print(&checks_program());
    let lines: Vec<&str> = printed.lines().collect();
    assert_eq!(lines.len(), CHECKS.len(), "{printed}");
    for (i, (check, got)) in CHECKS.iter().zip(&lines).enumerate() {
        assert_eq!(
            *got, check.3,
            "case {i}: {} {} {}",
            check.0, check.1, check.2
        );
    }
}

/// What `program` prints, run by the pscat binary on a 100 x 100 page.
fn run_and_print(program: &str) -> String {
    let dir = common::scratch_dir("pscat-shfn-checks");
    let file = dir.join("cases.ps");
    std::fs::write(&file, program).expect("write");
    let ours = std::process::Command::new(env!("CARGO_BIN_EXE_pscat"))
        .args(["--headless"])
        .arg(&file)
        .stdin(std::process::Stdio::null())
        .output_deadline()
        .expect("run pscat");
    let _ = std::fs::remove_dir_all(&dir);
    String::from_utf8_lossy(&ours.stdout).to_string()
}

#[test]
fn ghostscript_gives_the_same_answers() {
    if !common::gs_available() {
        return;
    }
    let dir = common::scratch_dir("pscat-shfn-gs");
    let file = dir.join("cases.ps");
    std::fs::write(&file, checks_program()).expect("write");
    let gs = std::process::Command::new("gs")
        .args([
            "-q",
            "-dNOSAFER",
            "-dBATCH",
            "-dNOPAUSE",
            "-sDEVICE=png16m",
            "-r72",
            "-g100x100",
        ])
        .arg("-sOutputFile=/dev/null")
        .arg(&file)
        .stdin(std::process::Stdio::null())
        .output_deadline()
        .expect("run gs");
    let _ = std::fs::remove_dir_all(&dir);
    let printed = String::from_utf8_lossy(&gs.stdout).to_string();
    let lines: Vec<&str> = printed.lines().collect();
    assert_eq!(lines.len(), CHECKS.len(), "gs:\n{printed}");
    for (i, (check, got)) in CHECKS.iter().zip(&lines).enumerate() {
        assert_eq!(
            *got, check.3,
            "gs, case {i}: {} {} {}",
            check.0, check.1, check.2
        );
    }
}

// ------------------------------------------------------- limits

/// A function-based shading whose calculator function runs about 600
/// operations a pixel: each one is a step, so a step limit stops it (a
/// pixel's flat charge alone is well under the limit), and the page is
/// left as it was.
#[test]
fn calculator_operations_are_steps_in_a_function_based_shading() {
    let src = "<< /ShadingType 1 /ColorSpace /DeviceGray /Matrix [100 0 0 100 0 0] \
        /Function << /FunctionType 4 /Domain [0 1 0 1] /Range [0 1] \
        /Function { 300 { 1 add 1 sub } repeat mul } >> >> shfill";
    let mut it = Interp::with_page(100, 100).expect("page");
    it.set_limits(Limits::none().with_max_steps(1_000_000))
        .expect("limits");
    assert_eq!(it.run_str(src), Err(PsError::StepsExceeded));
    assert!(it.steps_used() > 0);
    assert!(it.gfx().pixmap.data().iter().all(|&v| v == 255));
    // With room for it, it paints, and the operations were charged: about
    // 10000 pixels of 900 operations.
    let mut it = Interp::with_page(100, 100).expect("page");
    it.set_limits(Limits::none().with_max_steps(100_000_000))
        .expect("limits");
    it.run_str(src).expect("paints");
    assert!(it.steps_used() > 9_000_000, "{}", it.steps_used());
}

/// An axial shading's ramp: the operations its samples run are steps too.
#[test]
fn calculator_operations_are_steps_in_a_ramp() {
    let src = axial(
        "/DeviceGray",
        100,
        "<< /FunctionType 4 /Domain [0 1] /Range [0 1] \
         /Function { 5000 { 1 add 1 sub } repeat } >>",
    );
    let mut it = Interp::with_page(100, 10).expect("page");
    it.set_limits(Limits::none().with_max_steps(200_000))
        .expect("limits");
    assert_eq!(it.run_str(&src), Err(PsError::StepsExceeded));
    assert!(it.steps_used() > 0);
    assert!(it.gfx().pixmap.data().iter().all(|&v| v == 255));
    // 64 samples of 15000 operations.
    let mut it = Interp::with_page(100, 10).expect("page");
    it.set_limits(Limits::none().with_max_steps(100_000_000))
        .expect("limits");
    it.run_str(&src).expect("paints");
    assert!(it.steps_used() > 900_000, "{}", it.steps_used());
}

/// Compiling a long calculator procedure is charged by its length, even
/// when evaluating it runs almost none of it.
#[test]
fn compiling_a_calculator_function_is_charged() {
    // The steps `shfill` takes with a procedure of `n` pairs that never run.
    let steps = |n: usize| {
        let mut it = Interp::with_page(100, 10).expect("page");
        it.run_str(&format!(
            "/P [ /false cvx [ {n} {{ /dup cvx /pop cvx }} repeat ] cvx /if cvx ] cvx def"
        ))
        .expect("procedure");
        it.set_limits(Limits::none().with_max_steps(100_000_000))
            .expect("limits");
        it.run_str(&axial(
            "/DeviceGray",
            100,
            "<< /FunctionType 4 /Domain [0 1] /Range [0 1] /Function /P load >>",
        ))
        .expect("paints");
        it.steps_used()
    };
    let (short, long) = (steps(1), steps(30000));
    assert!(short > 0);
    // 60003 elements, a step for every 64: 938.
    assert!(long >= short + 900, "{short} {long}");
}

/// 4095 stitching legs that name one long procedure compile it once; past
/// `tint::CALC_MAX_ELEMENTS` (65536) elements of distinct procedures in one
/// shading is a limitcheck.
#[test]
fn a_shared_calculator_procedure_compiles_once() {
    let legs = |f: &str| {
        format!(
            "/B [ 1 1 4094 {{ 4095 div }} for ] def /E [ 4095 {{ 0 1 }} repeat ] def \
             << /ShadingType 2 /ColorSpace /DeviceGray /Coords [0 0 100 0] /Function \
             << /FunctionType 3 /Domain [0 1] /Bounds B /Encode E /Functions [ 4095 {{ {f} }} repeat ] >> \
             >> shfill"
        )
    };
    let long = "[ /false cvx [ 15000 { /dup cvx /pop cvx } repeat ] cvx /if cvx ] cvx";
    let mut it = Interp::with_page(100, 10).expect("page");
    it.run_str(&format!(
        "/F << /FunctionType 4 /Domain [0 1] /Range [0 1] /Function {long} >> def {}",
        legs("F")
    ))
    .unwrap_or_else(|e| panic!("{}", it.error_report(&e)));
    // Three distinct procedures of 30003 elements each.
    let mut it = Interp::with_page(100, 10).expect("page");
    let r = it.run_str(&format!(
        "/L {{ << /FunctionType 4 /Domain [0 1] /Range [0 1] /Function {long} >> }} def \
         /B [ 1 3 div 2 3 div ] def /E [ 0 1 0 1 0 1 ] def \
         << /ShadingType 2 /ColorSpace /DeviceGray /Coords [0 0 100 0] /Function \
         << /FunctionType 3 /Domain [0 1] /Bounds B /Encode E /Functions [ L L L ] >> \
         >> shfill"
    ));
    assert_eq!(r, Err(PsError::Limitcheck));
}

/// The same through a shading pattern (its own call of the function layer).
#[test]
fn calculator_operations_are_steps_in_a_shading_pattern() {
    let src = "<< /PatternType 2 /Shading << /ShadingType 1 /ColorSpace /DeviceGray \
        /Matrix [100 0 0 100 0 0] /Function << /FunctionType 4 /Domain [0 1 0 1] /Range [0 1] \
        /Function { 300 { 1 add 1 sub } repeat mul } >> >> >> matrix makepattern setpattern \
        0 0 100 100 rectfill";
    let mut it = Interp::with_page(100, 100).expect("page");
    it.set_limits(Limits::none().with_max_steps(1_000_000))
        .expect("limits");
    assert_eq!(it.run_str(src), Err(PsError::StepsExceeded));
    assert!(it.steps_used() > 0);
    assert!(it.gfx().pixmap.data().iter().all(|&v| v == 255));
}

/// A sampled function's table copy is a step a KiB.
#[test]
fn the_sample_table_copy_is_charged() {
    let steps = |bytes: usize| {
        let mut it = Interp::with_page(10, 10).expect("page");
        it.run_str(&format!("/S {bytes} string def"))
            .expect("string");
        it.set_limits(Limits::none().with_max_steps(100_000_000))
            .expect("limits");
        it.run_str(
            "<< /ShadingType 1 /ColorSpace /DeviceGray /Matrix [2 0 0 2 0 0] \
             /Function << /FunctionType 0 /Domain [0 1 0 1] /Range [0 1] /Size [2 2] \
             /BitsPerSample 8 /DataSource S >> >> shfill",
        )
        .expect("paints");
        it.steps_used()
    };
    let (small, big) = (steps(4), steps(8 << 20));
    assert!(big >= small + 8000, "{small} {big}");
}

/// The last row's operations are looked at before the layer is painted
/// (Codex round 1): one row of 100 pixels of 900 operations each.
#[test]
fn the_last_row_of_a_calculator_layer_is_charged_before_it_paints() {
    let src = "<< /ShadingType 1 /ColorSpace /DeviceGray /Matrix [100 0 0 1 0 0] \
        /Function << /FunctionType 4 /Domain [0 1 0 1] /Range [0 1] \
        /Function { 300 { 1 add 1 sub } repeat mul } >> >> shfill";
    let mut it = Interp::with_page(100, 1).expect("page");
    it.set_limits(Limits::none().with_max_steps(10_000))
        .expect("limits");
    assert_eq!(it.run_str(src), Err(PsError::StepsExceeded));
    assert!(it.steps_used() > 0);
    assert!(it.gfx().pixmap.data().iter().all(|&v| v == 255));
}

/// With PDF recording, the PDF copy's 65 x 65 samples of a calculator
/// function are made under the limits before anything is painted (Codex
/// round 1): one pixel paints within the limit, the PDF's samples do not.
#[test]
fn the_pdf_samples_of_a_calculator_function_are_limited() {
    let src = "<< /ShadingType 1 /ColorSpace /DeviceGray /Matrix [1 0 0 1 0 0] \
        /Function << /FunctionType 4 /Domain [0 1 0 1] /Range [0 1] \
        /Function { 300 { 1 add 1 sub } repeat mul } >> >> shfill";
    let mut it = Interp::with_page(1, 1).expect("page");
    it.set_limits(Limits::none().with_max_steps(10_000))
        .expect("limits");
    it.run_str(src).expect("one pixel paints");
    let mut it = Interp::with_page(1, 1).expect("page");
    it.gfx_mut().enable_pdf();
    it.set_limits(Limits::none().with_max_steps(10_000))
        .expect("limits");
    assert_eq!(it.run_str(src), Err(PsError::StepsExceeded));
    assert!(it.steps_used() > 0);
    assert!(it.gfx().pixmap.data().iter().all(|&v| v == 255));
    // In a shading pattern too.
    let mut it = Interp::with_page(1, 1).expect("page");
    it.gfx_mut().enable_pdf();
    it.set_limits(Limits::none().with_max_steps(10_000))
        .expect("limits");
    let pattern = format!(
        "<< /PatternType 2 /Shading {} >> matrix makepattern pop",
        src.trim_end_matches(" shfill")
    );
    assert_eq!(it.run_str(&pattern), Err(PsError::StepsExceeded));
    // Stopped near the limit, not after all 4225 samples (3.8 million
    // operations) ran.
    assert!(it.steps_used() < 1_000_000, "{}", it.steps_used());
}

/// A wave whose 63 or 189 cycles fit the 64 uniform samples exactly still
/// paints its cycles, not their mean (Codex rounds 2 and 3), as gs does.
#[test]
fn a_wave_that_fits_the_sample_grid_still_paints_its_cycles() {
    for degrees in ["22680", "68040"] {
        wave_paints_its_cycles(degrees);
    }
}

fn wave_paints_its_cycles(degrees: &str) {
    let program = axial(
        "/DeviceGray",
        400,
        &format!(
            "<< /FunctionType 4 /Domain [0 1] /Range [0 1] /Function {{ {degrees} mul sin 1 add 2 div }} >>"
        ),
    );
    let ours = our_pixels(&program, 400, 1);
    let row: Vec<u8> = ours.chunks(3).map(|p| p[0]).collect();
    let (min, max) = (row.iter().min().copied(), row.iter().max().copied());
    assert!(
        min < Some(40) && max > Some(215),
        "{degrees}: {min:?} {max:?}"
    );
    // At 63 cycles (6 pixels each) the ramp matches gs. At 189 (2 pixels
    // each) it needs more than the 1024 stops a ramp is refined to, so only
    // its range is pinned above.
    if degrees == "22680" && common::gs_available() {
        let theirs = gs_pixels(&program, 400, 20);
        let ours = our_pixels(&program, 400, 20);
        let (over, worst) = compare(&ours, &theirs, 400, 12 + CI_LEVELS);
        assert!(over <= 40, "{degrees}: {over} pixels: {worst}");
    }
}

/// A wide row of a costly calculator function is looked at within the row
/// (Codex round 3): 8000 pixels of 20000 operations each stop near a limit
/// of 1000 steps, not after 160 million operations.
#[test]
fn a_wide_calculator_row_is_looked_at_within_the_row() {
    let src = "<< /ShadingType 1 /ColorSpace /DeviceGray /Matrix [8000 0 0 1 0 0] \
        /Function << /FunctionType 4 /Domain [0 1 0 1] /Range [0 1] \
        /Function { pop pop 10000 { 1 pop } repeat 1 } >> >> shfill";
    let mut it = Interp::with_page(8000, 1).expect("page");
    it.set_limits(Limits::none().with_max_steps(1000))
        .expect("limits");
    assert_eq!(it.run_str(src), Err(PsError::StepsExceeded));
    assert!(it.steps_used() < 10_000_000, "{}", it.steps_used());
}
