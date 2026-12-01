//! Transfer functions: `settransfer`, `setcolortransfer` and their readbacks
//! (#1267). Expectations are Ghostscript 10.07.1's, pinned by hand in the
//! comments and, with gs installed, re-checked by `ghostscript_paints_the_same`.

use pscat::{Interp, Limits, PsError};

mod common;

fn run(src: &str) -> Interp {
    let mut it = Interp::with_page(100, 100).expect("test page");
    it.run_str(src)
        .unwrap_or_else(|e| panic!("run failed: {}", it.error_report(&e)));
    it
}

fn eval(src: &str) -> Vec<String> {
    run(src).operand_stack().iter().map(|o| o.repr()).collect()
}

fn px(it: &Interp, x: u32, y: u32) -> (u8, u8, u8) {
    let p = it.gfx().pixmap.pixel(x, y).expect("pixel in bounds");
    (p.red(), p.green(), p.blue())
}

/// The error a program stops with, and what it leaves on the operand stack.
fn fails(src: &str) -> (PsError, Vec<String>) {
    let mut it = Interp::with_page(100, 100).expect("test page");
    let e = it.run_str(src).expect_err("expected an error");
    let stack = it.operand_stack().iter().map(|o| o.repr()).collect();
    (e, stack)
}

const INVERT: &str = "{1 exch sub}";

// ---------------------------------------------------------------- readbacks

#[test]
fn the_initial_transfer_reads_back_as_empty_procedures() {
    // gs: currenttransfer == {}   currentcolortransfer pushes four {}.
    assert_eq!(
        eval("currenttransfer currenttransfer xcheck currenttransfer type"),
        ["{}", "true", "arraytype"]
    );
    assert_eq!(eval("currentcolortransfer"), ["{}", "{}", "{}", "{}"]);
    // The Photoshop prolog runs it: `0 _currenttransfer exec` is 0.
    assert_eq!(eval("0.5 currenttransfer exec"), ["0.5"]);
}

#[test]
fn settransfer_reads_back_the_procedure_and_sets_all_four() {
    assert_eq!(
        eval("{1 exch sub} settransfer currenttransfer currentcolortransfer"),
        [
            "{1 exch sub}",
            "{1 exch sub}",
            "{1 exch sub}",
            "{1 exch sub}",
            "{1 exch sub}"
        ]
    );
    // The very object the program gave, executable, with its length.
    assert_eq!(
        eval("{1 exch sub} settransfer currenttransfer xcheck currenttransfer length"),
        ["true", "3"]
    );
}

#[test]
fn setcolortransfer_reads_back_red_green_blue_gray() {
    // gs: red green blue gray in, `currenttransfer` is the gray one.
    assert_eq!(
        eval("{pop 0.1} {pop 0.2} {pop 0.3} {pop 0.4} setcolortransfer currentcolortransfer"),
        ["{pop 0.1}", "{pop 0.2}", "{pop 0.3}", "{pop 0.4}"]
    );
    assert_eq!(
        eval("{pop 0.1} {pop 0.2} {pop 0.3} {pop 0.4} setcolortransfer currenttransfer"),
        ["{pop 0.4}"]
    );
}

#[test]
fn a_packed_procedure_is_taken() {
    // `true setpacking` makes `{ }` a packedarraytype in gs, which takes it;
    // pscat has no packed arrays, and takes the procedure just the same.
    assert_eq!(
        eval(
            "true setpacking {1 exch sub} settransfer currenttransfer xcheck currenttransfer length"
        ),
        ["true", "3"]
    );
}

#[test]
fn the_transfer_follows_gsave_grestore_save_restore_and_gstates() {
    // gs: grestore brings the old one back.
    assert_eq!(
        eval("gsave {pop 1} settransfer grestore currenttransfer"),
        ["{}"]
    );
    assert_eq!(
        eval("{pop 1} settransfer save {pop 0} settransfer restore currenttransfer"),
        ["{pop 1}"]
    );
    assert_eq!(
        eval(
            "/g gstate def {pop 1} settransfer g currentgstate pop \
             {pop 0} settransfer g setgstate currenttransfer"
        ),
        ["{pop 1}"]
    );
    // grestore with nothing saved comes back to the job's initial state.
    assert_eq!(eval("{pop 1} settransfer grestore currenttransfer"), ["{}"]);
}

#[test]
fn initgraphics_showpage_and_erasepage_keep_the_transfer() {
    // gs: it is a device parameter, not part of what initgraphics resets.
    assert_eq!(
        eval(
            "{pop 1} settransfer initgraphics currenttransfer \
             erasepage currenttransfer showpage currenttransfer"
        ),
        ["{pop 1}", "{pop 1}", "{pop 1}"]
    );
}

#[test]
fn the_colour_readbacks_are_the_colour_the_program_set() {
    // gs: 0.7 setgray currentgray is 0.7 under {pop 0.5}.
    assert_eq!(
        eval("{pop 0.5} settransfer 0.7 setgray currentgray currentrgbcolor"),
        ["0.7", "0.7", "0.7", "0.7"]
    );
}

// ----------------------------------------------------------------- sampling

#[test]
fn each_procedure_runs_256_times_when_set_and_never_after() {
    // gs: 256 calls at settransfer, the same after any painting.
    assert_eq!(
        eval(
            "/n 0 def {/n n 1 add def 1 exch sub} settransfer n \
             0.5 setgray 0 0 10 10 rectfill showpage n"
        ),
        ["256", "256"]
    );
}

#[test]
fn setcolortransfer_samples_gray_then_blue_green_red() {
    // gs 10.07.1 runs gray, blue, green, red, each procedure 256 times.
    let out = eval(
        "/order 1024 array def /n 0 def \
         { pop order n (red) put /n n 1 add def 0.1 } \
         { pop order n (green) put /n n 1 add def 0.2 } \
         { pop order n (blue) put /n n 1 add def 0.3 } \
         { pop order n (gray) put /n n 1 add def 0.4 } \
         setcolortransfer \
         order 0 get order 255 get order 256 get order 512 get order 768 get order 1023 get n",
    );
    assert_eq!(
        out,
        [
            "(gray)", "(gray)", "(blue)", "(green)", "(red)", "(red)", "1024"
        ]
    );
}

// ------------------------------------------------------------------- errors

#[test]
fn a_non_procedure_or_a_missing_operand_is_refused_untouched() {
    // gs: typecheck in --settransfer--, the operands left on the stack.
    assert_eq!(
        fails("{1 exch sub} 7 settransfer"),
        (PsError::Typecheck, vec!["{1 exch sub}".into(), "7".into()])
    );
    assert_eq!(
        fails("1 settransfer"),
        (PsError::Typecheck, vec!["1".into()])
    );
    assert_eq!(
        fails("[1 2] settransfer"),
        (PsError::Typecheck, vec!["[1 2]".into()])
    );
    assert_eq!(fails("settransfer"), (PsError::StackUnderflow, vec![]));
    // setcolortransfer with three procedures: stackunderflow, all kept.
    assert_eq!(
        fails("{1} {2} {3} setcolortransfer"),
        (
            PsError::StackUnderflow,
            vec!["{1}".into(), "{2}".into(), "{3}".into()]
        )
    );
    assert_eq!(
        fails("{1} {2} 3 {4} setcolortransfer").0,
        PsError::Typecheck
    );
}

#[test]
fn a_procedure_that_leaves_no_result_is_a_stackunderflow() {
    // gs: stackunderflow, with the operand stack empty.
    assert_eq!(
        fails("{pop} settransfer"),
        (PsError::StackUnderflow, vec![])
    );
}

#[test]
fn a_procedure_that_leaves_a_non_number_is_a_typecheck() {
    // gs: typecheck, the stack holding what the 256 calls left.
    let (e, stack) = fails("{pop (a)} settransfer");
    assert_eq!(e, PsError::Typecheck);
    assert_eq!(stack.len(), 256);
    assert!(stack.iter().all(|s| s == "(a)"));
}

#[test]
fn a_procedure_that_errors_stops_where_it_failed() {
    // gs: undefined in foo, the stack `0.0 1`.
    assert_eq!(
        fails("{1 foo} settransfer"),
        (
            PsError::Undefined("foo".into()),
            vec!["0.0".into(), "1".into()]
        )
    );
}

#[test]
fn extra_results_are_left_on_the_stack_as_in_gs() {
    // gs: {dup} and {pop 5 6} are taken, 256 operands left behind.
    let stack = eval("{dup} settransfer");
    assert_eq!(stack.len(), 256);
    assert_eq!(eval("{pop 5 6} settransfer").len(), 256);
    // One of four that is not the last to run and leaves residue: gs finds
    // the next loop's operands displaced, a typecheck.
    assert_eq!(
        fails("{pop 3} {pop 4} {pop 5} {pop 1 2} setcolortransfer").0,
        PsError::Typecheck
    );
    // The same procedure as the last to run (red) is taken.
    let stack = eval("{pop 1 2} {pop 3} {pop 4} {pop 5} setcolortransfer count");
    assert_eq!(stack.last().map(String::as_str), Some("256"));
}

#[test]
fn a_failed_settransfer_leaves_the_transfer_in_force() {
    // gs leaves a half-made transfer; pscat installs nothing, so the one
    // before still paints and reads back.
    let mut it = Interp::with_page(100, 100).expect("page");
    it.run_str("{1 exch sub} settransfer").expect("set");
    it.run_str("{ {pop (a)} settransfer } stopped pop clear")
        .expect("caught");
    it.run_str("currenttransfer 0.25 setgray 0 0 10 10 rectfill")
        .expect("paint");
    assert_eq!(
        it.operand_stack()
            .iter()
            .map(|o| o.repr())
            .collect::<Vec<_>>(),
        ["{1 exch sub}"]
    );
    assert_eq!(px(&it, 5, 95), (191, 191, 191));
}

#[test]
fn an_exit_out_of_a_procedure_installs_nothing() {
    let it = run("{ {1 exch sub} settransfer } stopped pop \
         { { stop } settransfer } stopped pop clear currenttransfer");
    assert_eq!(
        it.operand_stack()
            .iter()
            .map(|o| o.repr())
            .collect::<Vec<_>>(),
        ["{1 exch sub}"]
    );
}

// ----------------------------------------------------------------- painting

/// The first column of a ramp of eleven grays, each swatch 9 wide and 9
/// tall, as `(r, g, b)` read at its middle.
fn ramp(prefix: &str) -> Vec<(u8, u8, u8)> {
    let it = run(&format!(
        "{prefix} 0 1 10 {{ dup 10 div setgray 9 mul 0 9 9 rectfill }} for"
    ));
    (0..11).map(|i| px(&it, i * 9 + 4, 95)).collect()
}

#[test]
fn an_inverting_transfer_inverts_a_gray_ramp() {
    // gs png16m: the level 255*(1-v).
    let plain = ramp("");
    let inv = ramp(&format!("{INVERT} settransfer"));
    for (p, i) in plain.iter().zip(&inv) {
        // Within a level: 0.5 of a level rounds up in `1 - v`, down in `255 - v`.
        assert!(
            (255 - p.0).abs_diff(i.0) <= 1 && (255 - p.1).abs_diff(i.1) <= 1,
            "{p:?} vs {i:?}"
        );
    }
    assert_eq!(plain[0], (0, 0, 0));
    assert_eq!(inv[0], (255, 255, 255));
}

#[test]
fn the_default_path_is_what_it_was() {
    // An identity transfer set by the program lands within a level of none.
    let plain = ramp("");
    let ident = ramp("{} settransfer");
    for (p, i) in plain.iter().zip(&ident) {
        assert!(p.0.abs_diff(i.0) <= 1, "{p:?} vs {i:?}");
    }
}

#[test]
fn the_colour_is_transferred_when_painted_not_when_set() {
    // gs: 191 either way round.
    let before = run("0.25 setgray {1 exch sub} settransfer 0 0 10 10 rectfill");
    let after = run("{1 exch sub} settransfer 0.25 setgray 0 0 10 10 rectfill");
    assert_eq!(px(&before, 5, 95), (191, 191, 191));
    assert_eq!(px(&after, 5, 95), (191, 191, 191));
}

#[test]
fn rgb_and_stroke_and_cmyk_go_through_the_same_three_tables() {
    // gs: red inverts to cyan; a 3-wide red stroke likewise.
    let it = run(
        "{1 exch sub} settransfer 1 0 0 setrgbcolor 10 10 20 20 rectfill \
         3 setlinewidth 50 10 moveto 50 40 lineto stroke \
         0 0 0 0 setcmykcolor 70 10 20 20 rectfill",
    );
    assert_eq!(px(&it, 20, 80), (0, 255, 255));
    assert_eq!(px(&it, 50, 75), (0, 255, 255));
    // white is (1 1 1): inverted, black.
    assert_eq!(px(&it, 80, 80), (0, 0, 0));
}

#[test]
fn setcolortransfer_drives_each_channel_with_its_own_table() {
    // gs 10.07.1 on png16m: gray, rgb and cmyk fills all take the red,
    // green and blue tables; the gray procedure paints nothing.
    let it = run("{pop 0.2} {pop 0.4} {pop 0.6} {pop 0.8} setcolortransfer \
         0 setgray 0 0 10 10 rectfill \
         1 0 0 setrgbcolor 20 0 10 10 rectfill \
         0 0 0 1 setcmykcolor 40 0 10 10 rectfill");
    for x in [5, 25, 45] {
        assert_eq!(px(&it, x, 95), (51, 102, 153), "x {x}");
    }
}

#[test]
fn a_transfer_is_clamped_to_zero_one() {
    // gs: {3 mul 1 sub} gives 0 below a third and 1 above two thirds.
    let t = ramp("{3 mul 1 sub} settransfer");
    assert_eq!(t[0].0, 0);
    assert_eq!(t[3].0, 0);
    assert_eq!(t[10].0, 255);
    assert_eq!(t[8].0, 255);
    // gs 51, 127, 204 for v = 0.4, 0.5, 0.6.
    assert!(t[4].0.abs_diff(51) <= 2, "{:?}", t[4]);
    assert!(t[5].0.abs_diff(127) <= 2, "{:?}", t[5]);
    assert!(t[6].0.abs_diff(204) <= 2, "{:?}", t[6]);
}

#[test]
fn between_two_samples_the_table_is_interpolated() {
    // gs: a step at 0.5 sampled at k/255 gives 126 at 127.5/255, not a hard
    // edge. pscat reads 127 there (within a few levels, as the pin says).
    let it = run("{0.5 gt {1} {0} ifelse} settransfer \
         127 255 div setgray 0 0 10 10 rectfill \
         127.5 255 div setgray 10 0 10 10 rectfill \
         128 255 div setgray 20 0 10 10 rectfill");
    assert_eq!(px(&it, 5, 95).0, 0);
    assert!(
        px(&it, 15, 95).0.abs_diff(126) <= 4,
        "{:?}",
        px(&it, 15, 95)
    );
    assert!(px(&it, 25, 95).0 >= 251);
}

#[test]
fn a_new_page_is_erased_through_the_transfer() {
    // gs: after `showpage` the erase fills gray 1 through the transfer, so an
    // inverting one leaves page 2 black behind the one fill.
    let mut it = Interp::with_page(20, 20).expect("page");
    it.run_str("{1 exch sub} settransfer 0 0 20 20 rectfill showpage 0 0 10 10 rectfill showpage")
        .expect("run");
    let pages = it.gfx().pages();
    let at = |p: &tiny_skia::Pixmap, x, y| {
        let c = p.pixel(x, y).expect("pixel");
        (c.red(), c.green(), c.blue())
    };
    // Page 1: black through the inverting transfer is white.
    assert_eq!(at(&pages[0], 5, 5), (255, 255, 255));
    assert_eq!(at(&pages[1], 5, 15), (255, 255, 255)); // the fill, black -> white
    assert_eq!(at(&pages[1], 15, 5), (0, 0, 0)); // the erased ground
}

#[test]
fn setpagedevice_erases_through_the_transfer() {
    // gs: the new page of a setpagedevice is erased through the transfer, so
    // an inverting one leaves it black behind the fill.
    let mut it = Interp::with_page(100, 100).expect("page");
    it.run_str(
        "{1 exch sub} settransfer << /PageSize [100 100] >> setpagedevice \
         1 0 0 setrgbcolor 10 10 10 10 rectfill showpage",
    )
    .expect("run");
    let p = it
        .gfx()
        .pages()
        .last()
        .expect("page")
        .pixel(60, 60)
        .expect("pixel");
    assert_eq!((p.red(), p.green(), p.blue()), (0, 0, 0));
}

#[test]
fn images_go_through_the_transfer() {
    // gs: a 4 x 1 gray image <00 55 aa ff> under {1 exch sub}.
    let it = run(&format!(
        "{INVERT} settransfer 0 0 translate 100 100 scale \
         4 1 8 [4 0 0 1 0 0] <0055aaff> image"
    ));
    assert_eq!(px(&it, 12, 50), (255, 255, 255));
    assert_eq!(px(&it, 37, 50), (170, 170, 170));
    assert_eq!(px(&it, 62, 50), (85, 85, 85));
    assert_eq!(px(&it, 87, 50), (0, 0, 0));
    // A colour image, and a stencil painting the current colour.
    let it = run(&format!(
        "{INVERT} settransfer 100 50 scale \
         2 1 8 [2 0 0 1 0 0] {{<ff0000 0000ff>}} false 3 colorimage"
    ));
    assert_eq!(px(&it, 25, 90), (0, 255, 255));
    assert_eq!(px(&it, 75, 90), (255, 255, 0));
    let it = run(&format!(
        "{INVERT} settransfer 1 0 0 setrgbcolor 100 100 scale \
         1 1 true [1 0 0 1 0 0] <80> imagemask"
    ));
    assert_eq!(px(&it, 50, 50), (0, 255, 255));
}

#[test]
fn a_gradient_goes_through_the_transfer() {
    // gs: the ramp inverts, white at the left to black at the right.
    let it = run(&format!(
        "{INVERT} settransfer \
         << /ShadingType 2 /ColorSpace /DeviceGray /Coords [0 0 100 0] \
            /Function << /FunctionType 2 /Domain [0 1] /C0 [0] /C1 [1] /N 1 >> >> shfill"
    ));
    assert!(px(&it, 1, 50).0 >= 250);
    assert!(px(&it, 50, 50).0.abs_diff(127) <= 2);
    assert!(px(&it, 98, 50).0 <= 4);
}

#[test]
fn a_function_based_shading_goes_through_the_transfer() {
    // Red, green, blue, white at the corners (0,0), (1,0), (0,1), (1,1).
    let shading = "<< /ShadingType 1 /ColorSpace /DeviceRGB /Matrix [100 0 0 100 0 0] \
         /Function << /FunctionType 0 /Domain [0 1 0 1] /Range [0 1 0 1 0 1] /Size [2 2] \
            /BitsPerSample 8 /DataSource <ff0000 00ff00 0000ff ffffff> >> >> shfill";
    let plain = run(shading);
    let inv = run(&format!("{INVERT} settransfer {shading}"));
    // Near the bottom-left corner: red, then cyan.
    let (p, i) = (px(&plain, 1, 98), px(&inv, 1, 98));
    assert!(p.0 > 240 && p.1 < 15 && p.2 < 15, "{p:?}");
    assert!(i.0 < 15 && i.1 > 240 && i.2 > 240, "{i:?}");
    // Near the top-right corner: white, then black.
    let i = px(&inv, 98, 1);
    assert!(i.0 < 15 && i.1 < 15 && i.2 < 15, "{i:?}");
}

// ---------------------------------------------------------- svg and pdf

#[test]
fn svg_and_pdf_carry_the_transferred_colours() {
    // Documented choice (notes/1267-transfer-functions.md): the vector
    // exports bake the transfer into every colour they write, as the raster
    // does, so the three outputs agree.
    let mut it = Interp::with_page(100, 100).expect("page");
    it.gfx_mut().enable_svg();
    it.gfx_mut().enable_pdf();
    it.run_str(&format!(
        "{INVERT} settransfer 0.25 setgray 10 10 30 30 rectfill \
         1 0 0 setrgbcolor 50 10 30 30 rectfill showpage"
    ))
    .expect("run");
    let svg = it.gfx().svg_pages().expect("svg")[0].clone();
    assert!(svg.contains("#bfbfbf"), "{svg}");
    assert!(svg.contains("#00ffff"), "{svg}");
    assert!(
        !svg.contains("#404040") && !svg.contains("#ff0000"),
        "{svg}"
    );
    let pdf = common::pdf_text(&it.gfx().pdf_document().expect("pdf"));
    assert!(pdf.contains("0.75 0.75 0.75 rg"), "{pdf}");
    assert!(pdf.contains("0 1 1 rg"), "{pdf}");
}

#[test]
fn svg_gradient_stops_are_transferred() {
    let mut it = Interp::with_page(100, 100).expect("page");
    it.gfx_mut().enable_svg();
    it.run_str(&format!(
        "{INVERT} settransfer \
         << /ShadingType 2 /ColorSpace /DeviceGray /Coords [0 0 100 0] \
            /Function << /FunctionType 2 /Domain [0 1] /C0 [0] /C1 [1] /N 1 >> >> shfill showpage"
    ))
    .expect("run");
    let svg = it.gfx().svg_pages().expect("svg")[0].clone();
    assert!(svg.contains("stop-color=\"#ffffff\""), "{svg}");
    assert!(svg.contains("stop-color=\"#000000\""), "{svg}");
}

// ------------------------------------------------------------------- limits

#[test]
fn a_step_limit_stops_a_procedure_that_runs_long_and_charges_it() {
    let mut it = Interp::with_page(100, 100).expect("page");
    it.set_limits(Limits::none().with_max_steps(20_000))
        .expect("no memory limit");
    // 256 calls of a 1000-iteration loop: far past 20 000 steps.
    let err = it
        .run_str("{ 1000 { } repeat 0 mul } settransfer")
        .expect_err("over the step limit");
    assert_eq!(err, PsError::StepsExceeded);
    assert!(it.steps_used() > 0);
    // Nothing was installed.
    it.set_limits(Limits::none()).expect("no memory limit");
    it.run_str("currenttransfer").expect("readback");
    assert_eq!(it.operand_stack().last().expect("proc").repr(), "{}");
}

// ------------------------------------------------------- gs, where installed

/// Pixels of `program` on a 100 x 100 page, from gs (`ppmraw`, 72 dpi), top
/// row first, or None where gs is not installed.
fn gs_pixels(program: &str, w: u32, h: u32) -> Option<Vec<u8>> {
    if !common::gs_available() {
        return None;
    }
    let dir = common::scratch_dir("pscat-transfer-gs");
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
            &format!("-g{w}x{h}"),
        ])
        .arg(format!("-sOutputFile={}", out.display()))
        .arg(&file)
        .stdin(std::process::Stdio::null())
        .status()
        .expect("run gs");
    assert!(status.success(), "gs rejected the program");
    let ppm = std::fs::read(&out).expect("gs output");
    let _ = std::fs::remove_dir_all(&dir);
    // "P6", a comment line, the size and 255, then the pixels: the last
    // w * h * 3 bytes.
    let len = (w * h * 3) as usize;
    Some(ppm[ppm.len() - len..].to_vec())
}

/// Largest per-channel difference between gs and pscat for `body` run as a
/// whole program (the page size is the same in both).
fn gs_diff(body: &str, w: u32, h: u32) -> Option<u8> {
    let gs = gs_pixels(&format!("%!PS\n{body}\nshowpage\n"), w, h)?;
    let mut it = Interp::with_page(w, h).expect("page");
    it.run_str(&format!("{body}\nshowpage\n"))
        .unwrap_or_else(|e| panic!("pscat failed: {}", it.error_report(&e)));
    let page = it.gfx().pages().last().expect("a page");
    let mut worst = 0u8;
    for y in 0..h {
        for x in 0..w {
            let p = page.pixel(x, y).expect("pixel");
            let at = ((y * w + x) * 3) as usize;
            for (c, v) in [p.red(), p.green(), p.blue()].into_iter().enumerate() {
                worst = worst.max(v.abs_diff(gs[at + c]));
            }
        }
    }
    Some(worst)
}

#[test]
fn ghostscript_paints_the_same() {
    // Rectangles on whole pixels (no edge to anti-alias), so what differs is
    // the transfer alone. gs rounds its 256-entry map in 15-bit fixed point:
    // a smooth table agrees to a level, a step to a few.
    let cases: [(&str, &str, u8); 8] = [
        (
            "invert a gray ramp",
            "{1 exch sub} settransfer 0 1 10 { dup 10 div setgray 9 mul 0 9 9 rectfill } for",
            1,
        ),
        (
            "gamma",
            "{0.45 exp} settransfer 0 1 10 { dup 10 div setgray 9 mul 0 9 9 rectfill } for",
            2,
        ),
        (
            "per-channel tables",
            "{pop 0.2} {pop 0.4} {pop 0.6} {pop 0.8} setcolortransfer \
             0 setgray 0 0 10 10 rectfill 1 0 0 setrgbcolor 20 0 10 10 rectfill",
            0,
        ),
        (
            "red and blue swapped",
            "{} {pop 0} {1 exch sub} {} setcolortransfer 0.3 0.6 0.9 setrgbcolor 0 0 50 50 rectfill",
            1,
        ),
        (
            "a step",
            "{0.5 gt {1} {0} ifelse} settransfer \
             0 1 99 { dup 99 div setgray 10 mul 0 10 10 rectfill } for",
            6,
        ),
        (
            "clamped",
            "{3 mul 1 sub} settransfer 0 1 10 { dup 10 div setgray 9 mul 0 9 9 rectfill } for",
            2,
        ),
        (
            "second page erase",
            "{1 exch sub} settransfer 0 0 99 99 rectfill showpage 0 0 50 50 rectfill",
            0,
        ),
        (
            "image and stencil",
            "{1 exch sub} settransfer gsave 10 10 translate 40 40 scale \
             4 1 8 [4 0 0 1 0 0] <0055aaff> image grestore \
             1 0 0 setrgbcolor gsave 60 10 translate 30 30 scale \
             2 1 true [2 0 0 1 0 0] <80> imagemask grestore",
            1,
        ),
    ];
    for (what, body, tolerance) in cases {
        let Some(worst) = gs_diff(body, 100, 100) else {
            return;
        };
        assert!(
            worst <= tolerance,
            "{what}: pscat and gs differ by {worst} levels (allowed {tolerance})"
        );
    }
}
