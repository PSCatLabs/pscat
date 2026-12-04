//! CIE-based colour spaces: `CIEBasedA`, `CIEBasedABC` (#1698, #1731),
//! `CIEBasedDEF` and `CIEBasedDEFG` (#1274).
//!
//! poppler's `pdftops` writes a PDF's ICCBased colour as `CIEBasedABC` or
//! `CIEBasedA`, so a converted PDF with ICC colour needs them; the table-driven
//! `CIEBasedDEF` and `CIEBasedDEFG` come from older calibrated PostScript.
//! Ghostscript 10.07.1 is the reference; every number here was measured on it
//! (`notes/1698-cie-abc-a.md`, `notes/1274-cie-def-defg.md`):
//!
//! - **The colour rendering dictionary is not used.** gs paints a CIE colour
//!   the same under any `setcolorrendering`: it turns the space into an ICC
//!   profile and renders it to its sRGB output profile. So the conversion is
//!   fixed: the PLRM's stages to XYZ (`RangeABC` clamp, `DecodeABC`,
//!   `MatrixABC`, `RangeLMN` clamp, `DecodeLMN`, `MatrixLMN`), then a Bradford
//!   adaptation from the space's `WhitePoint` to D50 (the ICC connection
//!   space), the D50-adapted sRGB matrix and the sRGB curve. `BlackPoint` is
//!   checked and otherwise ignored, as in gs.
//! - **A `CIEBasedDEF` or `CIEBasedDEFG` space is sampled onto a grid.** gs
//!   does not run the PLRM's stages for each colour: it evaluates them (the
//!   `DecodeDEF` procedures, the `Table` looked up multilinearly, then the ABC
//!   stages) at the nodes of a grid over `RangeDEF(G)`, `max(9, the
//!   dimension)` nodes along each axis, keeps each node's XYZ as an ICC table
//!   does (16 bits), and interpolates the grid tetrahedrally, as lcms does
//!   (the first input of `CIEBasedDEFG` linearly between two tetrahedral
//!   lookups). pscat builds the same grid, so a colour between nodes paints
//!   as gs paints it (measured: the PLRM's stages alone are up to 8 levels off
//!   gs on a smooth table, the grid up to 3).
//! - **Procedures are sampled at `setcolorspace`**, 512 calls each with the
//!   inputs `lo + k (hi - lo) / 511` over the component's range, in the order
//!   (G,) F, E, D, then N, M, L, then C, B, A (gs's order; every procedure is
//!   called, even one object used three times). The calls run through the
//!   machine (`PostOp::Cie` in `interp.rs`), never by recursion. Painting
//!   reads the samples, linear between them.
//! - **A space is sampled once.** gs keeps the profile it made from a space
//!   and finds it again for a space equal by content, and does not look at
//!   all when the operand is the space in force (the same array, even if it
//!   was changed since). pscat keeps the last [`CACHE_SIZE`] spaces, keyed
//!   by a copy of their numbers, procedures and table made when they were
//!   sampled.
//! - **The dictionary is checked in two stages**, as gs checks it: the
//!   space's `validate` pass, then the reading of each parameter as the
//!   space is set ([`parse`]).
//! - **The same space serves as a Separation or DeviceN alternate, a Pattern
//!   base and a shading's space** (#1731). The operator that needs it samples
//!   it first, then runs again (`ops::color::cie_ready`); a tint transform's
//!   output is converted through it, clamped into its ranges, not to 0..1.

use std::rc::Rc;

use crate::error::PsError;
use crate::object::{Object, Value};

/// Calls a procedure is sampled with (gs's CIE cache size).
pub(crate) const SAMPLES: usize = 512;

/// Spaces kept for reuse ([`Interp::cie_cache`](crate::interp::Interp)).
pub(crate) const CACHE_SIZE: usize = 8;

/// The most procedure elements a space's cache key copies; a space whose
/// procedures are larger is sampled every time it is set.
pub(crate) const KEY_BUDGET: usize = 1 << 14;

/// The D50 white of the ICC connection space.
const D50: [f64; 3] = [0.9642, 1.0, 0.8249];

/// Linear sRGB to XYZ, adapted to D50 (Bradford), as an ICC sRGB profile has
/// it; rows are X, Y, Z.
const SRGB_TO_D50: [f64; 9] = [
    0.436_074_7,
    0.385_064_9,
    0.143_080_4,
    0.222_504_5,
    0.716_878_6,
    0.060_616_9,
    0.013_932_2,
    0.097_104_5,
    0.714_173_3,
];

/// The Bradford cone response matrix; rows are the three cones.
const BRADFORD: [f64; 9] = [
    0.8951, 0.2664, -0.1614, -0.7502, 1.7135, 0.0367, 0.0389, -0.0685, 1.0296,
];

/// The fewest grid nodes an axis of a `CIEBasedDEF(G)` space has (gs's
/// `DEFAULT_TABLE_NSIZE`).
const GRID_MIN: usize = 9;

/// The largest XYZ value an ICC table holds (`1 + 32767/32768`): gs clamps a
/// grid node's XYZ to it and keeps it in 16 bits.
const XYZ_MAX: f64 = 1.0 + 32767.0 / 32768.0;

/// The largest magnitude gs takes in a CIE dictionary's number arrays
/// (`MAX_CIE_RANGE`); a larger one is a `limitcheck`.
const NUMBER_MAX: f32 = 10000.0;

/// The largest Table dimension gs takes (`max_ushort`).
const DIM_MAX: i64 = 65535;

/// The most strings a `CIEBasedDEFG` table may hold (`NH x NI`): checking
/// walks every one, and arrays shared between rows make that walk far longer
/// than the memory they take. A larger table is a `limitcheck` (gs takes one
/// as far as its memory goes; a table this size is already 12 MB).
const MAX_TABLE_STRINGS: i64 = 1 << 20;

/// Grid nodes built between two looks at the time limit.
const GRID_POLL: usize = 4096;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Family {
    A,
    Abc,
    Def,
    Defg,
}

impl Family {
    /// Components a colour has.
    pub(crate) fn n(self) -> usize {
        match self {
            Family::A => 1,
            Family::Abc | Family::Def => 3,
            Family::Defg => 4,
        }
    }

    /// Dimensions of the space's `Table` (0 for a space without one).
    fn table_n(self) -> usize {
        match self {
            Family::Def => 3,
            Family::Defg => 4,
            _ => 0,
        }
    }
}

/// The family a colour space name stands for.
pub(crate) fn family_of(name: &str) -> Option<Family> {
    match name {
        "CIEBasedA" => Some(Family::A),
        "CIEBasedABC" => Some(Family::Abc),
        "CIEBasedDEF" => Some(Family::Def),
        "CIEBasedDEFG" => Some(Family::Defg),
        _ => None,
    }
}

/// Whether `name` is a CIE-based family's name (gs: the name alone, where
/// an array belongs, is a `typecheck`).
pub(crate) fn is_family_name(name: &str) -> bool {
    family_of(name).is_some()
}

/// The family of a `[/CIEBasedABC dict]` (or `A`, `DEF`, `DEFG`) operand, by
/// its first element alone.
pub(crate) fn family(obj: &Object) -> Option<Family> {
    let Value::Array(a) = &obj.value else {
        return None;
    };
    match a.get(0).map(|o| o.value) {
        Some(Value::Name(n)) => family_of(&n),
        _ => None,
    }
}

/// Whether `obj`, an Indexed space's operand, has a CIE-based base.
pub(crate) fn indexed_over_cie(obj: &Object) -> bool {
    match &obj.value {
        Value::Array(a) => a.get(1).is_some_and(|b| family(&b).is_some()),
        _ => false,
    }
}

/// A `CIEBasedDEF(G)` space's `Table`: its dimensions and the strings it
/// holds, copied when the space is built (gs copies them at
/// `setcolorspace`, before any procedure runs).
struct Table {
    /// Its dimensions: 3 or 4.
    n: usize,
    dims: [usize; 4],
    /// The `Table` array itself.
    src: Object,
    /// Its bytes, every string in order ([`Spec::copy_table`]).
    bytes: Option<Rc<[u8]>>,
}

/// A space's dictionary, read and checked, before its procedures are sampled.
pub(crate) struct Spec {
    family: Family,
    /// The components' ranges (`RangeA`, `RangeABC`, `RangeDEF` or
    /// `RangeDEFG`): lo, hi per component.
    range: [f64; 8],
    /// `RangeABC` (`RangeA` for `CIEBasedA`): for `CIEBasedDEF(G)` the range
    /// the table's output maps onto.
    range_abc: [f64; 6],
    /// `MatrixABC`; for `CIEBasedA` `MatrixA` in the first row's place.
    matrix: [f64; 9],
    range_lmn: [f64; 6],
    matrix_lmn: [f64; 9],
    white: [f64; 3],
    /// `RangeHIJ(K)`: the table's input range.
    range_hij: [f64; 8],
    /// The decode procedures: A, B, C (or A alone), then L, M, N, then D, E,
    /// F (and G); `None` for one the dictionary leaves out (the identity).
    decode: [Option<Object>; 10],
    table: Option<Table>,
}

/// What a space's cache key holds: its numbers, and a copy of each
/// procedure and of its table, made before any procedure runs (so a
/// procedure that changes its own space is not taken for the one sampled).
pub(crate) struct Key {
    family: Family,
    nums: Vec<u64>,
    procs: Vec<Option<Object>>,
    table: Option<Rc<[u8]>>,
}

impl Key {
    /// Whether `spec` is the space this key was made from, by content.
    /// `budget` bounds the procedure walk (what it used is `budget` less what
    /// is left); `scanned` counts the table bytes compared.
    pub(crate) fn matches(&self, spec: &Spec, budget: &mut usize, scanned: &mut usize) -> bool {
        if self.family != spec.family || self.nums != spec.nums() {
            return false;
        }
        let procs = self
            .procs
            .iter()
            .zip(&spec.decode)
            .all(|(k, p)| match (k, p) {
                (None, None) => true,
                (Some(k), Some(p)) => crate::tint::same_content(k, p, budget),
                _ => false,
            });
        procs
            && match (&self.table, &spec.table) {
                (None, None) => true,
                (Some(k), Some(t)) => t.same_bytes(k, scanned),
                _ => false,
            }
    }
}

/// A component's decode procedure, sampled.
enum Curve {
    Identity,
    Table { lo: f64, hi: f64, v: Box<[f32]> },
}

impl Curve {
    #[inline]
    fn eval(&self, x: f64) -> f64 {
        match self {
            Curve::Identity => x,
            Curve::Table { lo, hi, v } => {
                let span = hi - lo;
                if span <= 0.0 {
                    return f64::from(v[0]);
                }
                let t = ((x - lo) / span).clamp(0.0, 1.0) * (SAMPLES - 1) as f64;
                let i = (t as usize).min(SAMPLES - 2);
                let f = t - i as f64;
                let (a, b) = (f64::from(v[i]), f64::from(v[i + 1]));
                a + (b - a) * f
            }
        }
    }
}

/// A `CIEBasedDEF(G)` space's XYZ at the nodes of a grid over its
/// components' ranges, `dims[k]` nodes along axis `k`, the first axis
/// slowest.
struct Grid {
    n: usize,
    dims: [usize; 4],
    xyz: Box<[f32]>,
}

impl Grid {
    /// Nodes from one node to the next along axis `k`.
    fn stride(&self, k: usize) -> usize {
        self.dims[k + 1..self.n].iter().product()
    }

    /// The XYZ at `t`, each component's position in its range (0..1),
    /// interpolated as lcms interpolates an ICC table: tetrahedrally over
    /// three inputs, and with four linearly along the first between two
    /// tetrahedral lookups.
    fn eval(&self, t: &[f64]) -> [f64; 3] {
        let mut at = 0;
        let mut f = [0.0; 4];
        for (k, &v) in t.iter().enumerate().take(self.n) {
            let g = self.dims[k];
            let p = if v.is_nan() { 0.0 } else { v.clamp(0.0, 1.0) } * (g - 1) as f64;
            let i = (p as usize).min(g - 2);
            f[k] = p - i as f64;
            at += i * self.stride(k);
        }
        let first = self.n - 3;
        let axes = [first, first + 1, first + 2];
        let lo = self.tetra(at, axes, [f[first], f[first + 1], f[first + 2]]);
        if first == 1 && f[0] > 0.0 {
            let hi = self.tetra(at + self.stride(0), axes, [f[1], f[2], f[3]]);
            return [0, 1, 2].map(|k| lo[k] + (hi[k] - lo[k]) * f[0]);
        }
        lo
    }

    /// Tetrahedral interpolation over `axes` in the cell whose low corner is
    /// node `at` (lcms's `TetrahedralInterp16`): from the corner, a step along
    /// each axis in the order of the fractions `f`, largest first.
    fn tetra(&self, at: usize, axes: [usize; 3], f: [f64; 3]) -> [f64; 3] {
        let mut order = [0, 1, 2];
        order.sort_by(|&a, &b| f[b].total_cmp(&f[a]));
        let node = |n: usize| -> [f64; 3] {
            match self.xyz.get(3 * n..3 * n + 3) {
                Some(s) => [f64::from(s[0]), f64::from(s[1]), f64::from(s[2])],
                None => [0.0; 3],
            }
        };
        let mut prev = node(at);
        let mut out = prev;
        let mut n = at;
        for a in order {
            n += self.stride(axes[a]);
            let next = node(n);
            for k in 0..3 {
                out[k] += f[a] * (next[k] - prev[k]);
            }
            prev = next;
        }
        out
    }
}

/// A CIE-based space ready to convert colours to sRGB.
pub(crate) struct Space {
    family: Family,
    /// The components' ranges.
    range: [f64; 8],
    range_abc: [f64; 6],
    /// A, B, C (or A), then L, M, N.
    curves: [Curve; 6],
    matrix: [f64; 9],
    range_lmn: [f64; 6],
    matrix_lmn: [f64; 9],
    /// XYZ (at the space's white) to linear sRGB: the Bradford adaptation to
    /// D50 and the inverse of [`SRGB_TO_D50`], as one matrix.
    to_rgb: [f64; 9],
    /// A `CIEBasedDEF(G)` space's grid.
    grid: Option<Grid>,
}

impl Space {
    /// Components a colour has.
    pub(crate) fn n(&self) -> usize {
        self.family.n()
    }

    /// The components' ranges: lo, hi for each.
    pub(crate) fn range(&self) -> &[f64] {
        &self.range[..2 * self.n()]
    }

    /// Component `k` clamped into its range, as `setcolor` keeps it (a NaN
    /// is the low end).
    pub(crate) fn clamp(&self, k: usize, v: f64) -> f64 {
        let (lo, hi) = (self.range[2 * k], self.range[2 * k + 1]);
        if v.is_nan() { lo } else { v.clamp(lo, hi) }
    }

    /// The initial colour: each component 0 clamped into its range (gs).
    pub(crate) fn initial(&self) -> Vec<f64> {
        (0..self.n()).map(|k| self.clamp(k, 0.0)).collect()
    }

    /// The colour `c` (one component per [`Space::n`]) as sRGB, each 0..1.
    pub(crate) fn rgb(&self, c: &[f64]) -> (f64, f64, f64) {
        let comp = |k: usize| self.clamp(k, c.get(k).copied().unwrap_or(0.0));
        let xyz = match (&self.grid, self.family) {
            (Some(grid), _) => {
                let mut t = [0.0; 4];
                for (k, slot) in t.iter_mut().enumerate().take(self.n()) {
                    let (lo, hi) = (self.range[2 * k], self.range[2 * k + 1]);
                    *slot = if hi > lo {
                        (comp(k) - lo) / (hi - lo)
                    } else {
                        0.0
                    };
                }
                grid.eval(&t[..self.n()])
            }
            (None, Family::A) => {
                let a = self.curves[0].eval(comp(0));
                let m = &self.matrix;
                self.lmn_to_xyz([a * m[0], a * m[1], a * m[2]])
            }
            (None, _) => self.abc_to_xyz([comp(0), comp(1), comp(2)]),
        };
        let rgb = mat_vec(&self.to_rgb, xyz);
        (encode(rgb[0]), encode(rgb[1]), encode(rgb[2]))
    }

    /// ABC to XYZ: the `RangeABC` clamp, `DecodeABC`, `MatrixABC`, then the
    /// LMN stages.
    fn abc_to_xyz(&self, abc: [f64; 3]) -> [f64; 3] {
        let mut d = [0.0; 3];
        for (k, slot) in d.iter_mut().enumerate() {
            let (lo, hi) = (self.range_abc[2 * k], self.range_abc[2 * k + 1]);
            let v = if abc[k].is_nan() {
                lo
            } else {
                abc[k].clamp(lo, hi)
            };
            *slot = self.curves[k].eval(v);
        }
        self.lmn_to_xyz(row_mul(&self.matrix, d))
    }

    /// LMN to XYZ: the `RangeLMN` clamp, `DecodeLMN`, `MatrixLMN`.
    fn lmn_to_xyz(&self, lmn: [f64; 3]) -> [f64; 3] {
        let mut dl = [0.0; 3];
        for (k, slot) in dl.iter_mut().enumerate() {
            let (lo, hi) = (self.range_lmn[2 * k], self.range_lmn[2 * k + 1]);
            let v = if lmn[k].is_nan() {
                lo
            } else {
                lmn[k].clamp(lo, hi)
            };
            *slot = self.curves[3 + k].eval(v);
        }
        row_mul(&self.matrix_lmn, dl)
    }
}

/// `[a b c]` times a PostScript 3x3 matrix given row by row: `[a b c] x M`,
/// the product the PLRM's `MatrixABC` and `MatrixLMN` define.
fn row_mul(m: &[f64; 9], v: [f64; 3]) -> [f64; 3] {
    [
        v[0] * m[0] + v[1] * m[3] + v[2] * m[6],
        v[0] * m[1] + v[1] * m[4] + v[2] * m[7],
        v[0] * m[2] + v[1] * m[5] + v[2] * m[8],
    ]
}

/// A column-vector matrix product, `M x v`, `m` row by row.
fn mat_vec(m: &[f64; 9], v: [f64; 3]) -> [f64; 3] {
    [
        m[0] * v[0] + m[1] * v[1] + m[2] * v[2],
        m[3] * v[0] + m[4] * v[1] + m[5] * v[2],
        m[6] * v[0] + m[7] * v[1] + m[8] * v[2],
    ]
}

fn mat_mul(a: &[f64; 9], b: &[f64; 9]) -> [f64; 9] {
    let mut out = [0.0; 9];
    for r in 0..3 {
        for c in 0..3 {
            out[3 * r + c] = (0..3).map(|k| a[3 * r + k] * b[3 * k + c]).sum();
        }
    }
    out
}

/// The inverse of `m`; the identity for a singular one (not reached: the
/// matrices inverted here are constants).
fn invert(m: &[f64; 9]) -> [f64; 9] {
    let [a, b, c, d, e, f, g, h, i] = *m;
    let det = a * (e * i - f * h) - b * (d * i - f * g) + c * (d * h - e * g);
    if det == 0.0 || !det.is_finite() {
        return [1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0];
    }
    [
        (e * i - f * h) / det,
        (c * h - b * i) / det,
        (b * f - c * e) / det,
        (f * g - d * i) / det,
        (a * i - c * g) / det,
        (c * d - a * f) / det,
        (d * h - e * g) / det,
        (b * g - a * h) / det,
        (a * e - b * d) / det,
    ]
}

/// XYZ at `white` to linear sRGB: Bradford to D50, then the D50 sRGB matrix
/// inverted.
fn xyz_to_rgb(white: &[f64; 3]) -> [f64; 9] {
    let src = mat_vec(&BRADFORD, *white);
    let dst = mat_vec(&BRADFORD, D50);
    let scale = [
        dst[0] / src[0],
        0.0,
        0.0,
        0.0,
        dst[1] / src[1],
        0.0,
        0.0,
        0.0,
        dst[2] / src[2],
    ];
    let adapt = mat_mul(&invert(&BRADFORD), &mat_mul(&scale, &BRADFORD));
    // Each row scaled so sRGB white is exactly D50 (the published matrix's
    // rows sum to it only to four places), so a neutral stays neutral, as in
    // gs.
    let mut to_xyz = SRGB_TO_D50;
    for (row, white) in to_xyz.chunks_mut(3).zip(D50) {
        let sum: f64 = row.iter().sum();
        row.iter_mut().for_each(|v| *v *= white / sum);
    }
    mat_mul(&invert(&to_xyz), &adapt)
}

/// A linear sRGB value, clamped to 0..1, through the sRGB curve.
fn encode(v: f64) -> f64 {
    let v = if v.is_nan() { 0.0 } else { v.clamp(0.0, 1.0) };
    if v <= 0.003_130_8 {
        12.92 * v
    } else {
        1.055 * crate::fmath::powf(v, 1.0 / 2.4) - 0.055
    }
}

/// An XYZ component as a grid node keeps it: clamped into what an ICC table
/// holds and cut to 16 bits, as gs's `gsicc_create_clut` stores it (and lcms
/// reads it back, 1.0 at 32768).
fn quantize_xyz(v: f64) -> f32 {
    let t = if v.is_nan() {
        0.0
    } else {
        (v / XYZ_MAX).clamp(0.0, 1.0)
    };
    ((t * 65535.0).floor() / 32768.0) as f32
}

// ------------------------------------------------------------ validation

const IDENTITY: [f64; 9] = [1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0];
const UNIT_RANGE: [f64; 8] = [0.0, 1.0, 0.0, 1.0, 0.0, 1.0, 0.0, 1.0];
const UNIT_RANGE3: [f64; 6] = [0.0, 1.0, 0.0, 1.0, 0.0, 1.0];

type Dict = crate::object::Dict;

/// A dictionary value as gs's first checking stage sees it: `None` when the
/// key is absent or null (the stage skips it; reading the parameter later
/// finds the null and stops with a `typecheck`, [`set_stage`]).
fn present(dict: &Dict, key: &str) -> Option<Object> {
    dict.get(key).filter(|v| !matches!(v.value, Value::Null))
}

/// The array an object is, packed or not (gs's `r_is_array`).
fn array_of(o: &Object) -> Option<&crate::object::PsArray> {
    match &o.value {
        Value::Array(a) => Some(a),
        _ => None,
    }
}

/// `len` numbers from `a`, as gs's `get_cie_param_array` reads them: a
/// non-number is a `typecheck`, and one past +-10000 a `limitcheck`.
fn param_numbers(a: &crate::object::PsArray, len: usize, out: &mut [f64]) -> Result<(), PsError> {
    for (i, slot) in out.iter_mut().enumerate().take(len) {
        let v = a
            .get(i)
            .and_then(|o| o.num())
            .ok_or(PsError::Typecheck)?
            .to_f64();
        let f = v as f32;
        // A NaN passes, as in gs (both its comparisons are false).
        if !f.is_nan() && !(-NUMBER_MAX..=NUMBER_MAX).contains(&f) {
            return Err(PsError::Limitcheck);
        }
        *slot = v;
    }
    Ok(())
}

/// An array of `len` numbers at `key`, checked as gs's first stage checks
/// one: not an array is a `typecheck`, the wrong length a `rangecheck`
/// (before the elements), then the elements. `false` when it is absent or
/// null.
fn numbers(dict: &Dict, key: &str, len: usize, out: &mut [f64]) -> Result<bool, PsError> {
    let Some(v) = present(dict, key) else {
        return Ok(false);
    };
    let a = array_of(&v).ok_or(PsError::Typecheck)?;
    if a.len() != len {
        return Err(PsError::Rangecheck);
    }
    param_numbers(a, len, out)?;
    Ok(true)
}

/// A range array: pairs with each low end at most its high end (compared as
/// gs's floats).
///
/// The endpoints are kept as gs keeps them, 32-bit reals: compared in that
/// precision, a pair could otherwise pass the check and still be reversed.
fn range(dict: &Dict, key: &str, len: usize, out: &mut [f64]) -> Result<(), PsError> {
    if numbers(dict, key, len, out)? {
        for v in out[..len].iter_mut() {
            *v = f64::from(*v as f32);
        }
        if out[..len]
            .chunks(2)
            .any(|p| p[1] < p[0] || p[0].is_nan() || p[1].is_nan())
        {
            return Err(PsError::Rangecheck);
        }
    }
    Ok(())
}

/// Whether `o` is a procedure (an executable array, packed or not).
fn is_proc(o: &Object) -> bool {
    o.executable && matches!(o.value, Value::Array(_))
}

/// Procedures at `key` (`DecodeABC`, `DecodeLMN`, `DecodeDEF(G)`), one per
/// slot of `out`: an array of that length (`rangecheck` otherwise,
/// `typecheck` for a value that is not an array) whose elements are
/// procedures (`typecheck`).
fn procedures(dict: &Dict, key: &str, out: &mut [Option<Object>]) -> Result<(), PsError> {
    let Some(v) = present(dict, key) else {
        return Ok(());
    };
    let a = array_of(&v).ok_or(PsError::Typecheck)?;
    if a.len() != out.len() {
        return Err(PsError::Rangecheck);
    }
    for (i, slot) in out.iter_mut().enumerate() {
        let p = a.get(i).ok_or(PsError::Typecheck)?;
        if !is_proc(&p) {
            return Err(PsError::Typecheck);
        }
        *slot = Some(p);
    }
    Ok(())
}

/// The first checking stage for the keys every family has
/// (`validatecieabcspace`, `validatecieaspace`): `WhitePoint` (required,
/// `undefined`; X and Z at least 0 and Y exactly 1), the ABC (or A) keys,
/// `RangeLMN`, `DecodeLMN`, `MatrixLMN`, then `BlackPoint` (its form only).
fn validate_common(dict: &Dict, spec: &mut Spec) -> Result<(), PsError> {
    let Some(wp) = present(dict, "WhitePoint") else {
        return Err(PsError::Undefined("WhitePoint".to_string()));
    };
    let a = array_of(&wp).ok_or(PsError::Typecheck)?;
    if a.len() != 3 {
        return Err(PsError::Rangecheck);
    }
    param_numbers(a, 3, &mut spec.white)?;
    let w = spec.white.map(|v| v as f32);
    if w[0] < 0.0 || w[1] != 1.0 || w[2] < 0.0 {
        return Err(PsError::Rangecheck);
    }
    if spec.family == Family::A {
        range(dict, "RangeA", 2, &mut spec.range_abc)?;
        if let Some(p) = present(dict, "DecodeA") {
            if !is_proc(&p) {
                return Err(PsError::Typecheck);
            }
            spec.decode[0] = Some(p);
        }
        let mut m = [1.0; 3];
        numbers(dict, "MatrixA", 3, &mut m)?;
        spec.matrix = [m[0], m[1], m[2], 0.0, 0.0, 0.0, 0.0, 0.0, 0.0];
    } else {
        range(dict, "RangeABC", 6, &mut spec.range_abc)?;
        procedures(dict, "DecodeABC", &mut spec.decode[..3])?;
        numbers(dict, "MatrixABC", 9, &mut spec.matrix)?;
    }
    range(dict, "RangeLMN", 6, &mut spec.range_lmn)?;
    procedures(dict, "DecodeLMN", &mut spec.decode[3..6])?;
    numbers(dict, "MatrixLMN", 9, &mut spec.matrix_lmn)?;
    let mut black = [0.0; 3];
    numbers(dict, "BlackPoint", 3, &mut black)?;
    Ok(())
}

/// The first stage's look at a `CIEBasedDEF` `Table` (`validateciedefspace`):
/// an array of 4, three numbers each above 1, an array of that many strings
/// of `3 x NI x NJ` bytes. gs compares the dimensions as reals here; the
/// second stage wants integers.
fn validate_def_table(t: &Object, walked: &mut usize) -> Result<(), PsError> {
    let a = array_of(t).ok_or(PsError::Typecheck)?;
    if a.len() != 4 {
        return Err(PsError::Rangecheck);
    }
    let mut d = [0.0; 3];
    param_numbers(a, 3, &mut d)?;
    let d = d.map(|v| v as f32);
    if d.iter().any(|&v| v <= 1.0) {
        return Err(PsError::Rangecheck);
    }
    let strings = a.get(3).ok_or(PsError::Rangecheck)?;
    let s = array_of(&strings).ok_or(PsError::Typecheck)?;
    if s.len() as f32 != d[0] {
        return Err(PsError::Rangecheck);
    }
    let nbytes = 3.0 * d[1] * d[2];
    *walked += s.len();
    for i in 0..s.len() {
        match s.get(i).map(|o| o.value) {
            Some(Value::String(st)) if st.len() as f32 == nbytes => {}
            Some(Value::String(_)) => return Err(PsError::Rangecheck),
            _ => return Err(PsError::Typecheck),
        }
    }
    Ok(())
}

/// The first stage's look at a `CIEBasedDEFG` `Table`
/// (`validateciedefgspace`): an array of 5, four integers each above 1, an
/// array of `NH` arrays. gs reads element `i` of the `i`th array where it
/// means each element, so only that string is checked here, and an `i` past
/// that array's end is a `rangecheck`. gs stops so even when the table is
/// correct (`NH` above `NI`, the arrays the right length), which pscat does
/// not copy: the second stage checks every string.
fn validate_defg_table(t: &Object, walked: &mut usize) -> Result<(), PsError> {
    let a = array_of(t).ok_or(PsError::Typecheck)?;
    if a.len() != 5 {
        return Err(PsError::Rangecheck);
    }
    let mut d = [0i64; 4];
    for (i, slot) in d.iter_mut().enumerate() {
        match a.get(i).map(|o| o.value) {
            Some(Value::Integer(n)) => *slot = n,
            _ => return Err(PsError::Typecheck),
        }
    }
    if d.iter().any(|&v| v <= 1) {
        return Err(PsError::Rangecheck);
    }
    if d[0].saturating_mul(d[1]) > MAX_TABLE_STRINGS {
        return Err(PsError::Limitcheck);
    }
    let outer = a.get(4).ok_or(PsError::Rangecheck)?;
    let o = array_of(&outer).ok_or(PsError::Typecheck)?;
    if o.len() as i64 != d[0] {
        return Err(PsError::Rangecheck);
    }
    let nbytes = 3.0 * d[2] as f32 * d[3] as f32;
    *walked += o.len();
    for i in 0..o.len() {
        let inner = o.get(i).ok_or(PsError::Rangecheck)?;
        let inner = array_of(&inner).ok_or(PsError::Typecheck)?;
        match inner.get(i).map(|o| o.value) {
            // Past the end of an array of the right length: a correct table
            // with `NH` above `NI`, which gs refuses here.
            None if inner.len() as i64 == d[1] => {}
            None => return Err(PsError::Rangecheck),
            Some(Value::String(st)) if st.len() as f32 == nbytes => {}
            Some(Value::String(_)) => return Err(PsError::Rangecheck),
            _ => return Err(PsError::Typecheck),
        }
    }
    Ok(())
}

/// The second checking stage: reading each parameter as the space is set
/// (gs's `ciedef(g)space`, `cie_abc_param`, `cie_a_param`,
/// `cie_table_param`). It catches what the first let through: a null value
/// (`typecheck`), a packed array where gs wants a plain one (`typecheck`), a
/// `WhitePoint` X or Z of 0 or a negative `BlackPoint` (`rangecheck`), and a
/// Table dimension that is not an integer (`typecheck`) or is past 65535
/// (`rangecheck`).
fn set_stage(dict: &Dict, spec: &mut Spec, walked: &mut usize) -> Result<(), PsError> {
    let fam = spec.family;
    let null = |key: &str| matches!(dict.get(key).map(|v| v.value), Some(Value::Null));
    let typecheck_if = |bad: bool| {
        if bad { Err(PsError::Typecheck) } else { Ok(()) }
    };
    // A procedure array gs reads with `check_array_only`: plain arrays only.
    let packed = |key: &str| dict.get(key).is_some_and(|v| v.packed);
    let table = dict.get("Table");
    if fam.table_n() > 0 {
        typecheck_if(table.as_ref().is_some_and(|t| t.packed))?;
    }
    let (r, m) = if fam == Family::A {
        ("RangeA", "MatrixA")
    } else {
        ("RangeABC", "MatrixABC")
    };
    for key in [r, m, "RangeLMN", "MatrixLMN", "BlackPoint"] {
        typecheck_if(null(key))?;
    }
    let mut black = [0.0; 3];
    numbers(dict, "BlackPoint", 3, &mut black)?;
    let w = spec.white.map(|v| v as f32);
    if w[0] <= 0.0 || w[1] != 1.0 || w[2] <= 0.0 || black.iter().any(|&v| (v as f32) < 0.0) {
        return Err(PsError::Rangecheck);
    }
    typecheck_if(null("DecodeLMN") || packed("DecodeLMN"))?;
    if fam == Family::A {
        typecheck_if(null("DecodeA"))?;
    } else {
        typecheck_if(null("DecodeABC") || packed("DecodeABC"))?;
    }
    let (rd, dd, rh) = match fam {
        Family::Def => ("RangeDEF", "DecodeDEF", "RangeHIJ"),
        Family::Defg => ("RangeDEFG", "DecodeDEFG", "RangeHIJK"),
        _ => return Ok(()),
    };
    typecheck_if(null(rd) || null(rh))?;
    let t = table.ok_or(PsError::Rangecheck)?;
    spec.table = Some(table_stage(&t, fam.table_n(), walked)?);
    typecheck_if(null(dd) || packed(dd))?;
    Ok(())
}

/// gs's `cie_table_param`: each dimension an integer (`typecheck`) from 2 to
/// 65535 (`rangecheck`), then the arrays (plain, `typecheck`; the right
/// length, `rangecheck`) and their strings (`typecheck`; readable,
/// `invalidaccess`; `3 x` the last two dimensions long, `rangecheck`).
fn table_stage(t: &Object, n: usize, walked: &mut usize) -> Result<Table, PsError> {
    let a = array_of(t).ok_or(PsError::Typecheck)?;
    let mut dims = [1usize; 4];
    for (i, slot) in dims.iter_mut().enumerate().take(n) {
        match a.get(i).map(|o| o.value) {
            Some(Value::Integer(d)) if (2..=DIM_MAX).contains(&d) => *slot = d as usize,
            Some(Value::Integer(_)) => return Err(PsError::Rangecheck),
            _ => return Err(PsError::Typecheck),
        }
    }
    let nbytes = 3 * dims[n - 2] * dims[n - 1];
    let mut strings = |arr: &Object, count: usize| -> Result<(), PsError> {
        let s = array_of(arr).ok_or(PsError::Typecheck)?;
        if arr.packed {
            return Err(PsError::Typecheck);
        }
        if s.len() != count {
            return Err(PsError::Rangecheck);
        }
        *walked += count;
        for i in 0..count {
            let o = s.get(i).ok_or(PsError::Rangecheck)?;
            match &o.value {
                // gs's `check_read_type`: a `noaccess` string is refused.
                Value::String(_) if o.noaccess => return Err(PsError::InvalidAccess),
                Value::String(st) if st.len() == nbytes => {}
                Value::String(_) => return Err(PsError::Rangecheck),
                _ => return Err(PsError::Typecheck),
            }
        }
        Ok(())
    };
    let body = a.get(n).ok_or(PsError::Rangecheck)?;
    if n == 3 {
        strings(&body, dims[0])?;
    } else {
        let o = array_of(&body).ok_or(PsError::Typecheck)?;
        if body.packed {
            return Err(PsError::Typecheck);
        }
        if o.len() != dims[0] {
            return Err(PsError::Rangecheck);
        }
        for i in 0..dims[0] {
            strings(&o.get(i).ok_or(PsError::Rangecheck)?, dims[1])?;
        }
    }
    Ok(Table {
        n,
        dims,
        src: t.clone(),
        bytes: None,
    })
}

/// Read and check `[/CIEBasedABC dict]` (or `A`, `DEF`, `DEFG`), in gs
/// 10.07.1's order (probed pairwise against gs, and read from its source):
/// the operand's length (2, else `rangecheck`), the dictionary (`typecheck`),
/// then two stages. The first (gs's `validate*space`): `WhitePoint`, the ABC
/// (or A) keys, the LMN keys and `BlackPoint` ([`validate_common`]), then for
/// `CIEBasedDEF(G)` the `Table` (required: `rangecheck`), `RangeDEF(G)`,
/// `DecodeDEF(G)` and `RangeHIJ(K)`. Each key is checked whole before the
/// next, and a number past +-10000 is a `limitcheck`. The second is
/// [`set_stage`]. `walked` counts the table's strings and arrays read, for
/// the caller to charge whether or not the space is good.
pub(crate) fn parse(obj: &Object, walked: &mut usize) -> Result<Spec, PsError> {
    let fam = family(obj).ok_or(PsError::Typecheck)?;
    let Value::Array(a) = &obj.value else {
        return Err(PsError::Typecheck);
    };
    if a.len() != 2 {
        return Err(PsError::Rangecheck);
    }
    let Some(Value::Dict(d)) = a.get(1).map(|o| o.value) else {
        return Err(PsError::Typecheck);
    };
    let dict = d.borrow();
    let mut spec = Spec {
        family: fam,
        range: UNIT_RANGE,
        range_abc: UNIT_RANGE3,
        matrix: IDENTITY,
        range_lmn: UNIT_RANGE3,
        matrix_lmn: IDENTITY,
        white: [0.0; 3],
        range_hij: UNIT_RANGE,
        decode: Default::default(),
        table: None,
    };
    validate_common(&dict, &mut spec)?;
    match fam {
        Family::A | Family::Abc => {
            let n = 2 * fam.n();
            spec.range[..n].copy_from_slice(&spec.range_abc[..n]);
        }
        Family::Def => {
            validate_def_table(&dict.get("Table").ok_or(PsError::Rangecheck)?, walked)?;
            // gs: a null `RangeDEF` is a `typecheck` here (its null test reads
            // the wrong variable), unlike every other key.
            if matches!(dict.get("RangeDEF").map(|v| v.value), Some(Value::Null)) {
                return Err(PsError::Typecheck);
            }
            range(&dict, "RangeDEF", 6, &mut spec.range)?;
            procedures(&dict, "DecodeDEF", &mut spec.decode[6..9])?;
            range(&dict, "RangeHIJ", 6, &mut spec.range_hij)?;
        }
        Family::Defg => {
            validate_defg_table(&dict.get("Table").ok_or(PsError::Rangecheck)?, walked)?;
            range(&dict, "RangeDEFG", 8, &mut spec.range)?;
            procedures(&dict, "DecodeDEFG", &mut spec.decode[6..10])?;
            range(&dict, "RangeHIJK", 8, &mut spec.range_hij)?;
        }
    }
    set_stage(&dict, &mut spec, walked)?;
    Ok(spec)
}

impl Table {
    /// The strings in table order, each handed to `f` until it says stop;
    /// `false` when one is missing or has the wrong length (the table was
    /// checked, so only a table changed since gets there).
    fn each_string(&self, mut f: impl FnMut(&[u8]) -> bool) -> bool {
        let n = self.n;
        let nbytes = 3 * self.dims[n - 2] * self.dims[n - 1];
        let Value::Array(a) = &self.src.value else {
            return false;
        };
        let Some(Value::Array(body)) = a.get(n).map(|o| o.value) else {
            return false;
        };
        let mut visit = |o: Object| match &o.value {
            Value::String(s) if s.len() == nbytes => f(&s.borrow_bytes()),
            _ => false,
        };
        if n == 3 {
            return (0..self.dims[0]).all(|h| body.get(h).is_some_and(&mut visit));
        }
        (0..self.dims[0]).all(|h| match body.get(h).map(|o| o.value) {
            Some(Value::Array(inner)) => {
                (0..self.dims[1]).all(|i| inner.get(i).is_some_and(&mut visit))
            }
            _ => false,
        })
    }

    /// Bytes the table holds.
    fn len(&self) -> usize {
        self.dims.iter().fold(3usize, |p, &d| p.saturating_mul(d))
    }

    /// Whether the table's strings hold `bytes`; `scanned` counts what was
    /// compared.
    fn same_bytes(&self, bytes: &[u8], scanned: &mut usize) -> bool {
        if bytes.len() != self.len() {
            return false;
        }
        let mut at = 0;
        self.each_string(|s| {
            *scanned += s.len();
            let same = bytes.get(at..at + s.len()) == Some(s);
            at += s.len();
            same
        })
    }
}

impl Spec {
    /// Every number the conversion reads, as bits, for the cache key.
    fn nums(&self) -> Vec<u64> {
        let dims = self
            .table
            .as_ref()
            .map_or([0.0; 4], |t| t.dims.map(|d| d as f64));
        self.range
            .iter()
            .chain(&self.range_abc)
            .chain(&self.matrix)
            .chain(&self.range_lmn)
            .chain(&self.matrix_lmn)
            .chain(&self.white)
            .chain(&self.range_hij)
            .chain(&dims)
            .map(|v| v.to_bits())
            .collect()
    }

    /// Bytes the space's table holds (0 without one).
    pub(crate) fn table_bytes(&self) -> usize {
        self.table.as_ref().map_or(0, Table::len)
    }

    /// Nodes along each axis of the space's grid: `max(9, the dimension)`
    /// (gs's `gsicc_create_mashed_clut`).
    fn grid_dims(t: &Table) -> [usize; 4] {
        let mut g = [1; 4];
        for (slot, &d) in g.iter_mut().zip(&t.dims).take(t.n) {
            *slot = d.max(GRID_MIN);
        }
        g
    }

    /// Nodes of the space's grid (0 without a table); `None` past what a
    /// `usize` counts.
    fn grid_nodes(&self) -> Option<usize> {
        let Some(t) = &self.table else {
            return Some(0);
        };
        Self::grid_dims(t)
            .iter()
            .try_fold(1usize, |p, &d| p.checked_mul(d))
    }

    /// Bytes the built space takes, for the memory check made before one is
    /// built: its curves, its grid and the copy of its table (`usize::MAX`
    /// past what a `usize` counts).
    pub(crate) fn space_bytes(&self) -> usize {
        let curves = 10 * SAMPLES * std::mem::size_of::<f32>();
        self.grid_nodes()
            .and_then(|n| n.checked_mul(3 * std::mem::size_of::<f32>()))
            .and_then(|grid| grid.checked_add(std::mem::size_of::<Space>() + curves))
            .and_then(|b| b.checked_add(self.table_bytes()))
            .unwrap_or(usize::MAX)
    }

    /// The work of building the grid, in steps: a node reads `2^n` table
    /// entries, and a step stands for 64 of them (0 without a table).
    pub(crate) fn grid_steps(&self) -> u64 {
        let Some(t) = &self.table else {
            return 0;
        };
        let nodes = self.grid_nodes().unwrap_or(usize::MAX);
        (nodes.saturating_mul(1 << t.n) / 64) as u64
    }

    /// Copy the table's bytes (once). The caller asked the memory cap for
    /// [`Spec::table_bytes`] first.
    pub(crate) fn copy_table(&mut self) -> Result<(), PsError> {
        let Some(t) = &mut self.table else {
            return Ok(());
        };
        if t.bytes.is_some() {
            return Ok(());
        }
        let mut out = Vec::new();
        // alloc-checked: `space_bytes()`, which counts the table, was asked
        // of the memory cap (`ops::color::find_cie`).
        out.try_reserve_exact(t.len())
            .map_err(|_| PsError::Limitcheck)?;
        if !t.each_string(|s| {
            out.extend_from_slice(s);
            true
        }) {
            return Err(PsError::Rangecheck);
        }
        t.bytes = Some(out.into());
        Ok(())
    }

    /// What [`Spec::key`] would copy, without copying it: the procedure
    /// elements (counted out of `budget`) and their strings' bytes, or `None`
    /// when the key would not be made. The table is shared with the space,
    /// not copied again.
    pub(crate) fn key_size(&self, budget: &mut usize) -> Option<usize> {
        let mut bytes = 0;
        self.decode
            .iter()
            .flatten()
            .all(|p| crate::tint::copy_deep_size(p, budget, 0, &mut bytes))
            .then_some(bytes)
    }

    /// The cache key: a copy of the numbers and procedures, and the table's
    /// bytes ([`Spec::copy_table`] first). `None` when the procedures are too
    /// large to copy within `budget` elements (counted out of it).
    pub(crate) fn key(&self, budget: &mut usize) -> Option<Key> {
        let procs = self
            .decode
            .iter()
            .map(|p| match p {
                None => Some(None),
                Some(p) => crate::tint::copy_deep(p, budget, 0).map(Some),
            })
            .collect::<Option<Vec<_>>>()?;
        let table = match &self.table {
            None => None,
            Some(t) => Some(t.bytes.clone()?),
        };
        Some(Key {
            family: self.family,
            nums: self.nums(),
            procs,
            table,
        })
    }

    /// The slots of the procedures to sample, in the order gs calls them:
    /// (G,) F, E, D, then N, M, L, then C, B, A.
    fn order(&self) -> Vec<usize> {
        [9, 8, 7, 6, 5, 4, 3, 2, 1, 0]
            .into_iter()
            .filter(|&i| self.decode[i].is_some())
            .collect()
    }

    /// The input range of slot `i`'s procedure.
    fn domain(&self, i: usize) -> (f64, f64) {
        match i {
            0..3 => (self.range_abc[2 * i], self.range_abc[2 * i + 1]),
            3..6 => (self.range_lmn[2 * (i - 3)], self.range_lmn[2 * (i - 3) + 1]),
            _ => (self.range[2 * (i - 6)], self.range[2 * (i - 6) + 1]),
        }
    }

    /// The space, from the samples of each procedure (`tables[i]` for slot
    /// `i`; `None` where there is no procedure), with its grid for a table.
    fn build(
        &self,
        tables: &mut [Option<Box<[f32]>>; 10],
        poll: &mut dyn FnMut() -> Result<(), PsError>,
    ) -> Result<Space, PsError> {
        let mut curve = |i: usize| match tables[i].take() {
            None => Curve::Identity,
            Some(v) => {
                let (lo, hi) = self.domain(i);
                Curve::Table { lo, hi, v }
            }
        };
        let curves: [Curve; 6] = std::array::from_fn(&mut curve);
        let pre: [Curve; 4] = std::array::from_fn(|i| curve(6 + i));
        let mut space = Space {
            family: self.family,
            range: self.range,
            range_abc: self.range_abc,
            curves,
            matrix: self.matrix,
            range_lmn: self.range_lmn,
            matrix_lmn: self.matrix_lmn,
            to_rgb: xyz_to_rgb(&self.white),
            grid: None,
        };
        if let Some(t) = &self.table {
            space.grid = Some(self.grid(&space, &pre, t, poll)?);
        }
        Ok(space)
    }

    /// The grid gs's `gsicc_create_clut` makes of a `CIEBasedDEF(G)` space:
    /// `max(9, the dimension)` nodes along each axis, evenly over the
    /// components' ranges, each node's colour through the PLRM's stages to
    /// XYZ ([`Spec::node_xyz`]). (gs places the nodes of every axis by the
    /// first axis's count, which scrambles a table whose dimensions differ
    /// when one is above 9; pscat places each axis's by its own.)
    /// `poll` looks at the time limit every [`GRID_POLL`] nodes (the steps
    /// were charged before).
    fn grid(
        &self,
        space: &Space,
        pre: &[Curve; 4],
        t: &Table,
        poll: &mut dyn FnMut() -> Result<(), PsError>,
    ) -> Result<Grid, PsError> {
        let n = t.n;
        let dims = Self::grid_dims(t);
        let nodes = self.grid_nodes().ok_or(PsError::Limitcheck)?;
        let bytes = t.bytes.as_deref().ok_or(PsError::Limitcheck)?;
        let mut xyz = Vec::new();
        // alloc-checked: `space_bytes()` (the grid with it) was asked of the
        // memory cap before the space was sampled (`ops::color::find_cie`).
        xyz.try_reserve_exact(nodes.saturating_mul(3))
            .map_err(|_| PsError::Limitcheck)?;
        let mut c = [0.0; 4];
        for node in 0..nodes {
            if node % GRID_POLL == GRID_POLL - 1 {
                poll()?;
            }
            let mut rest = node;
            for k in (0..n).rev() {
                let g = dims[k];
                let j = rest % g;
                rest /= g;
                let (lo, hi) = (self.range[2 * k] as f32, self.range[2 * k + 1] as f32);
                // gs's sample positions are 32-bit reals.
                c[k] = f64::from((j as f32 / (g - 1) as f32) * (hi - lo) + lo);
            }
            let v = self.node_xyz(space, pre, t, bytes, &c[..n]);
            xyz.extend(v.map(quantize_xyz));
        }
        Ok(Grid {
            n,
            dims,
            xyz: xyz.into_boxed_slice(),
        })
    }

    /// The PLRM's stages for one colour of a `CIEBasedDEF(G)` space, to XYZ:
    /// each component through its `DecodeDEF(G)` procedure, clamped into
    /// `RangeHIJ(K)` and mapped onto the table's indices, the table looked up
    /// multilinearly, its bytes mapped onto `RangeABC`, then the ABC stages.
    fn node_xyz(
        &self,
        space: &Space,
        pre: &[Curve; 4],
        t: &Table,
        bytes: &[u8],
        c: &[f64],
    ) -> [f64; 3] {
        let n = c.len();
        let mut i0 = [0usize; 4];
        let mut f = [0.0; 4];
        for k in 0..n {
            let (lo, hi) = (self.range_hij[2 * k], self.range_hij[2 * k + 1]);
            let h = pre[k].eval(c[k]);
            let h = if h.is_nan() { lo } else { h.clamp(lo, hi) };
            let last = t.dims[k] - 1;
            let p = if hi > lo {
                (h - lo) / (hi - lo) * last as f64
            } else {
                0.0
            };
            i0[k] = (p as usize).min(last - 1);
            f[k] = p - i0[k] as f64;
        }
        let mut abc = [0.0; 3];
        for corner in 0..(1usize << n) {
            let mut w = 1.0;
            let mut at = 0;
            for k in 0..n {
                let up = (corner >> (n - 1 - k)) & 1;
                w *= if up == 1 { f[k] } else { 1.0 - f[k] };
                at = at * t.dims[k] + i0[k] + up;
            }
            if w == 0.0 {
                continue;
            }
            for (q, slot) in abc.iter_mut().enumerate() {
                let b = bytes.get(3 * at + q).copied().unwrap_or(0);
                *slot += w * f64::from(b) / 255.0;
            }
        }
        for (k, v) in abc.iter_mut().enumerate() {
            let (lo, hi) = (self.range_abc[2 * k], self.range_abc[2 * k + 1]);
            *v = lo + *v * (hi - lo);
        }
        space.abc_to_xyz(abc)
    }

    /// The space at once, for one with no procedures.
    pub(crate) fn build_plain(
        &self,
        poll: &mut dyn FnMut() -> Result<(), PsError>,
    ) -> Option<Result<Space, PsError>> {
        self.decode
            .iter()
            .all(Option::is_none)
            .then(|| self.build(&mut Default::default(), poll))
    }
}

/// What a finished sampling run installs.
pub(crate) enum Then {
    /// The space itself; `src` is the operand `currentcolorspace` gives back.
    Space { src: Object },
    /// An Indexed space over it: each entry converted now.
    Indexed {
        hival: u32,
        lookup: Vec<u8>,
        src: Object,
    },
    /// The space alone, for an operator that runs again once it is sampled
    /// (#1731): the alternate of a Separation or DeviceN space, a Pattern
    /// base, a shading's space. `src` is the space's array; the operator finds
    /// the space by it (`Interp::pending_cie`).
    Pending { src: Object },
}

/// What a sampling run asks of the machine next.
pub(crate) enum Step {
    /// Call the procedure with this operand.
    Call(f64, Object),
    /// Every procedure sampled.
    Done,
}

/// A space's procedures being sampled: the loop the interpreter keeps on its
/// execution stack (`PostOp::Cie`). Each call's result is the top operand,
/// which must be a number (`typecheck`; none at all is a `stackunderflow`),
/// and anything else the call left above the operands it found is dropped.
/// Nothing is installed until the last call is in, so an error leaves the
/// colour space as it was.
pub(crate) struct Run {
    spec: Spec,
    key: Option<Key>,
    order: Vec<usize>,
    /// Index into `order` of the procedure being sampled.
    which: usize,
    /// Calls made to it so far.
    k: usize,
    /// The operand stack's depth when its first call was made.
    base: usize,
    current: Vec<f32>,
    tables: [Option<Box<[f32]>>; 10],
    then: Option<Then>,
}

/// A finished run: the space, its cache key and what to install.
pub(crate) type Finished = (Rc<Space>, Option<Key>, Option<Then>);

impl Run {
    pub(crate) fn new(spec: Spec, key: Option<Key>, then: Then) -> Run {
        let order = spec.order();
        Run {
            spec,
            key,
            order,
            which: 0,
            k: 0,
            base: 0,
            current: Vec::new(),
            tables: Default::default(),
            then: Some(then),
        }
    }

    /// The input of call `k` over `(lo, hi)`, as gs hands it over: a 32-bit
    /// real.
    fn input(k: usize, (lo, hi): (f64, f64)) -> f64 {
        let x = lo + (hi - lo) * k as f64 / (SAMPLES - 1) as f64;
        f64::from(x as f32)
    }

    /// The next call, or `Done`. An error leaves the operand stack as the
    /// call left it.
    pub(crate) fn step(&mut self, ostack: &mut Vec<Object>) -> Result<Step, PsError> {
        loop {
            let Some(&slot) = self.order.get(self.which) else {
                return Ok(Step::Done);
            };
            if self.k > 0 {
                let len = ostack.len();
                // gs: a call that leaves less than it was given is a
                // `stackunderflow`, whatever lies under its operand.
                if len <= self.base {
                    return Err(PsError::StackUnderflow);
                }
                let v = ostack[len - 1].num().ok_or(PsError::Typecheck)?.to_f64();
                self.current.push(if v.is_nan() { 0.0 } else { v as f32 });
                ostack.truncate(self.base);
            } else {
                self.base = ostack.len();
                // alloc-checked: `Spec::space_bytes()` (every table) was
                // asked of the memory cap before the run began (`find_cie`).
                self.current = Vec::with_capacity(SAMPLES);
            }
            if self.k == SAMPLES {
                self.tables[slot] = Some(std::mem::take(&mut self.current).into_boxed_slice());
                self.which += 1;
                self.k = 0;
                continue;
            }
            let x = Self::input(self.k, self.spec.domain(slot));
            self.k += 1;
            let proc = self.spec.decode[slot].clone().ok_or(PsError::Typecheck)?;
            return Ok(Step::Call(x, proc));
        }
    }

    /// The finished space (its grid built now, charged before the run
    /// began), its cache key and what to install.
    pub(crate) fn finish(
        mut self,
        poll: &mut dyn FnMut() -> Result<(), PsError>,
    ) -> Result<Finished, PsError> {
        let space = Rc::new(self.spec.build(&mut self.tables, poll)?);
        Ok((space, self.key, self.then.take()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn plain(white: [f64; 3], matrix: [f64; 9]) -> Space {
        Spec {
            family: Family::Abc,
            range: UNIT_RANGE,
            range_abc: UNIT_RANGE3,
            matrix,
            range_lmn: UNIT_RANGE3,
            matrix_lmn: IDENTITY,
            white,
            range_hij: UNIT_RANGE,
            decode: Default::default(),
            table: None,
        }
        .build_plain(&mut || Ok(()))
        .expect("no procedures")
        .expect("no table")
    }

    fn to8(v: f64) -> i64 {
        (v * 255.0).round() as i64
    }

    #[test]
    fn linear_srgb_at_d50_paints_srgb() {
        // gs 10.07.1: 0.5 gray in a linear sRGB-at-D50 space paints 187.
        let s = plain(
            D50,
            [
                0.4361, 0.2225, 0.0139, 0.3851, 0.7169, 0.0971, 0.1431, 0.0606, 0.7142,
            ],
        );
        let (r, g, b) = s.rgb(&[0.5, 0.5, 0.5]);
        for (got, want) in [to8(r), to8(g), to8(b)].into_iter().zip([187, 188, 188]) {
            assert!((got - want).abs() <= 1, "{got} against {want}");
        }
        let (r, g, b) = s.rgb(&[1.0, 1.0, 1.0]);
        assert_eq!((to8(r), to8(g), to8(b)), (255, 255, 255));
    }

    #[test]
    fn a_d65_white_is_adapted() {
        // gs 10.07.1: linear sRGB with a D65 white point, 0.2 0.4 0.8, paints
        // 123 169 232 (Bradford to D50 and back: 124 170 231 here).
        let s = plain(
            [0.9505, 1.0, 1.089],
            [
                0.4124, 0.2126, 0.0193, 0.3576, 0.7152, 0.1192, 0.1805, 0.0722, 0.9505,
            ],
        );
        let (r, g, b) = s.rgb(&[0.2, 0.4, 0.8]);
        let got = [to8(r), to8(g), to8(b)];
        for (got, want) in got.iter().zip([123, 169, 232]) {
            assert!((got - want).abs() <= 1, "{got:?} against {want}");
        }
    }

    #[test]
    fn a_curve_interpolates_and_clamps() {
        let v: Box<[f32]> = (0..SAMPLES)
            .map(|k| (k as f32 / (SAMPLES - 1) as f32).powi(2))
            .collect();
        let c = Curve::Table {
            lo: 0.0,
            hi: 1.0,
            v,
        };
        assert!((c.eval(0.5) - 0.25).abs() < 1e-5);
        assert_eq!(c.eval(-3.0), 0.0);
        assert_eq!(c.eval(9.0), 1.0);
        let flat = Curve::Table {
            lo: 0.5,
            hi: 0.5,
            v: vec![0.25; SAMPLES].into_boxed_slice(),
        };
        assert_eq!(flat.eval(0.7), 0.25);
    }

    #[test]
    fn inputs_are_gss() {
        // gs hands the second call 0.00195694715, 1/511 as a 32-bit real.
        assert_eq!(Run::input(1, (0.0, 1.0)), f64::from(1.0f32 / 511.0));
        assert_eq!(Run::input(511, (0.0, 0.9642)), f64::from(0.9642f32));
    }

    #[test]
    fn tetrahedral_interpolation_follows_the_largest_fraction() {
        // A 2-node grid whose X is 1 only at the far corner: along the
        // diagonal the value is the position, off it the smallest fraction
        // (lcms's tetrahedral form, not the trilinear product).
        let mut xyz = vec![0.0f32; 8 * 3];
        xyz[7 * 3] = 1.0;
        let grid = Grid {
            n: 3,
            dims: [2, 2, 2, 1],
            xyz: xyz.into_boxed_slice(),
        };
        assert!((grid.eval(&[0.5, 0.5, 0.5])[0] - 0.5).abs() < 1e-9);
        assert!((grid.eval(&[0.9, 0.3, 0.6])[0] - 0.3).abs() < 1e-9);
        assert_eq!(grid.eval(&[1.0, 1.0, 1.0])[0], 1.0);
    }

    #[test]
    fn four_inputs_blend_two_tetrahedral_lookups() {
        // g = 2 over four inputs: X is 1 on the whole far plane of the first
        // input, so the result is that input's position.
        let mut xyz = vec![0.0f32; 16 * 3];
        for n in 8..16 {
            xyz[3 * n] = 1.0;
        }
        let grid = Grid {
            n: 4,
            dims: [2, 2, 2, 2],
            xyz: xyz.into_boxed_slice(),
        };
        assert!((grid.eval(&[0.25, 0.7, 0.1, 0.9])[0] - 0.25).abs() < 1e-9);
    }

    #[test]
    fn a_node_keeps_16_bits_of_xyz() {
        assert_eq!(quantize_xyz(1.0), 1.0);
        assert_eq!(quantize_xyz(-0.5), 0.0);
        assert!(quantize_xyz(5.0) < 2.0);
        assert_eq!(quantize_xyz(0.5), 0.5);
    }
}
