//! The DeviceCMYK model switch (#1717): `--cmyk`, `UseFastColor`, and every
//! route a CMYK colour reaches the page by converting the same way.

mod common;

use common::CommandDeadline as _;
use pscat::Interp;
use pscat::cmyk::CmykModel;

/// One CMYK colour every route paints: 0.2 0.6 0.4 0.2, exact in 8 bits
/// (51 153 102 51) and in 12 (819 2457 1638 819).
const C: &str = "0.2 0.6 0.4 0.2";

fn interp(model: CmykModel) -> Interp {
    let mut it = Interp::with_page(40, 40).expect("test page");
    it.gfx_mut().set_cmyk_model(model);
    it
}

fn centre(it: &Interp) -> [u8; 3] {
    let p = it.gfx().pixmap.pixel(20, 20).expect("in bounds");
    [p.red(), p.green(), p.blue()]
}

fn paint(model: CmykModel, src: &str) -> [u8; 3] {
    let mut it = interp(model);
    it.run_str(src)
        .unwrap_or_else(|e| panic!("{src:?} failed: {e}"));
    centre(&it)
}

/// Each route, as a program that covers the page centre.
fn routes() -> Vec<(&'static str, String)> {
    let square = "newpath 0 0 moveto 40 0 lineto 40 40 lineto 0 40 lineto closepath";
    let mesh_pt = |x: u32, y: u32| format!("0 {x} {y} {C}");
    vec![
        (
            "setcmykcolor fill",
            format!("{C} setcmykcolor {square} fill"),
        ),
        (
            "setcmykcolor stroke",
            format!("{C} setcmykcolor 30 setlinewidth newpath 0 20 moveto 40 20 lineto stroke"),
        ),
        (
            "8-bit image",
            "40 40 scale 1 1 8 [1 0 0 1 0 0] {<33996633>} false 4 colorimage".to_string(),
        ),
        (
            "12-bit image",
            "/DeviceCMYK setcolorspace 40 40 scale << /ImageType 1 /Width 1 /Height 1 \
             /BitsPerComponent 12 /Decode [0 1 0 1 0 1 0 1] /ImageMatrix [1 0 0 1 0 0] \
             /DataSource <333999666333> >> image"
                .to_string(),
        ),
        (
            "Indexed over CMYK fill",
            format!("[/Indexed /DeviceCMYK 0 <33996633>] setcolorspace 0 setcolor {square} fill"),
        ),
        (
            "Indexed over CMYK image",
            "[/Indexed /DeviceCMYK 0 <33996633>] setcolorspace 40 40 scale \
             << /ImageType 1 /Width 1 /Height 1 /BitsPerComponent 8 /Decode [0 255] \
             /ImageMatrix [1 0 0 1 0 0] /DataSource <00> >> image"
                .to_string(),
        ),
        (
            "Separation, CMYK alternate, fill",
            format!(
                "[/Separation /Spot /DeviceCMYK {{pop {C}}}] setcolorspace 1 setcolor {square} fill"
            ),
        ),
        (
            "Separation, CMYK alternate, image",
            format!(
                "[/Separation /Spot /DeviceCMYK {{pop {C}}}] setcolorspace 40 40 scale \
                 << /ImageType 1 /Width 1 /Height 1 /BitsPerComponent 8 /Decode [0 1] \
                 /ImageMatrix [1 0 0 1 0 0] /DataSource <ff> >> image"
            ),
        ),
        (
            "DeviceN, CMYK alternate, fill",
            format!(
                "[/DeviceN [/A /B] /DeviceCMYK {{pop pop {C}}}] setcolorspace 1 1 setcolor \
                 {square} fill"
            ),
        ),
        (
            "Indexed over DeviceN, CMYK alternate",
            format!(
                "[/Indexed [/DeviceN [/A] /DeviceCMYK {{pop {C}}}] 0 <ff>] setcolorspace \
                 0 setcolor {square} fill"
            ),
        ),
        (
            "axial shading",
            format!(
                "<< /ShadingType 2 /ColorSpace /DeviceCMYK /Coords [0 0 40 0] /Extend [true true] \
                 /Function << /FunctionType 2 /Domain [0 1] /C0 [{C}] /C1 [{C}] /N 1 >> >> shfill"
            ),
        ),
        (
            "mesh shading",
            format!(
                "<< /ShadingType 4 /ColorSpace /DeviceCMYK /DataSource [{} {} {} {} {} {}] >> shfill",
                mesh_pt(0, 0),
                mesh_pt(40, 0),
                mesh_pt(0, 40),
                mesh_pt(40, 0),
                mesh_pt(40, 40),
                mesh_pt(0, 40),
            ),
        ),
        (
            "uncoloured pattern, CMYK base",
            format!(
                "<< /PatternType 1 /PaintType 2 /TilingType 1 /BBox [0 0 10 10] /XStep 10 \
                 /YStep 10 /PaintProc {{pop 0 0 10 10 rectfill}} >> matrix makepattern /P exch def \
                 [/Pattern /DeviceCMYK] setcolorspace {C} P setcolor {square} fill"
            ),
        ),
    ]
}

#[test]
fn every_route_converts_cmyk_the_same_way() {
    let formula = paint(
        CmykModel::Formula,
        &format!("{C} setcmykcolor 0 0 40 40 rectfill"),
    );
    let ink = paint(
        CmykModel::Ink,
        &format!("{C} setcmykcolor 0 0 40 40 rectfill"),
    );
    // (1 - 0.2)(1 - 0.2) = 0.64, (0.4)(0.8) = 0.32, (0.6)(0.8) = 0.48.
    assert_eq!(formula, [163, 82, 122]);
    assert_ne!(ink, formula);
    for (what, src) in routes() {
        for (model, want) in [(CmykModel::Formula, formula), (CmykModel::Ink, ink)] {
            let got = paint(model, &src);
            // An 8- or 12-bit sample is decoded in f32, a set colour in f64:
            // a level apart at most.
            let close = got
                .iter()
                .zip(want)
                .all(|(&g, w)| (i16::from(g) - i16::from(w)).abs() <= 1);
            assert!(close, "{what} in {model:?}: {got:?}, want {want:?}");
        }
    }
}

#[test]
fn use_fast_color_chooses_the_model_from_postscript() {
    let mut it = Interp::with_page(40, 40).expect("test page");
    let read = |it: &mut Interp, src: &str| {
        it.run_str(src).expect("runs");
        centre(it)
    };
    let fill = format!("{C} setcmykcolor 0 0 40 40 rectfill");
    let formula = read(&mut it, &fill);
    let ink = read(
        &mut it,
        &format!("<< /UseFastColor false >> setpagedevice {fill}"),
    );
    assert_eq!(it.gfx().cmyk_model(), CmykModel::Ink);
    assert_ne!(ink, formula);
    // Part of the device: grestore and restore bring the earlier choice
    // back, as gs 10.07.1 does.
    it.run_str("gsave << /UseFastColor true >> setpagedevice grestore")
        .expect("runs");
    assert_eq!(it.gfx().cmyk_model(), CmykModel::Ink);
    it.run_str("save << /UseFastColor true >> setpagedevice restore")
        .expect("runs");
    assert_eq!(it.gfx().cmyk_model(), CmykModel::Ink);
    it.run_str("<< /UseFastColor true >> setpagedevice")
        .expect("runs");
    assert_eq!(it.gfx().cmyk_model(), CmykModel::Formula);
    let back = read(&mut it, &fill);
    assert_eq!(back, formula);
    // Not a boolean: ignored, as gs ignores it.
    it.run_str("<< /UseFastColor 1 >> setpagedevice")
        .expect("runs");
    assert_eq!(it.gfx().cmyk_model(), CmykModel::Formula);
}

#[test]
fn currentpagedevice_reports_use_fast_color() {
    for (model, want) in [(CmykModel::Formula, "true"), (CmykModel::Ink, "false")] {
        let mut it = interp(model);
        it.run_str("currentpagedevice /UseFastColor get")
            .expect("runs");
        let got: Vec<String> = it.operand_stack().iter().map(|o| o.repr()).collect();
        assert_eq!(got, [want], "{model:?}");
    }
}

#[test]
fn colour_spaces_keep_the_model_they_were_made_under() {
    // An Indexed table made in ink mode keeps converting its entries with
    // ink after the device's choice changes (an image reads the table).
    let mut it = interp(CmykModel::Ink);
    it.run_str("[/Indexed /DeviceCMYK 0 <33996633>] setcolorspace")
        .expect("runs");
    it.gfx_mut().set_cmyk_model(CmykModel::Formula);
    it.run_str(
        "40 40 scale << /ImageType 1 /Width 1 /Height 1 /BitsPerComponent 8 \
         /Decode [0 255] /ImageMatrix [1 0 0 1 0 0] /DataSource <00> >> image",
    )
    .expect("runs");
    let ink = paint(
        CmykModel::Ink,
        &format!("{C} setcmykcolor 0 0 40 40 rectfill"),
    );
    assert_eq!(centre(&it), ink);
}

#[test]
fn readback_is_the_formula_in_either_mode() {
    // gs 10.07.1 reads back the formula's RGB and gray after setcmykcolor,
    // whatever its CMYK profile paints: 1 0.1 0 and 0.359 for 0 0.9 1 0.
    for model in [CmykModel::Formula, CmykModel::Ink] {
        let mut it = interp(model);
        it.run_str("0 0.9 1 0 setcmykcolor currentrgbcolor currentgray currentcmykcolor")
            .expect("runs");
        let got: Vec<String> = it.operand_stack().iter().map(|o| o.repr()).collect();
        assert_eq!(
            got,
            ["1.0", "0.1", "0.0", "0.359", "0.0", "0.9", "1.0", "0.0"],
            "{model:?}"
        );
    }
    // Indexed over DeviceCMYK and Separation with a CMYK alternate too
    // (gs 10.07.1: `[/Indexed /DeviceCMYK 0 <00ffff00>] setcolorspace
    // 0 setcolor currentrgbcolor` is 1 0 0), while the ink model paints.
    for src in [
        "[/Indexed /DeviceCMYK 0 <00ffff00>] setcolorspace 0 setcolor",
        "[/Separation /S /DeviceCMYK {pop 0 1 1 0}] setcolorspace 1 setcolor",
    ] {
        let mut it = interp(CmykModel::Ink);
        it.run_str(&format!("{src} currentrgbcolor")).expect("runs");
        let got: Vec<String> = it.operand_stack().iter().map(|o| o.repr()).collect();
        assert_eq!(got, ["1.0", "0.0", "0.0"], "{src}");
        it.run_str("clear 0 0 40 40 rectfill").expect("runs");
        assert_eq!(
            centre(&it),
            paint(CmykModel::Ink, "0 1 1 0 setcmykcolor 0 0 40 40 rectfill"),
            "{src} paints with ink"
        );
    }
}

#[test]
fn cli_flag_chooses_the_model() {
    let dir = common::scratch_dir("cmyk_model_cli");
    let src = dir.join("c.ps");
    std::fs::write(&src, format!("{C} setcmykcolor 0 0 40 40 rectfill\n")).expect("write");
    let run = |args: &[&str]| {
        let out = std::process::Command::new(env!("CARGO_BIN_EXE_pscat"))
            .args(args)
            .output_deadline()
            .expect("run pscat");
        (
            out.status.success(),
            String::from_utf8_lossy(&out.stderr).into_owned(),
        )
    };
    let ink = dir.join("ink.png");
    let formula = dir.join("formula.png");
    for (png, model) in [(&ink, "ink"), (&formula, "formula")] {
        let (ok, err) = run(&[
            "--cmyk",
            model,
            "--page",
            "40x40",
            "--png",
            png.to_str().expect("utf-8"),
            src.to_str().expect("utf-8"),
        ]);
        assert!(ok, "{err}");
    }
    let px = |p: &std::path::Path| {
        let pm = tiny_skia::Pixmap::load_png(p).expect("png");
        let c = pm.pixel(20, 20).expect("in bounds");
        [c.red(), c.green(), c.blue()]
    };
    assert_eq!(px(&formula), [163, 82, 122]);
    assert_eq!(
        px(&ink),
        paint(
            CmykModel::Ink,
            &format!("{C} setcmykcolor 0 0 40 40 rectfill")
        )
    );
    let (ok, err) = run(&["--cmyk", "profile", "-e", "1 ="]);
    assert!(
        !ok && err.contains("invalid --cmyk value: profile"),
        "{err}"
    );
}
