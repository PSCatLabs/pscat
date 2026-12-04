//! CIE-based colour spaces, `CIEBasedABC` and `CIEBasedA` (#1698, the first
//! slice of #1274), in the forms poppler's `pdftops` writes for a PDF's
//! ICCBased colour. Expectations are Ghostscript 10.07.1's (`-dNODISPLAY`, and
//! `png16m`/`ppmraw` at 72 dpi for pixels), pinned by hand in the comments and
//! re-checked against a real gs by `ghostscript_gives_the_same_answers` and
//! `ghostscript_paints_the_same`; where pscat differs on purpose the test
//! says so and `notes/1698-cie-abc-a.md` lists it.

// The gamma tables the tests write are reference data, not pixels: the
// platform libm is fine here (production math goes through src/fmath.rs, #738).
#![allow(clippy::disallowed_methods)]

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

const W: &str = "[0.9642 1 0.8249]";

/// The CIEBasedABC space `pdftops` 26.06 writes for macOS's Generic RGB
/// profile (a gamma curve, as `exp`).
const GENERIC_RGB: &str = "[/CIEBasedABC << /DecodeABC [ { 1.80078 exp } bind dup dup ] \
    /MatrixABC [ 0.454300 0.241913 0.014893 0.353348 0.673630 0.090637 0.156647 0.084457 0.719574 ] \
    /RangeLMN [ 0.0 0.9642 0.0 1.0000 0.0 0.8249 ] /BlackPoint [0.000000 0.000000 -0.000000] \
    /WhitePoint [0.964200 1.000000 0.824900] /RenderingIntent (Perceptual) >>]";

/// The CIEBasedA space `pdftops` writes for a gray gamma-1.8 profile.
const GRAY_18: &str = "[/CIEBasedA << /DecodeA { 1.80078 exp } bind /MatrixA [ 0.9642 1.0000 0.8249 ] \
    /RangeLMN [ 0.0 0.9642 0.0 1.0000 0.0 0.8249 ] /BlackPoint [0.000000 0.000000 -0.000000] \
    /WhitePoint [0.964200 1.000000 0.824900] /RenderingIntent (Perceptual) >>]";

/// `pdftops`'s other form of a decode procedure: a table of 16-bit samples,
/// looked up linearly (its exact text, with a gamma-2.2 table of `n` entries).
fn table_proc(n: usize) -> String {
    let table: Vec<String> = (0..n)
        .map(|k| {
            let x = k as f64 / (n - 1) as f64;
            format!("{}", (x.powf(2.2) * 65535.0).round() as u32)
        })
        .collect();
    format!(
        "{{ dup 0.0 lt {{ pop 0.0 }} if dup 1.0 gt {{ pop 1.0 }} if  [ {} ] dup length 1 sub 3 -1 roll mul \
         dup dup floor cvi exch ceiling cvi 3 index exch get 4 -1 roll 3 -1 roll get dup 3 1 roll sub \
         3 -1 roll dup floor cvi sub mul add 65535 div }} bind",
        table.join(" ")
    )
}

/// A CIEBasedABC space with table decode procedures, as `pdftops` writes for
/// an ICC profile with sampled curves (here with Adobe RGB's matrix).
fn table_rgb() -> String {
    format!(
        "[/CIEBasedABC << /DecodeABC [ {} dup dup ] \
         /MatrixABC [ 0.609741 0.311111 0.019470 0.205276 0.625671 0.060867 0.149185 0.063217 0.744568 ] \
         /RangeLMN [ 0.0 0.9642 0.0 1.0000 0.0 0.8249 ] /BlackPoint [0 0 0] /WhitePoint {W} >>]",
        table_proc(1024)
    )
}

fn table_gray() -> String {
    format!(
        "[/CIEBasedA << /DecodeA {} /MatrixA [ 0.9642 1.0000 0.8249 ] \
         /RangeLMN [ 0.0 0.9642 0.0 1.0000 0.0 0.8249 ] /WhitePoint {W} >>]",
        table_proc(256)
    )
}

/// The colour of the page at (x, y) after `program`.
fn pixel(it: &Interp, x: u32, y: u32) -> (u8, u8, u8) {
    let p = it.gfx().pixmap.pixel(x, y).expect("pixel");
    (p.red(), p.green(), p.blue())
}

fn near(got: (u8, u8, u8), want: (u8, u8, u8), tol: u8, what: &str) {
    let d = |a: u8, b: u8| a.abs_diff(b);
    assert!(
        d(got.0, want.0) <= tol && d(got.1, want.1) <= tol && d(got.2, want.2) <= tol,
        "{what}: {got:?} against gs {want:?}"
    );
}

const SWATCHES: [[f64; 3]; 9] = [
    [1.0, 0.0, 0.0],
    [0.0, 1.0, 0.0],
    [0.0, 0.0, 1.0],
    [0.5, 0.5, 0.5],
    [0.2, 0.4, 0.8],
    [0.9, 0.6, 0.1],
    [1.0, 1.0, 1.0],
    [0.0, 0.0, 0.0],
    [0.25, 0.75, 0.5],
];

/// Nine 10x10 swatches in a row along the bottom of the page, in the space
/// `space`, of the colours [`SWATCHES`] (their first component alone for a
/// one-component space).
fn swatch_row(space: &str, n: usize) -> String {
    let colours: String = SWATCHES
        .iter()
        .map(|c| {
            let c: Vec<String> = c[..n].iter().map(|v| v.to_string()).collect();
            format!("[{}] ", c.join(" "))
        })
        .collect();
    format!(
        "{space} setcolorspace /x 0 def [{colours}] {{ aload pop setcolor x 0 10 10 rectfill \
         /x x 10 add def }} forall"
    )
}

// ------------------------------------------------------------- the colours

#[test]
fn pdftops_rgb_paints_as_gs_paints_it() {
    // gs 10.07.1 png16m of the swatches in macOS Generic RGB, as pdftops
    // writes it.
    let want = [
        (255, 38, 0),
        (0, 249, 0),
        (4, 51, 255),
        (146, 146, 146),
        (65, 125, 214),
        (236, 169, 31),
        (255, 255, 255),
        (0, 0, 0),
        (74, 200, 146),
    ];
    let it = run(&swatch_row(GENERIC_RGB, 3));
    for (k, want) in want.into_iter().enumerate() {
        near(
            pixel(&it, 10 * k as u32 + 5, 95),
            want,
            1,
            &format!("swatch {k}"),
        );
    }
}

#[test]
fn pdftops_gray_paints_as_gs_paints_it() {
    // gs: 0.5 146, 0.2 66, 0.9 234 (gamma 1.8, D50 white); neutral.
    let it = run(&swatch_row(GRAY_18, 1));
    for (k, want) in [(3, 146), (4, 66), (5, 234), (6, 255), (7, 0), (8, 81)] {
        near(
            pixel(&it, 10 * k + 5, 95),
            (want, want, want),
            1,
            &format!("swatch {k}"),
        );
    }
}

#[test]
fn a_linear_space_at_d50_paints_srgb() {
    // gs: the D50-adapted sRGB matrix with no decoding paints 0.5 gray as
    // 187 188 188 (sRGB's curve at 0.5); a decode of {dup mul} as 137.
    let m = "[0.4361 0.2225 0.0139 0.3851 0.7169 0.0971 0.1431 0.0606 0.7142]";
    let it = run(&format!(
        "[/CIEBasedABC << /MatrixABC {m} /WhitePoint {W} >>] setcolorspace \
         0.5 0.5 0.5 setcolor 0 0 10 10 rectfill \
         [/CIEBasedABC << /MatrixABC {m} /DecodeABC [{{dup mul}} dup dup] /WhitePoint {W} >>] \
         setcolorspace 0.5 0.5 0.5 setcolor 10 0 10 10 rectfill"
    ));
    near(pixel(&it, 5, 95), (187, 188, 188), 1, "linear");
    near(pixel(&it, 15, 95), (137, 137, 137), 1, "squared");
}

#[test]
fn a_d65_white_is_adapted_to_d50() {
    // gs: linear sRGB primaries with a D65 white point: 0.5 gray stays
    // neutral (187 188 187) and 0.2 0.4 0.8 is 123 169 232.
    let it = run(
        "[/CIEBasedABC << /MatrixABC [0.4124 0.2126 0.0193 0.3576 0.7152 0.1192 0.1805 0.0722 0.9505] \
         /RangeLMN [0 0.9505 0 1 0 1.089] /WhitePoint [0.9505 1 1.089] >>] setcolorspace \
         0.5 0.5 0.5 setcolor 0 0 10 10 rectfill 0.2 0.4 0.8 setcolor 10 0 10 10 rectfill",
    );
    near(pixel(&it, 5, 95), (187, 188, 187), 1, "gray");
    near(pixel(&it, 15, 95), (123, 169, 232), 1, "blue");
}

#[test]
fn a_colour_rendering_dictionary_changes_no_pixel() {
    // gs paints a CIE colour the same under any CRD: it renders through its
    // own ICC profiles. One that maps everything to green changes nothing.
    let body = swatch_row(GENERIC_RGB, 3);
    let plain = run(&body).gfx().pixmap.data().to_vec();
    let crd = "currentcolorrendering dup length 1 add dict copy dup \
               /EncodeABC [{pop 0} {pop 1} {pop 0}] put setcolorrendering ";
    assert_eq!(run(&format!("{crd}{body}")).gfx().pixmap.data(), &plain[..]);
}

#[test]
fn images_and_indexed_entries_convert_as_fills_do() {
    // gs: an image in the space and an Indexed space over it paint the
    // colours a fill does (red 255 38 0, gray 146 146 146).
    let it = run(&format!(
        "{GENERIC_RGB} setcolorspace gsave 0 0 translate 20 10 scale \
         << /ImageType 1 /Width 2 /Height 1 /BitsPerComponent 8 /Decode [0 1 0 1 0 1] \
         /ImageMatrix [2 0 0 1 0 0] /DataSource <ff0000 808080> >> image grestore \
         [/Indexed {GENERIC_RGB} 1 <ff0000 808080>] setcolorspace \
         gsave 20 0 translate 20 10 scale << /ImageType 1 /Width 2 /Height 1 /BitsPerComponent 8 \
         /Decode [0 255] /ImageMatrix [2 0 0 1 0 0] /DataSource <0001> >> image grestore \
         1 setcolor 40 0 10 10 rectfill"
    ));
    for (x, want) in [
        (5, (255, 38, 0)),
        (15, (146, 146, 146)),
        (25, (255, 38, 0)),
        (35, (146, 146, 146)),
        (45, (146, 146, 146)),
    ] {
        near(pixel(&it, x, 95), want, 1, &format!("x {x}"));
    }
}

#[test]
fn a_table_procedure_paints_its_curve() {
    // pdftops' table form: 0.5 through a gamma-2.2 table and Adobe RGB's
    // matrix (gs 129 129 128 for the real profile; this table is a pure
    // gamma, close to it).
    let it = run(&swatch_row(&table_rgb(), 3));
    near(pixel(&it, 35, 95), (129, 129, 128), 2, "gray");
    near(pixel(&it, 65, 95), (255, 255, 255), 0, "white");
    near(pixel(&it, 75, 95), (0, 0, 0), 0, "black");
}

// ---------------------------------------------------------------- readbacks

#[test]
fn the_colour_reads_back_clamped_into_its_range() {
    // gs: the initial colour is 0 clamped into each range; setcolor clamps.
    let space = format!("[/CIEBasedABC << /WhitePoint {W} /RangeABC [0.2 1 -1 1 2 3] >>]");
    assert_eq!(
        eval(&format!("{space} setcolorspace currentcolor")),
        ["0.2", "0.0", "2.0"]
    );
    assert_eq!(
        eval(&format!(
            "{space} setcolorspace 5 -5 0.5 setcolor currentcolor"
        )),
        ["1.0", "-1.0", "2.0"]
    );
    let a = format!("[/CIEBasedA << /WhitePoint {W} /RangeA [0.2 1] >>]");
    assert_eq!(eval(&format!("{a} setcolorspace currentcolor")), ["0.2"]);
    assert_eq!(
        eval(&format!("{a} setcolorspace 5 setcolor currentcolor")),
        ["1.0"]
    );
    // An integer reads back as a real.
    assert_eq!(
        eval(&format!(
            "[/CIEBasedA << /WhitePoint {W} >>] setcolorspace 1 setcolor currentcolor"
        )),
        ["1.0"]
    );
}

#[test]
fn the_device_readbacks_are_black() {
    // gs: currentgray, currentrgbcolor and currenthsbcolor give 0, and
    // currentcmykcolor 0 0 0 1, in a CIE-based space and an Indexed space
    // over one, whatever the colour.
    for setup in [
        format!("{GENERIC_RGB} setcolorspace 0.5 0.5 0.5 setcolor"),
        format!("{GRAY_18} setcolorspace 0.7 setcolor"),
        format!("[/Indexed {GENERIC_RGB} 1 <ff0000 808080>] setcolorspace 1 setcolor"),
    ] {
        assert_eq!(
            eval(&format!(
                "{setup} currentgray currentrgbcolor currenthsbcolor currentcmykcolor"
            )),
            [
                "0.0", "0.0", "0.0", "0.0", "0.0", "0.0", "0.0", "0.0", "0.0", "0.0", "1.0"
            ],
            "{setup}"
        );
    }
}

#[test]
fn the_space_reads_back_as_set() {
    assert_eq!(
        eval(&format!(
            "/s [/CIEBasedABC << /WhitePoint {W} >>] def s setcolorspace currentcolorspace s eq"
        )),
        ["true"]
    );
    // Setting a device colour leaves the space.
    assert_eq!(
        eval(&format!(
            "{GENERIC_RGB} setcolorspace 0.5 0.5 0.5 setrgbcolor currentcolorspace 0 get"
        )),
        ["/DeviceRGB"]
    );
}

#[test]
fn setcolor_checks_its_operands_before_taking_them() {
    // gs: a bad operand is a typecheck and too few a stackunderflow; the
    // operands stay.
    let abc = format!("[/CIEBasedABC << /WhitePoint {W} >>] setcolorspace");
    assert_eq!(
        fails(&format!("{abc} 1 (a) 1 setcolor")),
        (
            PsError::Typecheck,
            vec!["1".into(), "(a)".into(), "1".into()]
        )
    );
    assert_eq!(
        fails(&format!("{abc} 1 1 setcolor")),
        (PsError::StackUnderflow, vec!["1".into(), "1".into()])
    );
}

// ----------------------------------------------------------------- checking

/// Each program and the error gs 10.07.1 gives it (`ok` for none).
const CHECKS: &[(&str, &str)] = &[
    ("[/CIEBasedABC]", "rangecheck"),
    ("[/CIEBasedABC 5]", "typecheck"),
    ("[/CIEBasedABC << >>]", "undefined"),
    ("[/CIEBasedABC << /WhitePoint W >> 7]", "rangecheck"),
    ("/CIEBasedABC", "typecheck"),
    ("/CIEBasedA", "typecheck"),
    ("[[/CIEBasedA << /WhitePoint W >>]]", "typecheck"),
    ("[/CIEBasedABC << /WhitePoint [1 1 1 1] >>]", "rangecheck"),
    ("[/CIEBasedABC << /WhitePoint [1 0.9 1] >>]", "rangecheck"),
    ("[/CIEBasedABC << /WhitePoint [0 1 1] >>]", "rangecheck"),
    ("[/CIEBasedABC << /WhitePoint [1 1 -1] >>]", "rangecheck"),
    ("[/CIEBasedABC << /WhitePoint [(a) 1 1] >>]", "typecheck"),
    ("[/CIEBasedABC << /WhitePoint 5 >>]", "typecheck"),
    ("[/CIEBasedABC << /WhitePoint [1 1 1] >>]", "ok"),
    (
        "[/CIEBasedABC << /WhitePoint W /BlackPoint [-1 0 0] >>]",
        "rangecheck",
    ),
    (
        "[/CIEBasedABC << /WhitePoint W /BlackPoint [0 0 -0.0] >>]",
        "ok",
    ),
    (
        "[/CIEBasedABC << /WhitePoint W /BlackPoint [0 0] >>]",
        "rangecheck",
    ),
    (
        "[/CIEBasedABC << /WhitePoint W /RangeABC [0 1 0 1] >>]",
        "rangecheck",
    ),
    (
        "[/CIEBasedABC << /WhitePoint W /RangeABC [1 0 0 1 0 1] >>]",
        "rangecheck",
    ),
    (
        "[/CIEBasedABC << /WhitePoint W /RangeABC [0 0 0 1 0 1] >>]",
        "ok",
    ),
    (
        "[/CIEBasedABC << /WhitePoint W /RangeABC [0 1 0 1 0 (a)] >>]",
        "typecheck",
    ),
    (
        "[/CIEBasedABC << /WhitePoint W /RangeABC [(a)] >>]",
        "rangecheck",
    ),
    (
        "[/CIEBasedABC << /WhitePoint W /RangeABC 5 >>]",
        "typecheck",
    ),
    (
        "[/CIEBasedABC << /WhitePoint W /MatrixABC [1 0 0 0 1 0 0 0] >>]",
        "rangecheck",
    ),
    (
        "[/CIEBasedABC << /WhitePoint W /MatrixABC [1 0 0 0 1 0 0 0 (a)] >>]",
        "typecheck",
    ),
    (
        "[/CIEBasedABC << /WhitePoint W /MatrixABC [0 0 0 0 0 0 0 0 0] >>]",
        "ok",
    ),
    (
        "[/CIEBasedABC << /WhitePoint W /DecodeABC [{} {}] >>]",
        "rangecheck",
    ),
    (
        "[/CIEBasedABC << /WhitePoint W /DecodeABC [{} {} 5] >>]",
        "typecheck",
    ),
    (
        "[/CIEBasedABC << /WhitePoint W /DecodeABC {} >>]",
        "rangecheck",
    ),
    (
        "[/CIEBasedABC << /WhitePoint W /DecodeABC 5 >>]",
        "typecheck",
    ),
    (
        "[/CIEBasedABC << /WhitePoint W /DecodeABC [{} {} /add load] >>]",
        "typecheck",
    ),
    (
        "[/CIEBasedABC << /WhitePoint W /DecodeABC [{} {} {} cvlit] >>]",
        "typecheck",
    ),
    (
        "[/CIEBasedABC << /WhitePoint W /DecodeABC [{} {} {}] cvx >>]",
        "ok",
    ),
    (
        "[/CIEBasedABC << /WhitePoint W /DecodeABC [{pop (a)} {} {}] >>]",
        "typecheck",
    ),
    (
        "[/CIEBasedABC << /WhitePoint W /DecodeABC [{pop} {} {}] >>]",
        "stackunderflow",
    ),
    (
        "[/CIEBasedABC << /WhitePoint W /DecodeABC [{dup} {} {}] >>]",
        "ok",
    ),
    (
        "[/CIEBasedABC << /WhitePoint W /DecodeABC [{10 mul} {} {}] >>]",
        "ok",
    ),
    (
        "[/CIEBasedABC << /WhitePoint W /RangeLMN [0 1 0 1] >>]",
        "rangecheck",
    ),
    (
        "[/CIEBasedABC << /WhitePoint W /RangeLMN [1 0 0 1 0 1] >>]",
        "rangecheck",
    ),
    (
        "[/CIEBasedABC << /WhitePoint W /DecodeLMN [{} {}] >>]",
        "rangecheck",
    ),
    (
        "[/CIEBasedABC << /WhitePoint W /MatrixLMN [1 0 0] >>]",
        "rangecheck",
    ),
    (
        "[/CIEBasedA << /WhitePoint W /RangeA [0 1 0] >>]",
        "rangecheck",
    ),
    (
        "[/CIEBasedA << /WhitePoint W /RangeA [1 0] >>]",
        "rangecheck",
    ),
    (
        "[/CIEBasedA << /WhitePoint W /DecodeA [{}] >>]",
        "typecheck",
    ),
    ("[/CIEBasedA << /WhitePoint W /DecodeA 5 >>]", "typecheck"),
    (
        "[/CIEBasedA << /WhitePoint W /DecodeA /add load >>]",
        "typecheck",
    ),
    (
        "[/CIEBasedA << /WhitePoint W /MatrixA [1 1] >>]",
        "rangecheck",
    ),
    (
        "[/CIEBasedA << /WhitePoint W /MatrixA [1 1 (a)] >>]",
        "typecheck",
    ),
    ("[/CIEBasedA << /WhitePoint W /RangeABC [0 1] >>]", "ok"),
    ("[/CIEBasedA << >>]", "undefined"),
    ("[/CIEBasedA << /WhitePoint W >> 7]", "rangecheck"),
    (
        "[/CIEBasedA << /WhitePoint W /DecodeA {pop} >>]",
        "stackunderflow",
    ),
    // The order, one key against the next (a typecheck checked before a
    // rangecheck shows as the typecheck).
    (
        "[/CIEBasedABC << /WhitePoint [1 0.9 1] /RangeABC 5 >>]",
        "rangecheck",
    ),
    (
        "[/CIEBasedABC << /WhitePoint W /RangeABC 5 /BlackPoint [1] >>]",
        "typecheck",
    ),
    (
        "[/CIEBasedABC << /WhitePoint W /BlackPoint 5 /RangeABC [1] >>]",
        "rangecheck",
    ),
    (
        "[/CIEBasedABC << /WhitePoint W /BlackPoint [-1 0 0] /MatrixLMN 5 >>]",
        "typecheck",
    ),
    (
        "[/CIEBasedABC << /WhitePoint W /RangeABC [1 0 0 1 0 1] /MatrixABC 5 >>]",
        "rangecheck",
    ),
    (
        "[/CIEBasedABC << /WhitePoint W /DecodeABC 5 /RangeABC [1] >>]",
        "rangecheck",
    ),
    (
        "[/CIEBasedABC << /WhitePoint W /DecodeABC 5 /MatrixABC [1] >>]",
        "typecheck",
    ),
    (
        "[/CIEBasedABC << /WhitePoint W /MatrixABC 5 /RangeLMN [1] >>]",
        "typecheck",
    ),
    (
        "[/CIEBasedABC << /WhitePoint W /RangeLMN 5 /DecodeLMN [1] >>]",
        "typecheck",
    ),
    (
        "[/CIEBasedABC << /WhitePoint W /DecodeLMN 5 /MatrixLMN [1] >>]",
        "typecheck",
    ),
    (
        "[/CIEBasedABC << /WhitePoint W /MatrixLMN 5 /BlackPoint [1] >>]",
        "typecheck",
    ),
    (
        "[/CIEBasedA << /WhitePoint W /RangeA [1 0] /DecodeA 5 >>]",
        "rangecheck",
    ),
    (
        "[/CIEBasedA << /WhitePoint W /MatrixA [1] /DecodeA 1 >>]",
        "typecheck",
    ),
    (
        "[/CIEBasedA << /WhitePoint W /MatrixA 5 /RangeLMN [1] >>]",
        "typecheck",
    ),
    (
        "[/Indexed [/CIEBasedABC << /WhitePoint W >>] 1 <ff0000 00ff00>]",
        "ok",
    ),
    (
        "[/Indexed [/CIEBasedABC << /WhitePoint W >>] 1 <ff0000 00ff>]",
        "rangecheck",
    ),
    ("[/Indexed [/CIEBasedA << >>] 1 <ff00>]", "undefined"),
    // The array in force is read again: changed to something invalid, it is
    // refused.
    (
        "/q [/CIEBasedABC << /WhitePoint W >>] def q setcolorspace q 1 get /WhitePoint 5 put q",
        "typecheck",
    ),
    // Packed procedures (`true setpacking`) are procedures.
    (
        "true setpacking [/CIEBasedABC << /WhitePoint W /DecodeABC \
         ( [{dup mul} {dup mul} {1 exch sub}] ) cvx exec >>] false setpacking",
        "ok",
    ),
    (
        "true setpacking [/CIEBasedA << /WhitePoint W /DecodeA ( {dup mul} ) cvx exec >>] \
         false setpacking",
        "ok",
    ),
];

/// The PostScript the checks run in, defining `W` and a `T` that prints each
/// verdict.
const CHECK_PRELUDE: &str = "/W [0.9642 1 0.8249] def \
    /T { mark exch stopped { $error /errorname get 32 string cvs } { (ok) } ifelse \
    print () = cleartomark } def";

#[test]
fn setcolorspace_checks_the_dictionary_as_gs_does() {
    for (program, want) in CHECKS {
        let mut it = Interp::with_page(100, 100).expect("page");
        it.run_str("/W [0.9642 1 0.8249] def").expect("prelude");
        let got = match it.run_str(&format!("{program} setcolorspace")) {
            Ok(()) => "ok".to_string(),
            Err(e) => e.name().to_string(),
        };
        assert_eq!(got, *want, "{program}");
    }
}

// ----------------------------------------------------------------- sampling

#[test]
fn each_procedure_is_called_512_times_over_its_range() {
    // gs: 512 calls a procedure, N M L before C B A, every one called even
    // when the same object is used three times; the inputs are k/511 over the
    // component's range, as 32-bit reals.
    let calls = eval(&format!(
        "/n 0 def /p {{ /n n 1 add def }} def \
         [/CIEBasedABC << /WhitePoint {W} /DecodeABC [/p load dup dup] /DecodeLMN [/p load dup dup] >>] \
         setcolorspace n"
    ));
    assert_eq!(calls, ["3072"]);
    let seq = eval(&format!(
        "/log 3072 array def /i 0 def /rec {{ log i 3 -1 roll put /i i 1 add def }} def \
         [/CIEBasedABC << /WhitePoint {W} /DecodeABC [{{(A) rec}} {{(B) rec}} {{(C) rec}}] \
         /DecodeLMN [{{(L) rec}} {{(M) rec}} {{(N) rec}}] >>] setcolorspace \
         log 0 get log 512 get log 1024 get log 1536 get log 2048 get log 2560 get i"
    ));
    assert_eq!(seq, ["(N)", "(M)", "(L)", "(C)", "(B)", "(A)", "3072"]);
    let inputs = eval(&format!(
        "/v 512 array def /j 0 def [/CIEBasedA << /WhitePoint {W} /RangeA [0 2] \
         /DecodeA {{ dup v j 3 -1 roll put /j j 1 add def }} >>] setcolorspace \
         v 0 get v 1 get v 511 get j"
    ));
    // 2/511 as a 32-bit real (gs prints it as 0.00391389418).
    assert_eq!(inputs, ["0.0", "0.003913894295692444", "2.0", "512"]);
}

#[test]
fn a_space_is_sampled_once() {
    // gs: setting a space equal by content to one already sampled, or the
    // very array in force (even changed since), calls nothing; a changed
    // space set after another one is sampled again.
    let out = eval(&format!(
        "/n 0 def \
         /mk {{ [/CIEBasedABC << /DecodeABC [{{/n n 1 add def}} {{/n n 1 add def}} {{/n n 1 add def}}] \
         /WhitePoint {W} >>] }} def \
         mk setcolorspace n \
         mk setcolorspace n \
         /DeviceRGB setcolorspace mk setcolorspace n \
         /q [/CIEBasedABC << /DecodeABC [{{/n n 3 add def}} {{/n n 1 add def}} {{/n n 1 add def}}] \
         /WhitePoint {W} >>] def q setcolorspace n \
         q 1 get /DecodeABC get 0 get 0 /pop load put q setcolorspace n"
    ));
    assert_eq!(out, ["1536", "1536", "1536", "4096", "4096"]);
    // The changed procedure runs when the space is set again after another.
    let (e, stack) = fails(&format!(
        "/n 0 def /q [/CIEBasedABC << /DecodeABC [{{/n n 3 add def}} {{/n n 1 add def}} \
         {{/n n 1 add def}}] /WhitePoint {W} >>] def q setcolorspace \
         q 1 get /DecodeABC get 0 get 0 /pop load put /DeviceGray setcolorspace q setcolorspace"
    ));
    assert_eq!(e, PsError::StackUnderflow);
    // 2560 from the first sampling and 1024 calls of the other two, then 3
    // added by the changed one, which leaves its sum and fails at `def`.
    assert_eq!(stack, ["3587"]);
}

#[test]
fn a_procedure_that_fails_leaves_the_space_as_it_was() {
    let (e, _) = fails(&format!(
        "[/CIEBasedABC << /WhitePoint {W} /DecodeABC [{{pop (a)}} {{}} {{}}] >>] setcolorspace"
    ));
    assert_eq!(e, PsError::Typecheck);
    let mut it = Interp::with_page(100, 100).expect("page");
    let _ = it.run_str(&format!(
        "/DeviceRGB setcolorspace [/CIEBasedA << /WhitePoint {W} /DecodeA {{pop}} >>] setcolorspace"
    ));
    it.run_str("clear currentcolorspace 0 get")
        .expect("readback");
    let stack: Vec<String> = it.operand_stack().iter().map(|o| o.repr()).collect();
    assert_eq!(stack, ["/DeviceRGB"]);
}

// ----------------------------------------------------------------- limits

#[test]
fn a_step_limit_stops_a_procedure_that_runs_long_and_charges_it() {
    let mut it = Interp::with_page(100, 100).expect("page");
    it.set_limits(Limits::none().with_max_steps(20_000))
        .expect("no memory limit");
    // 512 calls of a 1000-iteration loop: far past 20 000 steps.
    let err = it
        .run_str(&format!(
            "[/CIEBasedA << /WhitePoint {W} /DecodeA {{ 1000 {{ }} repeat }} >>] setcolorspace"
        ))
        .expect_err("over the step limit");
    assert_eq!(err, PsError::StepsExceeded);
    assert!(it.steps_used() > 0);
    it.set_limits(Limits::none()).expect("no memory limit");
    it.run_str("clear currentcolorspace 0 get")
        .expect("readback");
    let stack: Vec<String> = it.operand_stack().iter().map(|o| o.repr()).collect();
    assert_eq!(stack, ["/DeviceGray"], "nothing was installed");
}

#[test]
fn finding_a_space_already_sampled_is_charged() {
    // Two copies of a space whose procedures hold 16 000 elements: the
    // second is found by comparing them, charged a step per 64 elements, so
    // a 100-step limit stops it (and the same program passes without one).
    // Mutation-checked: without the charge in `set_cie` this test fails.
    let build = format!(
        "/mk {{ [/CIEBasedA << /WhitePoint {W} /DecodeLMN [ {{ }} {{ }} \
         [ 16000 {{ 0 }} repeat ] cvx ] >>] }} def /s1 mk def /s2 mk def"
    );
    let mut it = Interp::with_page(100, 100).expect("page");
    it.run_str(&build).expect("built");
    // The procedure leaves 16 000 zeros; its last one is the result.
    it.run_str("s1 setcolorspace").expect("sampled");
    it.set_limits(Limits::none().with_max_steps(100))
        .expect("no memory limit");
    let err = it
        .run_str("s2 setcolorspace")
        .expect_err("over the step limit");
    assert_eq!(err, PsError::StepsExceeded);
    assert!(it.steps_used() > 0);

    let mut it = Interp::with_page(100, 100).expect("page");
    it.run_str(&build).expect("built");
    it.run_str("s1 setcolorspace").expect("sampled");
    it.set_limits(Limits::none().with_max_steps(1000))
        .expect("no memory limit");
    it.run_str("s2 setcolorspace")
        .expect("found, within 1000 steps");
}

#[test]
fn the_uses_not_yet_supported_still_stop() {
    // gs takes all four; pscat does not yet (notes/1698-cie-abc-a.md, proposed
    // follow-ups). They stop as they did before #1698.
    let w = format!("<< /WhitePoint {W} >>");
    for (program, want) in [
        (
            format!("[/Separation /Foo [/CIEBasedABC {w}] {{dup dup}}] setcolorspace"),
            "undefined",
        ),
        (
            format!("[/DeviceN [/Foo] [/CIEBasedA {w}] {{}}] setcolorspace"),
            "undefined",
        ),
        (
            format!("[/Pattern [/CIEBasedABC {w}]] setcolorspace"),
            "undefined",
        ),
        (
            format!(
                "<< /ShadingType 2 /ColorSpace [/CIEBasedA {w}] /Coords [0 0 1 0] \
                 /Function << /FunctionType 2 /Domain [0 1] /C0 [0] /C1 [1] /N 1 >> >> shfill"
            ),
            "typecheck",
        ),
    ] {
        assert_eq!(fails(&program).0.name(), want, "{program}");
    }
}

#[test]
fn an_indexed_base_charges_its_entries() {
    // The lookup's copy (a step per KiB) and the entries' conversion (a step
    // per 64) are charged: 4096 entries cost at least 76 steps more than one.
    // Mutation-checked: without either charge in the Indexed arm this fails.
    let steps = |hival: usize| {
        let mut it = Interp::with_page(100, 100).expect("page");
        it.run_str(&format!(
            "/s [/CIEBasedABC << /WhitePoint {W} >>] def /l {} string def",
            (hival + 1) * 3
        ))
        .expect("built");
        it.set_limits(Limits::none().with_max_steps(1_000_000))
            .expect("no memory limit");
        let before = it.steps_used();
        it.run_str(&format!("[/Indexed s {hival} l] setcolorspace"))
            .expect("set");
        it.steps_used() - before
    };
    let (one, many) = (steps(0), steps(4095));
    assert!(
        many >= one + 76,
        "{many} steps for 4096 entries, {one} for one"
    );
}

#[test]
fn the_key_copy_is_charged_before_any_call() {
    // A 16 000-element procedure is copied for the cache key, a step per 64
    // elements, before the first call: a 100-step limit stops the copy, and
    // the procedure (which sets a flag first) never runs.
    // Mutation-checked: without the charge in `set_cie` the flag is set.
    let mut it = Interp::with_page(100, 100).expect("page");
    it.run_str(&format!(
        "/flag false def /s [/CIEBasedA << /WhitePoint {W} \
         /DecodeA [ /flag true /def cvx 15997 {{ 0 }} repeat ] cvx >>] def"
    ))
    .expect("built");
    it.set_limits(Limits::none().with_max_steps(100))
        .expect("no memory limit");
    let err = it
        .run_str("s setcolorspace")
        .expect_err("over the step limit");
    assert_eq!(err, PsError::StepsExceeded);
    assert!(it.steps_used() > 0);
    it.set_limits(Limits::none()).expect("no memory limit");
    it.run_str("clear flag").expect("readback");
    let stack: Vec<String> = it.operand_stack().iter().map(|o| o.repr()).collect();
    assert_eq!(stack, ["false"]);
}

// ------------------------------------------------------- gs, where installed

#[test]
fn ghostscript_gives_the_same_answers() {
    if !common::gs_available() {
        return;
    }
    let mut program = format!("{CHECK_PRELUDE}\n");
    for (case, _) in CHECKS {
        program.push_str(&format!("{{ {case} setcolorspace }} T\n"));
    }
    let dir = common::scratch_dir("pscat-cie-gs");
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
    let _ = std::fs::remove_dir_all(&dir);
    let gs_out = String::from_utf8_lossy(&gs.stdout).to_string();
    let our_out = String::from_utf8_lossy(&ours.stdout).to_string();
    let (g, o): (Vec<_>, Vec<_>) = (gs_out.lines().collect(), our_out.lines().collect());
    assert_eq!(g.len(), CHECKS.len(), "gs:\n{gs_out}");
    assert_eq!(o.len(), CHECKS.len(), "pscat:\n{our_out}");
    for (i, (case, want)) in CHECKS.iter().enumerate() {
        assert_eq!(g[i], *want, "gs, case {i}: {case}");
        assert_eq!(o[i], *want, "pscat, case {i}: {case}");
    }
}

/// Pixels of `program` on a `w` x `h` page from gs (`ppmraw`, 72 dpi), top
/// row first.
fn gs_pixels(program: &str, w: u32, h: u32) -> Vec<u8> {
    let dir = common::scratch_dir("pscat-cie-pixels");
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
        .status_deadline()
        .expect("run gs");
    assert!(status.success(), "gs rejected the program");
    let ppm = std::fs::read(&out).expect("gs output");
    let _ = std::fs::remove_dir_all(&dir);
    let len = (w * h * 3) as usize;
    ppm[ppm.len() - len..].to_vec()
}

#[test]
fn ghostscript_paints_the_same() {
    if !common::gs_available() {
        return;
    }
    let ramp: String = (0..64)
        .map(|i| format!("{:02x}{:02x}{:02x}", i * 4, 255 - i * 4, (i * 12) % 256))
        .collect();
    let gray_ramp: String = (0..64).map(|i| format!("{:02x}", i * 4)).collect();
    let image = |n: usize, data: &str| {
        let decode = vec!["0 1"; n].join(" ");
        format!(
            "gsave 0 0 translate 64 10 scale << /ImageType 1 /Width 64 /Height 1 \
             /BitsPerComponent 8 /Decode [{decode}] /ImageMatrix [64 0 0 1 0 0] \
             /DataSource <{data}> >> image grestore"
        )
    };
    // (what, program, tolerance). Fills agree to a level; in the RGB ramp
    // image one pixel (red 4/255 beside a strong green) is 2 levels off gs
    // (measured: pscat 0 228 103, gs 2 228 103).
    let cases: Vec<(&str, String, u8)> = vec![
        ("Generic RGB fills", swatch_row(GENERIC_RGB, 3), 1),
        ("gray fills", swatch_row(GRAY_18, 1), 1),
        ("table RGB fills", swatch_row(&table_rgb(), 3), 1),
        ("table gray fills", swatch_row(&table_gray(), 1), 1),
        (
            "Generic RGB image",
            format!("{GENERIC_RGB} setcolorspace {}", image(3, &ramp)),
            2,
        ),
        (
            "table gray image",
            format!("{} setcolorspace {}", table_gray(), image(1, &gray_ramp)),
            1,
        ),
        (
            "Indexed over Generic RGB",
            format!(
                "[/Indexed {GENERIC_RGB} 3 <ff0000 00ff00 0000ff 808080>] setcolorspace \
                 0 1 3 {{ dup setcolor 16 mul 0 16 10 rectfill }} for"
            ),
            1,
        ),
    ];
    for (what, program, tol) in cases {
        let gs = gs_pixels(&format!("{program} showpage"), 100, 10);
        let mut it = Interp::with_page(100, 10).expect("page");
        it.run_str(&program)
            .unwrap_or_else(|e| panic!("{what}: {}", it.error_report(&e)));
        let page = &it.gfx().pixmap;
        let mut worst = (0u8, 0, 0, [0u8; 3], [0u8; 3]);
        for y in 0..10u32 {
            for x in 0..100u32 {
                let p = page.pixel(x, y).expect("pixel");
                let at = ((y * 100 + x) * 3) as usize;
                let ours = [p.red(), p.green(), p.blue()];
                for (a, b) in ours.iter().zip(&gs[at..at + 3]) {
                    if a.abs_diff(*b) > worst.0 {
                        let theirs = [gs[at], gs[at + 1], gs[at + 2]];
                        worst = (a.abs_diff(*b), x, y, ours, theirs);
                    }
                }
            }
        }
        let (d, x, y, ours, theirs) = worst;
        assert!(
            d <= tol,
            "{what}: off by {d} at ({x}, {y}): pscat {ours:?}, gs {theirs:?}"
        );
    }
}
