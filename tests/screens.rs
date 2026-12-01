//! Screens and halftone dictionaries: `setscreen`, `setcolorscreen`,
//! `sethalftone` and their readbacks (#1268). Expectations are Ghostscript
//! 10.07.1's (`-dNODISPLAY` and `png16m` at 72 dpi), pinned by hand in the
//! comments; where a program differs from gs on purpose the test says so and
//! `notes/1268-screens-and-halftones.md` lists it.

use pscat::{Interp, Limits, PsError};

mod common;
use common::CommandDeadline as _;

fn run(src: &str) -> Interp {
    let mut it = Interp::with_page(100, 100).expect("test page");
    it.run_str(src)
        .unwrap_or_else(|e| panic!("run failed: {}", it.error_report(&e)));
    it
}

fn eval(src: &str) -> Vec<String> {
    run(src).operand_stack().iter().map(|o| o.repr()).collect()
}

/// The error a program stops with, and what it leaves on the operand stack.
fn fails(src: &str) -> (PsError, Vec<String>) {
    let mut it = Interp::with_page(100, 100).expect("test page");
    let e = it.run_str(src).expect_err("expected an error");
    let stack = it.operand_stack().iter().map(|o| o.repr()).collect();
    (e, stack)
}

fn error_of(src: &str) -> PsError {
    fails(src).0
}

const HT1: &str = "<< /HalftoneType 1 /Frequency 30 /Angle 15 /SpotFunction {pop} >>";

// ---------------------------------------------------------------- readbacks

const DEFAULT_SPOT: &str = "{180 --mul-- --cos-- --exch-- 180 --mul-- --cos-- --add-- 2 --div--}";

#[test]
fn the_initial_screen_is_the_devices_default() {
    // gs at 72 dpi: 4.49971914 lines per inch at 0 degrees, and a procedure
    // (a lookup in a string of thresholds). pscat reads the 72 dpi default as
    // 72 * 0.0624961 = 4.4997192, the PLRM's example spot function.
    assert_eq!(eval("currentscreen"), ["4.4997192", "0.0", DEFAULT_SPOT]);
    assert_eq!(eval("currentscreen xcheck exch pop exch pop"), ["true"]);
}

#[test]
fn the_initial_halftone_is_a_type_1_dictionary() {
    // gs: <</HalftoneType 1 /Frequency 4.4997 /Angle 0 /SpotFunction {...}>>
    assert_eq!(
        eval(
            "currenthalftone dup length exch dup /HalftoneType get exch \
             dup /Frequency get type exch dup /Angle get type exch /SpotFunction get xcheck"
        ),
        ["4", "1", "realtype", "realtype", "true"]
    );
}

#[test]
fn the_default_screen_round_trips_through_sethalftone() {
    // The Adobe Illustrator prolog does exactly this on every object.
    assert_eq!(
        eval("currenthalftone sethalftone currenthalftone /HalftoneType get"),
        ["1"]
    );
    assert_eq!(
        eval("currenthalftone dup /Frequency get exch sethalftone currentscreen pop pop exch pop"),
        ["4.4997192"]
    );
}

#[test]
fn the_default_colour_screen_is_four_copies_of_the_screen() {
    let one = ["4.4997192", "0.0", DEFAULT_SPOT];
    let want: Vec<&str> = one.iter().copied().cycle().take(12).collect();
    assert_eq!(eval("currentcolorscreen"), want);
}

#[test]
fn setscreen_reads_back_reals_and_the_procedure() {
    // gs: 7 3 {pop} setscreen currentscreen -> 7.0 3.0 {pop}: both reals.
    assert_eq!(
        eval("7 3 {pop} setscreen currentscreen"),
        ["7.0", "3.0", "{pop}"]
    );
    // 60 45 {pop}: the angle is kept as a number, not wrapped.
    assert_eq!(
        eval("60 450 {pop} setscreen currentscreen pop exch pop"),
        ["450.0"]
    );
    // The very procedure the program gave.
    assert_eq!(
        eval("60 45 {pop} setscreen currentscreen exch pop exch pop xcheck"),
        ["true"]
    );
}

#[test]
fn setscreen_makes_a_type_1_dictionary_with_four_entries() {
    // gs: <</HalftoneType 1 /Frequency 60.0 /Angle 45.0 /SpotFunction {pop}>>,
    // no /Actual* entries, and a fresh dictionary on every readback.
    assert_eq!(
        eval(
            "60 45 {pop} setscreen currenthalftone dup length exch dup /HalftoneType get exch \
             dup /Frequency get exch dup /Angle get exch /SpotFunction get"
        ),
        ["4", "1", "60.0", "45.0", "{pop}"]
    );
    assert_eq!(
        eval("60 45 {pop} setscreen currenthalftone currenthalftone eq"),
        ["false"]
    );
}

#[test]
fn setcolorscreen_reads_back_red_green_blue_gray() {
    // gs: currentcolorscreen gives red green blue gray as numbers and the
    // procedures; currentscreen the gray one (40 45 here).
    assert_eq!(
        eval(
            "10 0 {pop} 20 15 {pop pop 0} 30 30 {exch pop} 40 45 {pop pop 1} setcolorscreen \
             currentcolorscreen"
        ),
        [
            "10.0",
            "0.0",
            "{pop}",
            "20.0",
            "15.0",
            "{pop pop 0}",
            "30.0",
            "30.0",
            "{exch pop}",
            "40.0",
            "45.0",
            "{pop pop 1}"
        ]
    );
    assert_eq!(
        eval(
            "10 0 {pop} 20 15 {pop pop 0} 30 30 {exch pop} 40 45 {pop pop 1} setcolorscreen \
             currentscreen"
        ),
        ["40.0", "45.0", "{pop pop 1}"]
    );
}

#[test]
fn setcolorscreen_makes_a_type_2_dictionary_with_thirteen_entries() {
    // gs: HalftoneType 2 and Red/Green/Blue/Gray Frequency, Angle, SpotFunction.
    assert_eq!(
        eval(
            "10 0 {pop} 20 15 {pop pop 0} 30 30 {exch pop} 40 45 {pop pop 1} setcolorscreen \
             currenthalftone dup length exch dup /HalftoneType get exch \
             dup /RedFrequency get exch dup /GreenAngle get exch dup /BlueSpotFunction get exch \
             /GrayFrequency get"
        ),
        ["13", "2", "10.0", "15.0", "{exch pop}", "40.0"]
    );
}

#[test]
fn setscreen_after_setcolorscreen_gives_four_equal_screens() {
    assert_eq!(
        eval(
            "10 0 {pop} 20 15 {pop pop 0} 30 30 {exch pop} 40 45 {pop pop 1} setcolorscreen \
             60 45 {pop} setscreen currentcolorscreen 12 array astore \
             dup 0 get exch dup 3 get exch dup 6 get exch 9 get"
        ),
        ["60.0", "60.0", "60.0", "60.0"]
    );
}

// ------------------------------------------------------------------ state

#[test]
fn the_screen_follows_gsave_grestore_save_restore_and_gstates() {
    assert_eq!(
        eval(
            "20 10 {pop} setscreen gsave 30 20 {pop pop 1} setscreen grestore currentscreen pop pop"
        ),
        ["20.0"]
    );
    assert_eq!(
        eval(
            "20 10 {pop} setscreen save 30 20 {pop pop 1} setscreen restore currentscreen pop pop"
        ),
        ["20.0"]
    );
    assert_eq!(
        eval(
            "20 10 {pop} setscreen /g gstate def g currentgstate pop \
             30 20 {pop pop 1} setscreen g setgstate currentscreen pop pop"
        ),
        ["20.0"]
    );
    // grestore with nothing saved comes back to the job's initial state: gs
    // and pscat both read the device default again.
    assert_eq!(
        eval("20 10 {pop} setscreen grestore currentscreen pop pop 100 mul round"),
        ["450.0"]
    );
}

#[test]
fn initgraphics_showpage_and_erasepage_keep_the_screen() {
    // gs: a device parameter, so these leave it alone (20.0 after each).
    assert_eq!(
        eval(
            "20 10 {pop} setscreen initgraphics currentscreen pop pop \
             erasepage currentscreen pop pop showpage currentscreen pop pop"
        ),
        ["20.0", "20.0", "20.0"]
    );
}

#[test]
fn setpagedevice_puts_the_default_screen_back_and_leaves_the_transfer() {
    // gs 10.07.1: a call that changes nothing (`<< /Duplex false >>`) resets
    // the screen to the device's default and keeps the transfer function.
    assert_eq!(
        eval(
            "20 10 {pop} setscreen {1 exch sub} settransfer << /PageSize [100 100] >> setpagedevice \
             currentscreen pop pop 100 mul round currenttransfer"
        ),
        ["450.0", "{1 exch sub}"]
    );
}

// ----------------------------------------------------------- setscreen errors

#[test]
fn setscreen_refuses_a_bad_operand_untouched() {
    // gs: typecheck for a non-number or a non-procedure, rangecheck for a
    // frequency of 0 or less, each leaving the operands.
    for (src, err) in [
        ("60 45 3 setscreen", PsError::Typecheck),
        ("60 (a) {pop} setscreen", PsError::Typecheck),
        ("(a) 45 {pop} setscreen", PsError::Typecheck),
        ("0 45 {pop} setscreen", PsError::Rangecheck),
        ("-5 45 {pop} setscreen", PsError::Rangecheck),
        ("60 45 [1 2] setscreen", PsError::Typecheck),
        // gs takes a procedure only: an operator and a literal array are a
        // typecheck.
        ("60 45 /pop load setscreen", PsError::Typecheck),
        ("60 45 {pop} cvlit setscreen", PsError::Typecheck),
        ("1 2 setscreen", PsError::StackUnderflow),
        ("setscreen", PsError::StackUnderflow),
    ] {
        let (e, stack) = fails(src);
        assert_eq!(e, err, "{src}");
        let operands = src.split(" setscreen").next().expect("operands");
        let n = operands.split_whitespace().count();
        if err != PsError::StackUnderflow {
            assert!(
                stack.len() >= n.min(3),
                "{src}: operands kept, got {stack:?}"
            );
        }
    }
    // The screen in force is untouched by a refusal.
    assert_eq!(
        eval(
            "20 10 {pop} setscreen { 0 45 {pop} setscreen } stopped pop clear currentscreen pop pop"
        ),
        ["20.0"]
    );
}

#[test]
fn a_frequency_below_a_tenth_is_a_rangecheck() {
    // gs: 0.0999 is a rangecheck at 72 dpi, 0.1 and up are not (the cell would
    // not fit its device). pscat takes the 72 dpi boundary at every resolution.
    assert_eq!(
        error_of("0.09 45 {pop pop 0} setscreen"),
        PsError::Rangecheck
    );
    assert_eq!(eval("0.1 45 {pop pop 0} setscreen 1"), ["1"]);
}

// -------------------------------------------------------- sampling the spot

#[test]
fn a_spot_function_is_called_with_x_and_y_inside_the_cell() {
    // gs calls it for each pixel of the cell, x and y strictly inside -1..1.
    // pscat calls it on a grid of 1..=32 points a side; at 72 dpi a 4.5 line
    // screen has a 16 pixel cell, so 16 x 16 = 256 calls.
    let out = eval(
        "/n 0 def /lo 1 def /hi -1 def \
         4.5 0 { /y exch def /x exch def /n n 1 add def \
                 x lo lt { /lo x def } if y lo lt { /lo y def } if \
                 x hi gt { /hi x def } if y hi gt { /hi y def } if 0 } setscreen \
         n lo -1 gt hi 1 lt",
    );
    assert_eq!(out, ["256", "true", "true"]);
}

#[test]
fn the_grid_is_the_cell_in_device_pixels_between_one_and_thirty_two() {
    // 60 lines at 72 dpi: a 1.2 pixel cell, one call. 0.1 lines: capped at
    // 32 x 32 = 1024 calls.
    assert_eq!(
        eval("/n 0 def 60 45 { /n n 1 add def pop pop 0 } setscreen n"),
        ["1"]
    );
    assert_eq!(
        eval("/n 0 def 0.1 45 { /n n 1 add def pop pop 0 } setscreen n"),
        ["1024"]
    );
}

#[test]
fn a_spot_function_result_must_be_a_number_from_minus_one_to_one() {
    // gs: -1 and 1 are fine; 1.5 is a rangecheck; a string a typecheck; an
    // undefined name an undefined; nothing left a stackunderflow (on an empty
    // stack: the result is taken from whatever is on top).
    assert_eq!(eval("60 45 {pop pop 1} setscreen 1"), ["1"]);
    assert_eq!(eval("60 45 {pop pop -1} setscreen 1"), ["1"]);
    assert_eq!(
        error_of("60 45 {pop pop 1.5} setscreen"),
        PsError::Rangecheck
    );
    assert_eq!(
        error_of("60 45 {pop pop -1.001} setscreen"),
        PsError::Rangecheck
    );
    assert_eq!(
        error_of("60 45 {pop pop (a)} setscreen"),
        PsError::Typecheck
    );
    assert!(matches!(
        error_of("60 45 {foo} setscreen"),
        PsError::Undefined(_)
    ));
    assert_eq!(
        error_of("60 45 {pop pop} setscreen"),
        PsError::StackUnderflow
    );
}

#[test]
fn setscreen_takes_the_top_as_the_result_and_leaves_the_rest() {
    // gs: a function that leaves more than one value leaves the extra ones on
    // the stack (one x a call for `{pop}`); the count of calls differs from
    // gs's (its cell), so only that it is nonzero is pinned.
    let out = eval("60 45 {pop dup} setscreen count");
    assert_eq!(out.len(), 2);
    assert_ne!(out[1], "0");
}

#[test]
fn a_failed_setscreen_leaves_the_screen_in_force() {
    assert_eq!(
        eval(
            "20 10 {pop} setscreen { 30 20 {pop pop 5} setscreen } stopped pop clear \
             currentscreen pop pop"
        ),
        ["20.0"]
    );
}

#[test]
fn an_exit_out_of_a_spot_function_installs_nothing() {
    assert_eq!(
        eval(
            "20 10 {pop} setscreen { 1 { 30 20 {pop pop 0 exit} setscreen } repeat } stopped pop \
             clear currentscreen pop pop"
        ),
        ["20.0"]
    );
}

// ------------------------------------------------------------- sethalftone

#[test]
fn sethalftone_type_1_reads_back_the_very_dictionary() {
    // gs: currenthalftone is the dictionary sethalftone took (`eq`), and
    // /Frequency and /Angle keep their types (30 and 15 stay integers).
    assert_eq!(
        eval(&format!(
            "/d {HT1} def d sethalftone currenthalftone d eq currentscreen"
        )),
        ["true", "30", "15", "{pop}"]
    );
    // A key added afterwards is seen: the object is the same.
    assert_eq!(
        eval(&format!(
            "/d {HT1} def d sethalftone d /Foo 5 put currenthalftone /Foo known"
        )),
        ["true"]
    );
}

#[test]
fn sethalftone_type_1_makes_the_four_screens_equal() {
    assert_eq!(
        eval(&format!(
            "{HT1} sethalftone currentcolorscreen 12 array astore \
             dup 0 get exch dup 3 get exch dup 6 get exch 9 get"
        )),
        ["30", "30", "30", "30"]
    );
}

#[test]
fn a_type_1_dictionary_with_actual_entries_gets_them_filled_in() {
    // gs fills /ActualFrequency and /ActualAngle in when the dictionary has
    // them (29.67 and 15.95 for 30 and 15 on its 72 dpi device). pscat's
    // screen is exactly what was asked for.
    assert_eq!(
        eval(
            "/d << /HalftoneType 1 /Frequency 30 /Angle 15 /SpotFunction {pop} \
             /ActualFrequency 0 /ActualAngle 0 >> def d sethalftone \
             d /ActualFrequency get d /ActualAngle get"
        ),
        ["30.0", "15.0"]
    );
    // And never adds them.
    assert_eq!(eval(&format!("/d {HT1} def d sethalftone d length")), ["4"]);
}

#[test]
fn a_restore_undoes_the_actual_entries_sethalftone_filled_in() {
    assert_eq!(
        eval(
            "/d << /HalftoneType 1 /Frequency 30 /Angle 15 /SpotFunction {pop} \
             /ActualFrequency 0 >> def save d sethalftone d /ActualFrequency get exch restore \
             d /ActualFrequency get"
        ),
        ["30.0", "0"]
    );
}

#[test]
fn a_threshold_size_that_overflows_is_a_rangecheck() {
    // 65535 x 65535 cells twice over passes a 32-bit usize only by luck.
    assert_eq!(
        error_of(
            "<< /HalftoneType 10 /Xsquare 65535 /Ysquare 65535 /Thresholds 1 string >> sethalftone"
        ),
        PsError::Rangecheck
    );
    assert_eq!(
        error_of(
            "<< /HalftoneType 16 /Width 65535 /Height 65535 /Width2 65535 /Height2 65535 \
             /Thresholds 1 string >> sethalftone"
        ),
        PsError::Rangecheck
    );
}

#[test]
fn sethalftone_takes_every_type() {
    let ok = [
        // 1: a spot function.
        HT1.to_string(),
        // 2: four spot functions.
        "<< /HalftoneType 2 /RedFrequency 21 /RedAngle 1 /RedSpotFunction {pop} \
           /GreenFrequency 22 /GreenAngle 2 /GreenSpotFunction {pop} \
           /BlueFrequency 23 /BlueAngle 3 /BlueSpotFunction {pop} \
           /GrayFrequency 24 /GrayAngle 4 /GraySpotFunction {pop} >>"
            .to_string(),
        // 3: one threshold array, Width x Height bytes.
        "<< /HalftoneType 3 /Width 4 /Height 4 /Thresholds 16 string >>".to_string(),
        // 4: four threshold arrays.
        "<< /HalftoneType 4 /RedWidth 2 /RedHeight 2 /RedThresholds 4 string \
           /GreenWidth 2 /GreenHeight 2 /GreenThresholds 4 string \
           /BlueWidth 2 /BlueHeight 2 /BlueThresholds 4 string \
           /GrayWidth 2 /GrayHeight 2 /GrayThresholds 4 string >>"
            .to_string(),
        // 5: a /Default and colorants (the colorants are not checked: gs takes
        // an incomplete one, and a non-dictionary value).
        "<< /HalftoneType 5 /Default << /HalftoneType 3 /Width 2 /Height 2 /Thresholds 4 string >> \
           /Cyan << /HalftoneType 1 >> /Red 1 >>"
            .to_string(),
        // 6: a threshold array from a string (the PLRM) or a file (gs).
        "<< /HalftoneType 6 /Width 4 /Height 4 /Thresholds 16 string >>".to_string(),
        "<< /HalftoneType 6 /Width 4 /Height 4 /Thresholds (6162636465666768696a6b6c6d6e6f7071727374>) /ASCIIHexDecode filter >>"
            .to_string(),
        // 10: two squares, Xsquare^2 + Ysquare^2 bytes.
        "<< /HalftoneType 10 /Xsquare 2 /Ysquare 3 /Thresholds 13 string >>".to_string(),
        // 16: 16-bit thresholds, one rectangle or two.
        "<< /HalftoneType 16 /Width 4 /Height 4 /Thresholds 32 string >>".to_string(),
        "<< /HalftoneType 16 /Width 4 /Height 4 /Width2 2 /Height2 2 /Thresholds 40 string >>"
            .to_string(),
    ];
    for dict in ok {
        let it = run(&format!("{dict} dup sethalftone currenthalftone eq count"));
        let stack: Vec<String> = it.operand_stack().iter().map(|o| o.repr()).collect();
        assert_eq!(stack, ["true", "1"], "{dict}");
    }
}

#[test]
fn a_halftone_that_is_not_type_1_reads_back_to_currentscreen_as_60_0_and_the_dictionary() {
    // gs: 60 0 <the dictionary>, for every type but 1 (and a setcolorscreen's
    // type 2). currentcolorscreen gives it four times.
    for dict in [
        "<< /HalftoneType 3 /Width 4 /Height 4 /Thresholds 16 string >>",
        "<< /HalftoneType 5 /Default << /HalftoneType 1 /Frequency 20 /Angle 0 /SpotFunction {pop} >> >>",
        "<< /HalftoneType 2 /RedFrequency 21 /RedAngle 1 /RedSpotFunction {pop} \
           /GreenFrequency 22 /GreenAngle 2 /GreenSpotFunction {pop} \
           /BlueFrequency 23 /BlueAngle 3 /BlueSpotFunction {pop} \
           /GrayFrequency 24 /GrayAngle 4 /GraySpotFunction {pop} >>",
    ] {
        let out = eval(&format!(
            "/d {dict} def d sethalftone currentscreen d eq 3 1 roll"
        ));
        assert_eq!(out, ["true", "60.0", "0.0"], "{dict}");
        let out = eval(&format!(
            "/d {dict} def d sethalftone currentcolorscreen 12 array astore \
             dup 2 get d eq exch 11 get d eq exch pop"
        ));
        assert_eq!(out, ["true"], "{dict}");
    }
}

#[test]
fn sethalftone_errors_are_gss_and_leave_the_dictionary() {
    let t = "/Frequency 30 /Angle 15 /SpotFunction {pop}";
    let cases: Vec<(String, PsError)> = vec![
        ("3".into(), PsError::Typecheck),
        ("<< >>".into(), PsError::Undefined("HalftoneType".into())),
        (
            "<< /HalftoneType 1 >>".into(),
            PsError::Undefined("Frequency".into()),
        ),
        (
            "<< /HalftoneType 1 /Frequency 30 >>".into(),
            PsError::Undefined("Angle".into()),
        ),
        (
            "<< /HalftoneType 1 /Frequency 30 /Angle 15 >>".into(),
            PsError::Undefined("SpotFunction".into()),
        ),
        (
            "<< /HalftoneType 1 /Frequency 30 /Angle 15 /SpotFunction 1 >>".into(),
            PsError::Typecheck,
        ),
        (
            "<< /HalftoneType 1 /Frequency 0 /Angle 15 /SpotFunction {pop} >>".into(),
            PsError::Rangecheck,
        ),
        (
            "<< /HalftoneType 1 /Frequency (a) /Angle 15 /SpotFunction {pop} >>".into(),
            PsError::Typecheck,
        ),
        (
            "<< /HalftoneType 1 /Frequency 30 /Angle (a) /SpotFunction {pop} >>".into(),
            PsError::Typecheck,
        ),
        // The type: a real is a typecheck, an unknown one a rangecheck.
        (format!("<< /HalftoneType 1.0 {t} >>"), PsError::Typecheck),
        ("<< /HalftoneType (a) >>".into(), PsError::Typecheck),
        ("<< /HalftoneType 7 >>".into(), PsError::Rangecheck),
        ("<< /HalftoneType 0 >>".into(), PsError::Rangecheck),
        // Threshold arrays: missing, short, long, empty, over 65535.
        (
            "<< /HalftoneType 3 /Width 4 /Height 4 >>".into(),
            PsError::Undefined("Thresholds".into()),
        ),
        (
            "<< /HalftoneType 3 /Width 4 /Height 4 /Thresholds 15 string >>".into(),
            PsError::Rangecheck,
        ),
        (
            "<< /HalftoneType 3 /Width 4 /Height 4 /Thresholds 17 string >>".into(),
            PsError::Rangecheck,
        ),
        (
            "<< /HalftoneType 3 /Width 0 /Height 4 /Thresholds 16 string >>".into(),
            PsError::Rangecheck,
        ),
        (
            "<< /HalftoneType 3 /Width 70000 /Height 4 /Thresholds 16 string >>".into(),
            PsError::Rangecheck,
        ),
        (
            "<< /HalftoneType 3 /Width 4 /Height 4 /Thresholds [1 2] >>".into(),
            PsError::Typecheck,
        ),
        // Type 10: the string is Xsquare^2 + Ysquare^2 bytes.
        (
            "<< /HalftoneType 10 /Xsquare 2 /Ysquare 3 /Thresholds 12 string >>".into(),
            PsError::Rangecheck,
        ),
        // Type 4 needs all four colorants.
        (
            "<< /HalftoneType 4 /RedWidth 2 /RedHeight 2 /RedThresholds 4 string \
               /GreenWidth 2 /GreenHeight 2 /GreenThresholds 4 string \
               /BlueWidth 2 /BlueHeight 2 /BlueThresholds 4 string >>"
                .into(),
            PsError::Undefined("GrayWidth".into()),
        ),
        // Type 5: a /Default of a kind it allows.
        ("<< /HalftoneType 5 >>".into(), PsError::Rangecheck),
        (
            "<< /HalftoneType 5 /Default 3 >>".into(),
            PsError::Rangecheck,
        ),
        (
            format!("<< /HalftoneType 5 /Default << /HalftoneType 5 /Default {HT1} >> >>"),
            PsError::Rangecheck,
        ),
        // A type 16 with only one of the second rectangle's sides.
        (
            "<< /HalftoneType 16 /Width 4 /Height 4 /Width2 2 /Thresholds 40 string >>".into(),
            PsError::Undefined("Height2".into()),
        ),
        // A /TransferFunction that is not a procedure.
        (
            format!("<< /HalftoneType 1 {t} /TransferFunction 3 >>"),
            PsError::Typecheck,
        ),
    ];
    for (dict, want) in cases {
        let (e, stack) = fails(&format!("{dict} sethalftone"));
        assert_eq!(e, want, "{dict}");
        assert_eq!(
            stack.len(),
            1,
            "the dictionary stays: {dict} left {stack:?}"
        );
    }
    assert_eq!(fails("sethalftone"), (PsError::StackUnderflow, vec![]));
}

#[test]
fn a_spot_function_that_fails_in_sethalftone_leaves_just_the_dictionary() {
    // gs: ostack=1 whatever the function left: it wants exactly one result
    // above the dictionary, a typecheck for none or more than one.
    for (spot, want) in [
        ("{foo}", PsError::Undefined("foo".into())),
        ("{pop pop (a)}", PsError::Typecheck),
        ("{pop pop}", PsError::Typecheck),
        ("{pop pop 0.5 0.5}", PsError::Typecheck),
        ("{pop pop 5}", PsError::Rangecheck),
    ] {
        let (e, stack) = fails(&format!(
            "7 << /HalftoneType 1 /Frequency 30 /Angle 0 /SpotFunction {spot} >> sethalftone"
        ));
        assert_eq!(e, want, "{spot}");
        assert_eq!(
            stack.len(),
            2,
            "{spot}: the 7 and the dictionary, got {stack:?}"
        );
    }
    // The ones that pass: -1 and 1.
    assert_eq!(
        eval(
            "<< /HalftoneType 1 /Frequency 30 /Angle 0 /SpotFunction {pop pop 1} >> sethalftone count"
        ),
        ["0"]
    );
}

#[test]
fn sethalftone_takes_the_dictionary_off_the_stack() {
    assert_eq!(
        eval(&format!("1 2 {HT1} sethalftone count")),
        ["1", "2", "2"]
    );
}

#[test]
fn a_failed_sethalftone_leaves_the_screen_in_force() {
    assert_eq!(
        eval(&format!(
            "{HT1} sethalftone {{ << /HalftoneType 1 /Frequency 9 /Angle 0 /SpotFunction {{pop pop 5}} >> \
             sethalftone }} stopped pop clear currentscreen pop pop"
        )),
        ["30"]
    );
}

#[test]
fn a_type_6_threshold_file_is_read_and_a_short_one_is_a_rangecheck() {
    // gs: a 22-byte file for a 4 x 4 array is fine, an 8-byte one a rangecheck.
    assert_eq!(
        eval(
            "<< /HalftoneType 6 /Width 4 /Height 4 /Thresholds (6162636465666768696a6b6c6d6e6f7071727374>) /ASCIIHexDecode filter >> \
             dup sethalftone /Thresholds get read pop"
        ),
        ["113"]
    );
    assert_eq!(
        error_of(
            "<< /HalftoneType 6 /Width 4 /Height 4 /Thresholds (6162636465666768>) /ASCIIHexDecode filter >> sethalftone"
        ),
        PsError::Rangecheck
    );
    // gs reads the file at set time, leaving it where a later read finds `a`
    // again; pscat reads the bytes it needs and leaves the file after them.
}

#[test]
fn the_halftone_follows_gsave_and_grestore() {
    assert_eq!(
        eval(&format!(
            "{HT1} sethalftone gsave 60 45 {{pop}} setscreen grestore currentscreen pop pop"
        )),
        ["30"]
    );
}

// ------------------------------------------------------------- the raster

fn render(src: &str) -> Vec<u8> {
    let mut it = Interp::with_page(60, 60).expect("page");
    it.run_str(src)
        .unwrap_or_else(|e| panic!("run failed: {}", it.error_report(&e)));
    it.gfx().pixmap.data().to_vec()
}

#[test]
fn no_screen_changes_a_pixel() {
    // gs png16m: a gray ramp is byte-identical under setscreen, sethalftone
    // (any type) and a halftone dictionary's /TransferFunction. pscat's
    // contone output is the same with them all.
    let body = "0 1 59 { dup 59 div setgray 1 0 60 mul 0 1 60 rectfill pop } for \
                0.5 setgray 10 10 40 40 rectfill 1 0 0 setrgbcolor 20 20 20 20 rectfill";
    let plain = render(body);
    for setup in [
        "5 45 {dup mul exch dup mul add 1 exch sub} setscreen",
        "<< /HalftoneType 1 /Frequency 5 /Angle 45 /SpotFunction {pop pop 0} \
           /TransferFunction {1 exch sub} >> sethalftone",
        "<< /HalftoneType 3 /Width 2 /Height 2 /Thresholds <00 80 40 c0> >> sethalftone",
        "10 0 {pop} 20 15 {pop pop 0} 30 30 {exch pop} 40 45 {pop pop 1} setcolorscreen",
    ] {
        assert_eq!(render(&format!("{setup} {body}")), plain, "{setup}");
    }
}

// ----------------------------------------------------------------- limits

#[test]
fn a_step_limit_stops_a_spot_function_that_runs_long_and_charges_it() {
    let mut it = Interp::with_page(100, 100).expect("page");
    it.set_limits(Limits::none().with_max_steps(20_000))
        .expect("no memory limit");
    // 256 calls of a 1000-iteration loop: far past 20 000 steps.
    let err = it
        .run_str("4.5 0 { 1000 { } repeat pop pop 0 } setscreen")
        .expect_err("over the step limit");
    assert_eq!(err, PsError::StepsExceeded);
    assert!(it.steps_used() > 0);
    // Nothing was installed.
    it.set_limits(Limits::none()).expect("no memory limit");
    it.run_str("currentscreen pop pop 100 mul round")
        .expect("readback");
    assert_eq!(it.operand_stack().last().expect("freq").repr(), "450.0");
}

#[test]
fn a_step_limit_stops_sethalftone_and_charges_it() {
    let mut it = Interp::with_page(100, 100).expect("page");
    it.set_limits(Limits::none().with_max_steps(20_000))
        .expect("no memory limit");
    let err = it
        .run_str(
            "<< /HalftoneType 1 /Frequency 4.5 /Angle 0 \
             /SpotFunction { 1000 { } repeat pop pop 0 } >> sethalftone",
        )
        .expect_err("over the step limit");
    assert_eq!(err, PsError::StepsExceeded);
    assert!(it.steps_used() > 0);
    // Stopped by a limit, it leaves just the dictionary, as an error does.
    assert_eq!(it.operand_stack().len(), 1);
}

#[test]
fn a_threshold_file_is_charged_as_it_is_read() {
    // The program's own text as the file (`currentfile`): 1 MiB of it is the
    // thresholds, 1024 steps at a step per KiB, which a limit of 500 stops.
    // (Reading `currentfile` is not charged anywhere else, so the charge
    // deleted fails this test.)
    let src = format!(
        "<< /HalftoneType 6 /Width 1024 /Height 1024 /Thresholds currentfile >> sethalftone\n{}\n1 2 3",
        "x".repeat((1 << 20) - 1)
    );
    let mut free = Interp::with_page(100, 100).expect("page");
    free.run_str(&src).expect("read without a limit");
    // The file ended at the 1 MiB: the program goes on after it.
    let stack: Vec<String> = free.operand_stack().iter().map(|o| o.repr()).collect();
    assert_eq!(stack, ["1", "2", "3"]);

    let mut it = Interp::with_page(100, 100).expect("page");
    it.set_limits(Limits::none().with_max_steps(500))
        .expect("no memory limit");
    let err = it.run_str(&src).expect_err("over the step limit");
    assert_eq!(err, PsError::StepsExceeded);
    assert!(it.steps_used() > 0, "the read was charged");
}

#[test]
fn a_threshold_array_over_the_cap_is_a_rangecheck() {
    assert_eq!(
        error_of(
            "<< /HalftoneType 6 /Width 65535 /Height 65535 /Thresholds (6162636465666768>) /ASCIIHexDecode filter >> sethalftone"
        ),
        PsError::Rangecheck
    );
}

// ------------------------------------------------------- gs, where installed

/// One program, run by gs and by pscat: each case prints one line (`ok` and
/// the operand count, or the error and the count), so the two outputs are
/// compared line for line. Cases are the ones gs 10.07.1 and pscat agree on;
/// the differences are in `notes/1268-screens-and-halftones.md`.
#[test]
fn ghostscript_gives_the_same_errors_and_readbacks() {
    if !common::gs_available() {
        return;
    }
    let cases: &[&str] = &[
        "60 45 3 setscreen",
        "60 (a) {pop} setscreen",
        "(a) 45 {pop} setscreen",
        "0 45 {pop} setscreen",
        "-5 45 {pop} setscreen",
        "60 45 [1 2] setscreen",
        "60 45 /pop load setscreen",
        "60 45 {pop} cvlit setscreen",
        "1 2 setscreen",
        "setscreen",
        "60 45 {pop pop 1.5} setscreen",
        "60 45 {pop pop (a)} setscreen",
        "60 45 {pop pop} setscreen",
        "1 2 3 4 5 6 7 8 9 10 11 setcolorscreen",
        "0 2 {pop} 1 2 {pop} 1 2 {pop} 1 2 {pop} setcolorscreen",
        "1 2 {pop} 1 2 {pop} 1 2 {pop} 1 2 3 setcolorscreen",
        "3 sethalftone",
        "<< >> sethalftone",
        "<< /HalftoneType 1 >> sethalftone",
        "<< /HalftoneType 1 /Frequency 30 /Angle 15 >> sethalftone",
        "<< /HalftoneType 1 /Frequency 30 /Angle 15 /SpotFunction 1 >> sethalftone",
        "<< /HalftoneType 1 /Frequency 0 /Angle 15 /SpotFunction {pop} >> sethalftone",
        "<< /HalftoneType 1.0 /Frequency 30 /Angle 15 /SpotFunction {pop} >> sethalftone",
        "<< /HalftoneType 7 >> sethalftone",
        "<< /HalftoneType (a) >> sethalftone",
        "<< /HalftoneType 1 /Frequency 30 /Angle 0 /SpotFunction {foo} >> sethalftone",
        "<< /HalftoneType 1 /Frequency 30 /Angle 0 /SpotFunction {pop pop} >> sethalftone",
        "<< /HalftoneType 1 /Frequency 30 /Angle 0 /SpotFunction {pop pop 5} >> sethalftone",
        "<< /HalftoneType 1 /Frequency 30 /Angle 0 /SpotFunction {pop pop 0 0} >> sethalftone",
        "<< /HalftoneType 3 /Width 4 /Height 4 /Thresholds 16 string >> sethalftone",
        "<< /HalftoneType 3 /Width 4 /Height 4 /Thresholds 15 string >> sethalftone",
        "<< /HalftoneType 3 /Width 4 /Height 4 >> sethalftone",
        "<< /HalftoneType 3 /Width 0 /Height 4 /Thresholds 16 string >> sethalftone",
        "<< /HalftoneType 3 /Width 70000 /Height 4 /Thresholds 16 string >> sethalftone",
        "<< /HalftoneType 10 /Xsquare 2 /Ysquare 3 /Thresholds 13 string >> sethalftone",
        "<< /HalftoneType 10 /Xsquare 2 /Ysquare 3 /Thresholds 12 string >> sethalftone",
        "<< /HalftoneType 5 >> sethalftone",
        "<< /HalftoneType 5 /Default 3 >> sethalftone",
        "<< /HalftoneType 5 /Default << /HalftoneType 3 /Width 2 /Height 2 /Thresholds 4 string >> /Cyan 1 >> sethalftone",
        "<< /HalftoneType 1 /Frequency 30 /Angle 15 /SpotFunction {pop} /TransferFunction 3 >> sethalftone",
        "<< /HalftoneType 1 /Frequency 0 /Angle (a) /SpotFunction {pop} >> sethalftone",
        "0 0 {pop} 60 0 {pop} 60 0 {pop} 60 0 5 setcolorscreen",
        "<< /HalftoneType 5 /Default << /HalftoneType 1 /Frequency 30 /Angle 15 /SpotFunction {pop} >> /TransferFunction 5 >> sethalftone",
        "7 << /HalftoneType 1 /Frequency 60 /Angle 0 /SpotFunction {pop pop pop stop} >> sethalftone",
        // Readbacks, each as the type and the count that follow.
        "7 3 {pop} setscreen currentscreen pop type exch type",
        "60 450 {pop} setscreen currentscreen pop pop =only",
        "60 45 {pop} setscreen currenthalftone dup length exch /HalftoneType get",
        "10 0 {pop} 20 15 {pop pop 0} 30 30 {pop pop 1} 40 45 {pop} setcolorscreen currentscreen pop exch =only",
        "10 0 {pop} 20 15 {pop pop 0} 30 30 {pop pop 1} 40 45 {pop} setcolorscreen currenthalftone length",
        "<< /HalftoneType 1 /Frequency 30 /Angle 15 /SpotFunction {pop} >> sethalftone currentscreen pop type exch type",
        "<< /HalftoneType 3 /Width 4 /Height 4 /Thresholds 16 string >> sethalftone currentscreen pop type exch type",
        "<< /HalftoneType 3 /Width 4 /Height 4 /Thresholds 16 string >> sethalftone currentcolorscreen 12 array astore 11 get type",
        "20 10 {pop} setscreen << /Duplex false >> setpagedevice currentscreen pop pop type",
        "20 10 {pop} setscreen gsave 30 20 {pop} setscreen grestore currentscreen pop pop =only",
        "20 10 {pop} setscreen initgraphics currentscreen pop pop =only",
        "currenthalftone dup length exch /HalftoneType get",
        "currenthalftone sethalftone currenthalftone /HalftoneType get",
    ];
    // Where a spot function stops with x and y still on the stack, only the
    // verdict is compared: gs's coordinates are its own cell's pixels.
    let verdict_only: &[&str] = &["60 45 {foo} setscreen", "60 45 {pop pop 1.5} setscreen"];
    let mut program = String::from(
        "/T { stopped { (ERR ) print $error /errorname get 64 string cvs print \
             ( ostack=) print count = } { (ok ) print count = } ifelse \
             count array astore { dup type /integertype eq { =only } { dup type /realtype eq \
             { =only } { dup type /nametype eq { =only } { pop } ifelse } ifelse } ifelse \
             ( ) print } forall () = clear } def\n",
    );
    program.push_str(
        "/V { stopped { (ERR ) print $error /errorname get 64 string cvs print \
             ( ostack=) print count = } { (ok ) print count = } ifelse (-) = clear } def\n",
    );
    for case in cases {
        program.push_str(&format!("{{ {case} }} T\n"));
    }
    for case in verdict_only {
        program.push_str(&format!("{{ {case} }} V\n"));
    }
    let dir = common::scratch_dir("pscat-screens-gs");
    let file = dir.join("screens.ps");
    std::fs::write(&file, &program).expect("write");
    let gs = std::process::Command::new("gs")
        .args(["-q", "-dNODISPLAY", "-dBATCH", "-dNOSAFER"])
        .arg(&file)
        .stdin(std::process::Stdio::null())
        .output_deadline()
        .expect("run gs");
    let ours = std::process::Command::new(env!("CARGO_BIN_EXE_pscat"))
        .args(["--headless"])
        .arg(&file)
        .stdin(std::process::Stdio::null())
        .output_deadline()
        .expect("run pscat");
    let gs_lines = String::from_utf8_lossy(&gs.stdout).to_string();
    let our_lines = String::from_utf8_lossy(&ours.stdout).to_string();
    let _ = std::fs::remove_dir_all(&dir);
    let (g, o): (Vec<_>, Vec<_>) = (gs_lines.lines().collect(), our_lines.lines().collect());
    assert_eq!(g.len(), o.len(), "gs:\n{gs_lines}\npscat:\n{our_lines}");
    // Each case prints two lines: the verdict and the stack it left.
    for (i, case) in cases.iter().chain(verdict_only).enumerate() {
        let (gv, ov) = (&g[2 * i..2 * i + 2], &o[2 * i..2 * i + 2]);
        assert_eq!(gv, ov, "case {i}: {case}");
    }
}

// ------------------------------------------------- review round 1 (PR #1599)

#[test]
fn sethalftone_gives_the_dictionary_back_when_the_spot_function_ate_it() {
    // gs: `7 <dict>` after a function that pops below its own operands and stops.
    assert_eq!(
        eval(
            "/d << /HalftoneType 1 /Frequency 60 /Angle 0 /SpotFunction {pop pop pop stop} >> def \
             7 d { sethalftone } stopped pop count"
        ),
        ["7", "-dict-", "2"]
    );
}

#[test]
fn every_typecheck_comes_before_a_rangecheck() {
    // gs: typecheck, though the frequency is also out of range.
    assert_eq!(
        error_of("<< /HalftoneType 1 /Frequency 0 /Angle (a) /SpotFunction {pop} >> sethalftone"),
        PsError::Typecheck
    );
    assert_eq!(
        error_of("<< /HalftoneType 1 /Frequency 0 /Angle 0 /SpotFunction 5 >> sethalftone"),
        PsError::Typecheck
    );
    assert_eq!(
        error_of("0 0 {pop} 60 0 {pop} 60 0 {pop} 60 0 5 setcolorscreen"),
        PsError::Typecheck
    );
}

#[test]
fn a_type_5_dictionarys_own_transfer_function_is_ignored() {
    // gs 10.07.1: ok with /TransferFunction 5 on a type 5 dictionary.
    assert_eq!(
        eval(&format!(
            "<< /HalftoneType 5 /Default {HT1} /TransferFunction 5 >> sethalftone count"
        )),
        ["0"]
    );
}
