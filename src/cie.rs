//! CIE-based colour spaces: `CIEBasedABC` and `CIEBasedA` (#1698, the first
//! slice of #1274, and #1731; `CIEBasedDEF` and `CIEBasedDEFG` are still
//! `undefined`).
//!
//! poppler's `pdftops` writes a PDF's ICCBased colour as one of these, so a
//! converted PDF with ICC colour needs them. Ghostscript 10.07.1 is the
//! reference; every number here was measured on it
//! (`notes/1698-cie-abc-a.md`):
//!
//! - **The colour rendering dictionary is not used.** gs paints a CIE colour
//!   the same under any `setcolorrendering`: it turns the space into an ICC
//!   profile and renders it to its sRGB output profile. So the conversion is
//!   fixed: the PLRM's stages to XYZ (`RangeABC` clamp, `DecodeABC`,
//!   `MatrixABC`, `RangeLMN` clamp, `DecodeLMN`, `MatrixLMN`), then a Bradford
//!   adaptation from the space's `WhitePoint` to D50 (the ICC connection
//!   space), the D50-adapted sRGB matrix and the sRGB curve. `BlackPoint` is
//!   checked and otherwise ignored, as in gs.
//! - **Procedures are sampled at `setcolorspace`**, 512 calls each with the
//!   inputs `lo + k (hi - lo) / 511` over the component's range, in the order
//!   N, M, L, then C, B, A (gs's order; every procedure is called, even one
//!   object used three times). The calls run through the machine
//!   (`PostOp::Cie` in `interp.rs`), never by recursion. Painting reads the
//!   samples, linear between them.
//! - **A space is sampled once.** gs keeps the profile it made from a space
//!   and finds it again for a space equal by content, and does not look at
//!   all when the operand is the space in force (the same array, even if it
//!   was changed since). pscat keeps the last [`CACHE_SIZE`] spaces, keyed
//!   by a copy of their numbers and procedures made when they were sampled.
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

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Family {
    A,
    Abc,
}

impl Family {
    /// Components a colour has.
    pub(crate) fn n(self) -> usize {
        match self {
            Family::A => 1,
            Family::Abc => 3,
        }
    }
}

/// The family of a `[/CIEBasedABC dict]` or `[/CIEBasedA dict]` operand, by
/// its first element alone.
pub(crate) fn family(obj: &Object) -> Option<Family> {
    let Value::Array(a) = &obj.value else {
        return None;
    };
    match a.get(0).map(|o| o.value) {
        Some(Value::Name(n)) if &*n == "CIEBasedABC" => Some(Family::Abc),
        Some(Value::Name(n)) if &*n == "CIEBasedA" => Some(Family::A),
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

/// A space's dictionary, read and checked, before its procedures are sampled.
pub(crate) struct Spec {
    family: Family,
    /// `RangeABC` (or `RangeA`): lo, hi per component.
    range: [f64; 6],
    /// `MatrixABC`; for `CIEBasedA` `MatrixA` in the first row's place.
    matrix: [f64; 9],
    range_lmn: [f64; 6],
    matrix_lmn: [f64; 9],
    white: [f64; 3],
    /// The decode procedures: A, B, C (or A alone), then L, M, N; `None` for
    /// one the dictionary leaves out (the identity).
    decode: [Option<Object>; 6],
}

/// What a space's cache key holds: its numbers, and a copy of each
/// procedure, made before any of them runs (so a procedure that changes its
/// own space is not taken for the one sampled).
pub(crate) struct Key {
    family: Family,
    nums: Vec<u64>,
    procs: Vec<Option<Object>>,
}

impl Key {
    /// Whether `spec` is the space this key was made from, by content.
    /// `budget` bounds the walk; what it used is `budget` less what is left.
    pub(crate) fn matches(&self, spec: &Spec, budget: &mut usize) -> bool {
        if self.family != spec.family || self.nums != spec.nums() {
            return false;
        }
        self.procs
            .iter()
            .zip(&spec.decode)
            .all(|(k, p)| match (k, p) {
                (None, None) => true,
                (Some(k), Some(p)) => crate::tint::same_content(k, p, budget),
                _ => false,
            })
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

/// A CIE-based space ready to convert colours to sRGB.
pub(crate) struct Space {
    family: Family,
    range: [f64; 6],
    curves: [Curve; 6],
    matrix: [f64; 9],
    range_lmn: [f64; 6],
    matrix_lmn: [f64; 9],
    /// XYZ (at the space's white) to linear sRGB: the Bradford adaptation to
    /// D50 and the inverse of [`SRGB_TO_D50`], as one matrix.
    to_rgb: [f64; 9],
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

    /// Bytes a space takes, for the memory check made before one is built.
    pub(crate) fn bytes() -> usize {
        std::mem::size_of::<Space>() + 6 * SAMPLES * std::mem::size_of::<f32>()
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
        let m = &self.matrix;
        let lmn = match self.family {
            Family::A => {
                let a = self.curves[0].eval(self.clamp(0, c.first().copied().unwrap_or(0.0)));
                [a * m[0], a * m[1], a * m[2]]
            }
            Family::Abc => {
                let mut d = [0.0; 3];
                for (k, slot) in d.iter_mut().enumerate() {
                    let v = self.clamp(k, c.get(k).copied().unwrap_or(0.0));
                    *slot = self.curves[k].eval(v);
                }
                row_mul(m, d)
            }
        };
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
        let xyz = row_mul(&self.matrix_lmn, dl);
        let rgb = mat_vec(&self.to_rgb, xyz);
        (encode(rgb[0]), encode(rgb[1]), encode(rgb[2]))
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

// ------------------------------------------------------------ validation

const IDENTITY: [f64; 9] = [1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0];
const UNIT_RANGE: [f64; 6] = [0.0, 1.0, 0.0, 1.0, 0.0, 1.0];

/// An array of `len` numbers at `key`, or `None` when the key is absent.
/// gs looks at the length before the elements: `[(a)]` where three numbers
/// belong is a `rangecheck`, a string among three a `typecheck`, and a
/// value that is not an array a `typecheck`.
fn numbers(
    dict: &crate::object::Dict,
    key: &str,
    len: usize,
    out: &mut [f64],
) -> Result<bool, PsError> {
    let Some(v) = dict.get(key) else {
        return Ok(false);
    };
    let Value::Array(a) = &v.value else {
        return Err(PsError::Typecheck);
    };
    if a.len() != len {
        return Err(PsError::Rangecheck);
    }
    for (i, slot) in out.iter_mut().enumerate().take(len) {
        *slot = a
            .get(i)
            .and_then(|o| o.num())
            .ok_or(PsError::Typecheck)?
            .to_f64();
    }
    Ok(true)
}

/// A range array: pairs with each low end at most its high end.
fn range(
    dict: &crate::object::Dict,
    key: &str,
    len: usize,
    out: &mut [f64],
) -> Result<(), PsError> {
    if numbers(dict, key, len, out)?
        && out[..len]
            .chunks(2)
            .any(|p| !p[0].partial_cmp(&p[1]).is_some_and(|o| o.is_le()))
    {
        return Err(PsError::Rangecheck);
    }
    Ok(())
}

/// Whether `o` is a procedure (an executable array, packed or not).
fn is_proc(o: &Object) -> bool {
    o.executable && matches!(o.value, Value::Array(_))
}

/// Three procedures at `key` (`DecodeABC`, `DecodeLMN`): an array of length 3
/// (`rangecheck` otherwise, `typecheck` for a value that is not an array)
/// whose elements are procedures (`typecheck`).
fn procedures(
    dict: &crate::object::Dict,
    key: &str,
    out: &mut [Option<Object>],
) -> Result<(), PsError> {
    let Some(v) = dict.get(key) else {
        return Ok(());
    };
    let Value::Array(a) = &v.value else {
        return Err(PsError::Typecheck);
    };
    if a.len() != 3 {
        return Err(PsError::Rangecheck);
    }
    for (i, slot) in out.iter_mut().enumerate().take(3) {
        let p = a.get(i).ok_or(PsError::Typecheck)?;
        if !is_proc(&p) {
            return Err(PsError::Typecheck);
        }
        *slot = Some(p);
    }
    Ok(())
}

/// Read and check `[/CIEBasedABC dict]` or `[/CIEBasedA dict]`, in gs
/// 10.07.1's order (probed pairwise): the operand's length (2, else
/// `rangecheck`), the dictionary (`typecheck`), `WhitePoint` (required:
/// `undefined`; X and Z above 0 and Y exactly 1), `RangeABC`, `DecodeABC`,
/// `MatrixABC` (`RangeA`, `DecodeA`, `MatrixA`), `RangeLMN`, `DecodeLMN`,
/// `MatrixLMN`, `BlackPoint` (each component at least 0). Each key is checked
/// whole before the next.
pub(crate) fn parse(obj: &Object) -> Result<Spec, PsError> {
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
    let mut white = [0.0; 3];
    if !numbers(&dict, "WhitePoint", 3, &mut white)? {
        return Err(PsError::Undefined("WhitePoint".to_string()));
    }
    if !(white[0] > 0.0 && white[1] == 1.0 && white[2] > 0.0) {
        return Err(PsError::Rangecheck);
    }
    let mut spec = Spec {
        family: fam,
        range: UNIT_RANGE,
        matrix: IDENTITY,
        range_lmn: UNIT_RANGE,
        matrix_lmn: IDENTITY,
        white,
        decode: Default::default(),
    };
    match fam {
        Family::Abc => {
            range(&dict, "RangeABC", 6, &mut spec.range)?;
            procedures(&dict, "DecodeABC", &mut spec.decode[..3])?;
            numbers(&dict, "MatrixABC", 9, &mut spec.matrix)?;
        }
        Family::A => {
            range(&dict, "RangeA", 2, &mut spec.range)?;
            if let Some(p) = dict.get("DecodeA") {
                if !is_proc(&p) {
                    return Err(PsError::Typecheck);
                }
                spec.decode[0] = Some(p);
            }
            let mut m = [1.0; 3];
            numbers(&dict, "MatrixA", 3, &mut m)?;
            spec.matrix = [m[0], m[1], m[2], 0.0, 0.0, 0.0, 0.0, 0.0, 0.0];
        }
    }
    range(&dict, "RangeLMN", 6, &mut spec.range_lmn)?;
    procedures(&dict, "DecodeLMN", &mut spec.decode[3..])?;
    numbers(&dict, "MatrixLMN", 9, &mut spec.matrix_lmn)?;
    let mut black = [0.0; 3];
    // pdftops writes `-0.000000`: not below 0.
    if numbers(&dict, "BlackPoint", 3, &mut black)?
        && black
            .iter()
            .any(|v| !v.partial_cmp(&0.0).is_some_and(|o| o.is_ge()))
    {
        return Err(PsError::Rangecheck);
    }
    Ok(spec)
}

impl Spec {
    /// Every number the conversion reads, as bits, for the cache key.
    fn nums(&self) -> Vec<u64> {
        self.range
            .iter()
            .chain(&self.matrix)
            .chain(&self.range_lmn)
            .chain(&self.matrix_lmn)
            .chain(&self.white)
            .map(|v| v.to_bits())
            .collect()
    }

    /// What [`Spec::key`] would copy, without copying it: the procedure
    /// elements (counted out of `budget`) and their strings' bytes, or `None`
    /// when the key would not be made.
    pub(crate) fn key_size(&self, budget: &mut usize) -> Option<usize> {
        let mut bytes = 0;
        self.decode
            .iter()
            .flatten()
            .all(|p| crate::tint::copy_deep_size(p, budget, 0, &mut bytes))
            .then_some(bytes)
    }

    /// The cache key: a copy of the numbers and procedures. `None` when the
    /// procedures are too large to copy within `budget` elements (counted out
    /// of it).
    pub(crate) fn key(&self, budget: &mut usize) -> Option<Key> {
        let procs = self
            .decode
            .iter()
            .map(|p| match p {
                None => Some(None),
                Some(p) => crate::tint::copy_deep(p, budget, 0).map(Some),
            })
            .collect::<Option<Vec<_>>>()?;
        Some(Key {
            family: self.family,
            nums: self.nums(),
            procs,
        })
    }

    /// The slots of the procedures to sample, in the order gs calls them:
    /// N, M, L, then C, B, A.
    fn order(&self) -> Vec<usize> {
        [5, 4, 3, 2, 1, 0]
            .into_iter()
            .filter(|&i| self.decode[i].is_some())
            .collect()
    }

    /// The input range of slot `i`'s procedure.
    fn domain(&self, i: usize) -> (f64, f64) {
        if i < 3 {
            (self.range[2 * i], self.range[2 * i + 1])
        } else {
            (self.range_lmn[2 * (i - 3)], self.range_lmn[2 * (i - 3) + 1])
        }
    }

    /// The space, from the samples of each procedure (`tables[i]` for slot
    /// `i`; `None` where there is no procedure).
    fn build(&self, tables: &mut [Option<Box<[f32]>>; 6]) -> Space {
        let curves: [Curve; 6] = std::array::from_fn(|i| match tables[i].take() {
            None => Curve::Identity,
            Some(v) => {
                let (lo, hi) = self.domain(i);
                Curve::Table { lo, hi, v }
            }
        });
        Space {
            family: self.family,
            range: self.range,
            curves,
            matrix: self.matrix,
            range_lmn: self.range_lmn,
            matrix_lmn: self.matrix_lmn,
            to_rgb: xyz_to_rgb(&self.white),
        }
    }

    /// The space at once, for one with no procedures.
    pub(crate) fn build_plain(&self) -> Option<Space> {
        self.decode
            .iter()
            .all(Option::is_none)
            .then(|| self.build(&mut Default::default()))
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
    tables: [Option<Box<[f32]>>; 6],
    then: Option<Then>,
}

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
                // alloc-checked: `Space::bytes()` (every table) was asked of
                // the memory cap before the run began (`set_cie`).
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

    /// The finished space, its cache key and what to install.
    pub(crate) fn finish(mut self) -> (Rc<Space>, Option<Key>, Option<Then>) {
        let space = Rc::new(self.spec.build(&mut self.tables));
        (space, self.key, self.then.take())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn plain(white: [f64; 3], matrix: [f64; 9]) -> Space {
        Spec {
            family: Family::Abc,
            range: UNIT_RANGE,
            matrix,
            range_lmn: UNIT_RANGE,
            matrix_lmn: IDENTITY,
            white,
            decode: Default::default(),
        }
        .build_plain()
        .expect("no procedures")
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
}
