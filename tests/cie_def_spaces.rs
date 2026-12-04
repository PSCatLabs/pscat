//! `CIEBasedDEF` and `CIEBasedDEFG` (#1274), on the `CIEBasedABC` machinery of
//! #1698 and #1731. Expectations are Ghostscript 10.07.1's (`-dNODISPLAY`, and
//! `ppmraw` at 72 dpi for pixels), pinned by hand in the comments and
//! re-checked against a real gs by the `ghostscript_*` tests when gs is
//! installed; `notes/1274-cie-def-defg.md` lists where pscat differs on
//! purpose.

// The tables the tests write are reference data, not pixels: the platform
// libm is fine here (production math goes through src/fmath.rs, #738).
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

const W: &str = "[0.9642 1 0.8249]";

/// Linear sRGB at D50, as `MatrixABC`.
const M: &str = "[0.4361 0.2225 0.0139 0.3851 0.7169 0.0971 0.1431 0.0606 0.7142]";

/// A 2x2x2 table that is all zeros: the smallest `CIEBasedDEF` table.
const T3: &str = "[2 2 2 [<000000000000000000000000> <000000000000000000000000>]]";

/// The 2x2x2x2 `CIEBasedDEFG` form of [`T3`].
const T4: &str = "[2 2 2 2 [[<000000000000000000000000> <000000000000000000000000>] \
    [<000000000000000000000000> <000000000000000000000000>]]]";

/// The table of the pinned swatches: 3x3x3, nothing separable.
const PIN_TABLE: &str = "[3 3 3 [ <000000 0000ff 00ff00 0080ff ff0000 ff00ff ffff00 ffffff 808080> \
    <202020 2020ff 20ff20 20a0ff ff2020 ff20ff ffff20 ffffff a0a0a0> \
    <404040 4040ff 40ff40 40c0ff ff4040 ff40ff ffff40 ffffff c0c0c0> ]]";

fn pin_def() -> String {
    format!(
        "[/CIEBasedDEF << /WhitePoint {W} /Table {PIN_TABLE} /MatrixABC {M} \
         /DecodeABC [{{2.2 exp}} bind dup dup] /RangeDEF [0 1 0 2 0 1] \
         /DecodeDEF [{{}} {{0.5 mul}} {{dup mul}}] >>]"
    )
}

fn pin_defg() -> String {
    format!(
        "[/CIEBasedDEFG << /WhitePoint {W} /Table [2 2 2 2 [[<000000 0000ff 00ff00 00ffff> \
         <ff0000 ff00ff ffff00 ffffff>] [<101010 1010ff 10ff10 10ffff> <ff1010 ff10ff ffff10 808080>]]] \
         /MatrixABC {M} /DecodeABC [{{2.2 exp}} bind dup dup] >>]"
    )
}

/// A smooth table (3-D or 4-D, `dims` nodes along each axis) of three
/// outputs, nothing separable, as PostScript.
fn smooth_table(dims: &[usize]) -> String {
    let ent = |idx: &[usize]| -> String {
        let x: Vec<f64> = idx
            .iter()
            .zip(dims)
            .map(|(&i, &d)| i as f64 / (d - 1) as f64)
            .collect();
        let mut a = (x[0] * x[1] + x[2]) / 2.0;
        let mut b = 0.5 + 0.5 * (3.0 * x[0] + 2.0 * x[2] * x[1]).sin();
        let mut c = x[0] * x[0] * (1.0 - x[1]) + 0.3 * x[2] * x[1];
        if dims.len() == 4 {
            a *= 1.0 - 0.5 * x[3];
            b *= 1.0 - 0.7 * x[3];
            c = (c + 0.4 * x[3]).min(1.0);
        }
        [a, b, c]
            .iter()
            .map(|v| format!("{:02x}", (255.0 * v.clamp(0.0, 1.0)) as u8))
            .collect()
    };
    let n = dims.len();
    let string = |pre: &[usize]| -> String {
        let mut s = String::from("<");
        for i in 0..dims[n - 2] {
            for j in 0..dims[n - 1] {
                let mut idx = pre.to_vec();
                idx.extend([i, j]);
                s.push_str(&ent(&idx));
            }
        }
        s.push('>');
        s
    };
    let head: Vec<String> = dims.iter().map(usize::to_string).collect();
    let body: Vec<String> = if n == 3 {
        (0..dims[0]).map(|h| string(&[h])).collect()
    } else {
        (0..dims[0])
            .map(|h| {
                let inner: Vec<String> = (0..dims[1]).map(|i| string(&[h, i])).collect();
                format!("[{}]", inner.join(" "))
            })
            .collect()
    };
    format!("[{} [{}]]", head.join(" "), body.join(" "))
}

fn pixel(it: &Interp, x: u32, y: u32) -> (u8, u8, u8) {
    let p = it.gfx().pixmap.pixel(x, y).expect("pixel");
    (p.red(), p.green(), p.blue())
}

// ----------------------------------------------------------------- sampling

#[test]
fn procedures_are_sampled_in_gss_order() {
    // gs: DecodeDEF before DecodeLMN before DecodeABC, each backwards
    // (F E D N M L C B A), 512 calls apiece; DEFG starts with G. The inputs
    // run over RangeDEF(G).
    let seq = eval(&format!(
        "/log 5120 array def /i 0 def /rec {{ log i 3 -1 roll put /i i 1 add def }} def \
         [/CIEBasedDEF << /WhitePoint {W} /Table {T3} \
         /DecodeDEF [{{(D) rec}} {{(E) rec}} {{(F) rec}}] \
         /DecodeABC [{{(A) rec}} {{(B) rec}} {{(C) rec}}] \
         /DecodeLMN [{{(L) rec}} {{(M) rec}} {{(N) rec}}] >>] setcolorspace \
         [0 512 1024 1536 2048 2560 3072 3584 4096] {{ log exch get }} forall i"
    ));
    assert_eq!(
        seq,
        [
            "(F)", "(E)", "(D)", "(N)", "(M)", "(L)", "(C)", "(B)", "(A)", "4608"
        ]
    );
    let seq = eval(&format!(
        "/log 5120 array def /i 0 def /rec {{ log i 3 -1 roll put /i i 1 add def }} def \
         /v 5120 array def /rv {{ dup v i 3 -1 roll put }} def \
         [/CIEBasedDEFG << /WhitePoint {W} /Table {T4} /RangeDEFG [0 2 -1 1 0 1 0 4] \
         /DecodeDEFG [{{rv (D) rec}} {{rv (E) rec}} {{rv (F) rec}} {{rv (G) rec}}] \
         /DecodeABC [{{(A) rec}} {{(B) rec}} {{(C) rec}}] \
         /DecodeLMN [{{(L) rec}} {{(M) rec}} {{(N) rec}}] >>] setcolorspace \
         [0 512 1024 1536 2048 4608] {{ log exch get }} forall i \
         v 1 get v 511 get v 1537 get"
    ));
    // gs prints 4/511 as 0.00782778859 and 2/511 as 0.0039138943.
    assert_eq!(
        seq,
        [
            "(G)",
            "(F)",
            "(E)",
            "(D)",
            "(N)",
            "(A)",
            "5120",
            "0.007827788591384888",
            "4.0",
            "0.003913894295692444"
        ]
    );
}

#[test]
fn a_space_is_found_again_by_content_table_and_all() {
    // gs 10.07.1: 1536, then nothing for an equal space (a new array, new
    // strings), 1536 more when a table byte differs, and again when a kept
    // table's string is changed in place and the space set after another.
    let out = eval(&format!(
        "/n 0 def /c {{ /n n 1 add def }} def /S8 <010000 000000 000000 000000> def \
         /mk {{ [/CIEBasedDEF << /WhitePoint {W} /Table [2 2 2 [S8 S8]] /DecodeDEF [{{c}} {{c}} {{c}}] >>] }} def \
         mk setcolorspace n /DeviceRGB setcolorspace mk setcolorspace n \
         /t2 [2 2 2 [S8 <010000 000000 000000 000001>]] def /DeviceRGB setcolorspace \
         [/CIEBasedDEF << /WhitePoint {W} /Table t2 /DecodeDEF [{{c}} {{c}} {{c}}] >>] setcolorspace n \
         /DeviceRGB setcolorspace t2 3 get 1 get 11 5 put \
         [/CIEBasedDEF << /WhitePoint {W} /Table t2 /DecodeDEF [{{c}} {{c}} {{c}}] >>] setcolorspace n \
         /DeviceRGB setcolorspace mk setcolorspace n"
    ));
    assert_eq!(out, ["1536", "1536", "3072", "4608", "4608"]);
}

#[test]
fn inside_other_spaces_the_counts_are_gss() {
    // gs 10.07.1: a shading space is sampled once over three `shfill`s; a
    // DeviceN alternate before the tint transform (1536 + 36 x 36); an
    // Indexed base and a Pattern base once each.
    let out = eval(&format!(
        "/n 0 def /c {{ /n n 1 add def }} def \
         /sh << /ShadingType 2 /ColorSpace [/CIEBasedDEF << /WhitePoint {W} /Table {T3} \
         /DecodeDEF [{{c pop 0.1}} {{c}} {{c}}] /RangeHIJ [0 1 0 1 0 0.5] >>] /Coords [0 0 10 0] \
         /Function << /FunctionType 2 /Domain [0 1] /C0 [0 0 0] /C1 [1 1 1] /N 1 >> >> def \
         sh shfill n sh shfill n sh shfill n /n 0 def \
         [/DeviceN [/a /b] [/CIEBasedDEF << /WhitePoint {W} /Table {T3} /DecodeDEF [{{c}} {{c}} {{c}}] \
         /RangeDEF [0 1 0 1 0 2] >>] {{c pop dup dup}}] setcolorspace n /n 0 def \
         [/Indexed [/CIEBasedDEFG << /WhitePoint {W} /Table {T4} /DecodeDEFG [{{c}} {{c}} {{c}} {{c pop 0}}] \
         /RangeDEFG [0 1 0 2 0 1 0 1] >>] 1 <0102030405060708>] setcolorspace n /n 0 def \
         [/Pattern [/CIEBasedDEF << /WhitePoint {W} /Table {T3} /DecodeDEF [{{c}} {{c}} {{c}}] >>]] \
         setcolorspace n"
    ));
    assert_eq!(out, ["1536", "1536", "1536", "2832", "2048", "1536"]);
}

// ---------------------------------------------------------------- readbacks

#[test]
fn colours_read_back_clamped_and_the_device_readbacks_are_black() {
    // gs 10.07.1: the initial colour is 0 clamped into each range; `setcolor`
    // clamps; `currentgray`, `currentrgbcolor` and `currentcmykcolor` give
    // black whatever the colour.
    let out = eval(&format!(
        "[/CIEBasedDEF << /WhitePoint {W} /RangeDEF [0.2 1 -1 -0.5 0 2] /Table {T3} >>] setcolorspace \
         currentcolor 5 -5 1.5 setcolor currentcolor currentgray currentrgbcolor currentcmykcolor"
    ));
    assert_eq!(
        out,
        [
            "0.2", "-0.5", "0.0", "1.0", "-1.0", "1.5", "0.0", "0.0", "0.0", "0.0", "0.0", "0.0",
            "0.0", "1.0"
        ]
    );
    let out = eval(&format!(
        "[/CIEBasedDEFG << /WhitePoint {W} /RangeDEFG [0.2 1 -1 -0.5 0 2 3 4] /Table {T4} >>] \
         setcolorspace currentcolor 9 9 9 9 setcolor currentcolor currentcolorspace 0 get"
    ));
    assert_eq!(
        out,
        [
            "0.2",
            "-0.5",
            "0.0",
            "3.0",
            "1.0",
            "-0.5",
            "2.0",
            "4.0",
            "/CIEBasedDEFG"
        ]
    );
    // `setcolor` takes four numbers, checked before any is taken (gs).
    let mut it = Interp::with_page(10, 10).expect("page");
    it.run_str(&format!(
        "[/CIEBasedDEFG << /WhitePoint {W} /Table {T4} >>] setcolorspace"
    ))
    .expect("set");
    assert_eq!(it.run_str("1 2 3 setcolor"), Err(PsError::StackUnderflow));
    assert_eq!(
        it.run_str("clear 1 2 (a) 3 setcolor"),
        Err(PsError::Typecheck)
    );
    assert_eq!(it.operand_stack().len(), 4);
}

// ----------------------------------------------------------------- checking

/// `setcolorspace` errors, gs 10.07.1's (`T4` is a valid DEFG table, `S8` a
/// 12-byte string, `W` a white point). Pairs of a `typecheck` and a
/// `rangecheck` (or `limitcheck`) pin the order; the first stage is gs's
/// `validate`, the second its reading of each parameter
/// (`notes/1274-cie-def-defg.md`).
const CHECKS: &[(&str, &str)] = &[
    ("/CIEBasedDEF", "typecheck"),
    ("/CIEBasedDEFG", "typecheck"),
    ("[/CIEBasedDEF]", "rangecheck"),
    ("[/CIEBasedDEF 5]", "typecheck"),
    ("[/CIEBasedDEF << /Table T3 >>]", "undefined"),
    (
        "[/CIEBasedDEF << /WhitePoint W /Table T3 >> 1]",
        "rangecheck",
    ),
    // The Table: required (a rangecheck), then its form.
    ("[/CIEBasedDEF << /WhitePoint W >>]", "rangecheck"),
    ("[/CIEBasedDEF << /WhitePoint W /Table 5 >>]", "typecheck"),
    (
        "[/CIEBasedDEF << /WhitePoint W /Table null >>]",
        "typecheck",
    ),
    (
        "[/CIEBasedDEF << /WhitePoint W /Table [2 2 [S8 S8]] >>]",
        "rangecheck",
    ),
    (
        "[/CIEBasedDEF << /WhitePoint W /Table [2 (a) 2 [S8 S8]] >>]",
        "typecheck",
    ),
    (
        "[/CIEBasedDEF << /WhitePoint W /Table [1 2 2 [S8]] >>]",
        "rangecheck",
    ),
    (
        "[/CIEBasedDEF << /WhitePoint W /Table [2 2 21845 [S8 S8]] >>]",
        "limitcheck",
    ),
    (
        "[/CIEBasedDEF << /WhitePoint W /Table [2 2 2 5] >>]",
        "typecheck",
    ),
    (
        "[/CIEBasedDEF << /WhitePoint W /Table [2 2 2 [S8]] >>]",
        "rangecheck",
    ),
    (
        "[/CIEBasedDEF << /WhitePoint W /Table [2 2 2 [S8 5]] >>]",
        "typecheck",
    ),
    (
        "[/CIEBasedDEF << /WhitePoint W /Table [2 2 2 [S8 <00>]] >>]",
        "rangecheck",
    ),
    (
        "[/CIEBasedDEF << /WhitePoint W /Table [2 2 2 [<00> 5]] >>]",
        "rangecheck",
    ),
    // A real dimension passes the first stage and fails the second.
    (
        "[/CIEBasedDEF << /WhitePoint W /Table [2.0 2 2 [S8 S8]] >>]",
        "typecheck",
    ),
    (
        "[/CIEBasedDEF << /WhitePoint W /Table [2 1.5 4 [18 string 18 string]] >>]",
        "typecheck",
    ),
    (
        "[/CIEBasedDEF << /WhitePoint W /Table [2.5 2 2 [S8 S8]] >>]",
        "rangecheck",
    ),
    (
        "[/CIEBasedDEF << /WhitePoint W /Table [2.0 2 2 [S8]] >>]",
        "rangecheck",
    ),
    (
        "[/CIEBasedDEF << /WhitePoint W /BlackPoint [-1 0 0] /Table [2.0 2 2 [S8 S8]] >>]",
        "rangecheck",
    ),
    (
        "[/CIEBasedDEF << /WhitePoint W /RangeHIJ [1 0 0 1 0 1] /Table [2.0 2 2 [S8 S8]] >>]",
        "rangecheck",
    ),
    (
        "[/CIEBasedDEF << /WhitePoint W /RangeHIJ 5 /Table [1 2 2 [S8]] >>]",
        "rangecheck",
    ),
    // BlackPoint's form in the first stage, its values in the second.
    (
        "[/CIEBasedDEF << /WhitePoint W /BlackPoint 5 /Table [2 2 [S8 S8]] >>]",
        "typecheck",
    ),
    (
        "[/CIEBasedDEF << /WhitePoint W /BlackPoint [-1 0 0] /Table 5 >>]",
        "typecheck",
    ),
    (
        "[/CIEBasedDEF << /WhitePoint W /BlackPoint [-1 0 0] /RangeDEF 5 /Table T3 >>]",
        "typecheck",
    ),
    (
        "[/CIEBasedDEF << /WhitePoint W /BlackPoint [-1 0 0] /RangeHIJ null /Table T3 >>]",
        "rangecheck",
    ),
    (
        "[/CIEBasedDEF << /WhitePoint [0 1 1] /RangeDEF 5 /Table T3 >>]",
        "typecheck",
    ),
    (
        "[/CIEBasedDEF << /WhitePoint [0 1 1] /Table [2.0 2 2 [S8 S8]] >>]",
        "rangecheck",
    ),
    (
        "[/CIEBasedDEF << /WhitePoint [1 0.9 1] /RangeDEF 5 /Table T3 >>]",
        "rangecheck",
    ),
    // The DEF keys.
    (
        "[/CIEBasedDEF << /WhitePoint W /RangeDEF [1 0 0 1 0 1] /Table T3 >>]",
        "rangecheck",
    ),
    (
        "[/CIEBasedDEF << /WhitePoint W /RangeDEF null /Table T3 >>]",
        "typecheck",
    ),
    (
        "[/CIEBasedDEF << /WhitePoint W /DecodeDEF [1 2 3] /Table T3 >>]",
        "typecheck",
    ),
    (
        "[/CIEBasedDEF << /WhitePoint W /DecodeDEF null /Table T3 >>]",
        "typecheck",
    ),
    (
        "[/CIEBasedDEF << /WhitePoint W /RangeHIJ [0 1 0 1] /Table T3 >>]",
        "rangecheck",
    ),
    (
        "[/CIEBasedDEF << /WhitePoint W /RangeABC [1 0 0 1 0 1] /RangeDEF 5 /Table T3 >>]",
        "rangecheck",
    ),
    // Packed arrays where gs wants plain ones: the second stage.
    (
        "[/CIEBasedDEF << /WhitePoint W /Table [2 2 2 [S8 S8]] aload pop 4 packedarray >>]",
        "typecheck",
    ),
    (
        "[/CIEBasedDEF << /WhitePoint W /Table [2 2 2 S8 S8 2 packedarray] >>]",
        "typecheck",
    ),
    (
        "[/CIEBasedDEF << /WhitePoint W /BlackPoint [-1 0 0] /Table [2 2 2 S8 S8 2 packedarray] >>]",
        "rangecheck",
    ),
    // A `noaccess` string: the second stage.
    (
        "[/CIEBasedDEF << /WhitePoint W /Table [2 2 2 [S8 S8 noaccess]] >>]",
        "invalidaccess",
    ),
    (
        "[/CIEBasedDEF << /WhitePoint W /Table [2 2 2 [S8 noaccess 5]] >>]",
        "typecheck",
    ),
    (
        "[/CIEBasedDEF << /WhitePoint W /BlackPoint [-1 0 0] /Table [2 2 2 [S8 S8 noaccess]] >>]",
        "rangecheck",
    ),
    // DEFG: integer dimensions in the first stage.
    (
        "[/CIEBasedDEFG << /WhitePoint W /Table [2 2 2.0 2 [[S8 S8] [S8 S8]]] >>]",
        "typecheck",
    ),
    (
        "[/CIEBasedDEFG << /WhitePoint W /Table [2.0 2 2 2 [[S8 S8]]] >>]",
        "typecheck",
    ),
    (
        "[/CIEBasedDEFG << /WhitePoint W /Table [2 2 2 30000 [[S8 S8] [S8 S8]]] >>]",
        "rangecheck",
    ),
    (
        "[/CIEBasedDEFG << /WhitePoint W /Table [2 2 2 2 [5]] >>]",
        "rangecheck",
    ),
    (
        "[/CIEBasedDEFG << /WhitePoint W /Table [2 2 2 2 [[S8 S8] 5]] >>]",
        "typecheck",
    ),
    (
        "[/CIEBasedDEFG << /WhitePoint W /Table [2 2 2 2 [[S8 S8] [5]]] >>]",
        "rangecheck",
    ),
    (
        "[/CIEBasedDEFG << /WhitePoint W /Table [2 2 2 2 [[S8 <00>] 5]] >>]",
        "typecheck",
    ),
    // gs looks only at element i of the i-th array in its first stage.
    (
        "[/CIEBasedDEFG << /WhitePoint W /BlackPoint [-1 0 0] /Table [2 2 2 2 [[S8 5] [S8 S8]]] >>]",
        "rangecheck",
    ),
    (
        "[/CIEBasedDEFG << /WhitePoint W /RangeHIJK 5 /Table [2 2 2 2 [[S8 5] [S8 S8]]] >>]",
        "typecheck",
    ),
    (
        "[/CIEBasedDEFG << /WhitePoint W /RangeHIJK 5 /Table [2 2 2 2 [[S8 <00>] [S8 S8]]] >>]",
        "typecheck",
    ),
    (
        "[/CIEBasedDEFG << /WhitePoint W /BlackPoint [-1 0 0] /Table [2 2 2 2 [[S8] [S8 S8]]] >>]",
        "rangecheck",
    ),
    (
        "[/CIEBasedDEFG << /WhitePoint W /RangeDEFG null /Table T4 >>]",
        "typecheck",
    ),
    (
        "[/CIEBasedDEFG << /WhitePoint W /BlackPoint [-1 0 0] /RangeDEFG null /Table T4 >>]",
        "rangecheck",
    ),
    (
        "[/CIEBasedDEFG << /WhitePoint W /Table [2 2 2 2 [[S8 S8] [S8 S8]]] aload pop 5 packedarray >>]",
        "typecheck",
    ),
    // Every family: a number past +-10000 is a limitcheck (first stage).
    (
        "[/CIEBasedABC << /WhitePoint W /MatrixABC [20000 0 0 0 1 0 0 0 1] >>]",
        "limitcheck",
    ),
    (
        "[/CIEBasedABC << /WhitePoint W /MatrixABC [20000 0 0 0 1 0 0 0 1] /RangeLMN 5 >>]",
        "limitcheck",
    ),
    (
        "[/CIEBasedA << /WhitePoint W /RangeA [-20000 1] >>]",
        "limitcheck",
    ),
    ("[/CIEBasedABC << /WhitePoint [20000 1 1] >>]", "limitcheck"),
    // Null values: skipped by the first stage, a typecheck in the second.
    (
        "[/CIEBasedABC << /WhitePoint [0 1 1] /BlackPoint null >>]",
        "typecheck",
    ),
    (
        "[/CIEBasedABC << /WhitePoint [0 1 1] /DecodeLMN null >>]",
        "rangecheck",
    ),
    (
        "[/CIEBasedABC << /WhitePoint [0 1 1] /RangeABC null >>]",
        "typecheck",
    ),
    (
        "[/CIEBasedA << /WhitePoint [0 1 1] /DecodeA null >>]",
        "rangecheck",
    ),
    (
        "[/CIEBasedA << /WhitePoint [0 1 1] /RangeA null >>]",
        "typecheck",
    ),
    ("[/CIEBasedABC << /WhitePoint null >>]", "undefined"),
    // The names alone inside other spaces.
    ("[/Pattern /CIEBasedDEF]", "typecheck"),
    ("[/Separation /A /CIEBasedDEFG {}]", "typecheck"),
    // Valid spaces last: gs skips its second stage for a space whose hash
    // matches a profile it made before, and its hash takes a null value for
    // an absent key, so after these a null `DecodeDEF` would pass in gs.
    ("[/CIEBasedDEF << /WhitePoint W /Table T3 >>]", "ok"),
    ("[/CIEBasedDEFG << /WhitePoint W /Table T4 >>]", "ok"),
    (
        "[/CIEBasedDEF << /WhitePoint W /Table [2 2 2 [S8 S8]] cvx >>]",
        "ok",
    ),
    (
        "[/CIEBasedABC << /WhitePoint W /MatrixABC [10000 0 0 0 1 0 0 0 1] >>]",
        "ok",
    ),
];

/// The PostScript the checks run in: `W`, the tables, and a `T` that prints
/// each verdict.
const CHECK_PRELUDE: &str = "/W [0.9642 1 0.8249] def /S8 <000000000000000000000000> def \
    /T3 [2 2 2 [S8 S8]] def /T4 [2 2 2 2 [[S8 S8] [S8 S8]]] def \
    /T { mark exch stopped { $error /errorname get 32 string cvs } { (ok) } ifelse \
    print () = cleartomark } def";

#[test]
fn setcolorspace_checks_the_dictionary_as_gs_does() {
    for (program, want) in CHECKS {
        let mut it = Interp::with_page(10, 10).expect("page");
        it.run_str(CHECK_PRELUDE).expect("prelude");
        let got = match it.run_str(&format!("{program} setcolorspace")) {
            Ok(()) => "ok".to_string(),
            Err(e) => e.name().to_string(),
        };
        assert_eq!(got, *want, "{program}");
    }
}

#[test]
fn a_correct_defg_table_with_more_rows_than_columns_is_taken() {
    // gs 10.07.1 rangechecks `[3 2 2 2 ...]`: its first stage reads element
    // `i` of the `i`th array, past the end of a 2-element one. The table is
    // correct; pscat takes it (a deviation, in the notes).
    eval(&format!(
        "/S8 <000000000000000000000000> def /A [S8 S8] def \
         [/CIEBasedDEFG << /WhitePoint {W} /Table [3 2 2 2 [A A A]] >>] setcolorspace"
    ));
}

/// The pairwise programs of one family: for each two keys, one given a
/// value of one kind of error and the other another, so gs's order shows
/// in which error wins. Each line prints its verdict.
fn pairwise_program(family: &str) -> (String, usize) {
    let s8 = "<000000000000000000000000>";
    let a = format!("[{s8} {s8}]");
    let arr = |key: &str, n: usize, procs: bool| -> Vec<(String, String)> {
        let good = if procs { "{}" } else { "0" };
        let bad_elem = if procs { "1" } else { "(a)" };
        vec![
            (format!("{key}-t"), "5".to_string()),
            (
                format!("{key}-l"),
                format!("[{}]", vec![good; n - 1].join(" ")),
            ),
            (
                format!("{key}-e"),
                format!("[{bad_elem} {}]", vec![good; n - 1].join(" ")),
            ),
            (format!("{key}-n"), "null".to_string()),
        ]
    };
    let rng = |key: &str, n: usize| {
        let mut k = arr(key, n, false);
        k.push((
            format!("{key}-r"),
            format!("[1 0 {}]", vec!["0 1"; n / 2 - 1].join(" ")),
        ));
        k
    };
    let mut kinds: Vec<(String, String)> = [
        ("WhitePoint-t", "5"),
        ("WhitePoint-l", "[1 1]"),
        ("WhitePoint-r", "[1 0.9 1]"),
        ("WhitePoint-z", "[0 1 1]"),
        ("WhitePoint-big", "[1 1 20000]"),
        ("BlackPoint-t", "5"),
        ("BlackPoint-e", "[(a) 0 0]"),
        ("BlackPoint-r", "[-1 0 0]"),
        ("BlackPoint-n", "null"),
    ]
    .iter()
    .map(|(k, v)| (k.to_string(), v.to_string()))
    .collect();
    kinds.extend(rng("RangeABC", 6));
    kinds.extend(arr("DecodeABC", 3, true));
    kinds.extend(arr("MatrixABC", 9, false));
    kinds.push((
        "DecodeABC-p".into(),
        "[{} {} {}] aload pop 3 packedarray".into(),
    ));
    kinds.extend(rng("RangeLMN", 6));
    kinds.extend(arr("DecodeLMN", 3, true));
    let good;
    if family == "DEF" {
        kinds.extend(rng("RangeDEF", 6));
        kinds.extend(arr("DecodeDEF", 3, true));
        kinds.extend(rng("RangeHIJ", 6));
        good = format!("[2 2 2 {a}]");
        for (k, v) in [
            ("Table-t", "5".to_string()),
            ("Table-l", format!("[2 2 {a}]")),
            ("Table-de", format!("[2 (a) 2 {a}]")),
            ("Table-d1", format!("[1 2 2 [{s8}]]")),
            ("Table-dr", format!("[2 2.0 2 {a}]")),
            ("Table-dbig", format!("[2 2 70000 {a}]")),
            ("Table-at", "[2 2 2 5]".to_string()),
            ("Table-al", format!("[2 2 2 [{s8}]]")),
            ("Table-st", format!("[2 2 2 [{s8} 5]]")),
            ("Table-sl", format!("[2 2 2 [{s8} <00>]]")),
            ("Table-p", format!("[2 2 2 {a}] aload pop 4 packedarray")),
            ("Table-sp", format!("[2 2 2 {s8} {s8} 2 packedarray]")),
            ("Table-n", "null".to_string()),
        ] {
            kinds.push((k.to_string(), v));
        }
    } else {
        kinds.extend(rng("RangeDEFG", 8));
        kinds.extend(arr("DecodeDEFG", 4, true));
        kinds.extend(rng("RangeHIJK", 8));
        good = format!("[2 2 2 2 [{a} {a}]]");
        for (k, v) in [
            ("Table-t", "5".to_string()),
            ("Table-l", format!("[2 2 2 [{a} {a}]]")),
            ("Table-dr", format!("[2 2 2.0 2 [{a} {a}]]")),
            ("Table-d1", format!("[1 2 2 2 [{a}]]")),
            ("Table-at", "[2 2 2 2 5]".to_string()),
            ("Table-al", format!("[2 2 2 2 [{a}]]")),
            ("Table-it", format!("[2 2 2 2 [{a} 5]]")),
            ("Table-il", format!("[2 2 2 2 [{a} [{s8}]]]")),
            ("Table-sl", format!("[2 2 2 2 [{a} [{s8} <00>]]]")),
            ("Table-offdiag", format!("[2 2 2 2 [[{s8} 5] {a}]]")),
            ("Table-short", format!("[2 2 2 2 [[{s8}] {a}]]")),
            (
                "Table-ip",
                format!("[2 2 2 2 [{s8} {s8} 2 packedarray {a}]]"),
            ),
            ("Table-big", format!("[2 2 2 65536 [{a} {a}]]")),
            ("Table-n", "null".to_string()),
        ] {
            kinds.push((k.to_string(), v));
        }
    }
    kinds.push(("Table-missing".into(), String::new()));
    let key = |k: &str| k.rsplit_once('-').map_or(k, |(a, _)| a).to_string();
    let program_of = |pairs: &[&(String, String)]| {
        let mut d: Vec<(String, String)> = vec![
            ("WhitePoint".into(), "W".into()),
            ("Table".into(), good.clone()),
        ];
        for (k, v) in pairs {
            let name = key(k);
            d.retain(|(n, _)| *n != name);
            if !v.is_empty() {
                d.push((name, v.clone()));
            }
        }
        let body: Vec<String> = d.iter().map(|(k, v)| format!("/{k} {v}")).collect();
        format!(
            "{{ [/CIEBased{family} << {} >>] setcolorspace }} T\n",
            body.join(" ")
        )
    };
    let mut program = format!("{CHECK_PRELUDE}\n");
    let mut count = 0;
    for x in &kinds {
        for y in &kinds {
            if key(&x.0) == key(&y.0) && x.0 != y.0 {
                continue;
            }
            program.push_str(&program_of(&[x, y]));
            count += 1;
        }
    }
    (program, count)
}

/// gs's and pscat's printed output for `program`, line by line.
fn both_outputs(program: &str, tag: &str) -> (Vec<String>, Vec<String>) {
    let dir = common::scratch_dir(tag);
    let file = dir.join("cases.ps");
    std::fs::write(&file, program).expect("write");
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
    let lines = |o: &[u8]| {
        String::from_utf8_lossy(o)
            .lines()
            .map(str::to_string)
            .collect()
    };
    (lines(&gs.stdout), lines(&ours.stdout))
}

#[test]
fn ghostscript_gives_the_same_answers() {
    if !common::gs_available() {
        return;
    }
    let mut program = format!("{CHECK_PRELUDE}\n");
    for (case, _) in CHECKS {
        program.push_str(&format!("{{ {case} setcolorspace }} T\n"));
    }
    let (g, o) = both_outputs(&program, "pscat-cie-def-gs");
    assert_eq!(g.len(), CHECKS.len(), "gs: {g:?}");
    assert_eq!(o.len(), CHECKS.len(), "pscat: {o:?}");
    for (i, (case, want)) in CHECKS.iter().enumerate() {
        assert_eq!(g[i], *want, "gs, case {i}: {case}");
        assert_eq!(o[i], *want, "pscat, case {i}: {case}");
    }
}

#[test]
fn ghostscript_orders_every_pair_of_errors_the_same() {
    // Every ordered pair of failure kinds of two keys (and each kind alone):
    // 3250 programs for DEF and 3343 for DEFG, each error the same as gs's.
    if !common::gs_available() {
        return;
    }
    for family in ["DEF", "DEFG"] {
        let (program, count) = pairwise_program(family);
        let (g, o) = both_outputs(&program, "pscat-cie-def-pairs");
        assert_eq!(g.len(), count, "{family}: gs printed {} lines", g.len());
        assert_eq!(o.len(), count, "{family}: pscat printed {} lines", o.len());
        let cases: Vec<&str> = program.lines().skip(1).collect();
        let differ: Vec<String> = (0..count)
            .filter(|&i| g[i] != o[i])
            .map(|i| format!("{}: gs {}, pscat {}", cases[i], g[i], o[i]))
            .collect();
        assert!(differ.is_empty(), "{family}: {}", differ.join("\n"));
    }
}

// --------------------------------------------------------------- the colours

/// Swatches 10 x 10 along the bottom of a 120 x 20 page: six in the pinned
/// DEF space, six in the pinned DEFG space.
fn pin_program() -> String {
    format!(
        "/x 0 def {} setcolorspace [[0 0 0] [1 2 1] [0.5 1 0.5] [0.3 0.4 0.9] [0.9 1.7 0.2] \
         [0.25 0.5 0.75]] {{ aload pop setcolor x 0 10 10 rectfill /x x 10 add def }} forall \
         {} setcolorspace [[0 0 0 0] [1 1 1 1] [0.5 0.5 0.5 0.5] [0.3 0.4 0.9 0.1] \
         [0.9 0.7 0.2 0.6] [0.2 0.8 0.6 1]] {{ aload pop setcolor x 0 10 10 rectfill \
         /x x 10 add def }} forall",
        pin_def(),
        pin_defg()
    )
}

#[test]
fn the_swatches_paint_as_gs_paints_them() {
    // gs 10.07.1, ppmraw at 72 dpi.
    let want = [
        (0, 0, 0),
        (193, 193, 193),
        (145, 96, 145),
        (118, 108, 137),
        (202, 232, 128),
        (137, 25, 137),
        (0, 0, 0),
        (129, 129, 129),
        (124, 124, 124),
        (104, 230, 24),
        (175, 50, 151),
        (194, 144, 243),
    ];
    let mut it = Interp::with_page(120, 20).expect("page");
    it.run_str(&pin_program()).expect("ran");
    for (k, want) in want.iter().enumerate() {
        let got = pixel(&it, 10 * k as u32 + 5, 14);
        let d = |a: u8, b: u8| a.abs_diff(b);
        assert!(
            d(got.0, want.0) <= 1 && d(got.1, want.1) <= 1 && d(got.2, want.2) <= 1,
            "swatch {k}: {got:?} against gs {want:?}"
        );
    }
}

#[test]
fn a_colour_between_grid_nodes_paints_as_gss_grid_does() {
    // gs samples the space onto 9 nodes an axis and interpolates them: with
    // `DecodeDEF {3 exp}` over an identity table, 0.3 paints 48 (the PLRM's
    // pipeline alone gives 46), 0.6 paints 129.
    let mut it = Interp::with_page(20, 10).expect("page");
    it.run_str(&format!(
        "[/CIEBasedDEF << /WhitePoint {W} /Table [2 2 2 [<000000 0000ff 00ff00 00ffff> \
         <ff0000 ff00ff ffff00 ffffff>]] /MatrixABC {M} /DecodeDEF [{{3 exp}} bind dup dup] >>] \
         setcolorspace 0.3 0.3 0.3 setcolor 0 0 10 10 rectfill 0.6 0.6 0.6 setcolor 10 0 10 10 rectfill"
    ))
    .expect("ran");
    let (a, b) = (pixel(&it, 5, 5).0, pixel(&it, 15, 5).0);
    assert!(a.abs_diff(48) <= 1, "{a} against gs 48");
    assert!(b.abs_diff(129) <= 1, "{b} against gs 129");
}

/// Pixels of `program` on a `w` x `h` page from gs (`ppmraw`, 72 dpi), top
/// row first.
fn gs_pixels(program: &str, w: u32, h: u32) -> Vec<u8> {
    let dir = common::scratch_dir("pscat-cie-def-pixels");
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

/// The most any channel of pscat's page is off gs's in each region
/// `(what, x0, x1, y0, y1, tolerance)` (y from the top), asserted.
fn assert_regions_like_gs(
    program: &str,
    w: u32,
    h: u32,
    regions: &[(&str, u32, u32, u32, u32, u8)],
) {
    let gs = gs_pixels(&format!("{program} showpage"), w, h);
    let mut it = Interp::with_page(w, h).expect("page");
    it.run_str(program)
        .unwrap_or_else(|e| panic!("{}", it.error_report(&e)));
    let page = &it.gfx().pixmap;
    // Every region is measured before any fails, so one run shows them all.
    let mut off = Vec::new();
    for &(what, x0, x1, y0, y1, tol) in regions {
        let mut worst = (0u8, 0, 0, [0u8; 3], [0u8; 3]);
        for y in y0..y1 {
            for x in x0..x1 {
                let p = page.pixel(x, y).expect("pixel");
                let at = ((y * w + x) * 3) as usize;
                let ours = [p.red(), p.green(), p.blue()];
                let theirs = [gs[at], gs[at + 1], gs[at + 2]];
                let d = (0..3)
                    .map(|k| ours[k].abs_diff(theirs[k]))
                    .max()
                    .unwrap_or(0);
                if d > worst.0 {
                    worst = (d, x, y, ours, theirs);
                }
            }
        }
        if std::env::var_os("PSCAT_CIE_MEASURE").is_some() {
            eprintln!(
                "MEASURE {what}: max {} at ({}, {})",
                worst.0, worst.1, worst.2
            );
        }
        if worst.0 > tol {
            off.push(format!(
                "{what}: off by {} at ({}, {}): pscat {:?}, gs {:?}",
                worst.0, worst.1, worst.2, worst.3, worst.4
            ));
        }
    }
    assert!(off.is_empty(), "{}", off.join("\n"));
}

#[test]
fn ghostscript_paints_the_same() {
    // Fills of smooth tables (5 and 12 an axis, so gs's grid is 9 and 12),
    // with ranges, decode procedures and a `RangeHIJ(K)`. Measured on gs
    // 10.07.1: 2, 3 and 1 levels off; the tolerances keep 2 to spare for
    // CI's gs 10.06.
    if !common::gs_available() {
        return;
    }
    let colours = |n: usize, ranges: &[(f64, f64)]| -> String {
        (0..20)
            .map(|i| {
                let c: Vec<String> = (0..n)
                    .map(|k| {
                        let (lo, hi) = ranges[k];
                        let t = ((i * 7 + k * 5) % 20) as f64 / 19.0;
                        format!("{:.4}", lo - 0.1 + t * (hi - lo + 0.2))
                    })
                    .collect();
                format!("[{}]", c.join(" "))
            })
            .collect::<Vec<_>>()
            .join(" ")
    };
    let fills = |space: String, cols: String| {
        format!(
            "{space} setcolorspace /x 0 def [{cols}] {{ aload pop setcolor x 0 10 10 rectfill \
             /x x 10 add def }} forall"
        )
    };
    let decode_abc = "/DecodeABC [{2.2 exp} bind dup dup]";
    let cases = [
        (
            "DEF 5, ranges and decodes",
            fills(
                format!(
                    "[/CIEBasedDEF << /WhitePoint {W} /Table {} /MatrixABC {M} {decode_abc} \
                     /RangeDEF [-0.5 1.5 0 2 0.25 0.75] \
                     /DecodeDEF [{{0.5 add 0.5 mul}} {{0.5 mul}} {{0.25 sub 2 mul}}] >>]",
                    smooth_table(&[5, 5, 5])
                ),
                colours(3, &[(-0.5, 1.5), (0.0, 2.0), (0.25, 0.75)]),
            ),
        ),
        (
            "DEF 12",
            fills(
                format!(
                    "[/CIEBasedDEF << /WhitePoint {W} /Table {} /MatrixABC {M} {decode_abc} \
                     /DecodeDEF [{{2 exp}} {{0.5 exp}} {{dup mul 0.5 mul 0.25 add}}] >>]",
                    smooth_table(&[12, 12, 12])
                ),
                colours(3, &[(0.0, 1.0); 3]),
            ),
        ),
        (
            "DEFG 4, RangeABC and RangeHIJK",
            fills(
                format!(
                    "[/CIEBasedDEFG << /WhitePoint {W} /Table {} /MatrixABC {M} \
                     /RangeABC [0 0.8 0 1 0.2 1] /DecodeABC [{{2.2 exp}} {{1.8 exp}} {{0.9 mul}}] \
                     /RangeHIJK [0.1 0.9 0.1 0.9 0.1 0.9 0.1 0.9] >>]",
                    smooth_table(&[4, 4, 4, 4])
                ),
                colours(4, &[(0.0, 1.0); 4]),
            ),
        ),
        // Unequal dimensions, all 9 or fewer: gs's grid is 9 on every axis.
        (
            "DEF 2 x 5 x 3",
            fills(
                format!(
                    "[/CIEBasedDEF << /WhitePoint {W} /Table {} /MatrixABC {M} {decode_abc} >>]",
                    smooth_table(&[2, 5, 3])
                ),
                colours(3, &[(0.0, 1.0); 3]),
            ),
        ),
        (
            "DEFG 2 x 3 x 4 x 5",
            fills(
                format!(
                    "[/CIEBasedDEFG << /WhitePoint {W} /Table {} /MatrixABC {M} {decode_abc} >>]",
                    smooth_table(&[2, 3, 4, 5])
                ),
                colours(4, &[(0.0, 1.0); 4]),
            ),
        ),
    ];
    for (what, program) in &cases {
        assert_regions_like_gs(program, 200, 10, &[(what, 0, 200, 0, 10, 5)]);
    }
}

#[test]
fn ghostscript_paints_the_same_in_every_place_a_space_goes() {
    // Fills, images, an
    // Indexed space, a Separation and a DeviceN alternate (four process
    // colorants and `/All` over DEFG too, and an image through one), a
    // Pattern base, two `shfill`s and a shading pattern. Measured on gs 10.07.1 (largest channel
    // difference): fills, the Pattern 0; images 1 (DEF) and 3 (DEFG); the
    // Indexed, Separation and DeviceN spaces 1; the shadings 4 to 6, as for
    // CIEBasedABC (#1731). Two levels to spare for CI's gs 10.06.
    if !common::gs_available() {
        return;
    }
    let def = format!(
        "[/CIEBasedDEF << /WhitePoint {W} /Table {} /MatrixABC {M} \
         /DecodeABC [{{2.2 exp}} bind dup dup] /RangeDEF [0 1 0 2 0 1] >>]",
        smooth_table(&[5, 5, 5])
    );
    let defg = format!(
        "[/CIEBasedDEFG << /WhitePoint {W} /Table {} /MatrixABC {M} \
         /DecodeABC [{{2.2 exp}} bind dup dup] /DecodeDEFG [{{}} {{0.5 exp}} {{}} {{}}] >>]",
        smooth_table(&[5, 5, 5, 5])
    );
    let hex = |n: usize, f: &dyn Fn(usize, usize) -> usize| -> String {
        (0..32)
            .flat_map(|i| (0..n).map(move |k| (i, k)))
            .map(|(i, k)| format!("{:02x}", f(i, k) % 256))
            .collect()
    };
    let mul = [37, 91, 53, 29];
    let add = [0, 0, 7, 100];
    let data3 = hex(3, &|i, k| i * mul[k] + add[k]);
    let data4 = hex(4, &|i, k| i * mul[k] + add[k]);
    let program = format!(
        "/DEF {def} def /DEFG {defg} def \
         DEF setcolorspace 0.3 1.2 0.7 setcolor 0 0 20 20 rectfill \
         DEFG setcolorspace 0.3 0.6 0.7 0.2 setcolor 20 0 20 20 rectfill \
         gsave 40 0 translate 40 20 scale DEF setcolorspace << /ImageType 1 /Width 8 /Height 4 \
         /BitsPerComponent 8 /Decode [0 1 0 2 0 1] /ImageMatrix [8 0 0 4 0 0] \
         /DataSource <{data3}> >> image grestore \
         gsave 80 0 translate 40 20 scale DEFG setcolorspace << /ImageType 1 /Width 8 /Height 4 \
         /BitsPerComponent 8 /Decode [0 1 0 1 0 1 0 1] /ImageMatrix [8 0 0 4 0 0] \
         /DataSource <{data4}> >> image grestore \
         [/Indexed DEFG 3 <10203040 80706050 c0a08060 ffeedd00>] setcolorspace \
         0 1 3 {{ dup setcolor 10 mul 120 add 0 10 20 rectfill }} for \
         [/Separation /Spot DEFG {{ dup 0.5 mul 1 index 0.3 mul 2 index dup mul 4 -1 roll pop 0.7 }}] \
         setcolorspace 0.2 setcolor 160 0 10 20 rectfill 0.8 setcolor 170 0 10 20 rectfill \
         [/DeviceN [/a /b] DEF {{ /bb exch def /aa exch def aa bb add 2 div aa bb mul aa }}] \
         setcolorspace 0.3 0.6 setcolor 180 0 10 20 rectfill 0.9 0.1 setcolor 190 0 10 20 rectfill \
         << /PatternType 1 /PaintType 2 /TilingType 1 /BBox [0 0 4 4] /XStep 4 /YStep 4 \
         /PaintProc {{ pop 0 0 4 4 rectfill }} >> matrix makepattern /P exch def \
         [/Pattern DEF] setcolorspace 0.6 0.4 0.9 P setcolor 200 0 20 20 rectfill \
         gsave 0 20 80 20 rectclip << /ShadingType 2 /ColorSpace DEF /Coords [0 0 80 0] \
         /Function << /FunctionType 2 /Domain [0 1] /C0 [0 0 0] /C1 [1 2 1] /N 1 >> >> shfill grestore \
         gsave 80 20 80 20 rectclip << /ShadingType 2 /ColorSpace DEFG /Coords [80 0 160 0] \
         /Function << /FunctionType 2 /Domain [0 1] /C0 [0 0.2 0 1] /C1 [1 1 1 0] /N 1 >> >> \
         shfill grestore \
         << /PatternType 2 /Shading << /ShadingType 2 /ColorSpace DEF /Coords [160 0 220 0] \
         /Function << /FunctionType 2 /Domain [0 1] /C0 [1 0 0] /C1 [0 2 1] /N 1 >> >> >> \
         matrix makepattern setpattern 160 20 60 20 rectfill \
         [/DeviceN [/Cyan /Magenta /Yellow /Black] DEFG {{}}] setcolorspace 0.2 0.4 0.6 0.1 setcolor \
         220 0 20 20 rectfill [/Separation /All DEFG {{dup dup dup}}] setcolorspace 0.3 setcolor \
         240 0 20 20 rectfill gsave 260 0 translate 40 20 scale [/DeviceN [/a /b /c /d] DEFG {{}}] \
         setcolorspace << /ImageType 1 /Width 8 /Height 4 /BitsPerComponent 8 \
         /Decode [0 1 0 1 0 1 0 1] /ImageMatrix [8 0 0 4 0 0] /DataSource <{data4}> >> image grestore"
    );
    assert_regions_like_gs(
        &program,
        300,
        40,
        &[
            ("DEF fill", 0, 20, 20, 40, 2),
            ("DEFG fill", 20, 40, 20, 40, 2),
            ("DEF image", 40, 80, 20, 40, 3),
            ("DEFG image", 80, 120, 20, 40, 5),
            ("Indexed over DEFG", 120, 160, 20, 40, 3),
            ("Separation over DEFG", 160, 180, 20, 40, 3),
            ("DeviceN over DEF", 180, 200, 20, 40, 3),
            ("Pattern over DEF", 200, 220, 20, 40, 2),
            ("DEF shfill", 0, 80, 0, 20, 8),
            ("DEFG shfill", 80, 160, 0, 20, 7),
            ("DEF shading pattern", 160, 220, 0, 20, 6),
            ("DeviceN CMYK over DEFG", 220, 240, 20, 40, 3),
            ("Separation /All over DEFG", 240, 260, 20, 40, 2),
            ("DeviceN image over DEFG", 260, 300, 20, 40, 5),
        ],
    );
}

#[test]
fn ghostscript_counts_and_reads_back_the_same() {
    if !common::gs_available() {
        return;
    }
    let programs = [
        format!(
            "/n 0 def /c {{ /n n 1 add def }} def /S8 <010000 000000 000000 000000> def \
             /mk {{ [/CIEBasedDEF << /WhitePoint {W} /Table [2 2 2 [S8 S8]] /DecodeDEF [{{c}} {{c}} {{c}}] >>] }} def \
             mk setcolorspace n /DeviceRGB setcolorspace mk setcolorspace n \
             /DeviceRGB setcolorspace [/CIEBasedDEF << /WhitePoint {W} \
             /Table [2 2 2 [S8 <010000 000000 000000 000001>]] /DecodeDEF [{{c}} {{c}} {{c}}] >>] setcolorspace n"
        ),
        format!(
            "[/CIEBasedDEFG << /WhitePoint {W} /RangeDEFG [0.2 1 -1 -0.5 0 2 3 4] /Table {T4} >>] \
             setcolorspace currentcolor 9 9 9 9 setcolor currentcolor currentgray currentrgbcolor \
             currentcmykcolor"
        ),
    ];
    let dir = common::scratch_dir("pscat-cie-def-counts");
    for (i, program) in programs.iter().enumerate() {
        let file = dir.join(format!("p{i}.ps"));
        std::fs::write(&file, format!("{program} count array astore ==\n")).expect("write");
        let print = |tool: &str| {
            let mut cmd = std::process::Command::new(tool);
            if tool == "gs" {
                cmd.args(["-q", "-dNODISPLAY", "-dBATCH", "-dNOSAFER"]);
            } else {
                cmd.arg("--headless");
            }
            let out = cmd
                .arg(&file)
                .stdin(std::process::Stdio::null())
                .output_deadline()
                .expect("run");
            String::from_utf8_lossy(&out.stdout).trim().to_string()
        };
        assert_eq!(
            print(env!("CARGO_BIN_EXE_pscat")),
            print("gs"),
            "program {i}"
        );
    }
    let _ = std::fs::remove_dir_all(&dir);
}

// ------------------------------------------------------------------- limits

/// A DEF space with a `d0 x 100 x 100` table (30 000-byte strings).
fn big_def(d0: usize, name: &str) -> String {
    format!(
        "/{name} [/CIEBasedDEF << /WhitePoint {W} /Table [{d0} 100 100 \
         [ {d0} {{ 30000 string }} repeat ]] >>] def"
    )
}

/// Steps `program` takes, under a step limit far above it.
fn steps_of(it: &mut Interp, program: &str) -> u64 {
    it.set_limits(Limits::none().with_max_steps(u64::MAX / 2))
        .expect("no memory limit");
    let before = it.steps_used();
    it.run_str(program).expect("ran");
    it.steps_used() - before
}

#[test]
fn building_the_grid_and_copying_the_table_are_charged() {
    // `[10 100 100 ...]`: a 300 000-byte table and a 10 x 100 x 100 grid (8
    // corners a node). The grid is charged a step per 64 corner reads
    // (12 500) and the table copy a step per KiB (292), before either is
    // made. Mutation-checked: without the grid charge in `find_cie` the
    // first bound fails, without the copy charge the second.
    let mut it = Interp::with_page(10, 10).expect("page");
    it.run_str(&big_def(10, "s")).expect("built");
    let steps = steps_of(&mut it, "s setcolorspace");
    assert!(steps >= 12_500, "{steps} steps: the grid is not charged");
    assert!(
        steps >= 12_500 + 292,
        "{steps} steps: the table copy is not charged"
    );
}

#[test]
fn finding_a_table_again_is_charged() {
    // An equal space with new strings is found by comparing the tables, a
    // step per KiB (292 for 300 000 bytes), with no grid built.
    // Mutation-checked: without the charge in `find_cie` this fails.
    let mut it = Interp::with_page(10, 10).expect("page");
    it.run_str(&format!("{} {}", big_def(10, "s1"), big_def(10, "s2")))
        .expect("built");
    it.run_str("s1 setcolorspace /DeviceGray setcolorspace")
        .expect("set");
    let steps = steps_of(&mut it, "s2 setcolorspace");
    assert!(steps >= 292, "{steps} steps: the compare is not charged");
    assert!(steps < 12_500, "{steps} steps: the grid was built again");
}

#[test]
fn a_step_limit_stops_a_big_grid_before_it_is_built() {
    let mut it = Interp::with_page(10, 10).expect("page");
    it.run_str(&big_def(10, "s")).expect("built");
    it.set_limits(Limits::none().with_max_steps(1000))
        .expect("no memory limit");
    assert_eq!(it.run_str("s setcolorspace"), Err(PsError::StepsExceeded));
    assert!(it.steps_used() > 0);
    it.set_limits(Limits::none()).expect("no limits");
    it.run_str("clear currentcolorspace 0 get")
        .expect("readback");
    let stack: Vec<String> = it.operand_stack().iter().map(|o| o.repr()).collect();
    assert_eq!(stack, ["/DeviceGray"], "nothing was installed");
}

/// A DEFG space whose table holds `rows` rows of the same array of 1024
/// strings: little memory, but `rows x 1024` strings to check.
fn shared_defg(rows: usize, extra: &str) -> String {
    format!(
        "/S8 <000000000000000000000000> def /inner [ 1024 {{ S8 }} repeat ] def \
         /s [/CIEBasedDEFG << /WhitePoint {W} /Table [{rows} 1024 2 2 [ {rows} {{ inner }} repeat ]] \
         {extra} >>] def"
    )
}

#[test]
fn checking_a_table_is_charged_even_when_the_space_is_refused() {
    // 1024 x 1024 strings to check, then a null `DecodeDEFG` (a typecheck in
    // gs's second stage, after the table): the walk is charged a step per 64
    // strings either way, so a 1000-step limit stops it.
    // Mutation-checked: without the charge in `parse_cie` the typecheck wins.
    let mut it = Interp::with_page(10, 10).expect("page");
    it.run_str(&shared_defg(1024, "/DecodeDEFG null"))
        .expect("built");
    it.set_limits(Limits::none().with_max_steps(1000))
        .expect("no memory limit");
    assert_eq!(it.run_str("s setcolorspace"), Err(PsError::StepsExceeded));
    assert!(it.steps_used() > 0);
}

#[test]
fn a_defg_table_of_more_than_a_million_strings_is_a_limitcheck() {
    // A deviation: gs would check (and copy) it as far as its memory goes.
    let mut it = Interp::with_page(10, 10).expect("page");
    it.run_str(&shared_defg(1025, "")).expect("built");
    assert_eq!(it.run_str("s setcolorspace"), Err(PsError::Limitcheck));
}

#[test]
fn a_time_limit_stops_a_grid_while_it_is_built() {
    // 9000 x 9 x 9 nodes; the steps were charged before, so only the clock,
    // read every 4096 nodes, stops the build, and nothing is installed.
    // Mutation-checked: without the look in `Spec::grid` the space installs.
    let mut it = Interp::with_page(10, 10).expect("page");
    it.run_str(&format!(
        "/S8 <000000000000000000000000> def \
         /g [/CIEBasedDEF << /WhitePoint {W} /Table [9000 2 2 [ 9000 {{ S8 }} repeat ]] >>] def"
    ))
    .expect("built");
    it.set_limits(Limits::none().with_max_time(std::time::Duration::from_millis(2)))
        .expect("no memory limit");
    assert_eq!(it.run_str("g setcolorspace"), Err(PsError::TimeExceeded));
    it.set_limits(Limits::none()).expect("no limits");
    it.run_str("clear currentcolorspace 0 get")
        .expect("readback");
    let stack: Vec<String> = it.operand_stack().iter().map(|o| o.repr()).collect();
    assert_eq!(stack, ["/DeviceGray"], "nothing was installed");
}

#[test]
fn a_table_with_a_long_axis_is_gridded_along_its_own_count() {
    // `[2 17 2]`: gs places the nodes of every axis by the first dimension's
    // count, scrambling the colours (a deviation, in the notes). pscat gives
    // each axis its own (9, 17, 9), so a table that is linear in H, I and J
    // paints as the ABC space it stands for.
    let strings: Vec<String> = (0..2)
        .map(|h| {
            let mut s = String::from("<");
            for i in 0..17 {
                for j in 0..2 {
                    s.push_str(&format!(
                        "{:02x}{:02x}{:02x}",
                        i * 255 / 16,
                        h * 255,
                        j * 255
                    ));
                }
            }
            s.push('>');
            s
        })
        .collect();
    let colours = "[[0.1 0.3 0.9] [0.7 0.55 0.2] [0.33 0.9 0.05] [1 0.5 0]]";
    let program = format!(
        "/x 0 def [/CIEBasedDEF << /WhitePoint {W} /MatrixABC {M} \
         /Table [2 17 2 [{}]] >>] setcolorspace {colours} {{ aload pop setcolor x 0 10 10 rectfill \
         /x x 10 add def }} forall \
         [/CIEBasedABC << /WhitePoint {W} /MatrixABC {M} >>] setcolorspace {colours} \
         {{ aload pop 3 1 roll exch 3 -1 roll setcolor x 0 10 10 rectfill /x x 10 add def }} forall",
        strings.join(" ")
    );
    let mut it = Interp::with_page(80, 10).expect("page");
    it.run_str(&program).expect("ran");
    for k in 0..4 {
        let (a, b) = (pixel(&it, 10 * k + 5, 5), pixel(&it, 10 * k + 45, 5));
        let d = |x: u8, y: u8| x.abs_diff(y);
        assert!(
            d(a.0, b.0) <= 1 && d(a.1, b.1) <= 1 && d(a.2, b.2) <= 1,
            "colour {k}: DEF {a:?}, ABC {b:?}"
        );
    }
}

#[test]
fn a_range_reversed_below_a_32_bit_real_is_taken_as_gs_takes_it() {
    // Codex round 1: `[1.00000001 1 ...]` passes gs's check (both ends are
    // 1.0 as 32-bit reals) and read back as gs reads it; it panicked in a
    // clamp when the ends were kept in 64 bits.
    let out = eval(&format!(
        "[/CIEBasedABC << /WhitePoint {W} /RangeABC [1.00000001 1 0 1 0 1] >>] setcolorspace \
         currentcolor 0.5 0.5 0.5 setcolor 0 0 1 1 rectfill"
    ));
    assert_eq!(out, ["1.0", "0.0", "0.0"]);
}

#[test]
fn a_refused_alternate_is_charged_for_its_table() {
    // Codex round 1: a Separation or DeviceN space over a DEFG alternate whose
    // table (1024 x 1024 strings) is walked before a null `DecodeDEFG` refuses
    // it: the walk is charged, so a 1000-step limit stops it.
    // Mutation-checked: without the charges in `parse_separation` and
    // `parse_tint` (`ops/color.rs`) the typecheck wins.
    for space in ["[/Separation /Spot s {}]", "[/DeviceN [/a] s {}]"] {
        let mut it = Interp::with_page(10, 10).expect("page");
        it.run_str(&shared_defg(1024, "/DecodeDEFG null"))
            .expect("built");
        it.set_limits(Limits::none().with_max_steps(1000))
            .expect("no memory limit");
        assert_eq!(
            it.run_str(&format!("{space} setcolorspace")),
            Err(PsError::StepsExceeded),
            "{space}"
        );
        assert!(it.steps_used() > 0);
    }
}

#[test]
fn an_images_default_decode_is_the_components_ranges() {
    // PLRM, and gs 10.07.1: a CIE-based image's default `Decode` is its
    // components' ranges (`RangeDEF` here). CI's gs 10.06.0 paints this
    // image differently, so it is pinned against the explicit form.
    let space = format!(
        "[/CIEBasedDEF << /WhitePoint {W} /Table {} /MatrixABC {M} /RangeDEF [0 1 0 2 0 1] >>]",
        smooth_table(&[5, 5, 5])
    );
    let image = |decode: &str| {
        format!(
            "gsave 40 20 scale {space} setcolorspace << /ImageType 1 /Width 4 /Height 2 \
             /BitsPerComponent 8 {decode} /ImageMatrix [4 0 0 2 0 0] \
             /DataSource <102030 405060 708090 a0b0c0 d0e0f0 ff0000 00ff00 0000ff> >> image grestore"
        )
    };
    let render = |decode: &str| {
        let mut it = Interp::with_page(40, 20).expect("page");
        it.run_str(&image(decode)).expect("ran");
        (0..8)
            .map(|k| pixel(&it, 5 * k + 2, 15 - 10 * (k / 4)))
            .collect::<Vec<_>>()
    };
    assert_eq!(render(""), render("/Decode [0 1 0 2 0 1]"));
    assert_ne!(render(""), render("/Decode [0 1 0 1 0 1]"));
}
