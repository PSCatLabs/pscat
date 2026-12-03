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
    // `currentscreen` gives that dictionary as its third value, not the spot
    // function (#1637).
    assert_eq!(
        eval(&format!(
            "/d {HT1} def d sethalftone currenthalftone d eq currentscreen d eq 4 1 roll"
        )),
        ["true", "true", "30", "15"]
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

// ------------------------------------------- a dictionary for the procedure (#1623)

const HT3: &str = "<< /HalftoneType 3 /Width 1 /Height 1 /Thresholds <80> >>";

#[test]
fn setscreen_takes_the_dictionary_currentscreen_gave_back() {
    // The save/restore idiom after a `sethalftone` of a type other than 1:
    // `currentscreen` gives `60.0 0.0 <dict>` and `setscreen` takes it as if by
    // `sethalftone` (gs: ok, nothing left, `currenthalftone` the very dictionary).
    assert_eq!(
        eval(&format!(
            "/d {HT3} def d sethalftone currentscreen setscreen \
             count currenthalftone d eq"
        )),
        ["0", "true"]
    );
    // The issue's one-liner, and an inline dictionary.
    assert_eq!(
        eval(&format!(
            "{HT3} sethalftone currentscreen setscreen currenthalftone /HalftoneType get"
        )),
        ["3"]
    );
    // And a screen set after it is in force again.
    assert_eq!(
        eval(&format!(
            "{HT3} sethalftone currentscreen 20 10 {{pop}} setscreen setscreen \
             currenthalftone /HalftoneType get"
        )),
        ["3"]
    );
}

#[test]
fn a_dictionary_of_another_type_ignores_the_frequency_and_angle() {
    // gs: `/x /y <type 3> setscreen` is fine, and so is a frequency under the
    // 0.1 floor; the readback is `60.0 0.0 <dict>`.
    assert_eq!(
        eval(&format!(
            "/x /y {HT3} setscreen 0.01 (s) {HT3} setscreen count currentscreen pop exch"
        )),
        ["0", "0.0", "60.0"]
    );
}

#[test]
fn a_type_1_dictionary_takes_the_operands_frequency_and_angle() {
    // gs: the dictionary's own /Frequency and /Angle (50 and 30) lose to the
    // operands (20 and 10), which go in as given (integers), /AccurateScreens
    // is added, and `currenthalftone` is the very dictionary.
    assert_eq!(
        eval(&format!(
            "/d {HT1} def 20 10 d setscreen count currenthalftone d eq \
             d /Frequency get d /Angle get d /AccurateScreens get d length"
        )),
        ["0", "true", "20", "10", "false", "5"]
    );
    // The screen in force reads back as the operands, the spot function the
    // dictionary's.
    // (as numbers, and the dictionary where a procedure would be, #1637).
    assert_eq!(
        eval(&format!(
            "/d {HT1} def 20 10 d setscreen currentscreen d eq 3 1 roll"
        )),
        ["true", "20", "10"]
    );
    // A type 1 dictionary needs neither entry of its own.
    assert_eq!(
        eval(
            "20 10 << /HalftoneType 1 /SpotFunction {pop} >> setscreen \
             currenthalftone /Frequency get"
        ),
        ["20"]
    );
    // The user parameter gives /AccurateScreens its value.
    assert_eq!(
        eval(&format!(
            "<< /AccurateScreens true >> setuserparams /d {HT1} def 20 10 d setscreen \
             d /AccurateScreens get"
        )),
        ["true"]
    );
}

#[test]
fn setcolorscreen_takes_the_dictionary_and_the_last_frequency_and_angle() {
    // gs: eleven ignored operands and the dictionary; the frequency and angle
    // are the two numbers just before it (gs: 30 and 20).
    assert_eq!(
        eval(&format!(
            "/d {HT1} def 1 2 3 4 5 6 7 8 9 30 20 d setcolorscreen count \
             d /Frequency get d /Angle get currenthalftone d eq"
        )),
        ["0", "30", "20", "true"]
    );
    assert_eq!(
        eval(&format!(
            "1 2 3 4 5 6 7 8 9 10 11 {HT3} setcolorscreen count currenthalftone /HalftoneType get"
        )),
        ["0", "3"]
    );
    // `currentcolorscreen` gives the screen four times.
    assert_eq!(
        eval(&format!(
            "1 2 3 4 5 6 7 8 9 30 20 {HT1} setcolorscreen currentcolorscreen \
             12 array astore 3 get"
        )),
        ["30"]
    );
}

#[test]
fn a_restore_undoes_what_setscreen_wrote_into_the_dictionary() {
    // gs: the dictionary is back to its four entries, /Frequency as it was.
    assert_eq!(
        eval(&format!(
            "/d {HT1} def save 20 10 d setscreen d length exch restore d length d /Frequency get"
        )),
        ["5", "4", "30"]
    );
}

#[test]
fn a_refused_dictionary_stays_written_and_leaves_its_operands() {
    // gs: the frequency and angle are written before the dictionary is
    // looked at, so a `typecheck` leaves `/x /y <dict>` and /Frequency /x.
    let (e, stack) = fails(&format!("/x /y {HT1} setscreen"));
    assert_eq!(e, PsError::Typecheck);
    assert_eq!(stack, ["/x", "/y", "-dict-"]);
    assert_eq!(
        eval(&format!(
            "/d {HT1} def {{ /x /y d setscreen }} stopped pop clear d /Frequency get d length"
        )),
        ["/x", "5"]
    );
    // A frequency below the floor: rangecheck, the operands stay.
    let (e, stack) = fails(&format!("0.01 10 {HT1} setscreen"));
    assert_eq!(e, PsError::Rangecheck);
    assert_eq!(stack, ["0.01", "10", "-dict-"]);
    // The dictionary of an unknown type, an empty one and a typeless one.
    assert_eq!(
        error_of("20 10 << /HalftoneType 99 >> setscreen"),
        PsError::Rangecheck
    );
    assert_eq!(
        error_of("20 10 << >> setscreen"),
        PsError::Undefined("HalftoneType".into())
    );
    assert_eq!(
        error_of("20 10 << /HalftoneType (x) >> setscreen"),
        PsError::Typecheck
    );
    assert_eq!(
        error_of("20 10 << /HalftoneType 1 >> setscreen"),
        PsError::Undefined("SpotFunction".into())
    );
    // The screen in force is untouched.
    assert_eq!(
        eval(
            "30 0 {pop} setscreen { 20 10 << /HalftoneType 99 >> setscreen } stopped pop clear \
             currentscreen pop pop"
        ),
        ["30.0"]
    );
}

#[test]
fn a_spot_function_failing_in_a_dictionary_leaves_all_the_operands() {
    // gs: the three operands (twelve for setcolorscreen) stay, the function's
    // own mistakes aside; and, as `sethalftone`, exactly one result is wanted.
    for (spot, err) in [
        ("{pop pop 5}", PsError::Rangecheck),
        ("{pop pop 0 0}", PsError::Typecheck),
        ("{pop pop}", PsError::Typecheck),
    ] {
        let (e, stack) = fails(&format!(
            "20 10 << /HalftoneType 1 /SpotFunction {spot} >> setscreen"
        ));
        assert_eq!(e, err, "{spot}");
        assert_eq!(stack, ["20", "10", "-dict-"], "{spot}");
    }
    let (e, stack) = fails(
        "1 2 3 4 5 6 7 8 9 10 11 << /HalftoneType 1 /SpotFunction {pop pop 5} >> setcolorscreen",
    );
    assert_eq!(e, PsError::Rangecheck);
    assert_eq!(stack.len(), 12);
}

#[test]
fn a_dictionary_with_nothing_under_it_is_a_stackunderflow_that_changes_nothing() {
    // gs installs it and eats what there is; pscat leaves the operands (a
    // deliberate difference, `notes/1623-setscreen-halftone-dictionary.md`).
    let (e, stack) = fails(&format!("{HT1} setscreen"));
    assert_eq!(e, PsError::StackUnderflow);
    assert_eq!(stack, ["-dict-"]);
    assert_eq!(
        error_of(&format!("1 2 3 4 5 6 7 8 9 10 {HT1} setcolorscreen")),
        PsError::StackUnderflow
    );
}

#[test]
fn a_dictionary_in_a_colour_group_that_is_not_last_is_still_a_typecheck() {
    // gs looks at the top operand only: a dictionary anywhere else is a
    // procedure that is not one.
    assert_eq!(
        error_of(&format!(
            "1 2 {HT3} 1 2 {{pop}} 1 2 {{pop}} 1 2 {{pop}} setcolorscreen"
        )),
        PsError::Typecheck
    );
    assert_eq!(
        error_of(&format!("20 {HT3} {{pop}} setscreen")),
        PsError::Typecheck
    );
}

#[test]
fn a_step_limit_stops_a_spot_function_of_a_dictionary_given_to_setscreen() {
    let mut it = Interp::with_page(100, 100).expect("page");
    it.set_limits(Limits::none().with_max_steps(20_000))
        .expect("no memory limit");
    let err = it
        .run_str(
            "4.5 0 << /HalftoneType 1 /SpotFunction { 1000 { } repeat pop pop 0 } >> setscreen",
        )
        .expect_err("over the step limit");
    assert_eq!(err, PsError::StepsExceeded);
    assert!(it.steps_used() > 0);
}

#[test]
fn the_journals_copy_of_the_dictionary_is_charged_before_anything_is_written() {
    // Inside a `save` the first write to the dictionary copies it whole: a
    // dictionary of 100 000 entries is 1 500 steps of work, which a limit of
    // 500 stops, with the dictionary left as it was.
    let mut it = Interp::with_page(100, 100).expect("page");
    it.run_str(
        "/d2 100000 dict def 0 1 99999 { d2 exch 0 put } for \
         d2 /HalftoneType 1 put d2 /SpotFunction {pop} put save pop",
    )
    .expect("set up");
    it.set_limits(Limits::none().with_max_steps(500))
        .expect("no memory limit");
    let before = it.steps_used();
    let err = it
        .run_str("20 10 d2 setscreen")
        .expect_err("over the limit");
    assert_eq!(err, PsError::StepsExceeded);
    assert!(it.steps_used() > before, "the copy was charged");
    it.set_limits(Limits::none()).expect("no memory limit");
    it.run_str("d2 /Frequency known d2 /Angle known")
        .expect("read");
    let stack: Vec<String> = it.operand_stack().iter().map(|o| o.repr()).collect();
    assert_eq!(&stack[stack.len() - 2..], ["false", "false"]);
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
        // A halftone dictionary for the procedure (#1623).
        "<< /HalftoneType 3 /Width 1 /Height 1 /Thresholds <80> >> sethalftone currentscreen setscreen currenthalftone /HalftoneType get",
        "20 10 << /HalftoneType 1 /Frequency 50 /Angle 30 /SpotFunction {pop} >> setscreen currenthalftone dup /Frequency get exch /Angle get",
        "20 10 << /HalftoneType 1 /Frequency 50 /Angle 30 /SpotFunction {pop} >> setscreen currentscreen pop 3 1 roll",
        "20 10 << /HalftoneType 1 /Frequency 50 /Angle 30 /SpotFunction {pop} >> setscreen currenthalftone length",
        "20 10 << /HalftoneType 1 /Frequency 50 /Angle 30 /SpotFunction {pop} >> setscreen currenthalftone /AccurateScreens get =only",
        "20 10 << /HalftoneType 1 /SpotFunction {pop} >> setscreen currenthalftone /Frequency get",
        "20 10 << /HalftoneType 3 /Width 1 /Height 1 /Thresholds <80> >> setscreen currentscreen pop exch",
        "/x /y << /HalftoneType 3 /Width 1 /Height 1 /Thresholds <80> >> setscreen",
        "0.01 (s) << /HalftoneType 3 /Width 1 /Height 1 /Thresholds <80> >> setscreen",
        "/x /y << /HalftoneType 1 /Frequency 50 /Angle 30 /SpotFunction {pop} >> setscreen",
        "0.01 10 << /HalftoneType 1 /Frequency 50 /Angle 30 /SpotFunction {pop} >> setscreen",
        "20 10 << >> setscreen",
        "20 10 << /HalftoneType (x) >> setscreen",
        "20 10 << /HalftoneType 1 >> setscreen",
        "20 10 << /HalftoneType 2 >> setscreen",
        "20 10 << /HalftoneType 99 >> setscreen",
        "20 10 << /HalftoneType 1 /SpotFunction {pop pop 5} >> setscreen",
        "20 10 << /HalftoneType 1 /SpotFunction {pop pop 0 0} >> setscreen",
        "20 10 << /HalftoneType 1 /SpotFunction {pop pop} >> setscreen",
        "20 10 << /HalftoneType 1 /SpotFunction {foo} >> setscreen",
        "20 10 << /HalftoneType 1 /SpotFunction {pop pop pop stop} >> setscreen",
        "/d << /HalftoneType 1 /Frequency 1 /Angle 2 /SpotFunction {pop} >> def { /x /y d setscreen } stopped pop d /Frequency get =only d /Angle get =only d length",
        "/d << /HalftoneType 1 /Frequency 50 /Angle 30 /SpotFunction {pop} >> def save 20 10 d setscreen d length exch restore d length d /Frequency get",
        "1 2 3 4 5 6 7 8 9 10 11 << /HalftoneType 3 /Width 1 /Height 1 /Thresholds <80> >> setcolorscreen currenthalftone /HalftoneType get",
        "1 2 3 4 5 6 7 8 9 30 20 << /HalftoneType 1 /Frequency 50 /Angle 30 /SpotFunction {pop} >> setcolorscreen currenthalftone dup /Frequency get exch /Angle get",
        "1 2 3 4 5 6 7 8 9 10 11 << /HalftoneType 1 /SpotFunction {foo} >> setcolorscreen",
        "1 2 << /HalftoneType 3 /Width 1 /Height 1 /Thresholds <80> >> 1 2 {pop} 1 2 {pop} 1 2 {pop} setcolorscreen",
        "20 << /HalftoneType 3 /Width 1 /Height 1 /Thresholds <80> >> {pop} setscreen",
        // currentscreen and currentcolorscreen give a type 1 dictionary as itself (#1637).
        "<< /HalftoneType 1 /Frequency 30 /Angle 15 /SpotFunction {pop} >> sethalftone currentscreen type",
        "<< /HalftoneType 1 /Frequency 30 /Angle 15 /SpotFunction {pop} >> sethalftone currentcolorscreen 12 array astore 5 get type",
        "<< /HalftoneType 1 /Frequency 30 /Angle 15 /SpotFunction {pop} >> sethalftone currentcolorscreen 12 array astore 9 get type",
        "/d << /HalftoneType 1 /Frequency 30 /Angle 15 /SpotFunction {pop} >> def d sethalftone d /Frequency 50 put d /Angle (x) put currentscreen type exch",
        "/d << /HalftoneType 1 /Frequency 30 /Angle 15 /SpotFunction {pop} >> def d sethalftone d /HalftoneType 7 put currentscreen type",
        "/d << /HalftoneType 1 /Frequency 30 /Angle 15 /SpotFunction {pop} >> def d sethalftone d /HalftoneType 1.0 put currentscreen type",
        "/d << /HalftoneType 1 /Frequency 30 /Angle 15 /SpotFunction {pop} >> def d sethalftone d /HalftoneType (x) put currentscreen type",
        "/d << /HalftoneType 1 /Frequency 30 /Angle 15 /SpotFunction {pop} >> def d sethalftone d /Frequency undef currentscreen",
        "/d << /HalftoneType 1 /Frequency 30 /Angle 15 /SpotFunction {pop} >> def d sethalftone d /Angle undef currentcolorscreen",
        "/d << /HalftoneType 1 /Frequency 30 /Angle 15 /SpotFunction {pop} >> def d sethalftone d /HalftoneType undef currentscreen",
        "<< /HalftoneType 1 /Frequency 30 /Angle 15 /SpotFunction {pop} >> sethalftone currentscreen setscreen currenthalftone /Frequency get",
        "/d << /HalftoneType 1 /Frequency 30 /Angle 15 /SpotFunction {pop} >> def d sethalftone currentscreen setscreen currenthalftone d eq { 1 } { 0 } ifelse",
        "currenthalftone sethalftone currentscreen type",
        "<< /HalftoneType 1 /Frequency 30 /Angle 15 /SpotFunction {pop} >> sethalftone gsave currentscreen type grestore",
        // Too few operands under a dictionary (#1637): the screen is installed, what is there is taken.
        "{  << /HalftoneType 3 /Width 1 /Height 1 /Thresholds <80> >> setscreen } stopped pop clear currenthalftone /HalftoneType get",
        " << /HalftoneType 3 /Width 1 /Height 1 /Thresholds <80> >> setscreen",
        "{ 5 << /HalftoneType 3 /Width 1 /Height 1 /Thresholds <80> >> setscreen } stopped pop clear currenthalftone /HalftoneType get",
        "5 << /HalftoneType 3 /Width 1 /Height 1 /Thresholds <80> >> setscreen",
        "<< /HalftoneType 3 /Width 1 /Height 1 /Thresholds <80> >> setcolorscreen",
        "1 2 3 << /HalftoneType 3 /Width 1 /Height 1 /Thresholds <80> >> setcolorscreen",
        "1 2 3 4 5 6 7 8 9 10 << /HalftoneType 3 /Width 1 /Height 1 /Thresholds <80> >> setcolorscreen",
        "{ 1 2 3 4 5 << /HalftoneType 3 /Width 1 /Height 1 /Thresholds <80> >> setcolorscreen } stopped pop clear currenthalftone /HalftoneType get",
        "{ 1 2 << /HalftoneType 1 /SpotFunction {pop} >> setcolorscreen } stopped pop clear currenthalftone /Frequency get",
        "<< /HalftoneType 1 /SpotFunction {pop} >> setscreen",
        "7 << /HalftoneType 1 /SpotFunction {pop} >> setscreen",
        "5 << /HalftoneType 1 /SpotFunction {pop} >> setcolorscreen",
        "<< /HalftoneType 1 >> setscreen",
        "<< >> setscreen",
        "<< /HalftoneType 3 /Width 2 /Height 2 /Thresholds <00> >> setscreen",
        "1 << /HalftoneType 3 /Width 2 /Height 2 /Thresholds <00> >> setscreen",
        "<< /HalftoneType 3 /Width 2 /Height 2 /Thresholds <00> >> setcolorscreen",
        "<< /HalftoneType 99 >> setscreen",
        "{ << /HalftoneType 2 /RedFrequency 30 /RedAngle 45 /RedSpotFunction {pop} /GreenFrequency 30 /GreenAngle 45 /GreenSpotFunction {pop} /BlueFrequency 30 /BlueAngle 45 /BlueSpotFunction {pop} /GrayFrequency 30 /GrayAngle 45 /GraySpotFunction {pop} >> setscreen } stopped pop clear currentscreen pop pop",
        // A spot function that eats its way down the stack (#1637): gs keeps a `false` above the dictionary, and for the dictionary forms a second dictionary.
        "8 9 1 2 << /HalftoneType 1 /Frequency 5 /Angle 6 /SpotFunction {pop pop pop stop} >> sethalftone",
        "8 9 1 2 << /HalftoneType 1 /Frequency 5 /Angle 6 /SpotFunction {pop pop pop pop stop} >> sethalftone",
        "8 9 1 2 << /HalftoneType 1 /Frequency 5 /Angle 6 /SpotFunction {pop pop pop pop pop stop} >> sethalftone",
        "8 9 1 2 << /HalftoneType 1 /Frequency 5 /Angle 6 /SpotFunction {pop pop pop pop pop pop stop} >> sethalftone",
        "8 9 1 2 << /HalftoneType 1 /Frequency 5 /Angle 6 /SpotFunction {pop pop pop pop pop pop pop stop} >> sethalftone",
        "8 9 1 2 << /HalftoneType 1 /Frequency 5 /Angle 6 /SpotFunction {pop pop pop pop pop pop pop pop stop} >> sethalftone",
        "8 9 1 2 << /HalftoneType 1 /SpotFunction {pop pop pop stop} >> setscreen",
        "8 9 1 2 << /HalftoneType 1 /SpotFunction {pop pop pop pop stop} >> setscreen",
        "8 9 1 2 << /HalftoneType 1 /SpotFunction {pop pop pop pop pop stop} >> setscreen",
        "8 9 1 2 << /HalftoneType 1 /SpotFunction {pop pop pop pop pop pop stop} >> setscreen",
        "8 9 1 2 << /HalftoneType 1 /SpotFunction {pop pop pop pop pop pop pop stop} >> setscreen",
        "8 9 1 2 << /HalftoneType 1 /SpotFunction {pop pop pop pop pop pop pop pop stop} >> setscreen",
        "8 9 1 2 << /HalftoneType 1 /SpotFunction {pop pop pop pop pop pop pop pop pop stop} >> setscreen",
        "21 22 0 0 0 0 0 0 0 0 0 1 2 << /HalftoneType 1 /SpotFunction {pop pop pop pop stop} >> setcolorscreen",
        "21 22 0 0 0 0 0 0 0 0 0 1 2 << /HalftoneType 1 /SpotFunction {pop pop pop pop pop pop pop stop} >> setcolorscreen",
        "21 22 0 0 0 0 0 0 0 0 0 1 2 << /HalftoneType 1 /SpotFunction {pop pop pop pop pop pop pop pop pop pop stop} >> setcolorscreen",
        "21 22 0 0 0 0 0 0 0 0 0 1 2 << /HalftoneType 1 /SpotFunction {pop pop pop pop pop pop pop pop pop pop pop stop} >> setcolorscreen",
        "21 22 0 0 0 0 0 0 0 0 0 1 2 << /HalftoneType 1 /SpotFunction {pop pop pop pop pop pop pop pop pop pop pop pop stop} >> setcolorscreen",
        "8 9 1 2 << /HalftoneType 1 /SpotFunction {pop pop pop 1.5} >> setscreen",
        "8 9 1 2 << /HalftoneType 1 /Frequency 5 /Angle 6 /SpotFunction {pop pop pop 1.5} >> sethalftone",
        "8 9 1 2 << /HalftoneType 1 /SpotFunction {pop pop pop (a)} >> setscreen",
        "8 9 1 2 << /HalftoneType 1 /SpotFunction {count 1 index 1 index 1 index stop} >> setscreen",
        "8 9 1 2 << /HalftoneType 1 /Frequency 5 /Angle 6 /SpotFunction {pop pop count 1 add stop} >> sethalftone",
        "8 9 1 2 << /HalftoneType 1 /Frequency 5 /Angle 6 /SpotFunction {pop pop pop 0.5} >> sethalftone",
        "8 9 1 2 << /HalftoneType 1 /SpotFunction {pop pop pop pop 0.5} >> setscreen",
        "8 9 1 2 << /HalftoneType 1 /SpotFunction {pop pop pop pop pop pop} >> setscreen",
        "8 9 1 2 << /HalftoneType 1 /Frequency 5 /Angle 6 /SpotFunction {pop pop 0 1.5} >> sethalftone",
        "8 9 1 2 << /HalftoneType 1 /Frequency 5 /Angle 6 /SpotFunction {pop pop 1.5 0} >> sethalftone",
        "8 9 1 2 << /HalftoneType 1 /Frequency 5 /Angle 6 /SpotFunction {pop pop pop pop} >> sethalftone",
        "<< /HalftoneType 1 /Frequency 5 /Angle 6 /SpotFunction {pop pop pop pop} >> sethalftone",
        "/s << /HalftoneType 1 /Frequency 5 /Angle 6 /SpotFunction {pop pop 0 stop} >> def true setglobal 8 9 1 2 s { sethalftone } stopped { pstack } { } ifelse",
        "/seen 0 def /s << /HalftoneType 1 /SpotFunction {pop pop dup /seen exch store 0} >> def true setglobal 8 9 1 2 s { setscreen } stopped pop seen",
        "/seen 0 def 8 9 1 2 << /HalftoneType 1 /Frequency 5 /Angle 6 /SpotFunction {pop pop count /seen exch store 0} >> sethalftone seen",
        "/seen 0 def 8 9 1 2 << /HalftoneType 1 /SpotFunction {pop pop count /seen exch store 0} >> setscreen seen",
        "/seen 0 def 21 22 0 0 0 0 0 0 0 0 0 1 2 << /HalftoneType 1 /SpotFunction {pop pop count /seen exch store 0} >> setcolorscreen seen",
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
fn sethalftone_leaves_the_dictionary_when_the_spot_function_ate_only_what_gs_hides() {
    // gs: `7 <dict>` after a function that pops below its own operands and
    // stops: it ate x, y and the `false` gs keeps above the dictionary (#1637;
    // before that pscat put the dictionary back, here it never left).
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

// ------------------------------------------------- the type 1 dictionary (#1637)

#[test]
fn currentscreen_gives_a_type_1_dictionary_as_the_third_value() {
    // gs `.fixcurrenthalftonescreen`: `/Frequency /Angle <dict>`, the dictionary
    // the program set (so the `currentscreen setscreen` idiom reinstalls the
    // very dictionary and keeps keys such as /HalftoneName).
    assert_eq!(
        eval(&format!(
            "/d {HT1} dup /HalftoneName (mine) put def d sethalftone currentscreen setscreen \
             currenthalftone d eq currenthalftone /HalftoneName get"
        )),
        ["true", "(mine)"]
    );
    // Four times for `currentcolorscreen`.
    assert_eq!(
        eval(&format!(
            "/d {HT1} def d sethalftone currentcolorscreen 12 array astore \
             dup 2 get d eq exch dup 5 get d eq exch dup 8 get d eq exch 11 get d eq"
        )),
        ["true", "true", "true", "true"]
    );
}

#[test]
fn the_dictionary_is_read_when_currentscreen_asks() {
    // gs: a key changed after `sethalftone` shows, whatever it was changed to;
    // `/HalftoneType` other than 1 (a real 1.0 is 1) gives `60.0 0.0`.
    let out = |changes: &str| {
        eval(&format!(
            "/d {HT1} def d sethalftone {changes} currentscreen pop"
        ))
    };
    assert_eq!(out("d /Frequency 50 put"), ["50", "15"]);
    assert_eq!(out("d /Angle (x) put"), ["30", "(x)"]);
    assert_eq!(out("d /HalftoneType 1.0 put"), ["30", "15"]);
    assert_eq!(out("d /HalftoneType 7 put"), ["60.0", "0.0"]);
    assert_eq!(out("d /HalftoneType (x) put"), ["60.0", "0.0"]);
}

#[test]
fn currentscreen_with_a_key_gone_is_undefined_and_pushes_nothing() {
    for gone in ["/Frequency", "/Angle", "/HalftoneType"] {
        for op in ["currentscreen", "currentcolorscreen"] {
            let (e, stack) = fails(&format!("/d {HT1} def d sethalftone d {gone} undef {op}"));
            assert!(matches!(e, PsError::Undefined(_)), "{gone} {op}: {e:?}");
            assert!(stack.is_empty(), "{gone} {op}: {stack:?}");
        }
    }
}

#[test]
fn a_short_stack_still_installs_the_dictionary_and_then_underflows() {
    // gs: `<dict> setscreen` with nothing under the dictionary installs it,
    // takes what there is, and is a `stackunderflow`; so are 0 to 10 operands
    // under it for `setcolorscreen`.
    for (src, below_taken) in [
        (format!("{HT3} setscreen"), 0),
        (format!("1 {HT3} setscreen"), 1),
        (format!("{HT3} setcolorscreen"), 0),
        (format!("1 2 3 4 5 {HT3} setcolorscreen"), 5),
        (format!("1 2 3 4 5 6 7 8 9 10 {HT3} setcolorscreen"), 10),
    ] {
        let mut it = Interp::with_page(100, 100).expect("test page");
        let e = it.run_str(&src).expect_err("expected an error");
        assert_eq!(e, PsError::StackUnderflow, "{src} ({below_taken})");
        assert!(it.operand_stack().is_empty(), "{src}");
        it.run_str("currenthalftone /HalftoneType get")
            .expect("readback");
        assert_eq!(it.operand_stack()[0].repr(), "3", "{src}: installed");
    }
    // A type 1 dictionary takes the two numbers under it first.
    let mut it = Interp::with_page(100, 100).expect("test page");
    let e = it
        .run_str("1 2 << /HalftoneType 1 /SpotFunction {pop} >> setcolorscreen")
        .expect_err("expected an error");
    assert_eq!(e, PsError::StackUnderflow);
    assert!(it.operand_stack().is_empty());
    it.run_str("currenthalftone dup /Frequency get exch /Angle get")
        .expect("readback");
    let stack: Vec<String> = it.operand_stack().iter().map(|o| o.repr()).collect();
    assert_eq!(stack, ["1", "2"]);
}

#[test]
fn a_type_1_dictionary_with_fewer_than_two_operands_under_it_changes_nothing() {
    // gs asks for the frequency and the angle before it writes or installs
    // anything: a `stackunderflow` with the operands where they were, for both
    // operators.
    let spot = "<< /HalftoneType 1 /SpotFunction {pop} >>";
    for src in [
        format!("{spot} setscreen"),
        format!("7 {spot} setscreen"),
        format!("{spot} setcolorscreen"),
        format!("7 {spot} setcolorscreen"),
    ] {
        let (e, stack) = fails(&format!("/d {spot} def {}", src.replace(spot, "d")));
        assert_eq!(e, PsError::StackUnderflow, "{src}");
        assert_eq!(stack.len(), src.matches('7').count() + 1, "{src}");
    }
    assert_eq!(
        eval(&format!(
            "/d {spot} def {{ d setscreen }} stopped pop d length currenthalftone /Frequency get"
        )),
        ["-dict-", "2", "4.4997192"]
    );
}

#[test]
fn a_bad_dictionary_is_refused_before_the_operand_count_is_looked_at() {
    // gs: the dictionary's own error, the operands left as they were.
    let bad = "<< /HalftoneType 3 /Width 2 /Height 2 /Thresholds <00> >>";
    assert_eq!(fails(&format!("{bad} setscreen")).0, PsError::Rangecheck);
    assert_eq!(
        fails(&format!("{bad} setcolorscreen")).0,
        PsError::Rangecheck
    );
    assert_eq!(fails(&format!("1 {bad} setscreen")).1.len(), 2);
    assert_eq!(
        fails("<< /HalftoneType 99 >> setscreen").0,
        PsError::Rangecheck
    );
}

#[test]
fn a_spot_function_finds_what_gs_keeps_under_its_operands() {
    // gs runs these as PostScript: `sethalftone` leaves the dictionary and a
    // `false` (the saved VM mode, `true` under `true setglobal`) under x and y; `setscreen` and
    // `setcolorscreen` the dictionary twice. `count` after the function's two
    // pops is 6, 7 and 16 in gs 10.07.1 for 4, 4 and 13 operands under.
    let seen = |src: &str| eval(&format!("/seen 0 def {src} seen")).pop().unwrap();
    assert_eq!(
        seen(
            "8 9 1 2 << /HalftoneType 1 /Frequency 5 /Angle 6 /SpotFunction {pop pop count /seen exch store 0} >> sethalftone"
        ),
        "6"
    );
    assert_eq!(
        seen(
            "8 9 1 2 << /HalftoneType 1 /SpotFunction {pop pop count /seen exch store 0} >> setscreen"
        ),
        "7"
    );
    assert_eq!(
        seen(
            "21 22 0 0 0 0 0 0 0 0 0 1 2 << /HalftoneType 1 /SpotFunction {pop pop count /seen exch store 0} >> setcolorscreen"
        ),
        "16"
    );
}

#[test]
fn a_spot_function_that_stops_leaves_the_stack_cut_back_to_the_dictionary() {
    // gs: `8 9 1 2 <dict>` while the function ate no more than x, y and the
    // hidden `false` (three pops); one more takes the dictionary and it is not
    // put back, and each pop after that takes an operand from under it.
    let ht = |pops: usize, op: &str| {
        let body = "pop ".repeat(pops);
        let dict =
            format!("<< /HalftoneType 1 /Frequency 5 /Angle 6 /SpotFunction {{{body}stop}} >>");
        let out = eval(&format!("8 9 1 2 {dict} {{ {op} }} stopped pop"));
        out.iter()
            .map(|s| {
                if s == "-dict-" {
                    "D".to_string()
                } else {
                    s.clone()
                }
            })
            .collect::<Vec<_>>()
            .join(" ")
    };
    for pops in 0..=3 {
        assert_eq!(
            ht(pops, "sethalftone"),
            "8 9 1 2 D",
            "sethalftone, {pops} pops"
        );
    }
    assert_eq!(ht(4, "sethalftone"), "8 9 1 2");
    assert_eq!(ht(5, "sethalftone"), "8 9 1");
    assert_eq!(ht(7, "sethalftone"), "8");
    assert_eq!(ht(8, "sethalftone"), "");
    // The dictionary forms have one more hidden operand.
    for pops in 0..=4 {
        assert_eq!(ht(pops, "setscreen"), "8 9 1 2 D", "setscreen, {pops} pops");
    }
    assert_eq!(ht(5, "setscreen"), "8 9 1 2");
    assert_eq!(ht(6, "setscreen"), "8 9 1");
    assert_eq!(ht(8, "setscreen"), "8");
    assert_eq!(ht(9, "setscreen"), "");
}

#[test]
fn a_rangecheck_in_a_spot_function_is_looked_at_before_the_operand_count() {
    // gs: `{pop pop pop 1.5}` is a rangecheck, not a typecheck.
    assert_eq!(
        error_of("8 9 1 2 << /HalftoneType 1 /SpotFunction {pop pop pop 1.5} >> setscreen"),
        PsError::Rangecheck
    );
}

#[test]
fn a_spot_function_that_ate_into_what_gs_hides_underflows_the_stack() {
    // gs: a number left after the function took the hidden operands (or its
    // own) is a `stackunderflow` that takes everything; more than one result
    // is a `typecheck`; a range error is looked at before either.
    let one = |body: &str| {
        fails(&format!(
            "8 9 1 2 << /HalftoneType 1 /Frequency 5 /Angle 6 /SpotFunction {{{body}}} >> sethalftone"
        ))
    };
    assert_eq!(
        one("pop pop pop 0.5"),
        (PsError::StackUnderflow, Vec::<String>::new())
    );
    assert_eq!(one("pop pop pop pop pop 0.5").0, PsError::StackUnderflow);
    assert_eq!(one("pop pop 0.5 0.5").0, PsError::Typecheck);
    assert_eq!(one("pop pop 0 1.5").0, PsError::Rangecheck);
    assert_eq!(one("pop pop 1.5 0").0, PsError::Typecheck);
}

#[test]
fn the_operand_under_a_spot_function_is_the_saved_vm_mode() {
    // gs: `.currentglobal`, so `true` after `true setglobal`.
    assert_eq!(
        eval(
            "/seen null def /s << /HalftoneType 1 /Frequency 5 /Angle 6 \
             /SpotFunction {pop pop dup /seen exch store 0} >> def \
             true setglobal s sethalftone seen"
        )
        .last()
        .unwrap(),
        "true"
    );
}
