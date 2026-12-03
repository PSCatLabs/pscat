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

// ------------------------------------------- shading patterns (#1595)

/// Shadings on a 100 x 100 page: an axial ramp red to blue, a function-based
/// one (red, green, blue, white at the corners) and a triangle mesh.
const AXIAL: &str = "<< /ShadingType 2 /ColorSpace /DeviceRGB /Coords [0 0 100 0] \
     /Function << /FunctionType 2 /Domain [0 1] /C0 [1 0 0] /C1 [0 0 1] /N 1 >> \
     /Extend [true true] >>";
const TYPE1: &str = "<< /ShadingType 1 /ColorSpace /DeviceRGB /Matrix [100 0 0 100 0 0] \
     /Function << /FunctionType 0 /Domain [0 1 0 1] /Range [0 1 0 1 0 1] /Size [2 2] \
        /BitsPerSample 8 /DataSource <ff0000 00ff00 0000ff ffffff> >> >>";
const MESH: &str = "<< /ShadingType 4 /ColorSpace /DeviceRGB /BitsPerCoordinate 8 \
     /BitsPerComponent 8 /BitsPerFlag 8 /Decode [0 100 0 100 0 1 0 1 0 1] \
     /DataSource <00 00 00 ff 00 00  00 ff 00 00 ff 00  00 80 ff 00 00 ff> >>";

/// Meshes for the gs-pinned tests below (#1649), on the 100 x 100 page: a
/// triangle and a lattice, then flat square patches whose colour is a plane
/// (gray 0, 0, 1, 1 at the corners) or has a cross term.
const MESH_RGB: &str = "<< /ShadingType 4 /ColorSpace /DeviceRGB /DataSource \
     [0 0 0 1 0 0  0 100 0 0 1 0  0 50 100 0 0 1] >>";
const LATTICE: &str = "<< /ShadingType 5 /ColorSpace /DeviceRGB /VerticesPerRow 2 \
     /DataSource [0 0 1 0 0  100 0 0 1 0  0 100 0 0 1  100 100 1 1 1] >>";
/// A Coons patch whose gray colour is a plane (corners 0 0 1 1).
const PATCH_PLANE: &str = "<< /ShadingType 6 /ColorSpace /DeviceGray /DataSource [0 \
     0 0  0 33  0 66  0 100  33 100  66 100  100 100  100 66  100 33  100 0  66 0  33 0 \
     0 0 1 1] >>";
/// A Coons patch with a red, green, white and blue corner: a cross term.
const PATCH_CROSS: &str = "<< /ShadingType 6 /ColorSpace /DeviceRGB /DataSource [0 \
     0 0  0 33  0 66  0 100  33 100  66 100  100 100  100 66  100 33  100 0  66 0  33 0 \
     1 0 0  0 1 0  1 1 1  0 0 1] >>";
/// A tensor patch whose gray colour is a plane (corners 0 0 1 1).
const TENSOR_PLANE: &str = "<< /ShadingType 7 /ColorSpace /DeviceGray /DataSource [0 \
     0 0  0 33  0 66  0 100  33 100  66 100  100 100  100 66  100 33  100 0  66 0  33 0 \
     33 33  33 66  66 66  66 33  0 0 1 1] >>";
/// A CMYK triangle whose cyan and black both vary: its colour is not linear
/// in RGB, so it is blended in CMYK and converted at each pixel.
const MESH_CMYK: &str = "<< /ShadingType 4 /ColorSpace /DeviceCMYK /DataSource \
     [0 0 0 1 0 0 0  0 100 0 0 0 0 1  0 50 100 0 0 0 0] >>";
/// A triangle whose `/Function` is linear in the vertex's `t`: 0 at the
/// base, 1 at the top.
const MESH_RAMP: &str = "<< /ShadingType 4 /ColorSpace /DeviceGray \
     /Function << /FunctionType 2 /Domain [0 1] /C0 [0] /C1 [1] /N 1 >> \
     /DataSource [0  0 0 0  0 100 0 0  0 0 100 1] >>";
/// A function-based shading whose gray is x, from a 2 x 2 table.
const TYPE1_X: &str = "<< /ShadingType 1 /ColorSpace /DeviceGray /Matrix [100 0 0 100 0 0] \
     /Function << /FunctionType 0 /Domain [0 1 0 1] /Range [0 1] /Size [2 2] \
        /BitsPerSample 8 /DataSource <00 ff 00 ff> >> >>";

/// `shading` made into a pattern under the transfer `made`, painted over
/// the page under the transfer `used`.
fn pattern_page(made: &str, used: &str, shading: &str) -> Interp {
    run(&format!(
        "{made} settransfer << /PatternType 2 /Shading {shading} >> matrix makepattern \
         /P exch def {used} settransfer /Pattern setcolorspace P setcolor 0 0 100 100 rectfill"
    ))
}

/// Points inside the mesh's triangle and the other two shadings' squares.
const SPOTS: [(u32, u32); 4] = [(50, 70), (30, 90), (70, 90), (50, 40)];

fn near(a: (u8, u8, u8), b: (u8, u8, u8), by: u8) -> bool {
    a.0.abs_diff(b.0) <= by && a.1.abs_diff(b.1) <= by && a.2.abs_diff(b.2) <= by
}

#[test]
fn a_shading_pattern_takes_the_transfer_in_force_when_it_is_made() {
    // gs 10.07.1 (probes of #1595): a pattern made under an inversion and
    // painted under none is inverted; made under none and painted under an
    // inversion it is not; made and painted under it, inverted once. The
    // same for axial, function-based and mesh shadings.
    for (what, shading) in [("axial", AXIAL), ("type 1", TYPE1), ("mesh", MESH)] {
        let plain = pattern_page("{}", "{}", shading);
        let made = pattern_page(INVERT, "{}", shading);
        let used = pattern_page("{}", INVERT, shading);
        let both = pattern_page(INVERT, INVERT, shading);
        for (x, y) in SPOTS {
            let p = px(&plain, x, y);
            let flip = (255 - p.0, 255 - p.1, 255 - p.2);
            assert!(
                near(px(&made, x, y), flip, 3),
                "{what} made under: {:?} vs {flip:?}",
                px(&made, x, y)
            );
            assert!(near(px(&used, x, y), p, 3), "{what} used under");
            assert!(near(px(&both, x, y), flip, 3), "{what} both");
        }
        // The shading really painted: the spots are not the page's white.
        assert_ne!(px(&plain, 50, 70), (255, 255, 255), "{what}");
    }
}

#[test]
fn a_shading_pattern_is_mapped_once() {
    // An inverting table applied twice would cancel; a halving one shows it.
    let half = "{0.5 mul}";
    for (what, shading) in [("axial", AXIAL), ("type 1", TYPE1), ("mesh", MESH)] {
        let plain = pattern_page("{}", "{}", shading);
        let made = pattern_page(half, "{}", shading);
        for (x, y) in SPOTS {
            let p = px(&plain, x, y);
            let want = (p.0 / 2, p.1 / 2, p.2 / 2);
            assert!(
                near(px(&made, x, y), want, 2),
                "{what}: {:?} vs {want:?}",
                px(&made, x, y)
            );
        }
    }
    // The background, once, where the shading does not reach.
    let shading = "<< /ShadingType 2 /ColorSpace /DeviceRGB /Coords [40 0 60 0] \
         /Function << /FunctionType 2 /Domain [0 1] /C0 [1 0 0] /C1 [0 0 1] /N 1 >> \
         /Extend [false false] /Background [0.8 0.8 0.8] >>";
    let it = pattern_page(half, "{}", shading);
    assert!(
        near(px(&it, 5, 50), (102, 102, 102), 2),
        "{:?}",
        px(&it, 5, 50)
    );
    assert!(near(px(&it, 95, 50), (102, 102, 102), 2));
}

#[test]
fn a_ramp_between_two_stops_stays_linear_between_the_mapped_stops() {
    // gs 10.07.1: a 0 to 1 gray ramp under {dup mul} is still a straight
    // line (its two ends map to themselves): 128 at the middle, not 64, and
    // under {.5 sub abs 2 mul} it is 1 throughout. The stops are mapped and
    // the colour between them is linear (#1595; #1629 item 1 noted the
    // resampling the stops had before).
    let ramp = "<< /ShadingType 2 /ColorSpace /DeviceGray /Coords [0 0 100 0] \
         /Function << /FunctionType 2 /Domain [0 1] /C0 [0] /C1 [1] /N 1 >> \
         /Extend [true true] >> shfill";
    let it = run(&format!("{{dup mul}} settransfer {ramp}"));
    assert!(
        px(&it, 50, 50).0.abs_diff(128) <= 2,
        "{:?}",
        px(&it, 50, 50)
    );
    assert!(px(&it, 25, 50).0.abs_diff(65) <= 2);
    let it = run(&format!("{{.5 sub abs 2 mul}} settransfer {ramp}"));
    assert!(px(&it, 10, 50).0 >= 253 && px(&it, 50, 50).0 >= 253);
    // A shading pattern is the same.
    let it = pattern_page(
        "{dup mul}",
        "{}",
        "<< /ShadingType 2 /ColorSpace /DeviceGray /Coords [0 0 100 0] \
         /Function << /FunctionType 2 /Domain [0 1] /C0 [0] /C1 [1] /N 1 >> \
         /Extend [true true] >>",
    );
    assert!(px(&it, 50, 50).0.abs_diff(128) <= 2);
}

// Ghostscript 10.07.1 maps a mesh's colours as follows under a curved
// transfer (`{dup mul}`), measured on `png16m` at 72 dpi (#1649); each
// expected value below is a gs pixel, and pscat is held to within 2 levels
// of it. The unmapped colour at the same pixel is far away, so a program
// that maps each pixel (the old behaviour) or maps twice fails.
//
// - Type 4 and 5 (and a patch whose colour is a plane): the vertex colours
//   are mapped and the colour is blended linearly between them.
// - A `/Function`: its stops are mapped, the colour straight between.
// - A function-based shading, and a patch with a cross term in its colour:
//   mapped at each pixel (gs cuts them fine).
/// `((x, y), (r, g, b))`: a pixel and what gs painted there.
type Spot = ((u32, u32), (u8, u8, u8));

/// `shading` painted by `shfill` under `{dup mul}`.
fn square(shading: &str) -> Interp {
    run(&format!("{{dup mul}} settransfer {shading} shfill"))
}

fn assert_near(what: &str, it: &Interp, spots: &[Spot]) {
    for &((x, y), want) in spots {
        let got = px(it, x, y);
        assert!(
            near(got, want, 3),
            "{what} at ({x}, {y}): {got:?}, gs {want:?}"
        );
    }
}

#[test]
fn a_triangle_mesh_is_mapped_at_its_vertices_and_blended_as_gs_does() {
    // gs 10.07.1: (50,70) is 35% red, 35% green, 30% blue, so mapped at
    // the vertices and blended it is about (89, 89, 77) (88, 91, 75); mapped
    // at the pixel it would be (31, 31, 23).
    let spots = [
        ((50, 70), (88, 91, 75)),
        ((25, 75), (158, 33, 62)),
        ((30, 90), (165, 65, 24)),
        ((50, 40), (50, 52, 151)),
    ];
    assert_near("type 4", &square(MESH_RGB), &spots);
    // The same pattern is painted by `shading_layer`, made under the transfer.
    assert_near(
        "type 4 pattern",
        &pattern_page("{dup mul}", "{}", MESH_RGB),
        &spots,
    );
    // A lattice (type 5): red, green over blue, white.
    assert_near(
        "type 5",
        &square(LATTICE),
        &[
            ((50, 70), (50, 128, 75)),
            ((25, 75), (127, 65, 62)),
            ((30, 90), (152, 77, 24)),
        ],
    );
}

#[test]
fn a_mesh_function_is_mapped_at_its_stops_and_read_straight_as_gs_does() {
    // t runs 0 to 1 up the triangle and {dup mul} keeps both ends: gs reads
    // the ramp straight between them (t itself), not t squared.
    let spots = [
        ((25, 75), (62, 62, 62)),
        ((50, 70), (75, 75, 75)),
        ((20, 50), (126, 126, 126)),
        ((10, 90), (24, 24, 24)),
    ];
    assert_near("type 4 function", &square(MESH_RAMP), &spots);
    assert_near(
        "type 4 function pattern",
        &pattern_page("{dup mul}", "{}", MESH_RAMP),
        &spots,
    );
    // A curved function keeps its curve: t squared, then mapped, is t to
    // the fourth (gs: 3 at (50,70) where t = .3, 24 at 25 on the page).
    let curved = MESH_RAMP.replace("/N 1", "/N 2");
    assert_near(
        "type 4 curved function",
        &square(&curved),
        &[((50, 70), (3, 3, 3)), ((25, 75), (0, 0, 0))],
    );
}

#[test]
fn a_patch_is_mapped_at_its_corners_when_its_colour_is_a_plane_and_per_pixel_otherwise() {
    // Corner colours 0 0 1 1 make the colour a plane over the patch: gs
    // maps the corners and blends (128 at the middle, not 64).
    let plane = [
        ((50, 70), (128, 128, 128)),
        ((25, 75), (65, 65, 65)),
        ((40, 85), (103, 103, 103)),
        ((20, 50), (52, 52, 52)),
    ];
    assert_near("coons plane", &square(PATCH_PLANE), &plane);
    assert_near("tensor plane", &square(TENSOR_PLANE), &plane);
    assert_near(
        "coons plane pattern",
        &pattern_page("{dup mul}", "{}", PATCH_PLANE),
        &plane,
    );
    // A plane that varies along both axes (corners 0 0.5 1 0.5): gs fills
    // the patch as two triangles, c0 c1 c3 and c1 c2 c3, over the mapped
    // corners (0, .25, 1, .25), so the middle is .25 (64) and not the .5625
    // a bilinear blend of the mapped corners gives (Codex round 1).
    assert_near(
        "a plane over both axes",
        &square(&PATCH_PLANE.replace("0 0 1 1]", "0 0.5 1 0.5]")),
        &[
            ((50, 50), (64, 64, 64)),
            ((75, 25), (159, 159, 159)),
            ((25, 75), (32, 32, 32)),
            ((50, 25), (111, 111, 111)),
        ],
    );
    // Gray corners 0 0 1 0.999 are still a plane to gs (128 at the middle),
    // and 0 0 1 0.9 is not (56: mapped at each pixel).
    let nearly = |last: &str| PATCH_PLANE.replace("0 0 1 1]", &format!("0 0 1 {last}]"));
    assert_near(
        "a nearly flat patch",
        &square(&nearly("0.999")),
        &[((50, 70), (128, 128, 128)), ((25, 75), (65, 65, 65))],
    );
    assert_near(
        "a patch that is not flat",
        &square(&nearly("0.9")),
        &[((50, 70), (56, 56, 56)), ((25, 75), (14, 14, 14))],
    );
    // A cross term (red, green, white, blue corners): gs maps each pixel.
    assert_near(
        "coons cross term",
        &square(PATCH_CROSS),
        &[
            ((50, 70), (63, 23, 65)),
            ((25, 75), (99, 15, 16)),
            ((50, 50), (63, 62, 65)),
            ((10, 90), (172, 2, 2)),
        ],
    );
    assert_near(
        "coons cross term pattern",
        &pattern_page("{dup mul}", "{}", PATCH_CROSS),
        &[((50, 70), (63, 23, 65)), ((25, 75), (99, 15, 16))],
    );
}

#[test]
fn a_function_based_shading_is_still_mapped_at_each_pixel_as_gs_does() {
    // gs 10.07.1 cuts a Type 1 shading finely and maps each piece, even
    // where its table is a plane (gray = x here): 65 at x = 50, which is
    // 0.5 squared, not 128. So nothing changed for it in #1649.
    let spots = [
        ((50, 50), (65, 65, 65)),
        ((25, 75), (16, 16, 16)),
        ((75, 25), (145, 145, 145)),
        ((90, 50), (208, 208, 208)),
    ];
    assert_near("type 1", &square(TYPE1_X), &spots);
    assert_near(
        "type 1 pattern",
        &pattern_page("{dup mul}", "{}", TYPE1_X),
        &spots,
    );
    // The corners of a 2 x 2 RGB table, and a point inside it.
    assert_near(
        "type 1 rgb",
        &square(TYPE1),
        &[
            ((50, 70), (63, 65, 22)),
            ((30, 90), (110, 23, 2)),
            ((75, 75), (35, 144, 15)),
        ],
    );
}

#[test]
fn a_mesh_pattern_and_a_shfill_agree_and_every_colour_is_mapped_once() {
    // A halving table applied twice would be a quarter. For each kind of
    // mapping (vertex, ramp, pixel), under {0.5 mul}, whatever the colour
    // is, the pattern is half of the unmapped pattern, and under {dup mul}
    // the pattern and the `shfill` are the same page.
    for (what, shading) in [
        ("type 4", MESH_RGB),
        ("type 5", LATTICE),
        ("function mesh", MESH_RAMP),
        ("plane patch", PATCH_PLANE),
        ("cross patch", PATCH_CROSS),
        ("tensor plane", TENSOR_PLANE),
    ] {
        let plain = pattern_page("{}", "{}", shading);
        let halved = pattern_page("{0.5 mul}", "{}", shading);
        for (x, y) in [(50, 70), (25, 75), (30, 90), (40, 70), (35, 60)] {
            let p = px(&plain, x, y);
            let want = (p.0 / 2, p.1 / 2, p.2 / 2);
            assert!(
                near(px(&halved, x, y), want, 2),
                "{what} at ({x}, {y}): {:?} vs {want:?}",
                px(&halved, x, y)
            );
        }
        let made = pattern_page("{dup mul}", "{}", shading);
        let filled = square(shading);
        for (x, y) in [(50, 70), (25, 75), (30, 90), (40, 70), (35, 60)] {
            assert!(
                near(px(&made, x, y), px(&filled, x, y), 2),
                "{what} at ({x}, {y}): pattern {:?}, shfill {:?}",
                px(&made, x, y),
                px(&filled, x, y)
            );
        }
    }
}

#[test]
fn a_cmyk_mesh_is_still_mapped_at_each_pixel() {
    // Its colour is blended in CMYK and converted at each pixel, which is not
    // linear in RGB, so mapping the converted vertices would change the
    // picture even for a straight table. Not modelled on gs, whose CMYK
    // conversion is its own: the mapping is per pixel, as it was.
    let plain = run(&format!("{MESH_CMYK} shfill"));
    let squared = square(MESH_CMYK);
    for (x, y) in [(50, 70), (40, 80), (60, 85), (35, 60)] {
        let p = px(&plain, x, y);
        let sq = |c: u8| (f32::from(c) / 255.0).powi(2) * 255.0;
        let want = (sq(p.0) as u8, sq(p.1) as u8, sq(p.2) as u8);
        assert!(
            near(px(&squared, x, y), want, 2),
            "({x}, {y}): {:?} vs {want:?}",
            px(&squared, x, y)
        );
    }
}

#[test]
fn a_straight_transfer_leaves_every_kind_of_mesh_as_it_was() {
    // Inversion is a straight line, so mapping the vertices and blending is
    // the same as blending and mapping: the new path and the old agree.
    for (what, shading) in [
        ("type 4", MESH_RGB),
        ("type 5", LATTICE),
        ("function mesh", MESH_RAMP),
        ("plane patch", PATCH_PLANE),
        ("cross patch", PATCH_CROSS),
        ("cmyk", MESH_CMYK),
    ] {
        let plain = run(&format!("{shading} shfill"));
        let inverted = run(&format!("{INVERT} settransfer {shading} shfill"));
        for (x, y) in [(50, 70), (25, 75), (30, 90), (40, 70), (35, 60)] {
            let p = px(&plain, x, y);
            let want = (255 - p.0, 255 - p.1, 255 - p.2);
            assert!(
                near(px(&inverted, x, y), want, 2),
                "{what} at ({x}, {y}): {:?} vs {want:?}",
                px(&inverted, x, y)
            );
        }
    }
}

/// The layer of a Type 1 pattern is mapped under the limits. Both programs
/// set the inverting transfer once; in one the pattern is made after it (its
/// layer is mapped), in the other before it (not mapped). The first costs
/// the layer's pass more, and a cap between the two stops it. A mesh is
/// mapped as it is painted (at its vertices, or at each pixel it already
/// charges for, #1649): no pass of its own, so the same steps either way.
#[test]
fn mapping_a_shading_patterns_layer_is_held_against_the_step_limit() {
    let steps = |src: &str, cap: Option<u64>| {
        let mut it = Interp::with_page(100, 100).expect("page");
        // Steps are counted under a limit; no cap is a very high one.
        it.set_limits(Limits::none().with_max_steps(cap.unwrap_or(1 << 40)))
            .expect("no memory limit");
        let r = it.run_str(src);
        (r, it.steps_used())
    };
    let pair = |shading: &str| {
        let make =
            format!("<< /PatternType 2 /Shading {shading} >> matrix makepattern /P exch def");
        let paint = "/Pattern setcolorspace P setcolor 0 0 100 100 rectfill";
        (
            format!("{INVERT} settransfer {make} {paint}"),
            format!("{make} {INVERT} settransfer {paint}"),
        )
    };
    let (mapped_src, plain_src) = pair(TYPE1);
    let (r, mapped) = steps(&mapped_src, None);
    r.expect("runs");
    let (r, plain) = steps(&plain_src, None);
    r.expect("runs");
    // The 100 x 100 layer is 10 steps of work.
    assert!(mapped >= plain + 5, "type 1: {mapped} vs {plain}");
    let (r, used) = steps(&plain_src, Some(plain + 1));
    r.expect("the unmapped program fits its own count");
    assert!(used > 0);
    let (r, used) = steps(&mapped_src, Some(plain + 1));
    assert_eq!(r, Err(PsError::StepsExceeded), "type 1");
    assert!(used > 0, "type 1");
    // A mesh is charged for what it paints, mapped or not, and a cap below
    // that still stops it.
    for (what, shading) in [("triangles", MESH), ("patch", PATCH_CROSS)] {
        let (mapped_src, plain_src) = pair(shading);
        let (r, mapped) = steps(&mapped_src, None);
        r.expect("runs");
        let (r, plain) = steps(&plain_src, None);
        r.expect("runs");
        assert!(plain > 0, "{what}");
        assert_eq!(mapped, plain, "{what}: mapping is no pass of its own");
        let (r, used) = steps(&mapped_src, Some(plain - 1));
        assert_eq!(r, Err(PsError::StepsExceeded), "{what}");
        assert!(used > 0, "{what}");
    }
}

// --------------------------------------------- recorders: patterns, backdrop

/// The bytes of the `n`th FunctionType 0 stream of `pdf`, inflated.
fn function_stream(pdf: &[u8], n: usize) -> Vec<u8> {
    use std::io::Read as _;
    let key = b"/FunctionType 0";
    let mut at = 0;
    let mut found = 0;
    while let Some(i) = pdf[at..].windows(key.len()).position(|w| w == key) {
        let dict = at + i;
        let s = dict
            + pdf[dict..]
                .windows(7)
                .position(|w| w == b"stream\n")
                .expect("stream")
            + 7;
        at = s;
        if found < n {
            found += 1;
            continue;
        }
        let end = s + pdf[s..]
            .windows(10)
            .position(|w| w == b"\nendstream")
            .expect("endstream");
        let mut out = Vec::new();
        flate2::read::ZlibDecoder::new(&pdf[s..end])
            .read_to_end(&mut out)
            .expect("inflates");
        return out;
    }
    panic!("no FunctionType 0 stream");
}

fn recorded(src: &str) -> (Vec<String>, Vec<u8>) {
    let mut it = Interp::with_page(100, 100).expect("page");
    it.gfx_mut().enable_svg();
    it.gfx_mut().enable_pdf();
    it.run_str(src)
        .unwrap_or_else(|e| panic!("run failed: {}", it.error_report(&e)));
    (
        it.gfx().svg_pages().expect("svg"),
        it.gfx().pdf_document().expect("pdf"),
    )
}

#[test]
fn a_gradient_pattern_is_transferred_in_svg_and_pdf() {
    let src = |made: &str| {
        format!(
            "{made} settransfer << /PatternType 2 /Shading {AXIAL} >> matrix makepattern \
             /Pattern setcolorspace setcolor 0 0 100 100 rectfill showpage"
        )
    };
    let (svg, pdf) = recorded(&src(INVERT));
    assert!(svg[0].contains("stop-color=\"#00ffff\""), "{}", svg[0]);
    assert!(svg[0].contains("stop-color=\"#ffff00\""), "{}", svg[0]);
    assert!(!svg[0].contains("stop-color=\"#ff0000\""), "{}", svg[0]);
    let text = common::pdf_text(&pdf);
    assert!(text.contains("/C0 [0 1 1]"), "{text}");
    assert!(text.contains("/C1 [1 1 0]"), "{text}");
    // Made before the transfer is set: as it was.
    let (svg, pdf) = recorded(&format!(
        "<< /PatternType 2 /Shading {AXIAL} >> matrix makepattern /P exch def \
         {INVERT} settransfer /Pattern setcolorspace P setcolor 0 0 100 100 rectfill showpage"
    ));
    assert!(svg[0].contains("stop-color=\"#ff0000\""), "{}", svg[0]);
    assert!(common::pdf_text(&pdf).contains("/C0 [1 0 0]"));
}

#[test]
fn a_gradient_pattern_background_is_transferred_in_svg_and_pdf() {
    let shading = "<< /ShadingType 2 /ColorSpace /DeviceRGB /Coords [40 0 60 0] \
         /Function << /FunctionType 2 /Domain [0 1] /C0 [1 0 0] /C1 [0 0 1] /N 1 >> \
         /Extend [false false] /Background [1 0 0.5] >>";
    let (svg, pdf) = recorded(&format!(
        "{INVERT} settransfer << /PatternType 2 /Shading {shading} >> matrix makepattern \
         /Pattern setcolorspace setcolor 0 0 100 100 rectfill showpage"
    ));
    assert!(
        svg[0].contains("#00ff80") || svg[0].contains("#00ff7f"),
        "{}",
        svg[0]
    );
    assert!(common::pdf_text(&pdf).contains("/Background [0 1 0.5"));
}

#[test]
fn the_native_pdf_function_shading_is_transferred() {
    // The table is an 8-bit sample grid; with a transfer set each sample is
    // mapped (here inverted).
    let (_, plain) = recorded(&format!("{TYPE1} shfill showpage"));
    let (_, inv) = recorded(&format!("{INVERT} settransfer {TYPE1} shfill showpage"));
    let plain = function_stream(&plain, 0);
    let inv = function_stream(&inv, 0);
    // The same nodes, 3 bytes each; red and white at its corners.
    assert_eq!(plain.len(), inv.len());
    assert_eq!(&plain[..3], &[255, 0, 0]);
    assert_eq!(&plain[plain.len() - 3..], &[255, 255, 255]);
    assert_eq!(&inv[..3], &[0, 255, 255], "red, inverted");
    assert_eq!(&inv[inv.len() - 3..], &[0, 0, 0], "white, inverted");
    // The same through a pattern.
    let make = |tf: &str| {
        recorded(&format!(
            "{tf} settransfer << /PatternType 2 /Shading {TYPE1} >> matrix makepattern \
             /Pattern setcolorspace setcolor 0 0 100 100 rectfill showpage"
        ))
        .1
    };
    let inv = function_stream(&make(INVERT), 0);
    assert_eq!(&inv[..3], &[0, 255, 255]);
}

#[test]
fn a_function_shading_with_a_table_of_its_own_keeps_its_nodes_under_a_transfer() {
    // A 129 x 2 gray table of alternating black and white along x: the PDF
    // copy sits on its 129 nodes, so a transfer (an identity one too) maps
    // every node and the stripes stay. (Codex round 1 on PR #1644: a fixed
    // 65 x 65 grid sampled only the black nodes.)
    let row: String = (0..129)
        .map(|i| if i % 2 == 0 { "00" } else { "ff" })
        .collect();
    let shading = format!(
        "<< /ShadingType 1 /ColorSpace /DeviceGray /Matrix [100 0 0 100 0 0] \
         /Function << /FunctionType 0 /Domain [0 1 0 1] /Range [0 1] /Size [129 2] \
            /BitsPerSample 8 /DataSource <{row}{row}> >> >> shfill showpage"
    );
    let samples = |tf: &str| function_stream(&recorded(&format!("{tf} {shading}")).1, 0);
    let plain = samples("");
    let identity = samples("{} settransfer");
    let inverted = samples("{1 exch sub} settransfer");
    // Three bytes (the gray's RGB) a node, at least the 129 source nodes.
    assert!(plain.len() >= 129 * 3);
    assert_eq!(plain.len(), identity.len());
    assert_eq!(plain.len(), inverted.len());
    let nodes = |s: &[u8]| s.chunks(3).take(16).map(|c| c[0]).collect::<Vec<_>>();
    assert_eq!(identity, plain, "an identity transfer changes nothing");
    assert_ne!(nodes(&plain)[0], nodes(&plain)[1], "stripes in the table");
    for (p, i) in plain.iter().zip(&inverted) {
        assert_eq!(*i, 255 - *p);
    }
}

/// The first PNG an SVG embeds, decoded.
fn svg_image(svg: &str) -> tiny_skia::Pixmap {
    let b64 = svg
        .split("data:image/png;base64,")
        .nth(1)
        .and_then(|r| r.split('"').next())
        .expect("an embedded PNG");
    let val = |c: u8| match c {
        b'A'..=b'Z' => c - b'A',
        b'a'..=b'z' => c - b'a' + 26,
        b'0'..=b'9' => c - b'0' + 52,
        b'+' => 62,
        _ => 63,
    };
    let bytes: Vec<u8> = b64.bytes().filter(|&c| c != b'=').map(val).collect();
    let png: Vec<u8> = bytes
        .chunks(4)
        .flat_map(|q| {
            let n = q
                .iter()
                .enumerate()
                .fold(0u32, |n, (i, &v)| n | u32::from(v) << (18 - 6 * i));
            [(n >> 16) as u8, (n >> 8) as u8, n as u8]
                .into_iter()
                .take(q.len() - 1)
        })
        .collect();
    tiny_skia::Pixmap::decode_png(&png).expect("a PNG")
}

#[test]
fn a_type_1_or_mesh_pattern_embeds_the_layer_it_was_made_under_in_svg() {
    for (what, shading) in [("type 1", TYPE1), ("mesh", MESH)] {
        let page = |made: &str, used: &str| {
            let (svg, _) = recorded(&format!(
                "{made} settransfer << /PatternType 2 /Shading {shading} >> matrix makepattern \
                 /P exch def {used} settransfer /Pattern setcolorspace P setcolor \
                 0 0 100 100 rectfill showpage"
            ));
            svg_image(&svg[0])
        };
        let (plain, made, used) = (page("{}", "{}"), page(INVERT, "{}"), page("{}", INVERT));
        let at = |im: &tiny_skia::Pixmap| {
            let p = im.pixel(im.width() / 2, im.height() / 2).expect("pixel");
            (p.red(), p.green(), p.blue())
        };
        let p = at(&plain);
        assert!(p != (0, 0, 0) && p != (255, 255, 255), "{what}: {p:?}");
        assert!(
            near(at(&made), (255 - p.0, 255 - p.1, 255 - p.2), 3),
            "{what}"
        );
        assert!(near(at(&used), p, 3), "{what}: made before, used under");
    }
}

/// The 16-bit colour of the first vertex of the mesh stream in `pdf`.
fn first_mesh_vertex(pdf: &[u8]) -> [u16; 3] {
    use std::io::Read as _;
    let at = pdf
        .windows(15)
        .position(|w| w == b"/ShadingType 4 ")
        .expect("a mesh shading");
    let s = at
        + pdf[at..]
            .windows(7)
            .position(|w| w == b"stream\n")
            .expect("stream")
        + 7;
    let end = s + pdf[s..]
        .windows(10)
        .position(|w| w == b"\nendstream")
        .expect("endstream");
    let mut out = Vec::new();
    flate2::read::ZlibDecoder::new(&pdf[s..end])
        .read_to_end(&mut out)
        .expect("inflates");
    // flag 8 bits, x and y 32 bits each, then r, g, b of 16.
    let c = |i: usize| u16::from_be_bytes([out[9 + 2 * i], out[10 + 2 * i]]);
    [c(0), c(1), c(2)]
}

#[test]
fn the_native_pdf_mesh_shading_is_transferred() {
    let (_, plain) = recorded(&format!("{MESH} shfill showpage"));
    let (_, inv) = recorded(&format!("{INVERT} settransfer {MESH} shfill showpage"));
    assert_eq!(first_mesh_vertex(&plain), [65535, 0, 0]);
    assert_eq!(first_mesh_vertex(&inv), [0, 65535, 65535]);
    let (_, pat) = recorded(&format!(
        "{INVERT} settransfer << /PatternType 2 /Shading {MESH} >> matrix makepattern \
         /Pattern setcolorspace setcolor 0 0 100 100 rectfill showpage"
    ));
    assert_eq!(first_mesh_vertex(&pat), [0, 65535, 65535]);
}

#[test]
fn a_mesh_with_a_function_has_its_ramp_transferred_in_pdf() {
    let mesh = "<< /ShadingType 4 /ColorSpace /DeviceGray /BitsPerCoordinate 8 \
         /BitsPerComponent 8 /BitsPerFlag 8 /Decode [0 100 0 100 0 1] \
         /Function << /FunctionType 2 /Domain [0 1] /C0 [0] /C1 [1] /N 1 >> \
         /DataSource <00 00 00 00  00 ff 00 80  00 80 ff ff> >>";
    let (_, plain) = recorded(&format!("{mesh} shfill showpage"));
    let (_, inv) = recorded(&format!("{INVERT} settransfer {mesh} shfill showpage"));
    let (plain, inv) = (common::pdf_text(&plain), common::pdf_text(&inv));
    assert!(plain.contains("/C0 [0 0 0] /C1 [1 1 1]"), "{plain}");
    assert!(inv.contains("/C0 [1 1 1] /C1 [0 0 0]"), "{inv}");
}

#[test]
fn the_backdrop_of_a_new_page_follows_the_transfer_in_all_three_outputs() {
    // gs: after `showpage` the page is erased to gray 1 through the transfer,
    // so an inverting one leaves it black. SVG and PDF used to leave it white
    // where the PNG was black (#1595).
    let (svg, pdf) = recorded(&format!(
        "{INVERT} settransfer 0.25 setgray 10 10 20 20 rectfill showpage \
         0.25 setgray 10 10 20 20 rectfill showpage"
    ));
    // Page 1 is as the first page of a job is: white.
    assert!(svg[0].contains("<rect width=\"100\" height=\"100\" fill=\"#ffffff\"/>"));
    assert!(svg[1].contains("<rect width=\"100\" height=\"100\" fill=\"#000000\"/>"));
    assert!(!svg[1].contains("fill=\"#ffffff\"/>"), "{}", svg[1]);
    let pdf = common::pdf_text(&pdf);
    assert_eq!(pdf.matches("0 0 0 rg 0 0 100 100 re f").count(), 1, "{pdf}");
    // erasepage and setpagedevice are the same.
    let (svg, pdf) = recorded(&format!(
        "{INVERT} settransfer erasepage 1 0 0 setrgbcolor 10 10 20 20 rectfill showpage"
    ));
    assert!(svg[0].contains("fill=\"#000000\"/>"), "{}", svg[0]);
    assert!(common::pdf_text(&pdf).contains("0 0 0 rg 0 0 100 100 re f"));
    let (svg, pdf) = recorded(&format!(
        "{INVERT} settransfer << /PageSize [100 100] >> setpagedevice \
         1 0 0 setrgbcolor 10 10 20 20 rectfill showpage"
    ));
    assert!(
        svg[0].contains("<rect width=\"100\" height=\"100\" fill=\"#000000\"/>"),
        "{}",
        svg[0]
    );
    assert!(common::pdf_text(&pdf).contains("0 0 0 rg 0 0 100 100 re f"));
    // A gray ground comes out as the table says: 1 through {0.5 mul}.
    let (svg, _) = recorded("{0.5 mul} settransfer erasepage showpage");
    assert!(svg[0].contains("fill=\"#808080\"/>"), "{}", svg[0]);
    // The PNG agrees.
    let mut it = Interp::with_page(60, 60).expect("page");
    it.run_str("{1 exch sub} settransfer showpage 0.25 setgray 0 0 10 10 rectfill showpage")
        .expect("run");
    let p = it.gfx().pages()[1].pixel(30, 30).expect("pixel");
    assert_eq!((p.red(), p.green(), p.blue()), (0, 0, 0));
}

#[test]
fn with_no_transfer_or_one_that_keeps_white_the_pages_are_as_they_were() {
    let (plain_svg, plain_pdf) =
        recorded("0.5 setgray 10 10 20 20 rectfill showpage erasepage showpage");
    let (svg, pdf) =
        recorded("{} settransfer 0.5 setgray 10 10 20 20 rectfill showpage erasepage showpage");
    // White stays the white the recorders always wrote.
    assert_eq!(svg, plain_svg);
    assert_eq!(pdf, plain_pdf);
    for page in &plain_svg {
        assert!(page.contains("fill=\"#ffffff\"/>"));
    }
    assert!(!common::pdf_text(&plain_pdf).contains(" re f Q"));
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

#[test]
fn ghostscript_paints_shading_patterns_the_same() {
    // Whole-page fills, so what differs is the transfer alone. A mesh whose
    // triangle reaches past the page, so its edges are off it.
    let mesh = "<< /ShadingType 4 /ColorSpace /DeviceRGB /BitsPerCoordinate 8 \
         /BitsPerComponent 8 /BitsPerFlag 8 /Decode [-300 400 -300 400 0 1 0 1 0 1] \
         /DataSource <00 00 00 ff 00 00  00 ff 00 00 ff 00  00 80 ff 00 00 ff> >>";
    let ramp = |n: u32| {
        format!(
            "<< /ShadingType 2 /ColorSpace /DeviceGray /Coords [0 0 100 0] \
             /Function << /FunctionType 2 /Domain [0 1] /C0 [0] /C1 [1] /N {n} >> \
             /Extend [true true] >>"
        )
    };
    let pattern = |made: &str, used: &str, shading: &str| {
        format!(
            "{made} settransfer << /PatternType 2 /Shading {shading} >> matrix makepattern \
             /P exch def {used} settransfer /Pattern setcolorspace P setcolor 0 0 100 100 rectfill"
        )
    };
    let cases = [
        ("axial, made inverted", pattern(INVERT, "{}", AXIAL), 2),
        ("axial, used inverted", pattern("{}", INVERT, AXIAL), 2),
        ("type 1, made inverted", pattern(INVERT, "{}", TYPE1), 3),
        ("type 1, used inverted", pattern("{}", INVERT, TYPE1), 3),
        ("mesh, made inverted", pattern(INVERT, "{}", mesh), 3),
        ("mesh, used inverted", pattern("{}", INVERT, mesh), 3),
        ("mesh, made halved", pattern("{0.5 mul}", "{}", mesh), 3),
        (
            "linear ramp, {dup mul}",
            pattern("{dup mul}", "{}", &ramp(1)),
            2,
        ),
        (
            "linear ramp, a table with a fold",
            pattern("{.5 sub abs 2 mul}", "{}", &ramp(1)),
            2,
        ),
        (
            // pscat paints the exact curve (171 of 255 at x = 90); gs shades a
            // curved leg in coarser linear pieces (188), so this is loose.
            "curved ramp, {dup mul}",
            pattern("{dup mul}", "{}", &ramp(2)),
            24,
        ),
    ];
    for (what, body, tolerance) in cases {
        let Some(worst) = gs_diff(&body, 100, 100) else {
            return;
        };
        assert!(
            worst <= tolerance,
            "{what}: pscat and gs differ by {worst} levels (allowed {tolerance})"
        );
    }
}

#[test]
fn ghostscript_backdrop_and_shfill_ramps_agree() {
    let ramp = "<< /ShadingType 2 /ColorSpace /DeviceGray /Coords [0 0 100 0] \
         /Function << /FunctionType 2 /Domain [0 1] /C0 [0] /C1 [1] /N 1 >> \
         /Extend [true true] >> shfill";
    for (what, body) in [
        (
            "shfill under {dup mul}",
            format!("{{dup mul}} settransfer {ramp}"),
        ),
        (
            "shfill under a fold",
            format!("{{.5 sub abs 2 mul}} settransfer {ramp}"),
        ),
        (
            "page 2 of an inversion",
            "{1 exch sub} settransfer 0.25 setgray 10 10 40 40 rectfill showpage \
             0.25 setgray 30 30 40 40 rectfill"
                .to_string(),
        ),
    ] {
        let Some(worst) = gs_diff(&body, 100, 100) else {
            return;
        };
        assert!(worst <= 2, "{what}: pscat and gs differ by {worst} levels");
    }
}
