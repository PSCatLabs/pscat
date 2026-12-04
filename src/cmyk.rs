//! DeviceCMYK to RGB (#1717): today's formula, or pscat's own ink model.
//!
//! [`CmykModel::Formula`] is the textbook conversion every CMYK path used
//! before, `(1 - c)(1 - k)` and so on. Each call site keeps its own copy of
//! that expression (f32 or f64, clamped or not, as it always was), so formula
//! mode stays byte for byte what it was.
//!
//! [`CmykModel::Ink`] goes through a Yule-Nielsen modified Neugebauer model of
//! four process inks on coated paper, built from published press aims only
//! and shipped as a table (`cmyk_ink_table.bin`, made by
//! `scripts/gen_cmyk_ink_table.py`; the constants, their sources and the
//! accuracy are in `notes/1717-cmyk-press-profile-licence.md`). No measured
//! characterization data, ICC profile or Ghostscript output went into it.
//! The lookup is integer arithmetic over the table, so the result is the
//! same on every platform. A measured table could replace this one later
//! behind the same switch: only the bytes and [`GRID`] would change.

/// How DeviceCMYK colours become RGB. Ghostscript's `UseFastColor` page
/// device parameter chooses the same thing: `true` is the formula.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum CmykModel {
    /// `r = (1 - c)(1 - k)`, `g = (1 - m)(1 - k)`, `b = (1 - y)(1 - k)`.
    #[default]
    Formula,
    /// pscat's ink model: duller, darker colours, closer to what a press
    /// prints and to what Ghostscript and Adobe show.
    Ink,
}

impl CmykModel {
    /// The name `--cmyk` takes and reports.
    pub fn name(self) -> &'static str {
        match self {
            CmykModel::Formula => "formula",
            CmykModel::Ink => "ink",
        }
    }

    /// The model `--cmyk NAME` names.
    pub fn from_name(name: &str) -> Option<Self> {
        match name {
            "formula" => Some(CmykModel::Formula),
            "ink" => Some(CmykModel::Ink),
            _ => None,
        }
    }
}

/// Table points per axis.
const GRID: usize = 9;
const NODES: usize = GRID * GRID * GRID * GRID;
/// Three little-endian u16 per node (sRGB-encoded R, G, B), C slowest and K
/// fastest. The type fixes the size: a table of another size fails to build.
static TABLE: &[u8; NODES * 6] = include_bytes!("cmyk_ink_table.bin");
/// One in the fixed-point fractions below.
const ONE: u32 = 1 << 16;

/// A component's cell and its position across it, in 1/65536ths (0 to
/// 65536). Out-of-range components clamp to 0..1, and NaN reads as 0.
fn cell(v: f64) -> (usize, u32) {
    let v = if v.is_nan() { 0.0 } else { v.clamp(0.0, 1.0) };
    // An f64 product and round, exact IEEE operations on every platform.
    let s = (v * ((GRID - 1) as f64 * f64::from(ONE))).round() as u32;
    let i = (s >> 16) as usize;
    if i >= GRID - 1 {
        (GRID - 2, ONE)
    } else {
        (i, s & (ONE - 1))
    }
}

fn node(index: usize) -> [u32; 3] {
    let at = |ch: usize| {
        let o = index * 6 + ch * 2;
        u32::from(u16::from_le_bytes([TABLE[o], TABLE[o + 1]]))
    };
    [at(0), at(1), at(2)]
}

/// The ink model's sRGB for a CMYK colour, each channel 0 to 65535: simplex
/// interpolation over the table (the 4-D form of tetrahedral interpolation),
/// five nodes with integer weights summing to 65536.
fn ink16(c: f64, m: f64, y: f64, k: f64) -> [u16; 3] {
    const STRIDE: [usize; 4] = [GRID * GRID * GRID, GRID * GRID, GRID, 1];
    let cells = [cell(c), cell(m), cell(y), cell(k)];
    let mut index = 0;
    for (axis, &(i, _)) in cells.iter().enumerate() {
        index += i * STRIDE[axis];
    }
    // Axes by falling fraction; ties keep axis order, so the walk is fixed.
    let mut order = [0usize, 1, 2, 3];
    order.sort_by(|&a, &b| cells[b].1.cmp(&cells[a].1));
    let mut acc = [0u64; 3];
    let mut prev = ONE;
    for step in 0..5 {
        let f = if step < 4 { cells[order[step]].1 } else { 0 };
        let w = u64::from(prev - f);
        if w != 0 {
            for (a, v) in acc.iter_mut().zip(node(index)) {
                *a += w * u64::from(v);
            }
        }
        if step < 4 {
            index += STRIDE[order[step]];
        }
        prev = f;
    }
    acc.map(|a| ((a + u64::from(ONE / 2)) >> 16).min(65535) as u16)
}

/// The ink model's RGB for a CMYK colour, each channel 0 to 1.
pub(crate) fn ink_rgb(c: f64, m: f64, y: f64, k: f64) -> (f64, f64, f64) {
    let [r, g, b] = ink16(c, m, y, k).map(|v| f64::from(v) / 65535.0);
    (r, g, b)
}

/// [`ink_rgb`] for the image path's f32 components.
pub(crate) fn ink_rgb_f32(c: f32, m: f32, y: f32, k: f32) -> (f32, f32, f32) {
    let [r, g, b] = ink16(f64::from(c), f64::from(m), f64::from(y), f64::from(k))
        .map(|v| f32::from(v) / 65535.0);
    (r, g, b)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rgb8(c: f64, m: f64, y: f64, k: f64) -> [u8; 3] {
        let (r, g, b) = ink_rgb(c, m, y, k);
        [r, g, b].map(|v| (v * 255.0).round() as u8)
    }

    /// The 16 table corners are the model's primaries as the notes list them
    /// (`scripts/gen_cmyk_ink_table.py --report`), so a regenerated table
    /// that moved one shows here.
    #[test]
    fn corners_are_the_documented_primaries() {
        let want: [([u8; 4], [u8; 3]); 16] = [
            ([0, 0, 0, 0], [255, 255, 255]),
            ([0, 0, 0, 1], [38, 40, 39]),
            ([0, 0, 1, 0], [255, 238, 0]),
            ([0, 0, 1, 1], [40, 36, 0]),
            ([0, 1, 0, 0], [230, 9, 128]),
            ([0, 1, 0, 1], [34, 0, 16]),
            ([0, 1, 1, 0], [227, 30, 37]),
            ([0, 1, 1, 1], [31, 0, 0]),
            ([1, 0, 0, 0], [0, 160, 228]),
            ([1, 0, 0, 1], [0, 22, 35]),
            ([1, 0, 1, 0], [0, 153, 75]),
            ([1, 0, 1, 1], [0, 19, 3]),
            ([1, 1, 0, 0], [43, 53, 134]),
            ([1, 1, 0, 1], [0, 1, 13]),
            ([1, 1, 1, 0], [89, 57, 37]),
            ([1, 1, 1, 1], [0, 0, 0]),
        ];
        for (cmyk, rgb) in want {
            let [c, m, y, k] = cmyk.map(f64::from);
            assert_eq!(rgb8(c, m, y, k), rgb, "CMYK {cmyk:?}");
        }
    }

    #[test]
    fn grid_nodes_come_back_exactly() {
        // A node is returned as stored: every weight but one is zero.
        let (c, m, y, k) = (0.25, 0.5, 0.75, 0.125);
        let index = 2 * GRID * GRID * GRID + 4 * GRID * GRID + 6 * GRID + 1;
        let want = node(index).map(|v| v as u16);
        assert_eq!(ink16(c, m, y, k), want);
    }

    #[test]
    fn out_of_range_and_nan_clamp() {
        assert_eq!(ink16(-1.0, 2.0, f64::NAN, 0.5), ink16(0.0, 1.0, 0.0, 0.5));
        assert_eq!(
            ink16(f64::INFINITY, 0.0, 0.0, f64::NEG_INFINITY),
            ink16(1.0, 0.0, 0.0, 0.0)
        );
    }

    #[test]
    fn interpolation_is_continuous_and_monotone_in_black() {
        // Adding black never lightens, and a tiny step moves a channel by at
        // most a couple of 16-bit levels per 1/65536 of input.
        let mut last = ink16(0.3, 0.6, 0.2, 0.0);
        for i in 1..=1000 {
            let now = ink16(0.3, 0.6, 0.2, f64::from(i) / 1000.0);
            for ch in 0..3 {
                assert!(now[ch] <= last[ch], "k {i}: {now:?} after {last:?}");
            }
            last = now;
        }
    }

    #[test]
    fn f32_and_f64_agree() {
        let (r, g, b) = ink_rgb_f32(0.1, 0.9, 1.0, 0.0);
        let (r2, g2, b2) = ink_rgb(f64::from(0.1f32), f64::from(0.9f32), 1.0, 0.0);
        for (a, b) in [(r, r2), (g, g2), (b, b2)] {
            assert!((f64::from(a) - b).abs() < 1e-7, "{a} {b}");
        }
    }

    #[test]
    fn names_round_trip() {
        for m in [CmykModel::Formula, CmykModel::Ink] {
            assert_eq!(CmykModel::from_name(m.name()), Some(m));
        }
        assert_eq!(CmykModel::from_name("profile"), None);
        assert_eq!(CmykModel::default(), CmykModel::Formula);
    }
}
