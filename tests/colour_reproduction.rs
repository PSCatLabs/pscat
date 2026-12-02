//! Colour reproduction: `setblackgeneration`, `setundercolorremoval`,
//! `setcolorrendering`, `currentcolorrendering`, `findcolorrendering` and
//! their readbacks (#1269). Expectations are Ghostscript 10.07.1's (`-dNODISPLAY`
//! and `png16m` at 72 dpi), pinned by hand in the comments and re-checked
//! against a real gs by `ghostscript_gives_the_same_answers`; where a program
//! differs from gs on purpose the test says so and
//! `notes/1269-colour-reproduction.md` lists it.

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

/// A program's CMYK colour, in thousandths: gs works in 15-bit fractions, so
/// its values are only good to a few parts in 100 000.
fn cmyk_milli(src: &str) -> Vec<i64> {
    eval(&format!(
        "{src} currentcmykcolor 4 {{ 1000 mul round cvi 4 1 roll }} repeat"
    ))
    .iter()
    .map(|s| s.parse().expect("integer"))
    .collect()
}

/// A valid colour rendering dictionary, to change one entry of.
const CRD: &str = "<< /ColorRenderingType 1 /WhitePoint [0.9505 1 1.089] /BlackPoint [0 0 0] \
    /RangePQR [-0.5 2 -0.5 2 -0.5 2] \
    /MatrixPQR [0.8951 -0.7502 0.0389 0.2664 1.7135 -0.0685 -0.1614 0.0367 1.0296] \
    /TransformPQR [{pop} {pop} {pop}] \
    /MatrixLMN [3.24045 -0.969265 0.055643 -1.53714 1.87601 -0.204026 -0.498531 0.041556 1.05727] \
    /EncodeABC [{} {} {}] >>";

// ------------------------------------------------- black generation and UCR

#[test]
fn the_initial_functions_are_pop_0_and_one_object() {
    // gs: `{pop 0}`, a packed array (here an ordinary read-only one), the very
    // same object for both.
    assert_eq!(eval("currentblackgeneration"), ["{--pop-- 0}"]);
    assert_eq!(eval("currentundercolorremoval"), ["{--pop-- 0}"]);
    assert_eq!(
        eval(
            "currentblackgeneration xcheck currentblackgeneration length \
             currentblackgeneration currentundercolorremoval eq \
             currentblackgeneration currentblackgeneration eq"
        ),
        ["true", "2", "true", "true"]
    );
}

#[test]
fn a_function_reads_back_as_the_procedure_given() {
    assert_eq!(
        eval("/f {pop 0.5} def /f load setblackgeneration currentblackgeneration /f load eq"),
        ["true"]
    );
    assert_eq!(
        eval("{pop 0.25} setundercolorremoval currentundercolorremoval"),
        ["{pop 0.25}"]
    );
    // The two are independent.
    assert_eq!(
        eval(
            "{pop 0.5} setblackgeneration currentundercolorremoval \
             {pop 0.7} setundercolorremoval currentblackgeneration"
        ),
        ["{--pop-- 0}", "{pop 0.5}"]
    );
}

#[test]
fn a_function_follows_the_graphics_state() {
    let probe = "currentblackgeneration length";
    // gsave/grestore, save/restore and gstates carry it (gs does).
    assert_eq!(
        eval(&format!(
            "{{pop 0.5}} setblackgeneration gsave {{pop 0.5 0.3 add}} setblackgeneration {probe} grestore {probe}"
        )),
        ["4", "2"]
    );
    assert_eq!(
        eval(&format!(
            "save {{pop 0.5 0.3 add}} setblackgeneration restore {probe}"
        )),
        ["2"]
    );
    assert_eq!(
        eval(&format!(
            "gstate currentgstate {{pop 0.5 0.3 add}} setblackgeneration setgstate {probe}"
        )),
        ["2"]
    );
    // grestore with nothing saved comes back to the default.
    assert_eq!(
        eval(&format!(
            "{{pop 0.5 0.3 add}} setundercolorremoval grestore {probe}"
        )),
        ["2"]
    );
    // initgraphics, showpage, erasepage and setpagedevice leave it alone: it
    // is a device parameter (gs, measured).
    for keep in [
        "initgraphics",
        "showpage",
        "erasepage",
        "<< /Duplex false >> setpagedevice",
        "<< /PageSize [100 100] >> setpagedevice",
    ] {
        assert_eq!(
            eval(&format!(
                "{{pop 0.5 0.3 add}} setblackgeneration {{pop 0.5 0.3 add}} setundercolorremoval \
                 {keep} {probe} currentundercolorremoval length"
            )),
            ["4", "4"],
            "{keep}"
        );
    }
}

#[test]
fn a_bad_operand_is_refused_untouched() {
    for set in ["setblackgeneration", "setundercolorremoval"] {
        // gs: typecheck for anything but an executable array, stackunderflow
        // for no operand. The operand stays.
        for bad in [
            "1",
            "[1 2]",
            "{pop 0.5} cvlit",
            "/pop load",
            "/a cvx",
            "(a) cvx",
        ] {
            let (e, stack) = fails(&format!("{bad} {set}"));
            assert_eq!(e, PsError::Typecheck, "{bad} {set}");
            assert_eq!(stack.len(), 1, "{bad} {set}");
        }
        assert_eq!(error_of(set), PsError::StackUnderflow);
        // A packed procedure is a procedure.
        assert_eq!(
            eval(&format!("true setpacking {{pop 0.5}} {set} count")),
            ["0"]
        );
    }
}

#[test]
fn the_function_is_called_256_times_with_k_over_255() {
    // gs samples a function once, when it is set (256 calls); painting and
    // `currentcmykcolor` read the table, never the procedure.
    assert_eq!(
        eval(
            "/n 0 def /first -1 def /last -1 def \
             { dup /last exch def first 0 lt { dup /first exch def } if /n n 1 add def pop 0.5 } \
             setblackgeneration n first last \
             0.2 0.4 0.6 setrgbcolor currentcmykcolor pop pop pop pop n"
        ),
        ["256", "0.0", "1.0", "256"]
    );
    assert_eq!(
        eval("/n 0 def {/n n 1 add def pop 0.5} setundercolorremoval n"),
        ["256"]
    );
}

#[test]
fn the_results_are_the_top_256_operands_and_errors_are_the_procedures() {
    // The procedure's results pile up on the operand stack and the top 256 are
    // the table, as for settransfer (gs does the same for all three).
    for set in ["setblackgeneration", "setundercolorremoval"] {
        // Nothing left for a table: stackunderflow, with nothing on the stack.
        let (e, stack) = fails(&format!("{{pop}} {set}"));
        assert_eq!((e, stack.len()), (PsError::StackUnderflow, 0));
        // A non-number result: typecheck, the 256 results left behind.
        let (e, stack) = fails(&format!("{{pop (a)}} {set}"));
        assert_eq!((e, stack.len()), (PsError::Typecheck, 256));
        // Two results a call: accepted, 256 of the 512 left on the stack.
        assert_eq!(
            eval(&format!("{{pop 1 2}} {set} count /n exch def clear n")),
            ["256"]
        );
        // The input left in place under the result: 256 inputs stay.
        assert_eq!(
            eval(&format!("{{0.5}} {set} count /n exch def clear n")),
            ["256"]
        );
        // An error in the procedure stops where it happened: `0.0 1` left.
        let (e, stack) = fails(&format!("{{1 foo}} {set}"));
        assert_eq!(e, PsError::Undefined("foo".to_string()));
        assert_eq!(stack, ["0.0", "1"]);
        // A refused call changes nothing: the function in force is still the default.
        let mut it = Interp::with_page(100, 100).expect("page");
        let _ = it.run_str(&format!("{{pop (a)}} {set}"));
        it.run_str("clear currentblackgeneration length currentundercolorremoval length")
            .expect("readback");
        let stack: Vec<String> = it.operand_stack().iter().map(|o| o.repr()).collect();
        assert_eq!(stack, ["2", "2"]);
    }
}

// ----------------------------------------------- where the functions apply

#[test]
fn rgb_to_cmyk_with_the_initial_functions_is_the_complement() {
    // gs: 0.8 0.6 0.4 0.0, and the same under {pop 0} {pop 0}.
    assert_eq!(cmyk_milli("0.2 0.4 0.6 setrgbcolor"), [800, 600, 400, 0]);
    assert_eq!(
        cmyk_milli(
            "{pop 0} setblackgeneration {pop 0} setundercolorremoval 0.2 0.4 0.6 setrgbcolor"
        ),
        [800, 600, 400, 0]
    );
}

#[test]
fn black_generation_makes_the_black_and_undercolor_removal_takes_the_rest() {
    // The PLRM: k = BG(min), each of c m y reduced by UCR(min). gs values.
    let set = |bg: &str, ucr: &str| {
        cmyk_milli(&format!(
            "{bg} setblackgeneration {ucr} setundercolorremoval 0.2 0.4 0.6 setrgbcolor"
        ))
    };
    assert_eq!(set("{pop 0.5}", "{pop 0}"), [800, 600, 400, 500]);
    assert_eq!(set("{}", "{pop 0}"), [800, 600, 400, 400]);
    assert_eq!(set("{}", "{}"), [400, 200, 0, 400]);
    assert_eq!(set("{pop 1}", "{pop 0}"), [800, 600, 400, 1000]);
    // The black is clamped to 0..1.
    assert_eq!(set("{pop 2}", "{pop 0}"), [800, 600, 400, 1000]);
    assert_eq!(set("{pop -1}", "{pop 0}"), [800, 600, 400, 0]);
    // UCR works on the original minimum, not on the black that BG made.
    assert_eq!(set("{pop 0.9}", "{}"), [400, 200, 0, 900]);
    // Removal can take everything, and a negative one adds ink, to a limit of 1.
    assert_eq!(set("{pop 0}", "{pop 1}"), [0, 0, 0, 0]);
    assert_eq!(set("{pop 0}", "{pop 5}"), [0, 0, 0, 0]);
    assert_eq!(set("{pop 0}", "{pop -0.2}"), [1000, 800, 600, 0]);
    assert_eq!(set("{pop 0}", "{neg}"), [1000, 1000, 800, 0]);
    // A step function reads the sample at or past the step: 0.4 is sample 102
    // of 255 (0.4), under the 0.5 step, and 0.6 over it.
    assert_eq!(set("{0.5 lt {0} {1} ifelse}", "{pop 0}")[3], 0);
    assert_eq!(
        cmyk_milli("{0.5 lt {0} {1} ifelse} setblackgeneration 0.4 0.4 0.4 setrgbcolor")[3],
        1000
    );
    // White has no black to generate, and black all of it.
    assert_eq!(
        cmyk_milli("{} setblackgeneration {} setundercolorremoval 1 1 1 setrgbcolor"),
        [0, 0, 0, 0]
    );
    assert_eq!(
        cmyk_milli("{} setblackgeneration {} setundercolorremoval 0 0 0 setrgbcolor"),
        [0, 0, 0, 1000]
    );
}

#[test]
fn a_function_is_looked_up_in_its_256_samples() {
    // gs: 0.1 through {dup mul} is 0.010409, the 26th sample squared (a line
    // between samples 25 and 26 would give 0.0100); {} is exact. pscat reads
    // the nearest sample the same way.
    let k = eval(
        "{dup mul} setblackgeneration {pop 0} setundercolorremoval \
         0.9 0.5 0.1 setrgbcolor currentcmykcolor exch pop exch pop exch pop 10000 mul round",
    );
    assert_eq!(k, ["104.0"]);
    let k = eval(
        "{} setblackgeneration 0.9 0.5 0.1 setrgbcolor \
         currentcmykcolor exch pop exch pop exch pop 10000 mul round",
    );
    assert_eq!(k, ["1000.0"]);
}

#[test]
fn every_colour_that_converts_from_rgb_goes_through_the_functions() {
    // gs: hsb, Indexed, and Separation and DeviceN (#1275) with an RGB alternate all convert as
    // setrgbcolor does.
    let set = "{} setblackgeneration {} setundercolorremoval";
    assert_eq!(
        cmyk_milli(&format!("{set} 0.5 0.5 0.5 sethsbcolor")),
        [250, 0, 0, 500]
    );
    assert_eq!(
        cmyk_milli(&format!(
            "{set} [/Indexed /DeviceRGB 1 <334499 ff0000>] setcolorspace 0 setcolor"
        )),
        [400, 333, 0, 400]
    );
    assert_eq!(
        cmyk_milli(&format!(
            "{set} [/Separation /X /DeviceRGB {{pop 0.2 0.4 0.6}}] setcolorspace 1 setcolor"
        )),
        [400, 200, 0, 400]
    );
    assert_eq!(
        cmyk_milli(&format!(
            "{set} [/DeviceN [/X /Y] /DeviceRGB {{pop pop 0.2 0.4 0.6}}] setcolorspace 1 1 setcolor"
        )),
        [400, 200, 0, 400]
    );
}

#[test]
fn gray_and_cmyk_colours_do_not_convert() {
    let set = "{pop 1} setblackgeneration {} setundercolorremoval";
    // A gray is 0 0 0 1-g (gs: 0.7 whatever BG says), a Separation over gray
    // the same, and a colour set as CMYK reads back as set.
    assert_eq!(cmyk_milli(&format!("{set} 0.3 setgray")), [0, 0, 0, 700]);
    assert_eq!(
        cmyk_milli(&format!(
            "{set} [/Separation /X /DeviceGray {{pop 0.6}}] setcolorspace 1 setcolor"
        )),
        [0, 0, 0, 400]
    );
    assert_eq!(
        cmyk_milli(&format!("{set} 0.1 0.2 0.3 0.4 setcmykcolor")),
        [100, 200, 300, 400]
    );
    assert_eq!(
        cmyk_milli(&format!(
            "{set} [/Separation /X /DeviceCMYK {{pop 0.2 0.4 0.6 0.1}}] setcolorspace 1 setcolor"
        )),
        [200, 400, 600, 100]
    );
}

#[test]
fn the_functions_in_force_when_the_colour_is_read_are_the_ones_used() {
    // The colour stays as the program set it (RGB); the conversion happens
    // when it is read, through whatever is in force then, as in gs.
    assert_eq!(
        cmyk_milli("0.2 0.4 0.6 setrgbcolor {pop 0.5} setblackgeneration"),
        [800, 600, 400, 500]
    );
    assert_eq!(
        cmyk_milli(
            "{pop 0.5} setblackgeneration 0.2 0.4 0.6 setrgbcolor \
             gsave {pop 0.1} setblackgeneration currentcmykcolor pop pop pop pop grestore"
        ),
        [800, 600, 400, 500]
    );
    // And painting reads the RGB, so the colour as RGB is unchanged.
    assert_eq!(
        eval("{pop 0.5} setblackgeneration 0.2 0.4 0.6 setrgbcolor currentrgbcolor"),
        ["0.2", "0.4", "0.6"]
    );
}

fn render(src: &str) -> Vec<u8> {
    let mut it = Interp::with_page(60, 60).expect("page");
    it.run_str(src)
        .unwrap_or_else(|e| panic!("run failed: {}", it.error_report(&e)));
    it.gfx().pixmap.data().to_vec()
}

#[test]
fn no_function_or_dictionary_changes_a_pixel() {
    // gs png16m: RGB, CMYK, HSB and gray fills are byte-identical under any
    // black generation, undercolor removal or colour rendering (md5, five
    // variants). pscat's output is RGB, so they are the same here.
    let body = "0.2 0.4 0.6 setrgbcolor 5 5 20 20 rectfill \
                0.1 0.7 0.3 0.2 setcmykcolor 30 5 20 20 rectfill \
                0.9 0.3 0.1 sethsbcolor 5 30 20 20 rectfill 0.5 setgray 30 30 20 20 rectfill";
    let plain = render(body);
    for setup in [
        "{pop 0.7} setblackgeneration",
        "{} setundercolorremoval",
        "{} setblackgeneration {pop 0.5} setundercolorremoval",
        &format!("{CRD} setcolorrendering"),
    ] {
        assert_eq!(render(&format!("{setup} {body}")), plain, "{setup}");
    }
}

// ------------------------------------------------- colour rendering: reading

#[test]
fn the_default_crd_is_gss_srgb_dictionary() {
    // gs: 8 entries, type 1, D65 white, a Bradford cone space, the sRGB matrix.
    assert_eq!(
        eval(
            "currentcolorrendering dup length exch \
             dup /ColorRenderingType get exch dup /WhitePoint get exch dup /BlackPoint get exch \
             dup /RangePQR get exch dup /TransformPQR get length exch /EncodeABC get length"
        ),
        [
            "8",
            "1",
            "[0.9505 1 1.089]",
            "[0 0 0]",
            "[-0.5 2 -0.5 2 -0.5 2]",
            "3",
            "3"
        ]
    );
    assert_eq!(
        eval(
            "currentcolorrendering /MatrixPQR get 0 get currentcolorrendering /MatrixLMN get 8 get"
        ),
        ["0.8951", "1.057229"]
    );
    // The procedures are procedures; the arrays read-only, as in gs.
    assert_eq!(
        eval(
            "currentcolorrendering /EncodeABC get 0 get xcheck \
             currentcolorrendering /TransformPQR get 2 get xcheck \
             currentcolorrendering /WhitePoint get wcheck"
        ),
        ["true", "true", "false"]
    );
}

#[test]
fn the_default_crd_is_one_object_and_the_default_resource() {
    // gs: the same dictionary every call, and the /DefaultColorRendering
    // instance of the ColorRendering category.
    assert_eq!(
        eval(
            "currentcolorrendering currentcolorrendering eq \
             /DefaultColorRendering /ColorRendering findresource currentcolorrendering eq \
             /DefaultColorRendering /ColorRendering resourcestatus"
        ),
        ["true", "true", "0", "-1", "true"]
    );
    assert_eq!(eval("/Other /ColorRendering resourcestatus"), ["false"]);
    assert_eq!(
        error_of("/Other /ColorRendering findresource"),
        PsError::UndefinedResource
    );
    // A string key finds it too (gs).
    assert_eq!(
        eval("(DefaultColorRendering) /ColorRendering findresource length"),
        ["8"]
    );
}

#[test]
fn a_set_dictionary_is_the_very_object_and_nothing_is_added() {
    // gs: `eq` to what was set (not a copy) and its length unchanged; a key
    // changed afterwards shows.
    assert_eq!(
        eval(&format!(
            "{CRD} dup setcolorrendering currentcolorrendering eq"
        )),
        ["true"]
    );
    assert_eq!(
        eval(&format!(
            "{CRD} dup setcolorrendering length currentcolorrendering length"
        )),
        ["8", "8"]
    );
    assert_eq!(
        eval(&format!(
            "{CRD} dup setcolorrendering /RangePQR [9 9 9 9 9 9] put \
             currentcolorrendering /RangePQR get 0 get"
        )),
        ["9"]
    );
    // The operand is taken: nothing is left.
    assert_eq!(eval(&format!("{CRD} setcolorrendering count")), ["0"]);
    // And a read-only dictionary is accepted (gs).
    assert_eq!(
        eval(&format!("{CRD} readonly setcolorrendering count")),
        ["0"]
    );
}

#[test]
fn a_dictionary_follows_the_graphics_state() {
    let set = format!("{CRD} dup /BlackPoint [0.1 0 0] put");
    let probe = "currentcolorrendering /BlackPoint get 0 get";
    // gs: gsave/grestore, save/restore and gstates carry it; initgraphics,
    // showpage, erasepage and setpagedevice leave it.
    assert_eq!(
        eval(&format!(
            "{set} setcolorrendering gsave {CRD} setcolorrendering grestore {probe}"
        )),
        ["0.1"]
    );
    assert_eq!(
        eval(&format!("save {set} setcolorrendering restore {probe}")),
        ["0"]
    );
    assert_eq!(
        eval(&format!(
            "gstate currentgstate {set} setcolorrendering setgstate {probe}"
        )),
        ["0"]
    );
    assert_eq!(
        eval(&format!("{set} setcolorrendering grestore {probe}")),
        ["0"]
    );
    for keep in [
        "initgraphics",
        "showpage",
        "erasepage",
        "<< /Duplex false >> setpagedevice",
        "<< /PageSize [200 200] >> setpagedevice",
    ] {
        assert_eq!(
            eval(&format!("{set} setcolorrendering {keep} {probe}")),
            ["0.1"],
            "{keep}"
        );
    }
}

// ----------------------------------------- colour rendering: what is checked

/// Each program and the error gs 10.07.1 gives it (`ok` for none), in the
/// order gs checks. The dictionary stays on the operand stack on an error.
#[test]
fn setcolorrendering_checks_the_dictionary_as_gs_does() {
    let with = |key: &str, val: &str| format!("{CRD} dup /{key} {val} put setcolorrendering");
    let without = |key: &str| format!("{CRD} dup /{key} undef setcolorrendering");
    let rc = PsError::Rangecheck;
    let tc = PsError::Typecheck;
    let un = |k: &str| PsError::Undefined(k.to_string());
    let cases: Vec<(String, Option<PsError>)> = vec![
        // The operand.
        ("1 setcolorrendering".into(), Some(tc.clone())),
        ("[1 2] setcolorrendering".into(), Some(tc.clone())),
        ("setcolorrendering".into(), Some(PsError::StackUnderflow)),
        (
            "<< >> setcolorrendering".into(),
            Some(un("ColorRenderingType")),
        ),
        (format!("{CRD} setcolorrendering"), None),
        // ColorRenderingType: missing, not an integer, not 1.
        (
            without("ColorRenderingType"),
            Some(un("ColorRenderingType")),
        ),
        (with("ColorRenderingType", "2"), Some(rc.clone())),
        (with("ColorRenderingType", "0"), Some(rc.clone())),
        (with("ColorRenderingType", "1.0"), Some(tc.clone())),
        (with("ColorRenderingType", "(a)"), Some(tc.clone())),
        // TransformPQR is required, the other procedure arrays are not.
        (without("TransformPQR"), Some(un("TransformPQR"))),
        (without("EncodeABC"), None),
        (with("EncodeLMN", "[{} {} {}]"), None),
        (with("EncodeABC", "[{} {}]"), Some(rc.clone())),
        (with("EncodeABC", "[{} {} {} {}]"), Some(rc.clone())),
        (with("EncodeABC", "[{} {} 1]"), Some(tc.clone())),
        (with("EncodeABC", "[1]"), Some(rc.clone())),
        (with("EncodeABC", "1"), Some(tc.clone())),
        (with("EncodeABC", "[/pop load {} {}]"), Some(tc.clone())),
        (with("EncodeABC", "[[1 2] {} {}]"), Some(tc.clone())),
        // The procedures are not called.
        (with("EncodeABC", "[{foo} {pop (a)} {1 2 3}]"), None),
        (with("TransformPQR", "[{} {} {}]"), None),
        (with("TransformPQR", "[{pop} {pop}]"), Some(rc.clone())),
        (with("TransformPQR", "[{pop} {pop} 1]"), Some(tc.clone())),
        // WhitePoint: three numbers, X and Z above 0, Y exactly 1.
        (without("WhitePoint"), Some(rc.clone())),
        (with("WhitePoint", "[1 1 1]"), None),
        (with("WhitePoint", "[1 2]"), Some(rc.clone())),
        (with("WhitePoint", "[1 2 3 4]"), Some(rc.clone())),
        (with("WhitePoint", "[1 1 (a)]"), Some(tc.clone())),
        (with("WhitePoint", "[(a)]"), Some(tc.clone())),
        (with("WhitePoint", "5"), Some(tc.clone())),
        (with("WhitePoint", "[0 1 1]"), Some(rc.clone())),
        (with("WhitePoint", "[1 1 0]"), Some(rc.clone())),
        (with("WhitePoint", "[-1 1 1]"), Some(rc.clone())),
        (with("WhitePoint", "[1 1.5 1]"), Some(rc.clone())),
        (with("WhitePoint", "[1 1.000001 1]"), Some(rc.clone())),
        // BlackPoint: optional, three non-negative numbers.
        (without("BlackPoint"), None),
        (with("BlackPoint", "[1 1 1]"), None),
        (with("BlackPoint", "[1 2]"), Some(rc.clone())),
        (with("BlackPoint", "[-1 0 0]"), Some(rc.clone())),
        (with("BlackPoint", "[1 2 (a)]"), Some(tc.clone())),
        // The matrices and ranges: optional, 9 or 6 numbers, any values.
        (without("MatrixPQR"), None),
        (with("MatrixPQR", "[0 0 0 0 0 0 0 0 0]"), None),
        (with("MatrixPQR", "[1 2 3]"), Some(rc.clone())),
        (with("MatrixPQR", "[1 0 0 0 1 0 0 0 (a)]"), Some(tc.clone())),
        (with("MatrixLMN", "[1 2 3]"), Some(rc.clone())),
        (with("MatrixABC", "[1 0 0 0 1 0 0 0 1]"), None),
        (with("MatrixABC", "[1 0 0]"), Some(rc.clone())),
        (with("RangePQR", "[2 1 0 1 0 1]"), None),
        (with("RangePQR", "[1 2 3 4 5]"), Some(rc.clone())),
        (with("RangeLMN", "[0 1 0 1 0 1]"), None),
        (with("RangeLMN", "[0 1 0 1 0]"), Some(rc.clone())),
        (with("RangeABC", "[0 1 0 1 0 (a)]"), Some(tc.clone())),
        // Elements are looked at before the length: a non-number is a
        // typecheck even in the wrong length.
        (with("RangePQR", "[(a)]"), Some(tc.clone())),
        (with("MatrixPQR", "[1 (a)]"), Some(tc.clone())),
        // Keys of no meaning here are kept and ignored.
        (with("Foo", "1"), None),
        (with("RenderingIntent", "/Perceptual"), None),
    ];
    for (src, want) in cases {
        let (got, stack) = match Interp::with_page(100, 100)
            .expect("page")
            .run_str(&format!("{src} count"))
        {
            Ok(()) => (None, vec![]),
            Err(e) => {
                let mut it = Interp::with_page(100, 100).expect("page");
                let _ = it.run_str(&src);
                (
                    Some(e),
                    it.operand_stack().iter().map(|o| o.repr()).collect(),
                )
            }
        };
        assert_eq!(got, want, "{src}");
        if want.is_some() && want != Some(PsError::StackUnderflow) {
            assert_eq!(stack.len(), 1, "{src}: the dictionary stays on the stack");
        }
    }
}

#[test]
fn the_checks_come_in_gss_order() {
    // Each program has two faults: gs reports the first of these.
    let both = |a: (&str, &str), b: (&str, &str)| {
        error_of(&format!(
            "{CRD} dup /{} {} put dup /{} {} put setcolorrendering",
            a.0, a.1, b.0, b.1
        ))
    };
    let tc = PsError::Typecheck;
    let rc = PsError::Rangecheck;
    // ColorRenderingType, then the three procedure arrays, RenderTable, the
    // LMN and ABC entries, the points, MatrixPQR and RangePQR last.
    let order = [
        "ColorRenderingType",
        "EncodeLMN",
        "EncodeABC",
        "TransformPQR",
        "RenderTable",
        "MatrixLMN",
        "RangeLMN",
        "MatrixABC",
        "RangeABC",
        "WhitePoint",
        "BlackPoint",
        "MatrixPQR",
        "RangePQR",
    ];
    for (i, first) in order.iter().enumerate() {
        for later in &order[i + 1..] {
            // `1` is a typecheck for every entry but ColorRenderingType's
            // `1.5`; `[]` a rangecheck for the arrays. The earlier key's error
            // is the one reported.
            fn bad<'a>(k: &'a str, kind: &PsError) -> (&'a str, &'static str) {
                match (k, kind) {
                    ("ColorRenderingType", PsError::Typecheck) => ("ColorRenderingType", "1.5"),
                    ("ColorRenderingType", _) => ("ColorRenderingType", "2"),
                    (k, PsError::Typecheck) => (k, "1"),
                    (k, _) => (k, "[]"),
                }
            }
            assert_eq!(
                both(bad(first, &tc), bad(later, &rc)),
                tc,
                "{first} before {later}"
            );
            assert_eq!(
                both(bad(first, &rc), bad(later, &tc)),
                rc,
                "{first} before {later}"
            );
        }
    }
}

#[test]
fn a_render_table_is_checked_as_gs_does() {
    // [Na Nb Nc table m T0 .. Tm-1], table an array of Na strings of
    // Nb x Nc x m bytes, m 3 or 4, each of Na Nb Nc at least 2.
    let s = |n: usize| format!("({})", "x".repeat(n));
    let table = |na: usize, len: usize| {
        format!(
            "[{}]",
            (0..na).map(|_| s(len)).collect::<Vec<_>>().join(" ")
        )
    };
    let rt = |body: &str| {
        error_of(&format!(
            "{CRD} dup /EncodeLMN [{{}} {{}} {{}}] put dup /RenderTable {body} put setcolorrendering"
        ))
    };
    let ok = |body: &str| {
        eval(&format!(
            "{CRD} dup /EncodeLMN [{{}} {{}} {{}}] put dup /RenderTable {body} put \
             setcolorrendering count"
        ))
    };
    let t = table(2, 12);
    assert_eq!(ok(&format!("[2 2 2 {t} 3 {{}} {{}} {{}}]")), ["0"]);
    assert_eq!(
        ok(&format!("[2 2 2 {} 4 {{}} {{}} {{}} {{}}]", table(2, 16))),
        ["0"]
    );
    assert_eq!(
        ok(&format!("[3 2 2 {} 3 {{}} {{}} {{}}]", table(3, 12))),
        ["0"]
    );
    // Strings of any access, procedures not called.
    assert_eq!(
        ok(&format!("[2 2 2 {t} 3 {{foo}} {{pop}} {{1 2 3}}]")),
        ["0"]
    );
    let rc = PsError::Rangecheck;
    let tc = PsError::Typecheck;
    // A count or a size that does not add up.
    assert_eq!(
        rt(&format!("[2 2 2 {} 3 {{}} {{}} {{}}]", table(1, 12))),
        rc
    );
    assert_eq!(
        rt(&format!("[2 2 2 {} 3 {{}} {{}} {{}}]", table(3, 12))),
        rc
    );
    assert_eq!(
        rt(&format!("[2 2 2 {} 3 {{}} {{}} {{}}]", table(2, 11))),
        rc
    );
    assert_eq!(
        rt(&format!("[2 2 2 {} 3 {{}} {{}} {{}}]", table(2, 13))),
        rc
    );
    // Sizes under 2, and an m other than 3 or 4.
    assert_eq!(
        rt(&format!("[1 2 2 {} 3 {{}} {{}} {{}}]", table(1, 12))),
        rc
    );
    assert_eq!(rt(&format!("[2 1 2 {} 3 {{}} {{}} {{}}]", table(2, 6))), rc);
    assert_eq!(
        rt(&format!(
            "[2 2 2 {} 5 {{}} {{}} {{}} {{}} {{}}]",
            table(2, 20)
        )),
        rc
    );
    assert_eq!(rt(&format!("[2 2 2 {} 2 {{}} {{}}]", table(2, 8))), rc);
    // The wrong number of procedures, a non-procedure, a short array.
    assert_eq!(rt(&format!("[2 2 2 {t} 3 {{}} {{}}]")), rc);
    assert_eq!(rt(&format!("[2 2 2 {t} 3 {{}} {{}} {{}} {{}}]")), rc);
    assert_eq!(rt(&format!("[2 2 2 {t} 3 {{}} {{}} 1]")), tc);
    assert_eq!(rt(&format!("[2 2 2 {t} 3 5]")), tc);
    assert_eq!(rt("[2 2 2]"), rc);
    assert_eq!(rt("[]"), rc);
    // Types: an integer where an integer is wanted, strings in the table.
    assert_eq!(rt(&format!("[2.0 2 2 {t} 3 {{}} {{}} {{}}]")), tc);
    assert_eq!(rt(&format!("[2 2 2 {t} 3.0 {{}} {{}} {{}}]")), tc);
    assert_eq!(rt("[2 2 2 /a 3 {} {} {}]"), tc);
    assert_eq!(rt("[2 2 2 [1 2] 3 {} {} {}]"), tc);
    assert_eq!(rt("1"), tc);
    // Sizes are checked before the table's type.
    assert_eq!(rt("[1 2 3 4 5]"), rc);
}

// ------------------------------------------------------ findcolorrendering

#[test]
fn findcolorrendering_names_a_crd_for_an_intent_or_gives_the_default() {
    // gs: no resource named intent.pagedevice.halftone: the default and false.
    assert_eq!(
        eval("/Perceptual findcolorrendering"),
        ["/DefaultColorRendering", "false"]
    );
    // A string and an executable name are taken too.
    assert_eq!(
        eval("(Saturation) findcolorrendering"),
        ["/DefaultColorRendering", "false"]
    );
    assert_eq!(
        eval("/Perceptual cvx findcolorrendering"),
        ["/DefaultColorRendering", "false"]
    );
    // With a resource of that name: it and true. The name is
    // intent.pagedevicename.halftonename, `none` for a missing one.
    assert_eq!(
        eval(
            "/Perceptual.none.none currentcolorrendering /ColorRendering defineresource pop \
             /Perceptual findcolorrendering"
        ),
        ["/Perceptual.none.none", "true"]
    );
    assert_eq!(
        eval(
            "/Perceptual.none.none currentcolorrendering /ColorRendering defineresource pop \
             (Perceptual) findcolorrendering"
        ),
        ["/Perceptual.none.none", "true"]
    );
    assert_eq!(
        eval(
            "/Perceptual.none.none currentcolorrendering /ColorRendering defineresource pop \
             /Other findcolorrendering"
        ),
        ["/DefaultColorRendering", "false"]
    );
    // The halftone's /HalftoneName, a string or a name.
    for name in ["(Hx)", "/Hx"] {
        assert_eq!(
            eval(&format!(
                "/X.none.Hx currentcolorrendering /ColorRendering defineresource pop \
                 /X findcolorrendering \
                 << /HalftoneType 1 /Frequency 60 /Angle 0 /SpotFunction {{pop}} /HalftoneName {name} >> sethalftone \
                 /X findcolorrendering"
            )),
            ["/DefaultColorRendering", "false", "/X.none.Hx", "true"],
            "{name}"
        );
    }
}

#[test]
fn findcolorrendering_refuses_a_bad_intent_untouched() {
    for bad in ["1", "1.5", "[/a]", "null", "true", "<< >>", "{a}"] {
        let (e, stack) = fails(&format!("{bad} findcolorrendering"));
        assert_eq!(e, PsError::Typecheck, "{bad}");
        assert_eq!(stack.len(), 1, "{bad}");
    }
    assert_eq!(error_of("findcolorrendering"), PsError::StackUnderflow);
    // A halftone name that is neither a name nor a string is a typecheck (gs
    // concatenates it).
    assert_eq!(
        error_of(
            "<< /HalftoneType 1 /Frequency 60 /Angle 0 /SpotFunction {pop} /HalftoneName 5 >> sethalftone \
             /X findcolorrendering"
        ),
        PsError::Typecheck
    );
}

#[test]
fn the_colorrendering_category_takes_dictionaries() {
    // gs: a CRD is a dictionary (any: an empty one is accepted) and
    // findresource and resourcestatus agree.
    assert_eq!(
        error_of("/Foo 1 /ColorRendering defineresource"),
        PsError::Typecheck
    );
    assert_eq!(
        eval("/Foo << >> /ColorRendering defineresource length"),
        ["0"]
    );
    assert_eq!(
        eval(
            "/Foo currentcolorrendering /ColorRendering defineresource pop \
             /Foo /ColorRendering findresource currentcolorrendering eq \
             /Foo /ColorRendering resourcestatus"
        ),
        ["true", "0", "-1", "true"]
    );
    assert_eq!(
        eval(
            "/Foo currentcolorrendering /ColorRendering defineresource pop \
             /Foo /ColorRendering undefineresource /Foo /ColorRendering resourcestatus"
        ),
        ["false"]
    );
}

// ----------------------------------------------------------------- limits

#[test]
fn a_step_limit_stops_a_function_that_runs_long_and_charges_it() {
    for set in ["setblackgeneration", "setundercolorremoval"] {
        let mut it = Interp::with_page(100, 100).expect("page");
        it.set_limits(Limits::none().with_max_steps(20_000))
            .expect("no memory limit");
        // 256 calls of a 1000-iteration loop: far past 20 000 steps.
        let err = it
            .run_str(&format!("{{ 1000 {{ }} repeat pop 0 }} {set}"))
            .expect_err("over the step limit");
        assert_eq!(err, PsError::StepsExceeded, "{set}");
        assert!(it.steps_used() > 0, "{set}");
        // Nothing was installed.
        it.set_limits(Limits::none()).expect("no memory limit");
        it.run_str("clear currentblackgeneration length currentundercolorremoval length")
            .expect("readback");
        let stack: Vec<String> = it.operand_stack().iter().map(|o| o.repr()).collect();
        assert_eq!(stack, ["2", "2"], "{set}");
    }
}

#[test]
fn a_render_table_walk_is_charged() {
    // Na = 300 000 strings of 12 bytes: the walk is charged, 64 slots a step,
    // so a 1000-step limit stops it (and the same table passes without one).
    // Mutation-checked: without the charge in `check_render_table` this
    // test fails.
    let n = 300_000;
    let build = format!(
        "/s 12 string def /t {n} array def 0 1 {} {{ t exch s put }} for \
         /crd {CRD} def crd /EncodeLMN [{{}} {{}} {{}}] put \
         crd /RenderTable [{n} 2 2 t 3 {{}} {{}} {{}}] put",
        n - 1
    );
    let mut it = Interp::with_page(100, 100).expect("page");
    it.run_str(&build).expect("built");
    it.run_str("crd setcolorrendering count").expect("accepted");
    assert_eq!(it.operand_stack().last().expect("count").repr(), "0");

    let mut it = Interp::with_page(100, 100).expect("page");
    it.run_str(&build).expect("built");
    it.set_limits(Limits::none().with_max_steps(1000))
        .expect("no memory limit");
    let err = it
        .run_str("crd setcolorrendering")
        .expect_err("over the step limit");
    assert_eq!(err, PsError::StepsExceeded);
    assert!(it.steps_used() > 0, "the walk was charged");
    // The dictionary is still on the stack, and none was set.
    it.set_limits(Limits::none()).expect("no memory limit");
    it.run_str("count currentcolorrendering /RenderTable known")
        .expect("readback");
    let stack: Vec<String> = it.operand_stack().iter().map(|o| o.repr()).collect();
    assert_eq!(&stack[stack.len() - 2..], ["1", "false"]);
}

#[test]
fn findcolorrendering_charges_the_name_it_builds() {
    // A 4 MiB intent is copied into the name: charged a step a KiB, so a
    // 1000-step limit stops it.
    let mut it = Interp::with_page(100, 100).expect("page");
    it.run_str("/big 4194304 string def").expect("string");
    it.set_limits(Limits::none().with_max_steps(1000))
        .expect("no memory limit");
    let err = it
        .run_str("big findcolorrendering")
        .expect_err("over the step limit");
    assert_eq!(err, PsError::StepsExceeded);
    assert!(it.steps_used() > 0);
}

// ------------------------------------------------------- gs, where installed

/// One program per line of `tests/data/colour_reproduction_cases.txt`, run by
/// gs and by pscat: each prints the verdict and the top of the operand stack
/// (numbers to four places for a real, a dictionary as `<dict>`, an array as
/// its length), so the two outputs are compared line for line. The cases are
/// the ones gs 10.07.1 and pscat agree on; the differences are in
/// `notes/1269-colour-reproduction.md` and are left out of the file.
#[test]
fn ghostscript_gives_the_same_answers() {
    if !common::gs_available() {
        return;
    }
    let data = std::fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/data/colour_reproduction_cases.txt"
    ))
    .expect("cases");
    let cases: Vec<&str> = data
        .lines()
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
        .collect();
    assert!(cases.len() > 800, "{} cases", cases.len());
    let mut program = String::from(
        "/PO { dup type /integertype eq { =only } { dup type /realtype eq \
         { 10000 mul round cvi =only (r) print } { dup type /nametype eq { =only } \
         { dup type /booleantype eq { =only } { dup type /stringtype eq { print } \
         { dup type /dicttype eq { pop (<dict>) print } \
         { dup type /arraytype eq 1 index type /packedarraytype eq or \
         { dup xcheck { (P) } { (A) } ifelse print length =only } { pop (_) print } ifelse } \
         ifelse } ifelse } ifelse } ifelse } ifelse } ifelse } def\n\
         /T { gsave stopped { (ERR ) print $error /errorname get 64 string cvs print \
         ( ostack=) print count =only } { (ok ) print count =only } ifelse \
         ( | ) print count 6 gt { count 6 sub { pop } repeat } if \
         count array astore { PO ( ) print } forall () = clear grestore } def\n\
         /CMI { currentcmykcolor 4 { 100 mul round cvi 4 1 roll } repeat } def\n\
         /A3 { setrgbcolor CMI } def\n",
    );
    program.push_str(&format!("{CRD_PRELUDE}\n"));
    for case in &cases {
        program.push_str(&format!("{{ {case} }} T\n"));
    }
    let dir = common::scratch_dir("pscat-colour-reproduction-gs");
    let file = dir.join("cases.ps");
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
    assert_eq!(
        g.len(),
        o.len(),
        "gs:\n{}\npscat:\n{}",
        &gs_lines[..gs_lines.len().min(2000)],
        &our_lines[..our_lines.len().min(2000)]
    );
    for (i, case) in cases.iter().enumerate() {
        assert_eq!(g[i], o[i], "case {i}: {case}");
    }
}

/// What the cases in the data file assume: `crd` makes a fresh valid
/// dictionary and `w` puts a key into the one on top.
const CRD_PRELUDE: &str = "/crd { << /ColorRenderingType 1 /WhitePoint [0.9505 1 1.089] \
    /BlackPoint [0 0 0] /RangePQR [-0.5 2 -0.5 2 -0.5 2] \
    /MatrixPQR [0.8951 -0.7502 0.0389 0.2664 1.7135 -0.0685 -0.1614 0.0367 1.0296] \
    /TransformPQR [{pop} {pop} {pop}] \
    /MatrixLMN [3.24045 -0.969265 0.055643 -1.53714 1.87601 -0.204026 -0.498531 0.041556 1.05727] \
    /EncodeABC [{} {} {}] >> } def \
    /w { 2 dict begin /v exch def /k exch def dup k v put end } def";
