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
    // As a Separation or DeviceN alternate, a Pattern base, an Indexed space's
    // Separation base (#1731): checked where the alternate is (after the tint
    // transform, before the attributes), as the space itself is checked.
    (
        "[/Separation /Foo [/CIEBasedABC << /WhitePoint W >>] {dup dup}]",
        "ok",
    ),
    (
        "[/Separation /Foo [/CIEBasedA << /WhitePoint W >>] {}]",
        "ok",
    ),
    (
        "[/Separation /Foo [/CIEBasedABC << /WhitePoint W /RangeABC [1 0 0 1 0 1] >>] 5]",
        "typecheck",
    ),
    (
        "[/Separation 5 [/CIEBasedABC << /WhitePoint W /RangeABC [1 0 0 1 0 1] >>] {}]",
        "typecheck",
    ),
    (
        "[/Separation /Foo [/CIEBasedABC << /WhitePoint W /RangeABC [1 0 0 1 0 1] >>] {}]",
        "rangecheck",
    ),
    ("[/Separation /Foo [/CIEBasedABC << >>] {}]", "undefined"),
    ("[/Separation /Foo [/CIEBasedABC] {}]", "rangecheck"),
    ("[/Separation /Foo /CIEBasedABC {}]", "typecheck"),
    (
        "[/Separation /All [/CIEBasedA << /WhitePoint W >>] {}]",
        "ok",
    ),
    (
        "[/DeviceN [/A /B] [/CIEBasedABC << /WhitePoint W >>] {pop dup dup}]",
        "ok",
    ),
    (
        "[/DeviceN [/A] [/CIEBasedABC << /WhitePoint W /RangeABC [1 0 0 1 0 1] >>] 5]",
        "typecheck",
    ),
    (
        "[/DeviceN [/A] [/CIEBasedABC << /WhitePoint [1 2 1] >>] {} << /Subtype 5 >>]",
        "rangecheck",
    ),
    ("[/Pattern [/CIEBasedABC << /WhitePoint W >>]]", "ok"),
    (
        "[/Pattern [/CIEBasedABC << /WhitePoint [1 2 1] >>]]",
        "rangecheck",
    ),
    ("[/Pattern /CIEBasedABC]", "typecheck"),
    (
        "[/Indexed [/Separation /Foo [/CIEBasedABC << /WhitePoint W >>] {dup dup}] 1 <00ff>]",
        "ok",
    ),
    // A DeviceN space's `/Colorants`: a CIE-based space is checked, and its
    // name alone is a `typecheck`, as for an alternate.
    (
        "[/DeviceN [/A] /DeviceRGB {pop 0 0 0} << /Colorants << /A [/CIEBasedABC << /WhitePoint [1 2 1] >>] >> >>]",
        "rangecheck",
    ),
    (
        "[/DeviceN [/A] /DeviceRGB {pop 0 0 0} << /Colorants << /A [/CIEBasedA << >>] >> >>]",
        "undefined",
    ),
    (
        "[/DeviceN [/A] /DeviceRGB {pop 0 0 0} << /Process << /ColorSpace [/CIEBasedABC << /WhitePoint [1 2 1] >>] /Components [/A] >> >>]",
        "rangecheck",
    ),
    (
        "[/DeviceN [/A] /DeviceRGB {pop 0 0 0} << /Colorants << /A /CIEBasedABC >> >>]",
        "typecheck",
    ),
    (
        "[/DeviceN [/A] /DeviceRGB {pop 0 0 0} << /Colorants << /A [/Separation /A [/CIEBasedABC << /WhitePoint [1 2 1] >>] {dup dup}] >> >>]",
        "rangecheck",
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

// ------------------------------------------- inside other spaces (#1731)

/// The tint transform `pdftops` writes for a spot colour whose alternate is an
/// ICCBased RGB space (its text, from a PDF with `/C1 [0.9 0.2 0.1]`).
const PDFTOPS_TINT: &str = "{ dup 0 lt { pop 0 } { dup 1 gt { pop 1 } if } ifelse \
    0 index 1 exp -0.1 mul 1 add 1 index 1 exp -0.8 mul 1 add 2 index 1 exp -0.9 mul 1 add \
    4 3 roll pop }";

/// A Separation space over Generic RGB, as `pdftops` writes it.
fn spot_over_rgb() -> String {
    format!("[/Separation (Spot) {GENERIC_RGB} {PDFTOPS_TINT}]")
}

/// A CIE-based space whose components run 0..2, each halved by its decode
/// procedure, with the D50 sRGB matrix: a component of 1.5 paints as 0.75
/// linear, so a tint transform's output clamped to 0..1 (0.5 linear) shows.
const RANGE_02: &str = "[/CIEBasedABC << /WhitePoint [0.9642 1 0.8249] /RangeABC [0 2 0 2 0 2] \
    /DecodeABC [{0.5 mul} dup dup] \
    /MatrixABC [0.4361 0.2225 0.0139 0.3851 0.7169 0.0971 0.1431 0.0606 0.7142] >>]";

#[test]
fn cie_spaces_are_taken_inside_other_spaces_and_by_shfill() {
    // gs 10.07.1 takes all four (before #1731 pscat stopped with `undefined`,
    // `undefined`, `undefined` and `typecheck`).
    let w = format!("<< /WhitePoint {W} >>");
    for program in [
        format!("[/Separation /Foo [/CIEBasedABC {w}] {{dup dup}}] setcolorspace 0.5 setcolor"),
        format!("[/DeviceN [/Foo] [/CIEBasedA {w}] {{}}] setcolorspace 0.5 setcolor"),
        format!("[/Pattern [/CIEBasedABC {w}]] setcolorspace"),
        format!(
            "<< /ShadingType 2 /ColorSpace [/CIEBasedA {w}] /Coords [0 0 1 0] \
             /Function << /FunctionType 2 /Domain [0 1] /C0 [0] /C1 [1] /N 1 >> >> shfill"
        ),
    ] {
        run(&format!("{program} 0 0 10 10 rectfill"));
    }
}

/// The calls a CIE-based alternate and a tint transform get (#1731).
fn alternate_order() -> String {
    format!(
        "/nc 0 def /nt 0 def /at -1 def \
         /dp {{ /nc nc 1 add def }} def /tp {{ at 0 lt {{ /at nc def }} if /nt nt 1 add def }} def \
         [/Separation /Foo [/CIEBasedABC << /WhitePoint {W} /DecodeABC [/dp load dup dup] >>] \
         {{ tp dup dup }}] setcolorspace nc at \
         [/Separation /Foo [/CIEBasedABC << /WhitePoint {W} /DecodeABC [/dp load dup dup] >>] \
         {{ dup dup }}] setcolorspace nc \
         /nc 0 def /nt 0 def /at -1 def \
         [/DeviceN [/A /B] [/CIEBasedABC << /WhitePoint {W} /DecodeABC [{{/nc nc 1 add def 1 mul}} dup dup] >>] \
         {{ tp pop pop 0.5 0.5 0.5 }}] setcolorspace nc nt at \
         /nc 0 def \
         [/DeviceN [/A /B] [/CIEBasedA << /WhitePoint {W} /DecodeA {{/nc nc 2 add def}} >>] {{ pop }}] \
         setcolorspace nc \
         /nc 0 def [/Pattern [/CIEBasedABC << /WhitePoint {W} /DecodeABC [{{/nc nc 3 add def}} dup dup] >>]] \
         setcolorspace nc"
    )
}

/// `/All` and `/None` over a CIE-based alternate.
fn all_and_none() -> String {
    format!(
        "/nc 0 def [/Separation /All [/CIEBasedABC << /WhitePoint {W} \
         /DecodeABC [{{/nc nc 1 add def}} {{}} {{}}] >>] {{dup dup}}] setcolorspace nc \
         /nc 0 def [/Separation /None [/CIEBasedABC << /WhitePoint {W} \
         /DecodeABC [{{/nc nc 1 add def pop 0}} {{}} {{}}] >>] {{dup dup}}] setcolorspace nc"
    )
}

/// The calls `shfill` and `makepattern` make of a shading's space.
fn shading_counts() -> String {
    let ramp =
        "/Coords [0 0 100 0] /Function << /FunctionType 2 /Domain [0 1] /C0 [0] /C1 [1] /N 1 >>";
    format!(
        "/nc 0 def /nt 0 def \
         /s1 << /ShadingType 2 /ColorSpace [/CIEBasedA << /WhitePoint {W} /DecodeA {{/nc nc 1 add def}} >>] \
         {ramp} >> def \
         s1 shfill nc s1 shfill nc /DeviceRGB setcolorspace s1 shfill nc currentcolorspace 0 get \
         /nc 0 def \
         /s2 << /ShadingType 2 /ColorSpace [/Separation /Foo [/CIEBasedABC << /WhitePoint {W} \
         /DecodeABC [{{/nc nc 1 add def}} dup dup] >>] {{/nt nt 1 add def dup dup}}] {ramp} >> def \
         s2 shfill nc nt s2 shfill nc nt \
         /nc 0 def << /PatternType 2 /Shading << /ShadingType 2 /ColorSpace [/CIEBasedA << /WhitePoint {W} \
         /DecodeA {{/nc nc 1 add def 0.5 mul}} >>] {ramp} >> >> matrix makepattern pop nc"
    )
}

/// A shading over a CIE-based alternate too big to keep.
fn too_big() -> String {
    format!(
        "/nc 0 def /nt 0 def \
         /big [ 8200 {{ 0 /pop load }} repeat {{ /nc nc 1 add def }} /exec load ] cvx def \
         << /ShadingType 2 /ColorSpace [/Separation /Foo [/CIEBasedA << /WhitePoint {W} /DecodeA /big load >>] \
         {{/nt nt 1 add def}}] /Coords [0 0 100 0] \
         /Function << /FunctionType 2 /Domain [0 1] /C0 [0] /C1 [1] /N 1 >> >> shfill nc nt"
    )
}

/// Readbacks through a CIE-based alternate or base.
fn readbacks() -> String {
    let pd = "<< /PatternType 1 /PaintType 2 /TilingType 1 /BBox [0 0 10 10] /XStep 10 /YStep 10 \
              /PaintProc { 0 0 10 10 rectfill } >> matrix makepattern";
    format!(
        "/c3 [/CIEBasedABC << /WhitePoint {W} >>] def /pd {pd} def \
         [/Separation /Foo c3 {{dup dup}}] setcolorspace 0.5 setcolor \
         currentcolor currentgray currentrgbcolor 3 array astore currentcmykcolor 4 array astore \
         [/DeviceN [/A /B] c3 {{pop dup dup}}] setcolorspace 0.5 0.2 setcolor \
         currentcolor 2 array astore currentrgbcolor 3 array astore \
         [/Pattern c3] setcolorspace 0.2 0.3 2 pd setcolor currentcolor pop 3 array astore \
         currentrgbcolor 3 array astore \
         c3 setcolorspace 0.2 0.3 0.4 pd setpattern currentcolorspace 0 get currentcolor pop 3 array astore"
    )
}

#[test]
fn an_alternate_is_sampled_before_the_tint_transform() {
    // gs 10.07.1: the alternate's procedures first (1536 calls, all done
    // before the tint transform's first call), then the tint transform: a
    // DeviceN one sampled on its grid (36 x 36 points for two inputs and three
    // outputs), a calculator function not at all. A space equal by content to
    // one sampled samples nothing again.
    let out = eval(&alternate_order());
    assert_eq!(
        out,
        [
            "1536", "1536", "1536", "1536", "1296", "1536", "1024", "4608"
        ]
    );
    // `/All` and `/None` sample the alternate too (gs: 512 calls of a space
    // with one procedure), though neither paints through it.
    let out = eval(&all_and_none());
    assert_eq!(out, ["512", "512"]);
}

#[test]
fn a_shading_space_is_sampled_once_and_its_tint_transform_each_time() {
    // gs 10.07.1: a CIE-based shading space is sampled at the first `shfill`
    // and found again after; a Separation space over one samples the
    // alternate once and its tint transform at every `shfill` (512 calls).
    let out = eval(&shading_counts());
    assert_eq!(
        out,
        [
            "512",
            "512",
            "512",
            "/DeviceRGB",
            "1536",
            "512",
            "1536",
            "1024",
            "512"
        ]
    );
}

#[test]
fn an_alternate_too_big_to_keep_is_sampled_once_a_use() {
    // A CIE-based alternate whose procedure is over the cache key's budget is
    // not kept (`cie::KEY_BUDGET`), so `shfill` finds it again only through
    // the space it sampled for this call: its procedure runs 512 times, then
    // the tint transform's 512 points, and `shfill` paints.
    let out = eval(&too_big());
    assert_eq!(out, ["512", "512"]);
}

#[test]
fn a_tint_transform_output_is_clamped_into_the_alternates_range() {
    // gs 10.07.1, 72 dpi: a tint transform giving 1.5 1.5 1.5 in a space whose
    // components run 0..2 paints 225 gray (0.75 linear) in a fill, an image
    // (through the sampled function) and a shading, as the space itself does;
    // clamped to 0..1 it would be 188.
    let tint = "{pop 1.5 1.5 1.5}";
    let sep = format!("[/Separation /Foo {RANGE_02} {tint}]");
    let it = run(&format!(
        "{RANGE_02} setcolorspace 1.5 1.5 1.5 setcolor 0 0 10 10 rectfill \
         {sep} setcolorspace 0.5 setcolor 10 0 10 10 rectfill \
         [/DeviceN [/A] {RANGE_02} {tint}] setcolorspace 0.5 setcolor 20 0 10 10 rectfill \
         {sep} setcolorspace gsave 30 0 translate 10 10 scale << /ImageType 1 /Width 1 /Height 1 \
         /BitsPerComponent 8 /Decode [0 1] /ImageMatrix [1 0 0 1 0 0] /DataSource <80> >> image grestore \
         << /ShadingType 2 /ColorSpace {sep} /Coords [40 0 50 0] \
         /Function << /FunctionType 2 /Domain [0 1] /C0 [0.5] /C1 [0.5] /N 1 >> >> shfill"
    ));
    for x in [5, 15, 25, 35, 45] {
        near(pixel(&it, x, 95), (225, 225, 225), 1, &format!("x = {x}"));
    }
}

#[test]
fn the_readbacks_are_black_through_a_cie_alternate_or_base() {
    // gs 10.07.1: the tint (or components) read back as set; currentgray,
    // currentrgbcolor and currentcmykcolor give black. An uncoloured pattern's
    // components are clamped into the base's ranges; `setpattern` in a
    // CIE-based space makes it the base.
    let out = eval(&readbacks());
    assert_eq!(
        out,
        [
            "0.5",
            "0.0",
            "[0.0 0.0 0.0]",
            "[0.0 0.0 0.0 1.0]",
            "[0.5 0.2]",
            "[0.0 0.0 0.0]",
            "[0.2 0.3 1.0]",
            "[0.0 0.0 0.0]",
            "/Pattern",
            "[0.2 0.3 0.4]",
        ]
    );
}

#[test]
fn a_shading_in_a_cie_space_or_over_one_paints_as_gs_paints_it() {
    // gs 10.07.1, 72 dpi: an axial shading in Generic RGB from 0.2 0.3 0.8 to
    // 0.8 0.7 0.2, and one over the spot colour from tint 0 to 1, at a quarter,
    // half and three quarters of the way.
    let axial = |cs: &str, c0: &str, c1: &str| {
        run(&format!(
            "<< /ShadingType 2 /ColorSpace {cs} /Coords [0 0 100 0] /Function << /FunctionType 2 \
             /Domain [0 1] /C0 [{c0}] /C1 [{c1}] /N 1 >> >> shfill"
        ))
    };
    let it = axial(GENERIC_RGB, "0.2 0.3 0.8", "0.8 0.7 0.2");
    for (x, want) in [
        (25, (106, 123, 179)),
        (50, (146, 146, 145)),
        (75, (180, 168, 104)),
    ] {
        near(pixel(&it, x, 50), want, 3, &format!("Generic RGB at {x}"));
    }
    let it = axial(&spot_over_rgb(), "0", "1");
    for (x, want) in [
        (25, (250, 212, 205)),
        (50, (245, 170, 156)),
        (75, (241, 122, 99)),
    ] {
        near(pixel(&it, x, 50), want, 2, &format!("spot at {x}"));
    }
}

#[test]
fn a_spot_colour_over_an_icc_alternate_paints_as_gs_paints_it() {
    // gs 10.07.1, 72 dpi, of pdftops's text: tint 1 is the alternate's
    // 0.9 0.2 0.1 in Generic RGB, tint 0.5 halfway to white.
    let it = run(&format!(
        "{} setcolorspace 1 setcolor 0 0 10 10 rectfill 0.5 setcolor 10 0 10 10 rectfill",
        spot_over_rgb()
    ));
    near(pixel(&it, 5, 95), (237, 74, 32), 1, "tint 1");
    near(pixel(&it, 15, 95), (246, 171, 158), 1, "tint 0.5");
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

#[test]
fn an_alternate_is_charged_as_the_space_itself_is() {
    // #1731: a CIE-based alternate goes through `setcolorspace`'s charges
    // (#1698). Found again by content, its 16 000-element procedure is
    // compared a step per 64 elements, so a 100-step limit stops a second
    // Separation space over an equal one; a new one's key copy is charged
    // before its procedure (which sets a flag first) is called; and a
    // procedure that runs long is stopped with nothing installed.
    // Mutation-checked: without the charges in `find_cie` the first two fail.
    let build = format!(
        "/mk {{ [/Separation /Foo [/CIEBasedA << /WhitePoint {W} /DecodeLMN [ {{ }} {{ }} \
         [ 16000 {{ 0 }} repeat ] cvx ] >>] {{ }}] }} def /s1 mk def /s2 mk def"
    );
    let mut it = Interp::with_page(100, 100).expect("page");
    it.run_str(&build).expect("built");
    it.run_str("s1 setcolorspace").expect("sampled");
    it.set_limits(Limits::none().with_max_steps(100))
        .expect("no memory limit");
    let before = it.steps_used();
    let err = it
        .run_str("s2 setcolorspace")
        .expect_err("over the step limit");
    assert_eq!(err, PsError::StepsExceeded);
    assert!(it.steps_used() > before);

    let mut it = Interp::with_page(100, 100).expect("page");
    it.run_str(&format!(
        "/flag false def /s [/DeviceN [/A] [/CIEBasedA << /WhitePoint {W} \
         /DecodeA [ /flag true /def cvx 15997 {{ 0 }} repeat ] cvx >>] {{ }}] def"
    ))
    .expect("built");
    it.set_limits(Limits::none().with_max_steps(100))
        .expect("no memory limit");
    assert_eq!(it.run_str("s setcolorspace"), Err(PsError::StepsExceeded));
    it.set_limits(Limits::none()).expect("no memory limit");
    it.run_str("clear flag currentcolorspace 0 get")
        .expect("readback");
    let stack: Vec<String> = it.operand_stack().iter().map(|o| o.repr()).collect();
    assert_eq!(stack, ["false", "/DeviceGray"]);

    let mut it = Interp::with_page(100, 100).expect("page");
    it.set_limits(Limits::none().with_max_steps(20_000))
        .expect("no memory limit");
    let err = it
        .run_str(&format!(
            "<< /ShadingType 2 /ColorSpace [/CIEBasedA << /WhitePoint {W} /DecodeA {{ 1000 {{ }} repeat }} >>] \
             /Coords [0 0 1 0] /Function << /FunctionType 2 /Domain [0 1] /C0 [0] /C1 [1] /N 1 >> >> shfill"
        ))
        .expect_err("over the step limit");
    assert_eq!(err, PsError::StepsExceeded);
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

#[test]
fn ghostscript_counts_and_reads_back_the_same() {
    // The call counts and readbacks of the #1731 tests, each program's stack
    // printed by gs and by pscat.
    if !common::gs_available() {
        return;
    }
    let programs = [
        alternate_order(),
        all_and_none(),
        shading_counts(),
        too_big(),
        readbacks(),
    ];
    let dir = common::scratch_dir("pscat-cie-counts");
    let print = |tool: &str, file: &std::path::Path| {
        let mut cmd = std::process::Command::new(tool);
        if tool == "gs" {
            cmd.args(["-q", "-dNODISPLAY", "-dBATCH", "-dNOSAFER"]);
        } else {
            cmd.arg("--headless");
        }
        let out = cmd
            .arg(file)
            .stdin(std::process::Stdio::null())
            .output_deadline()
            .expect("run");
        String::from_utf8_lossy(&out.stdout).trim().to_string()
    };
    for (i, program) in programs.iter().enumerate() {
        let file = dir.join(format!("p{i}.ps"));
        std::fs::write(&file, format!("{program} count array astore ==\n")).expect("write");
        let theirs = print("gs", &file);
        let ours = print(env!("CARGO_BIN_EXE_pscat"), &file);
        assert_eq!(ours, theirs, "program {i}: {program}");
    }
    let _ = std::fs::remove_dir_all(&dir);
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
        assert_like_gs(what, &program, 100, 10, tol);
    }
}

/// The worst pixel: the difference, where, and pscat's and gs's colours.
type Worst = (u8, u32, u32, [u8; 3], [u8; 3]);

/// The most any channel of pscat's page of `program` (`w` x `h`) is off gs's,
/// with where and the two pixels; and the mean of that per pixel.
fn off_gs(what: &str, program: &str, w: u32, h: u32) -> (Worst, f64) {
    let gs = gs_pixels(&format!("{program} showpage"), w, h);
    let mut it = Interp::with_page(w, h).expect("page");
    it.run_str(program)
        .unwrap_or_else(|e| panic!("{what}: {}", it.error_report(&e)));
    let page = &it.gfx().pixmap;
    let mut worst = (0u8, 0, 0, [0u8; 3], [0u8; 3]);
    let mut total = 0u64;
    for y in 0..h {
        for x in 0..w {
            let p = page.pixel(x, y).expect("pixel");
            let at = ((y * w + x) * 3) as usize;
            let ours = [p.red(), p.green(), p.blue()];
            let theirs = [gs[at], gs[at + 1], gs[at + 2]];
            let d = ours
                .iter()
                .zip(&theirs)
                .map(|(a, b)| a.abs_diff(*b))
                .max()
                .unwrap_or(0);
            total += u64::from(d);
            if d > worst.0 {
                worst = (d, x, y, ours, theirs);
            }
        }
    }
    (worst, total as f64 / f64::from(w * h))
}

/// pscat paints `program` within `tol` levels of gs, everywhere.
fn assert_like_gs(what: &str, program: &str, w: u32, h: u32, tol: u8) {
    let ((d, x, y, ours, theirs), mean) = off_gs(what, program, w, h);
    if std::env::var_os("PSCAT_CIE_MEASURE").is_some() {
        eprintln!(
            "MEASURE {what}: max {d} at ({x}, {y}) pscat {ours:?} gs {theirs:?}, mean {mean:.3}"
        );
    }
    assert!(
        d <= tol,
        "{what}: off by {d} at ({x}, {y}): pscat {ours:?}, gs {theirs:?}"
    );
}

#[test]
fn ghostscript_paints_the_same_inside_other_spaces() {
    // #1731: fills, images, an Indexed space, patterns and each kind of
    // shading, in a Separation or DeviceN space over a CIE-based alternate, a
    // Pattern space over a CIE-based base, or a CIE-based shading space.
    // Fills, images, Indexed entries and patterns agree to a level (2 in the
    // sampled image, as for the space itself). A shading agrees as pscat's
    // shadings in device spaces do (measured: the function-based and mesh
    // cases below in DeviceRGB are 8 and 7 off gs; here 11 and 11), with two
    // levels to spare for CI's older gs. The function-based shading over the
    // 0..2 alternate is 34 off at one edge pixel, as it is over a unit-range
    // `CIEBasedA` space (a DeviceGray alternate there is 14 off: the sRGB
    // curve magnifies the dark end). The colours are inside sRGB: outside it
    // gs's clipping differs (the notes).
    if !common::gs_available() {
        return;
    }
    let ramp: String = (0..64).map(|i| format!("{:02x}", i * 4)).collect();
    let image = |n: usize, data: &str| {
        let decode = vec!["0 1"; n].join(" ");
        format!(
            "gsave 0 0 translate 100 10 scale << /ImageType 1 /Width 64 /Height 1 \
             /BitsPerComponent 8 /Decode [{decode}] /ImageMatrix [64 0 0 1 0 0] \
             /DataSource <{data}> >> image grestore"
        )
    };
    let tints = "[0 0.1 0.2 0.3 0.4 0.5 0.6 0.7 0.8 1] { setcolor x 0 10 10 rectfill /x x 10 add def } forall";
    let spot = spot_over_rgb();
    let gray_sep = format!("[/Separation /G {GRAY_18} {{1 exch sub}}]");
    // A tint transform that is not a calculator function (it calls a
    // procedure by name), so images read it sampled.
    let sampled = format!(
        "/tt {{ dup 0.3 mul exch 1 exch sub }} def [/DeviceN [/A] {} {{ tt 0.5 }}]",
        table_rgb()
    );
    let range = format!("[/Separation /R {RANGE_02} {{2 mul dup dup}}]");
    // The same through a procedure that is not a calculator function (`dict`
    // is not one of its operators), so images and shadings read it sampled,
    // each output kept as a fraction of 0..2.
    let range_sampled = format!("[/Separation /R {RANGE_02} {{2 mul dup dup 0 dict pop}}]");
    let pd = "<< /PatternType 1 /PaintType 2 /TilingType 1 /BBox [0 0 10 10] /XStep 10 /YStep 10 \
              /PaintProc { 0 0 10 10 rectfill } >> matrix makepattern";
    let axial = |cs: &str, c0: &str, c1: &str| {
        format!(
            "<< /ShadingType 2 /ColorSpace {cs} /Coords [0 0 100 0] /Function << /FunctionType 2 \
             /Domain [0 1] /C0 [{c0}] /C1 [{c1}] /N 1 >> >> shfill"
        )
    };
    let cases: Vec<(&str, String, u8)> = vec![
        (
            "spot over Generic RGB, fills",
            format!("/x 0 def {spot} setcolorspace {tints}"),
            1,
        ),
        (
            "spot over gray 1.8, fills",
            format!("/x 0 def {gray_sep} setcolorspace {tints}"),
            1,
        ),
        (
            "spot over Generic RGB, image",
            format!("{spot} setcolorspace {}", image(1, &ramp)),
            1,
        ),
        (
            "sampled DeviceN over a table space, fills",
            format!("/x 0 def {sampled} setcolorspace {tints}"),
            1,
        ),
        (
            "sampled DeviceN over a table space, image",
            format!("{sampled} setcolorspace {}", image(1, &ramp)),
            2,
        ),
        (
            "a 0..2 alternate, image",
            format!("{range} setcolorspace {}", image(1, &ramp)),
            1,
        ),
        (
            "a 0..2 alternate, sampled, image",
            format!("{range_sampled} setcolorspace {}", image(1, &ramp)),
            2,
        ),
        (
            "a 0..2 alternate, sampled, axial",
            axial(&range_sampled, "0", "1"),
            7,
        ),
        (
            "a 0..2 alternate, function-based",
            format!(
                "<< /ShadingType 1 /ColorSpace {range} /Matrix [100 0 0 10 0 0] /Function << /FunctionType 0 \
                 /Domain [0 1 0 1] /Range [0 1] /Size [2 2] /BitsPerSample 8 /DataSource <00 ff ff 00> >> >> shfill"
            ),
            36,
        ),
        (
            "Indexed over the spot",
            format!(
                "[/Indexed {spot} 3 <00 55 aa ff>] setcolorspace 0 1 3 {{ dup setcolor 25 mul 0 25 10 rectfill }} for"
            ),
            1,
        ),
        (
            "uncoloured pattern over Generic RGB",
            format!(
                "/pd {pd} def [/Pattern {GENERIC_RGB}] setcolorspace 0.2 0.4 0.8 pd setcolor 0 0 50 10 rectfill \
                     {GENERIC_RGB} setcolorspace 0.9 0.6 0.1 pd setpattern 50 0 50 10 rectfill"
            ),
            1,
        ),
        (
            "axial in Generic RGB",
            axial(GENERIC_RGB, "0.2 0.3 0.8", "0.8 0.7 0.2"),
            6,
        ),
        ("axial in gray 1.8", axial(GRAY_18, "0", "1"), 3),
        ("axial over the spot", axial(&spot, "0", "1"), 4),
        (
            "axial in a table space",
            axial(&table_rgb(), "0.1 0.9 0.2", "0.9 0.1 0.7"),
            8,
        ),
        (
            "radial in Generic RGB",
            format!(
                "<< /ShadingType 3 /ColorSpace {GENERIC_RGB} /Coords [50 5 0 50 5 50] /Extend [true true] \
                     /Function << /FunctionType 2 /Domain [0 1] /C0 [0.8 0.3 0.2] /C1 [0.2 0.4 0.8] /N 1 >> >> shfill"
            ),
            6,
        ),
        (
            "function-based in Generic RGB",
            format!(
                "<< /ShadingType 1 /ColorSpace {GENERIC_RGB} /Matrix [100 0 0 10 0 0] /Function << /FunctionType 0 \
                     /Domain [0 1 0 1] /Range [0 1 0 1 0 1] /Size [2 2] /BitsPerSample 8 \
                     /DataSource <cc4433 33cc44 4433cc cccc33> >> >> shfill"
            ),
            13,
        ),
        (
            "mesh in Generic RGB",
            format!(
                "<< /ShadingType 4 /ColorSpace {GENERIC_RGB} /BitsPerCoordinate 8 /BitsPerComponent 8 /BitsPerFlag 8 \
                     /Decode [0 100 0 10 0 1 0 1 0 1] /DataSource <00 0000 cc4433 00 ff00 33cc44 00 00ff 4433cc \
                     00 ff00 33cc44 00 ffff cccc33 00 00ff 4433cc> >> shfill"
            ),
            13,
        ),
        (
            "mesh over the spot",
            format!(
                "<< /ShadingType 4 /ColorSpace {spot} /BitsPerCoordinate 8 /BitsPerComponent 8 /BitsPerFlag 8 \
                     /Decode [0 100 0 10 0 1] /DataSource <00 0000 00 00 ff00 ff 00 00ff 80 \
                     00 ff00 ff 00 ffff 40 00 00ff 80> >> shfill"
            ),
            11,
        ),
        (
            "shading pattern in gray 1.8",
            format!(
                "<< /PatternType 2 /Shading {} >> matrix makepattern setpattern 0 0 100 10 rectfill",
                axial(GRAY_18, "1", "0").trim_end_matches(" shfill")
            ),
            5,
        ),
    ];
    for (what, program, tol) in cases {
        assert_like_gs(what, &program, 100, 10, tol);
    }
}

// ------------------------------------------------- pdftops, end to end

/// A matrix/TRC ICC v2 RGB profile (sRGB's D50 primaries, gamma 2.2), made
/// here so the test needs no profile from the system.
fn icc_profile() -> Vec<u8> {
    let s15 = |v: f64| ((v * 65536.0).round() as i32).to_be_bytes();
    let xyz = |x: f64, y: f64, z: f64| {
        let mut t = b"XYZ \0\0\0\0".to_vec();
        for v in [x, y, z] {
            t.extend(s15(v));
        }
        t
    };
    let curv = |g: f64| {
        let mut t = b"curv\0\0\0\0".to_vec();
        t.extend(1u32.to_be_bytes());
        t.extend(((g * 256.0).round() as u16).to_be_bytes());
        t.extend([0, 0]);
        t
    };
    let mut desc = b"desc\0\0\0\0".to_vec();
    desc.extend(9u32.to_be_bytes());
    desc.extend(b"test rgb\0");
    desc.extend([0u8; 4 + 4 + 2 + 1 + 67 + 1]);
    let tags: Vec<(&[u8; 4], Vec<u8>)> = vec![
        (b"desc", desc),
        (b"cprt", b"text\0\0\0\0none\0".to_vec()),
        (b"wtpt", xyz(0.9642, 1.0, 0.8249)),
        (b"rXYZ", xyz(0.4361, 0.2225, 0.0139)),
        (b"gXYZ", xyz(0.3851, 0.7169, 0.0971)),
        (b"bXYZ", xyz(0.1431, 0.0606, 0.7142)),
        (b"rTRC", curv(2.2)),
        (b"gTRC", curv(2.2)),
        (b"bTRC", curv(2.2)),
    ];
    let mut table = (tags.len() as u32).to_be_bytes().to_vec();
    let mut data = Vec::new();
    let start = 128 + 4 + 12 * tags.len();
    for (sig, body) in &tags {
        while !(start + data.len()).is_multiple_of(4) {
            data.push(0);
        }
        table.extend(*sig);
        table.extend(((start + data.len()) as u32).to_be_bytes());
        table.extend((body.len() as u32).to_be_bytes());
        data.extend(body);
    }
    let mut header = ((start + data.len()) as u32).to_be_bytes().to_vec();
    header.extend(b"none");
    header.extend(0x0210_0000u32.to_be_bytes());
    header.extend(b"mntrRGB XYZ ");
    header.extend([0u8; 12]);
    header.extend(b"acsp");
    header.extend([0u8; 24]);
    header.extend([0u8; 4]);
    for v in [0.9642, 1.0, 0.8249] {
        header.extend(s15(v));
    }
    header.resize(128, 0);
    [header, table, data].concat()
}

/// A one-page PDF in that profile: a spot colour over it at tints 1 and 0.5,
/// a fill in it, and an axial shading in it and one over the spot colour. Each
/// shading's function is a step (two constant halves), so `pdftops`, which
/// writes a shading as fills, paints each half as one rectangle.
fn icc_pdf() -> Vec<u8> {
    let icc = icc_profile();
    let step = |a: &str, b: &str| {
        format!(
            "<< /FunctionType 3 /Domain [0 1] /Bounds [0.5] /Encode [0 1 0 1] /Functions \
             [<< /FunctionType 2 /Domain [0 1] /C0 [{a}] /C1 [{a}] /N 1 >> \
             << /FunctionType 2 /Domain [0 1] /C0 [{b}] /C1 [{b}] /N 1 >>] >>"
        )
    };
    let content = "/CS0 cs 1 scn 0 0 100 50 re f /CS0 cs 0.5 scn 100 0 100 50 re f \
                   /CS1 cs 0.2 0.6 0.9 scn 0 50 100 50 re f \
                   q 0 100 200 50 re W n /Sh0 sh Q q 0 150 200 50 re W n /Sh1 sh Q";
    let spot = "[/Separation /Spot [/ICCBased 1 0 R] \
                << /FunctionType 2 /Domain [0 1] /C0 [1 1 1] /C1 [0.9 0.2 0.1] /N 1 >>]";
    let mut objects: Vec<Vec<u8>> = Vec::new();
    let mut profile = format!("<< /N 3 /Length {} >>\nstream\n", icc.len()).into_bytes();
    profile.extend(&icc);
    profile.extend(b"\nendstream");
    objects.push(profile);
    objects.push(
        format!(
            "<< /ShadingType 2 /ColorSpace [/ICCBased 1 0 R] /Coords [0 0 200 0] /Function {} >>",
            step("0.1 0.3 0.9", "0.9 0.7 0.2")
        )
        .into_bytes(),
    );
    objects.push(
        format!(
            "<< /ShadingType 2 /ColorSpace {spot} /Coords [0 0 200 0] /Function {} >>",
            step("0.3", "0.8")
        )
        .into_bytes(),
    );
    objects.push(
        format!(
            "<< /Length {} >>\nstream\n{content}\nendstream",
            content.len()
        )
        .into_bytes(),
    );
    objects.push(
        format!(
            "<< /Type /Page /Parent 6 0 R /MediaBox [0 0 200 200] /Contents 4 0 R /Resources \
             << /ColorSpace << /CS0 {spot} /CS1 [/ICCBased 1 0 R] >> /Shading << /Sh0 2 0 R /Sh1 3 0 R >> >> >>"
        )
        .into_bytes(),
    );
    objects.push(b"<< /Type /Pages /Kids [5 0 R] /Count 1 >>".to_vec());
    objects.push(b"<< /Type /Catalog /Pages 6 0 R >>".to_vec());
    let mut pdf = b"%PDF-1.4\n".to_vec();
    let mut offsets = Vec::new();
    for (i, o) in objects.iter().enumerate() {
        offsets.push(pdf.len());
        pdf.extend(format!("{} 0 obj\n", i + 1).into_bytes());
        pdf.extend(o);
        pdf.extend(b"\nendobj\n");
    }
    let xref = pdf.len();
    pdf.extend(format!("xref\n0 {}\n0000000000 65535 f \n", objects.len() + 1).into_bytes());
    for o in offsets {
        pdf.extend(format!("{o:010} 00000 n \n").into_bytes());
    }
    pdf.extend(
        format!(
            "trailer\n<< /Size {} /Root 7 0 R >>\nstartxref\n{xref}\n%%EOF\n",
            objects.len() + 1
        )
        .into_bytes(),
    );
    pdf
}

#[test]
fn a_pdftops_file_with_a_spot_colour_over_an_icc_alternate_paints_as_gs_paints_it() {
    // poppler's `pdftops -level3` of a PDF with an ICCBased profile, a spot
    // colour over it and shadings in both (written as fills, `pdftops` writes
    // no `shfill` for these): before #1731 pscat stopped at the spot colour's
    // `setcolorspace`. Each region's middle agrees with gs to a level.
    let have_pdftops = std::process::Command::new("pdftops")
        .arg("-v")
        .stdin(std::process::Stdio::null())
        .output()
        .is_ok_and(|o| o.status.success());
    if !common::gs_available() || !have_pdftops {
        return;
    }
    let dir = common::scratch_dir("pscat-cie-pdftops");
    let (pdf, ps) = (dir.join("t.pdf"), dir.join("t.ps"));
    std::fs::write(&pdf, icc_pdf()).expect("write");
    let status = std::process::Command::new("pdftops")
        .arg("-level3")
        .args([&pdf, &ps])
        .stdin(std::process::Stdio::null())
        .status_deadline()
        .expect("run pdftops");
    assert!(status.success(), "pdftops");
    let text = std::fs::read_to_string(&ps).expect("pdftops output");
    let _ = std::fs::remove_dir_all(&dir);
    // Another poppler may write the ICC colour another way: then there is
    // nothing here to test.
    if !(text.contains("/CIEBasedABC") && text.contains("/Separation")) {
        eprintln!("pdftops wrote no CIEBasedABC alternate: skipped");
        return;
    }
    // The prolog's CMaps call `usefont`, which pscat does not have yet (#1680);
    // its argument is the default.
    let program: String = text
        .lines()
        .filter(|l| l.trim() != "0 usefont")
        .map(|l| format!("{l}\n"))
        .collect();
    let gs = gs_pixels(&program, 200, 200);
    let mut it = Interp::with_page(200, 200).expect("page");
    it.run_str(&program)
        .unwrap_or_else(|e| panic!("{}", it.error_report(&e)));
    for (x, y, what) in [
        (50, 175, "tint 1"),
        (150, 175, "tint 0.5"),
        (50, 125, "an ICC fill"),
        (50, 75, "the ICC shading's first half"),
        (150, 75, "its second half"),
        (50, 25, "the spot shading's first half"),
        (150, 25, "its second half"),
    ] {
        let at = ((y * 200 + x) * 3) as usize;
        near(pixel(&it, x, y), (gs[at], gs[at + 1], gs[at + 2]), 1, what);
    }
}
