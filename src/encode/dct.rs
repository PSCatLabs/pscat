//! `DCTEncode` (#1685): a baseline JPEG, as gs 10.07.1 has libjpeg write one.
//!
//! gs's `s_DCTE_process` drives libjpeg (libjpeg-turbo 3.2.1 in the gs the
//! cases were pinned on): `jpeg_set_defaults`, then gs's parameters
//! ([`DctParams`], set up in the order gs's `s_DCTE_put_params` makes its
//! calls), then a scan line at a time. This is a port of the parts of
//! libjpeg that run for it, so the bytes are libjpeg's:
//!
//! - the colour conversion (`jccolor.c`: RGB to YCbCr, CMYK to YCCK, in
//!   16-bit fixed point), the downsampling (`jcsample.c`: full size, 2:1
//!   and 2:2 with libjpeg's alternating bias, and the general integer
//!   ratio), and the edge replication (`jcprepct.c`, `jcsample.c`);
//! - the integer forward DCT (`jfdctint.c`, `JDCT_ISLOW`) and the quantiser
//!   by reciprocal (`jcdctmgr.c`);
//! - the MCU walk with libjpeg's dummy blocks at the right and bottom edges
//!   (`jccoefct.c`) and the Huffman coder with restart markers (`jchuff.c`);
//! - the markers (`jcmarker.c`), after gs's `Marker` string and its own
//!   Adobe APP14 marker.
//!
//! What libjpeg refuses when gs starts it (sampling factors that do not
//! divide, more than 10 blocks in an MCU, a dimension over 65500, a bad
//! Huffman table) is an `ioerror` on the first write that runs the encoder,
//! as gs's `ERRC` is. The output is held in a small buffer and written out
//! as the target has room, a few MCUs at a time.

use crate::PsError;
use crate::limits::DecodeBudget;

use super::Step;

/// libjpeg's `jpeg_natural_order`: the natural position of the i-th
/// coefficient in zigzag order.
pub(crate) const NATURAL: [usize; 64] = [
    0, 1, 8, 16, 9, 2, 3, 10, 17, 24, 32, 25, 18, 11, 4, 5, 12, 19, 26, 33, 40, 48, 41, 34, 27, 20,
    13, 6, 7, 14, 21, 28, 35, 42, 49, 56, 57, 50, 43, 36, 29, 22, 15, 23, 30, 37, 44, 51, 58, 59,
    52, 45, 38, 31, 39, 46, 53, 60, 61, 54, 47, 55, 62, 63,
];

/// ITU T.81 Annex K's tables, in natural order (`jcparam.c`).
const STD_LUMINANCE_QUANT: [u32; 64] = [
    16, 11, 10, 16, 24, 40, 51, 61, 12, 12, 14, 19, 26, 58, 60, 55, 14, 13, 16, 24, 40, 57, 69, 56,
    14, 17, 22, 29, 51, 87, 80, 62, 18, 22, 37, 56, 68, 109, 103, 77, 24, 35, 55, 64, 81, 104, 113,
    92, 49, 64, 78, 87, 103, 121, 120, 101, 72, 92, 95, 98, 112, 100, 103, 99,
];
const STD_CHROMINANCE_QUANT: [u32; 64] = [
    17, 18, 24, 47, 99, 99, 99, 99, 18, 21, 26, 66, 99, 99, 99, 99, 24, 26, 56, 99, 99, 99, 99, 99,
    47, 66, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99,
    99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99,
];

// Annex K.3's Huffman tables (`jstdhuff.c`): the counts of codes of each
// length from 1 to 16, then the symbols.
const BITS_DC_LUMINANCE: [u8; 16] = [0, 1, 5, 1, 1, 1, 1, 1, 1, 0, 0, 0, 0, 0, 0, 0];
const VAL_DC_LUMINANCE: [u8; 12] = [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11];
const BITS_DC_CHROMINANCE: [u8; 16] = [0, 3, 1, 1, 1, 1, 1, 1, 1, 1, 1, 0, 0, 0, 0, 0];
const VAL_DC_CHROMINANCE: [u8; 12] = [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11];
const BITS_AC_LUMINANCE: [u8; 16] = [0, 2, 1, 3, 3, 2, 4, 3, 5, 5, 4, 4, 0, 0, 1, 0x7d];
const VAL_AC_LUMINANCE: [u8; 162] = [
    0x01, 0x02, 0x03, 0x00, 0x04, 0x11, 0x05, 0x12, 0x21, 0x31, 0x41, 0x06, 0x13, 0x51, 0x61, 0x07,
    0x22, 0x71, 0x14, 0x32, 0x81, 0x91, 0xa1, 0x08, 0x23, 0x42, 0xb1, 0xc1, 0x15, 0x52, 0xd1, 0xf0,
    0x24, 0x33, 0x62, 0x72, 0x82, 0x09, 0x0a, 0x16, 0x17, 0x18, 0x19, 0x1a, 0x25, 0x26, 0x27, 0x28,
    0x29, 0x2a, 0x34, 0x35, 0x36, 0x37, 0x38, 0x39, 0x3a, 0x43, 0x44, 0x45, 0x46, 0x47, 0x48, 0x49,
    0x4a, 0x53, 0x54, 0x55, 0x56, 0x57, 0x58, 0x59, 0x5a, 0x63, 0x64, 0x65, 0x66, 0x67, 0x68, 0x69,
    0x6a, 0x73, 0x74, 0x75, 0x76, 0x77, 0x78, 0x79, 0x7a, 0x83, 0x84, 0x85, 0x86, 0x87, 0x88, 0x89,
    0x8a, 0x92, 0x93, 0x94, 0x95, 0x96, 0x97, 0x98, 0x99, 0x9a, 0xa2, 0xa3, 0xa4, 0xa5, 0xa6, 0xa7,
    0xa8, 0xa9, 0xaa, 0xb2, 0xb3, 0xb4, 0xb5, 0xb6, 0xb7, 0xb8, 0xb9, 0xba, 0xc2, 0xc3, 0xc4, 0xc5,
    0xc6, 0xc7, 0xc8, 0xc9, 0xca, 0xd2, 0xd3, 0xd4, 0xd5, 0xd6, 0xd7, 0xd8, 0xd9, 0xda, 0xe1, 0xe2,
    0xe3, 0xe4, 0xe5, 0xe6, 0xe7, 0xe8, 0xe9, 0xea, 0xf1, 0xf2, 0xf3, 0xf4, 0xf5, 0xf6, 0xf7, 0xf8,
    0xf9, 0xfa,
];
const BITS_AC_CHROMINANCE: [u8; 16] = [0, 2, 1, 2, 4, 4, 3, 4, 7, 5, 4, 4, 0, 1, 2, 0x77];
const VAL_AC_CHROMINANCE: [u8; 162] = [
    0x00, 0x01, 0x02, 0x03, 0x11, 0x04, 0x05, 0x21, 0x31, 0x06, 0x12, 0x41, 0x51, 0x07, 0x61, 0x71,
    0x13, 0x22, 0x32, 0x81, 0x08, 0x14, 0x42, 0x91, 0xa1, 0xb1, 0xc1, 0x09, 0x23, 0x33, 0x52, 0xf0,
    0x15, 0x62, 0x72, 0xd1, 0x0a, 0x16, 0x24, 0x34, 0xe1, 0x25, 0xf1, 0x17, 0x18, 0x19, 0x1a, 0x26,
    0x27, 0x28, 0x29, 0x2a, 0x35, 0x36, 0x37, 0x38, 0x39, 0x3a, 0x43, 0x44, 0x45, 0x46, 0x47, 0x48,
    0x49, 0x4a, 0x53, 0x54, 0x55, 0x56, 0x57, 0x58, 0x59, 0x5a, 0x63, 0x64, 0x65, 0x66, 0x67, 0x68,
    0x69, 0x6a, 0x73, 0x74, 0x75, 0x76, 0x77, 0x78, 0x79, 0x7a, 0x82, 0x83, 0x84, 0x85, 0x86, 0x87,
    0x88, 0x89, 0x8a, 0x92, 0x93, 0x94, 0x95, 0x96, 0x97, 0x98, 0x99, 0x9a, 0xa2, 0xa3, 0xa4, 0xa5,
    0xa6, 0xa7, 0xa8, 0xa9, 0xaa, 0xb2, 0xb3, 0xb4, 0xb5, 0xb6, 0xb7, 0xb8, 0xb9, 0xba, 0xc2, 0xc3,
    0xc4, 0xc5, 0xc6, 0xc7, 0xc8, 0xc9, 0xca, 0xd2, 0xd3, 0xd4, 0xd5, 0xd6, 0xd7, 0xd8, 0xd9, 0xda,
    0xe2, 0xe3, 0xe4, 0xe5, 0xe6, 0xe7, 0xe8, 0xe9, 0xea, 0xf2, 0xf3, 0xf4, 0xf5, 0xf6, 0xf7, 0xf8,
    0xf9, 0xfa,
];

/// libjpeg's `JPEG_MAX_DIMENSION`: gs takes up to 65535, libjpeg refuses
/// more than this when it starts.
const JPEG_MAX_DIMENSION: u32 = 65500;
/// libjpeg's `C_MAX_BLOCKS_IN_MCU`.
const MAX_BLOCKS_IN_MCU: usize = 10;
/// Output held before the encoder waits for the target to take it.
const PENDING_CHUNK: usize = 4096;
/// Charge the blocks transformed every this many bytes of samples.
const CHARGE_EVERY: usize = 64 * 1024;

/// A Huffman table: the counts of codes of each length 1 to 16 and the
/// symbols (`JHUFF_TBL`).
#[derive(Clone, PartialEq, Eq, Debug)]
pub(crate) struct HuffTable {
    pub bits: [u8; 16],
    pub vals: Vec<u8>,
}

impl HuffTable {
    fn std(bits: &[u8; 16], vals: &[u8]) -> Self {
        HuffTable {
            bits: *bits,
            vals: vals.to_vec(),
        }
    }
}

/// libjpeg's `J_COLOR_SPACE` for the JPEG's own components.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum ColorSpace {
    Gray,
    Rgb,
    YCbCr,
    Cmyk,
    Ycck,
}

/// One component's `jpeg_component_info`, as the parameters leave it.
#[derive(Clone, Debug)]
pub(crate) struct CompSpec {
    pub id: u8,
    pub h: usize,
    pub v: usize,
    pub quant: usize,
    pub dc: usize,
    pub ac: usize,
}

/// libjpeg's compression parameters as gs leaves them, built by the same
/// calls in the same order (so gs's quirks follow: `jpeg_set_colorspace`
/// after the tables resets the components' table numbers, and a table slot
/// the tables did not fill keeps libjpeg's quality-75 default).
#[derive(Clone, Debug)]
pub(crate) struct DctParams {
    pub columns: u32,
    pub rows: u32,
    /// The input's components (`Colors`: 1, 3 or 4).
    pub colors: usize,
    pub space: ColorSpace,
    pub comps: Vec<CompSpec>,
    pub quant: [Option<[u16; 64]>; 4],
    pub dc: [Option<HuffTable>; 4],
    pub ac: [Option<HuffTable>; 4],
    pub restart_interval: u32,
    /// gs's `Marker` string, written after SOI.
    pub markers: Vec<u8>,
    /// gs's Adobe marker and its `ColorTransform` byte; `None` for
    /// `NoMarker`.
    pub adobe: Option<u8>,
}

impl DctParams {
    /// `jpeg_set_defaults` for `colors` input components (gs's
    /// `in_color_space`: gray, RGB or CMYK).
    pub(crate) fn defaults(columns: u32, rows: u32, colors: usize) -> Self {
        let mut p = DctParams {
            columns,
            rows,
            colors,
            space: ColorSpace::Gray,
            comps: Vec::new(),
            quant: [None; 4],
            dc: [
                Some(HuffTable::std(&BITS_DC_LUMINANCE, &VAL_DC_LUMINANCE)),
                Some(HuffTable::std(&BITS_DC_CHROMINANCE, &VAL_DC_CHROMINANCE)),
                None,
                None,
            ],
            ac: [
                Some(HuffTable::std(&BITS_AC_LUMINANCE, &VAL_AC_LUMINANCE)),
                Some(HuffTable::std(&BITS_AC_CHROMINANCE, &VAL_AC_CHROMINANCE)),
                None,
                None,
            ],
            restart_interval: 0,
            markers: Vec::new(),
            adobe: None,
        };
        // `jpeg_set_quality(cinfo, 75, TRUE)`: a scale of 50.
        p.set_linear_quality(50);
        p.set_colorspace(match colors {
            1 => ColorSpace::Gray,
            3 => ColorSpace::YCbCr,
            _ => ColorSpace::Cmyk,
        });
        p
    }

    /// `jpeg_set_linear_quality(cinfo, scale, TRUE)`: the Annex K tables
    /// scaled by `scale` %, into slots 0 and 1.
    pub(crate) fn set_linear_quality(&mut self, scale: i32) {
        let table = |basic: &[u32; 64]| {
            let mut t = [0u16; 64];
            for (q, &b) in t.iter_mut().zip(basic) {
                let v = (i64::from(b) * i64::from(scale) + 50) / 100;
                *q = v.clamp(1, 255) as u16;
            }
            t
        };
        self.quant[0] = Some(table(&STD_LUMINANCE_QUANT));
        self.quant[1] = Some(table(&STD_CHROMINANCE_QUANT));
    }

    /// `jpeg_set_colorspace`: the components, their sampling and their
    /// table numbers.
    pub(crate) fn set_colorspace(&mut self, space: ColorSpace) {
        let c = |id, h, v, t| CompSpec {
            id,
            h,
            v,
            quant: t,
            dc: t,
            ac: t,
        };
        self.space = space;
        self.comps = match space {
            ColorSpace::Gray => vec![c(1, 1, 1, 0)],
            ColorSpace::Rgb => vec![c(0x52, 1, 1, 0), c(0x47, 1, 1, 0), c(0x42, 1, 1, 0)],
            ColorSpace::YCbCr => vec![c(1, 2, 2, 0), c(2, 1, 1, 1), c(3, 1, 1, 1)],
            ColorSpace::Cmyk => vec![
                c(0x43, 1, 1, 0),
                c(0x4d, 1, 1, 0),
                c(0x59, 1, 1, 0),
                c(0x4b, 1, 1, 0),
            ],
            ColorSpace::Ycck => vec![c(1, 2, 2, 0), c(2, 1, 1, 1), c(3, 1, 1, 1), c(4, 2, 2, 0)],
        };
    }

    /// What the encoder's buffers take, asked of the memory cap before it
    /// is made.
    pub(crate) fn heap_bytes(&self) -> usize {
        let g = Geometry::new(self);
        let mut n = self.columns as usize * self.colors
            + std::mem::size_of::<DctEncodeState>()
            + self.markers.len();
        for c in &g.comps {
            n += g.max_v * c.color_w + c.v * 8 * c.main_w;
        }
        n + MAX_BLOCKS_IN_MCU.max(g.blocks_in_mcu) * 128 + 2 * PENDING_CHUNK + 4 * 64 * 6
    }
}

/// How a component is downsampled (`jcsample.c`).
#[derive(Clone, Copy, Debug)]
enum Down {
    Full,
    H2V1,
    H2V2,
    Int { h: usize, v: usize },
}

/// A component's geometry and buffers.
struct Comp {
    spec: CompSpec,
    h: usize,
    v: usize,
    width_in_blocks: usize,
    mcu_width: usize,
    mcu_height: usize,
    mcu_sample_width: usize,
    last_col_width: usize,
    last_row_height: usize,
    down: Down,
    /// Full-resolution rows of a row group (`max_v` rows of `color_w`).
    color: Vec<u8>,
    color_w: usize,
    /// Downsampled rows of an iMCU row (`v * 8` rows of `main_w`).
    main: Vec<u8>,
    main_w: usize,
}

/// The image's layout (`jcmaster.c`'s `initial_setup` and
/// `per_scan_setup`), and what libjpeg would refuse.
struct Geometry {
    comps: Vec<Comp>,
    max_v: usize,
    mcus_per_row: usize,
    total_imcu_rows: usize,
    blocks_in_mcu: usize,
    /// libjpeg's `ERREXIT` when it starts.
    refused: bool,
}

impl Geometry {
    fn new(p: &DctParams) -> Self {
        let (w, h) = (p.columns as usize, p.rows as usize);
        let max_h = p.comps.iter().map(|c| c.h).max().unwrap_or(1);
        let max_v = p.comps.iter().map(|c| c.v).max().unwrap_or(1);
        let mut refused = p.columns > JPEG_MAX_DIMENSION || p.rows > JPEG_MAX_DIMENSION;
        let single = p.comps.len() == 1;
        let mut blocks_in_mcu = 0;
        let mut comps = Vec::new();
        for s in &p.comps {
            let width_in_blocks = (w * s.h).div_ceil(max_h * 8);
            let height_in_blocks = (h * s.v).div_ceil(max_v * 8);
            let down = if s.h == max_h && s.v == max_v {
                Down::Full
            } else if s.h * 2 == max_h && s.v == max_v {
                Down::H2V1
            } else if s.h * 2 == max_h && s.v * 2 == max_v {
                Down::H2V2
            } else if max_h % s.h == 0 && max_v % s.v == 0 {
                Down::Int {
                    h: max_h / s.h,
                    v: max_v / s.v,
                }
            } else {
                // JERR_FRACT_SAMPLE_NOTIMPL
                refused = true;
                Down::Full
            };
            let (mcu_width, mcu_height) = if single { (1, 1) } else { (s.h, s.v) };
            let last = |n: usize, m: usize| if n.is_multiple_of(m) { m } else { n % m };
            let (last_col_width, last_row_height) = if single {
                (1, last(height_in_blocks, s.v))
            } else {
                (last(width_in_blocks, s.h), last(height_in_blocks, s.v))
            };
            blocks_in_mcu += mcu_width * mcu_height;
            let main_w = width_in_blocks * 8;
            comps.push(Comp {
                spec: s.clone(),
                h: s.h,
                v: s.v,
                width_in_blocks,
                mcu_width,
                mcu_height,
                mcu_sample_width: mcu_width * 8,
                last_col_width,
                last_row_height,
                down,
                color: Vec::new(),
                color_w: (main_w * max_h / s.h).max(w),
                main: Vec::new(),
                main_w,
            });
        }
        // JERR_BAD_MCU_SIZE
        if blocks_in_mcu > MAX_BLOCKS_IN_MCU {
            refused = true;
        }
        let mcus_per_row = if single {
            comps[0].width_in_blocks
        } else {
            w.div_ceil(max_h * 8)
        };
        Geometry {
            comps,
            max_v,
            mcus_per_row,
            total_imcu_rows: h.div_ceil(max_v * 8),
            blocks_in_mcu,
            refused,
        }
    }
}

/// A Huffman table ready to code with (`c_derived_tbl`).
struct Derived {
    code: [u32; 256],
    size: [u8; 256],
}

/// `jpeg_make_c_derived_tbl`: `None` where libjpeg says
/// `JERR_BAD_HUFF_TABLE`.
fn derive(t: &HuffTable, dc: bool) -> Option<Box<Derived>> {
    let mut huffsize = Vec::with_capacity(257);
    for (l, &n) in t.bits.iter().enumerate() {
        if huffsize.len() + n as usize > 256 {
            return None;
        }
        huffsize.extend(std::iter::repeat_n(l as u8 + 1, n as usize));
    }
    if t.vals.len() < huffsize.len() {
        return None;
    }
    let mut huffcode = Vec::with_capacity(huffsize.len());
    let mut code: u32 = 0;
    let mut p = 0;
    let mut si = huffsize.first().copied().unwrap_or(0);
    while p < huffsize.len() {
        while p < huffsize.len() && huffsize[p] == si {
            huffcode.push(code);
            code += 1;
            p += 1;
        }
        if code >= 1 << si {
            return None;
        }
        code <<= 1;
        si += 1;
    }
    let mut d = Box::new(Derived {
        code: [0; 256],
        size: [0; 256],
    });
    let max = if dc { 15 } else { 255 };
    for (p, &s) in huffsize.iter().enumerate() {
        let sym = t.vals[p] as usize;
        if sym > max || d.size[sym] != 0 {
            return None;
        }
        d.code[sym] = huffcode[p];
        d.size[sym] = s;
    }
    Some(d)
}

/// The quantiser for one table (`jcdctmgr.c`'s `compute_reciprocal` with
/// libjpeg-turbo's 16-bit `DCTELEM`): a reciprocal, a rounding correction and
/// a shift for each coefficient, so that the quantised value is libjpeg's.
struct Divisors {
    recip: [u16; 64],
    corr: [u16; 64],
    shift: [u32; 64],
}

fn divisors(q: &[u16; 64]) -> Divisors {
    let mut d = Divisors {
        recip: [0; 64],
        corr: [0; 64],
        shift: [0; 64],
    };
    for (i, &qv) in q.iter().enumerate() {
        // The DCT's output is scaled up by 8.
        // A table value is 1 to 255 (the parameters keep it so); 0 would
        // divide by zero.
        let divisor = u32::from(qv.max(1)) << 3;
        let b = 32 - divisor.leading_zeros() - 1;
        let mut r = 16 + b;
        let mut fq = (1u32 << r) / divisor;
        let fr = (1u32 << r) % divisor;
        let mut c = divisor / 2;
        if fr == 0 {
            fq >>= 1;
            r -= 1;
        } else if fr <= divisor / 2 {
            c += 1;
        } else {
            fq += 1;
        }
        d.recip[i] = fq as u16;
        d.corr[i] = c as u16;
        d.shift[i] = r - 16;
    }
    d
}

/// `jpeg_fdct_islow`: libjpeg's integer DCT, on level-shifted samples.
fn fdct_islow(data: &mut [i32; 64]) {
    const CONST_BITS: i32 = 13;
    const PASS1_BITS: i32 = 2;
    const F_0_298: i32 = 2446;
    const F_0_390: i32 = 3196;
    const F_0_541: i32 = 4433;
    const F_0_765: i32 = 6270;
    const F_0_899: i32 = 7373;
    const F_1_175: i32 = 9633;
    const F_1_501: i32 = 12299;
    const F_1_847: i32 = 15137;
    const F_1_961: i32 = 16069;
    const F_2_053: i32 = 16819;
    const F_2_562: i32 = 20995;
    const F_3_072: i32 = 25172;
    let descale = |x: i32, n: i32| (x + (1 << (n - 1))) >> n;
    // Pass 1: rows.
    for r in 0..8 {
        let d = &mut data[r * 8..r * 8 + 8];
        let tmp0 = d[0] + d[7];
        let tmp7 = d[0] - d[7];
        let tmp1 = d[1] + d[6];
        let tmp6 = d[1] - d[6];
        let tmp2 = d[2] + d[5];
        let tmp5 = d[2] - d[5];
        let tmp3 = d[3] + d[4];
        let tmp4 = d[3] - d[4];
        let tmp10 = tmp0 + tmp3;
        let tmp13 = tmp0 - tmp3;
        let tmp11 = tmp1 + tmp2;
        let tmp12 = tmp1 - tmp2;
        d[0] = (tmp10 + tmp11) << PASS1_BITS;
        d[4] = (tmp10 - tmp11) << PASS1_BITS;
        let z1 = (tmp12 + tmp13) * F_0_541;
        d[2] = descale(z1 + tmp13 * F_0_765, CONST_BITS - PASS1_BITS);
        d[6] = descale(z1 + tmp12 * -F_1_847, CONST_BITS - PASS1_BITS);
        let z1 = tmp4 + tmp7;
        let z2 = tmp5 + tmp6;
        let z3 = tmp4 + tmp6;
        let z4 = tmp5 + tmp7;
        let z5 = (z3 + z4) * F_1_175;
        let tmp4 = tmp4 * F_0_298;
        let tmp5 = tmp5 * F_2_053;
        let tmp6 = tmp6 * F_3_072;
        let tmp7 = tmp7 * F_1_501;
        let z1 = z1 * -F_0_899;
        let z2 = z2 * -F_2_562;
        let z3 = z3 * -F_1_961 + z5;
        let z4 = z4 * -F_0_390 + z5;
        d[7] = descale(tmp4 + z1 + z3, CONST_BITS - PASS1_BITS);
        d[5] = descale(tmp5 + z2 + z4, CONST_BITS - PASS1_BITS);
        d[3] = descale(tmp6 + z2 + z3, CONST_BITS - PASS1_BITS);
        d[1] = descale(tmp7 + z1 + z4, CONST_BITS - PASS1_BITS);
    }
    // Pass 2: columns.
    for c in 0..8 {
        let at = |k: usize| c + 8 * k;
        let tmp0 = data[at(0)] + data[at(7)];
        let tmp7 = data[at(0)] - data[at(7)];
        let tmp1 = data[at(1)] + data[at(6)];
        let tmp6 = data[at(1)] - data[at(6)];
        let tmp2 = data[at(2)] + data[at(5)];
        let tmp5 = data[at(2)] - data[at(5)];
        let tmp3 = data[at(3)] + data[at(4)];
        let tmp4 = data[at(3)] - data[at(4)];
        let tmp10 = tmp0 + tmp3;
        let tmp13 = tmp0 - tmp3;
        let tmp11 = tmp1 + tmp2;
        let tmp12 = tmp1 - tmp2;
        data[at(0)] = descale(tmp10 + tmp11, PASS1_BITS);
        data[at(4)] = descale(tmp10 - tmp11, PASS1_BITS);
        let z1 = (tmp12 + tmp13) * F_0_541;
        data[at(2)] = descale(z1 + tmp13 * F_0_765, CONST_BITS + PASS1_BITS);
        data[at(6)] = descale(z1 + tmp12 * -F_1_847, CONST_BITS + PASS1_BITS);
        let z1 = tmp4 + tmp7;
        let z2 = tmp5 + tmp6;
        let z3 = tmp4 + tmp6;
        let z4 = tmp5 + tmp7;
        let z5 = (z3 + z4) * F_1_175;
        let tmp4 = tmp4 * F_0_298;
        let tmp5 = tmp5 * F_2_053;
        let tmp6 = tmp6 * F_3_072;
        let tmp7 = tmp7 * F_1_501;
        let z1 = z1 * -F_0_899;
        let z2 = z2 * -F_2_562;
        let z3 = z3 * -F_1_961 + z5;
        let z4 = z4 * -F_0_390 + z5;
        data[at(7)] = descale(tmp4 + z1 + z3, CONST_BITS + PASS1_BITS);
        data[at(5)] = descale(tmp5 + z2 + z4, CONST_BITS + PASS1_BITS);
        data[at(3)] = descale(tmp6 + z2 + z3, CONST_BITS + PASS1_BITS);
        data[at(1)] = descale(tmp7 + z1 + z4, CONST_BITS + PASS1_BITS);
    }
}

/// `quantize`, by libjpeg-turbo's reciprocals.
fn quantize(ws: &[i32; 64], d: &Divisors, out: &mut [i16; 64]) {
    for i in 0..64 {
        let t = ws[i];
        let mag = t.unsigned_abs();
        let p = ((mag + u32::from(d.corr[i])) as u64 * u64::from(d.recip[i])) >> (d.shift[i] + 16);
        let q = p as i32;
        out[i] = if t < 0 { -q } else { q } as i16;
    }
}

/// RGB to YCbCr in libjpeg's fixed point (`jccolor.c`): Y, Cb, Cr.
fn ycc(r: i32, g: i32, b: i32) -> (u8, u8, u8) {
    const HALF: i32 = 1 << 15;
    const OFF: i32 = 128 << 16;
    let y = (19595 * r + 38470 * g + 7471 * b + HALF) >> 16;
    let cb = (-11059 * r - 21709 * g + 32768 * b + OFF + HALF - 1) >> 16;
    let cr = (32768 * r - 27439 * g - 5329 * b + OFF + HALF - 1) >> 16;
    (y as u8, cb as u8, cr as u8)
}

/// libjpeg's `expand_right_edge`: copy each row's last sample out to
/// `to` columns.
fn expand_right(buf: &mut [u8], stride: usize, rows: usize, from: usize, to: usize) {
    if to <= from || from == 0 {
        return;
    }
    for r in 0..rows {
        let row = &mut buf[r * stride..r * stride + to];
        let v = row[from - 1];
        row[from..to].fill(v);
    }
}

/// The state of a `DCTEncode` filter.
pub(crate) struct DctEncodeState {
    p: DctParams,
    g: Geometry,
    started: bool,
    /// The trailer (the last bits and EOI) is written.
    done: bool,
    divisors: [Option<Box<Divisors>>; 4],
    dc_tbl: [Option<Box<Derived>>; 4],
    ac_tbl: [Option<Box<Derived>>; 4],
    /// The scan line being collected.
    line: Vec<u8>,
    next_scanline: u32,
    // `jcprepct.c`
    next_buf_row: usize,
    rows_to_go: u32,
    rowgroup_ctr: usize,
    // `jccoefct.c`
    imcu_ready: bool,
    imcu_row_num: usize,
    mcu_ctr: usize,
    mcu_vert_offset: usize,
    mcu_rows_per_imcu_row: usize,
    mcu: Vec<[i16; 64]>,
    // `jchuff.c`
    last_dc: [i32; 4],
    restarts_to_go: u32,
    next_restart_num: u8,
    bits: u64,
    nbits: u32,
    pending: Vec<u8>,
    pending_at: usize,
    uncharged: usize,
}

impl DctEncodeState {
    pub(crate) fn new(p: DctParams) -> Box<Self> {
        let mut g = Geometry::new(&p);
        for c in &mut g.comps {
            c.color = vec![0; g.max_v * c.color_w];
            c.main = vec![0; c.v * 8 * c.main_w];
        }
        let line = Vec::with_capacity(p.columns as usize * p.colors);
        let blocks = g.blocks_in_mcu.min(64);
        let rows = p.rows;
        let interval = p.restart_interval;
        Box::new(DctEncodeState {
            p,
            g,
            started: false,
            done: false,
            divisors: [None, None, None, None],
            dc_tbl: [None, None, None, None],
            ac_tbl: [None, None, None, None],
            line,
            next_scanline: 0,
            next_buf_row: 0,
            rows_to_go: rows,
            rowgroup_ctr: 0,
            imcu_ready: false,
            imcu_row_num: 0,
            mcu_ctr: 0,
            mcu_vert_offset: 0,
            mcu_rows_per_imcu_row: 0,
            mcu: vec![[0; 64]; blocks],
            last_dc: [0; 4],
            restarts_to_go: interval,
            next_restart_num: 0,
            bits: 0,
            nbits: 0,
            pending: Vec::new(),
            pending_at: 0,
            uncharged: 0,
        })
    }

    pub(crate) fn process(
        &mut self,
        input: &[u8],
        out: &mut Vec<u8>,
        room: usize,
        last: bool,
        budget: Option<&DecodeBudget>,
    ) -> Result<Step, PsError> {
        let mut room = room;
        if !self.drain(out, &mut room) {
            return Ok(Step {
                consumed: 0,
                full: true,
            });
        }
        if !self.started {
            self.start()?;
            self.started = true;
            if !self.drain(out, &mut room) {
                return Ok(Step {
                    consumed: 0,
                    full: true,
                });
            }
        }
        let width = self.p.columns as usize * self.p.colors;
        let mut consumed = 0;
        loop {
            if self.imcu_ready {
                self.encode_imcu(budget)?;
                if !self.drain(out, &mut room) {
                    return Ok(Step {
                        consumed,
                        full: true,
                    });
                }
                continue;
            }
            if self.next_scanline == self.p.rows {
                if !self.done {
                    if let Some(b) = budget {
                        b.charge(std::mem::take(&mut self.uncharged))?;
                    }
                    self.finish();
                    self.done = true;
                }
                // gs ends the stream with the last row, and takes nothing
                // more.
                let full = !self.drain(out, &mut room);
                return Ok(Step {
                    consumed: input.len(),
                    full,
                });
            }
            if consumed == input.len() {
                break;
            }
            let n = (width - self.line.len()).min(input.len() - consumed);
            self.line.extend_from_slice(&input[consumed..consumed + n]);
            consumed += n;
            if self.line.len() == width {
                self.take_row();
                self.line.clear();
                self.next_scanline += 1;
            }
        }
        if last {
            // Fewer rows than `Rows`: gs's "premature EOD", an `ERRC`. What
            // was done is charged first (the driver charges only a run that
            // returns).
            if let Some(b) = budget {
                b.charge(std::mem::take(&mut self.uncharged) + consumed)?;
            }
            return Err(PsError::Io);
        }
        Ok(Step {
            consumed,
            full: false,
        })
    }

    /// Write out what is held, as `room` allows; whether all of it went.
    fn drain(&mut self, out: &mut Vec<u8>, room: &mut usize) -> bool {
        let n = (self.pending.len() - self.pending_at).min(*room);
        out.extend_from_slice(&self.pending[self.pending_at..self.pending_at + n]);
        self.pending_at += n;
        *room -= n;
        if self.pending_at == self.pending.len() {
            self.pending.clear();
            self.pending_at = 0;
            true
        } else {
            false
        }
    }

    /// `jpeg_start_compress` and the headers: SOI, gs's markers, the
    /// tables, the frame and the scan.
    fn start(&mut self) -> Result<(), PsError> {
        if self.g.refused {
            return Err(PsError::Io);
        }
        for c in &self.g.comps {
            let s = &c.spec;
            let q = self.p.quant[s.quant].as_ref().ok_or(PsError::Io)?;
            if self.divisors[s.quant].is_none() {
                self.divisors[s.quant] = Some(Box::new(divisors(q)));
            }
            if self.dc_tbl[s.dc].is_none() {
                let t = self.p.dc[s.dc].as_ref().ok_or(PsError::Io)?;
                self.dc_tbl[s.dc] = Some(derive(t, true).ok_or(PsError::Io)?);
            }
            if self.ac_tbl[s.ac].is_none() {
                let t = self.p.ac[s.ac].as_ref().ok_or(PsError::Io)?;
                self.ac_tbl[s.ac] = Some(derive(t, false).ok_or(PsError::Io)?);
            }
        }
        let o = &mut self.pending;
        o.extend_from_slice(&[0xff, 0xd8]);
        o.extend_from_slice(&self.p.markers);
        if let Some(ct) = self.p.adobe {
            o.extend_from_slice(&[
                0xff, 0xee, 0, 14, b'A', b'd', b'o', b'b', b'e', 0, 100, 0, 0, 0, 0, ct,
            ]);
        }
        // DQT, each table once.
        let mut sent = [false; 4];
        let mut prec = false;
        for c in &self.g.comps {
            let n = c.spec.quant;
            let q = self.p.quant[n].as_ref().ok_or(PsError::Io)?;
            let wide = q.iter().any(|&v| v > 255);
            prec |= wide;
            if !sent[n] {
                sent[n] = true;
                let len: u16 = if wide { 64 * 2 + 3 } else { 64 + 3 };
                o.extend_from_slice(&[0xff, 0xdb]);
                o.extend_from_slice(&len.to_be_bytes());
                o.push(n as u8 + if wide { 0x10 } else { 0 });
                for &k in &NATURAL {
                    if wide {
                        o.push((q[k] >> 8) as u8);
                    }
                    o.push(q[k] as u8);
                }
            }
        }
        // SOF0, or SOF1 for tables past the baseline's.
        let baseline = !prec
            && self
                .g
                .comps
                .iter()
                .all(|c| c.spec.dc <= 1 && c.spec.ac <= 1);
        let n = self.g.comps.len();
        o.extend_from_slice(&[0xff, if baseline { 0xc0 } else { 0xc1 }]);
        o.extend_from_slice(&((3 * n + 8) as u16).to_be_bytes());
        o.push(8);
        o.extend_from_slice(&(self.p.rows as u16).to_be_bytes());
        o.extend_from_slice(&(self.p.columns as u16).to_be_bytes());
        o.push(n as u8);
        for c in &self.g.comps {
            o.extend_from_slice(&[c.spec.id, ((c.h << 4) + c.v) as u8, c.spec.quant as u8]);
        }
        // DHT, each table once, DC then AC for each component.
        let mut sent_dc = [false; 4];
        let mut sent_ac = [false; 4];
        for c in &self.g.comps {
            for (ac, n) in [(false, c.spec.dc), (true, c.spec.ac)] {
                let sent = if ac { &mut sent_ac[n] } else { &mut sent_dc[n] };
                if *sent {
                    continue;
                }
                *sent = true;
                let t = if ac { &self.p.ac[n] } else { &self.p.dc[n] };
                let t = t.as_ref().ok_or(PsError::Io)?;
                let count: usize = t.bits.iter().map(|&b| b as usize).sum();
                o.extend_from_slice(&[0xff, 0xc4]);
                o.extend_from_slice(&((2 + 1 + 16 + count) as u16).to_be_bytes());
                o.push(n as u8 + if ac { 0x10 } else { 0 });
                o.extend_from_slice(&t.bits);
                o.extend_from_slice(&t.vals[..count]);
            }
        }
        if self.p.restart_interval != 0 {
            o.extend_from_slice(&[0xff, 0xdd, 0, 4]);
            o.extend_from_slice(&(self.p.restart_interval as u16).to_be_bytes());
        }
        o.extend_from_slice(&[0xff, 0xda]);
        o.extend_from_slice(&((2 * n + 6) as u16).to_be_bytes());
        o.push(n as u8);
        for c in &self.g.comps {
            o.extend_from_slice(&[c.spec.id, ((c.spec.dc << 4) + c.spec.ac) as u8]);
        }
        o.extend_from_slice(&[0, 63, 0]);
        self.start_imcu_row();
        Ok(())
    }

    /// `start_iMCU_row`.
    fn start_imcu_row(&mut self) {
        self.mcu_rows_per_imcu_row = if self.g.comps.len() > 1 {
            1
        } else if self.imcu_row_num + 1 < self.g.total_imcu_rows {
            self.g.comps[0].v
        } else {
            self.g.comps[0].last_row_height
        };
        self.mcu_ctr = 0;
        self.mcu_vert_offset = 0;
    }

    /// One scan line in: colour conversion into the row group, and on a
    /// whole group the downsampling into the iMCU row (`pre_process_data`).
    fn take_row(&mut self) {
        let w = self.p.columns as usize;
        let r = self.next_buf_row;
        let line = &self.line;
        let comps = &mut self.g.comps;
        let cw: Vec<usize> = comps.iter().map(|c| c.color_w).collect();
        match self.p.space {
            ColorSpace::YCbCr => {
                for x in 0..w {
                    let (y, cb, cr) = ycc(
                        i32::from(line[3 * x]),
                        i32::from(line[3 * x + 1]),
                        i32::from(line[3 * x + 2]),
                    );
                    comps[0].color[r * cw[0] + x] = y;
                    comps[1].color[r * cw[1] + x] = cb;
                    comps[2].color[r * cw[2] + x] = cr;
                }
            }
            ColorSpace::Ycck => {
                for x in 0..w {
                    let (y, cb, cr) = ycc(
                        255 - i32::from(line[4 * x]),
                        255 - i32::from(line[4 * x + 1]),
                        255 - i32::from(line[4 * x + 2]),
                    );
                    comps[0].color[r * cw[0] + x] = y;
                    comps[1].color[r * cw[1] + x] = cb;
                    comps[2].color[r * cw[2] + x] = cr;
                    comps[3].color[r * cw[3] + x] = line[4 * x + 3];
                }
            }
            // Gray, RGB and CMYK are copied.
            _ => {
                let n = comps.len();
                for (ci, c) in comps.iter_mut().enumerate() {
                    let row = &mut c.color[r * c.color_w..r * c.color_w + w];
                    for (x, s) in row.iter_mut().enumerate() {
                        *s = line[n * x + ci];
                    }
                }
            }
        }
        self.next_buf_row += 1;
        self.rows_to_go -= 1;
        let max_v = self.g.max_v;
        if self.rows_to_go == 0 && self.next_buf_row < max_v {
            for c in comps.iter_mut() {
                let src = (self.next_buf_row - 1) * c.color_w;
                for row in self.next_buf_row..max_v {
                    c.color.copy_within(src..src + w, row * c.color_w);
                }
            }
            self.next_buf_row = max_v;
        }
        if self.next_buf_row == max_v {
            let g = self.rowgroup_ctr;
            for c in comps.iter_mut() {
                downsample(c, w, max_v, g);
            }
            self.next_buf_row = 0;
            self.rowgroup_ctr += 1;
        }
        if self.rows_to_go == 0 && self.rowgroup_ctr < 8 {
            for c in comps.iter_mut() {
                let from = self.rowgroup_ctr * c.v;
                let src = (from - 1) * c.main_w;
                for row in from..8 * c.v {
                    c.main.copy_within(src..src + c.main_w, row * c.main_w);
                }
            }
            self.rowgroup_ctr = 8;
        }
        if self.rowgroup_ctr == 8 {
            self.imcu_ready = true;
        }
    }

    /// `compress_data` for the iMCU row, resumable: it stops after an MCU
    /// once `PENDING_CHUNK` bytes are held, and goes on from there.
    fn encode_imcu(&mut self, budget: Option<&DecodeBudget>) -> Result<(), PsError> {
        while self.mcu_vert_offset < self.mcu_rows_per_imcu_row {
            while self.mcu_ctr < self.g.mcus_per_row {
                self.encode_mcu(self.mcu_vert_offset, self.mcu_ctr, budget)?;
                self.mcu_ctr += 1;
                if self.pending.len() >= PENDING_CHUNK {
                    return Ok(());
                }
            }
            self.mcu_ctr = 0;
            self.mcu_vert_offset += 1;
        }
        self.imcu_row_num += 1;
        self.start_imcu_row();
        self.imcu_ready = false;
        self.rowgroup_ctr = 0;
        Ok(())
    }

    /// One MCU: its blocks transformed (dummy blocks past the edges), then
    /// Huffman coded (`encode_mcu_huff`).
    fn encode_mcu(
        &mut self,
        yoffset: usize,
        col: usize,
        budget: Option<&DecodeBudget>,
    ) -> Result<(), PsError> {
        let last_col = self.g.mcus_per_row - 1;
        let last_row = self.g.total_imcu_rows - 1;
        let mut blkn = 0;
        let mut ws = [0i32; 64];
        for c in &self.g.comps {
            let d = self.divisors[c.spec.quant].as_deref().ok_or(PsError::Io)?;
            let blockcnt = if col < last_col {
                c.mcu_width
            } else {
                c.last_col_width
            };
            let xpos = col * c.mcu_sample_width;
            let mut ypos = yoffset * 8;
            for yindex in 0..c.mcu_height {
                if self.imcu_row_num < last_row || yoffset + yindex < c.last_row_height {
                    for bi in 0..blockcnt {
                        let x0 = xpos + bi * 8;
                        for r in 0..8 {
                            let row = (ypos + r) * c.main_w + x0;
                            for k in 0..8 {
                                ws[r * 8 + k] = i32::from(c.main[row + k]) - 128;
                            }
                        }
                        fdct_islow(&mut ws);
                        quantize(&ws, d, &mut self.mcu[blkn + bi]);
                    }
                    for bi in blockcnt..c.mcu_width {
                        let dc = self.mcu[blkn + bi - 1][0];
                        self.mcu[blkn + bi] = [0; 64];
                        self.mcu[blkn + bi][0] = dc;
                    }
                } else {
                    let dc = self.mcu[blkn - 1][0];
                    for bi in 0..c.mcu_width {
                        self.mcu[blkn + bi] = [0; 64];
                        self.mcu[blkn + bi][0] = dc;
                    }
                }
                blkn += c.mcu_width;
                ypos += 8;
            }
        }
        self.uncharged += blkn * 64;
        if self.uncharged >= CHARGE_EVERY {
            if let Some(b) = budget {
                b.charge(self.uncharged)?;
            }
            self.uncharged = 0;
        }
        // Restart marker.
        if self.p.restart_interval != 0 && self.restarts_to_go == 0 {
            flush_bits(&mut self.bits, &mut self.nbits, &mut self.pending);
            self.pending
                .extend_from_slice(&[0xff, 0xd0 + self.next_restart_num]);
            self.last_dc = [0; 4];
        }
        let mut blkn = 0;
        for ci in 0..self.g.comps.len() {
            let c = &self.g.comps[ci];
            let (dc, ac) = (c.spec.dc, c.spec.ac);
            for _ in 0..c.mcu_width * c.mcu_height {
                let dct = self.dc_tbl[dc].as_deref().ok_or(PsError::Io)?;
                let act = self.ac_tbl[ac].as_deref().ok_or(PsError::Io)?;
                let mut w = Bits {
                    bits: &mut self.bits,
                    n: &mut self.nbits,
                    out: &mut self.pending,
                };
                encode_block(&mut w, &self.mcu[blkn], &mut self.last_dc[ci], dct, act)?;
                blkn += 1;
            }
        }
        if self.p.restart_interval != 0 {
            if self.restarts_to_go == 0 {
                self.restarts_to_go = self.p.restart_interval;
                self.next_restart_num = (self.next_restart_num + 1) & 7;
            }
            self.restarts_to_go -= 1;
        }
        Ok(())
    }

    /// `jpeg_finish_compress`: the last bits and EOI.
    fn finish(&mut self) {
        flush_bits(&mut self.bits, &mut self.nbits, &mut self.pending);
        self.pending.extend_from_slice(&[0xff, 0xd9]);
    }
}

/// The Huffman coder's bit buffer and output (`emit_bits`): whole bytes
/// go out with a 0 after each `FF`.
struct Bits<'a> {
    bits: &'a mut u64,
    n: &'a mut u32,
    out: &'a mut Vec<u8>,
}

impl Bits<'_> {
    fn put(&mut self, code: u32, n: u32) {
        *self.bits = (*self.bits << n) | u64::from(code);
        *self.n += n;
        while *self.n >= 8 {
            *self.n -= 8;
            let byte = (*self.bits >> *self.n) as u8;
            self.out.push(byte);
            if byte == 0xff {
                self.out.push(0);
            }
        }
        *self.bits &= (1 << *self.n) - 1;
    }
}

/// `flush_bits`: pad the last byte with 1 bits.
fn flush_bits(bits: &mut u64, n: &mut u32, out: &mut Vec<u8>) {
    if *n > 0 {
        let pad = 8 - *n;
        Bits { bits, n, out }.put((1 << pad) - 1, pad);
    }
    *bits = 0;
    *n = 0;
}

/// `encode_one_block`: the DC difference, then the AC run/size codes. A
/// symbol the table has no code for is an `ioerror` (libjpeg-turbo would
/// write a code of no bits; only a `HuffTables` table can lack one).
fn encode_block(
    w: &mut Bits,
    b: &[i16; 64],
    last_dc: &mut i32,
    dct: &Derived,
    act: &Derived,
) -> Result<(), PsError> {
    let emit = |t: &Derived, sym: usize, w: &mut Bits| {
        if t.size[sym] == 0 {
            return Err(PsError::Io);
        }
        w.put(t.code[sym], u32::from(t.size[sym]));
        Ok(())
    };
    let v = i32::from(b[0]);
    let diff = v - *last_dc;
    *last_dc = v;
    let (mag, bits) = if diff < 0 {
        (-diff, diff - 1)
    } else {
        (diff, diff)
    };
    let n = 32 - (mag as u32).leading_zeros();
    if n > 11 {
        return Err(PsError::Io);
    }
    emit(dct, n as usize, w)?;
    if n > 0 {
        w.put(bits as u32 & ((1 << n) - 1), n);
    }
    let mut run = 0usize;
    for &k in &NATURAL[1..] {
        let v = i32::from(b[k]);
        if v == 0 {
            run += 1;
            continue;
        }
        while run > 15 {
            emit(act, 0xf0, w)?;
            run -= 16;
        }
        let (mag, bits) = if v < 0 { (-v, v - 1) } else { (v, v) };
        let n = 32 - (mag as u32).leading_zeros();
        if n > 10 {
            return Err(PsError::Io);
        }
        emit(act, (run << 4) + n as usize, w)?;
        w.put(bits as u32 & ((1 << n) - 1), n);
        run = 0;
    }
    if run > 0 {
        emit(act, 0, w)?;
    }
    Ok(())
}

/// Downsample a row group (`max_v` rows of `c.color`) into row group `g` of
/// the iMCU row (`sep_downsample` and its methods).
fn downsample(c: &mut Comp, w: usize, max_v: usize, g: usize) {
    let out_cols = c.main_w;
    let out0 = g * c.v;
    match c.down {
        Down::Full => {
            for r in 0..max_v {
                let (s, d) = (r * c.color_w, (out0 + r) * c.main_w);
                c.main[d..d + w].copy_from_slice(&c.color[s..s + w]);
            }
            expand_right(&mut c.main[out0 * c.main_w..], c.main_w, max_v, w, out_cols);
        }
        Down::H2V1 => {
            expand_right(&mut c.color, c.color_w, max_v, w, out_cols * 2);
            for r in 0..c.v {
                let (s, d) = (r * c.color_w, (out0 + r) * c.main_w);
                let mut bias = 0;
                for x in 0..out_cols {
                    let a = u32::from(c.color[s + 2 * x]) + u32::from(c.color[s + 2 * x + 1]);
                    c.main[d + x] = ((a + bias) >> 1) as u8;
                    bias ^= 1;
                }
            }
        }
        Down::H2V2 => {
            expand_right(&mut c.color, c.color_w, max_v, w, out_cols * 2);
            for r in 0..c.v {
                let (s0, s1) = (2 * r * c.color_w, (2 * r + 1) * c.color_w);
                let d = (out0 + r) * c.main_w;
                let mut bias = 1;
                for x in 0..out_cols {
                    let a = u32::from(c.color[s0 + 2 * x])
                        + u32::from(c.color[s0 + 2 * x + 1])
                        + u32::from(c.color[s1 + 2 * x])
                        + u32::from(c.color[s1 + 2 * x + 1]);
                    c.main[d + x] = ((a + bias) >> 2) as u8;
                    bias ^= 3;
                }
            }
        }
        Down::Int { h, v } => {
            expand_right(&mut c.color, c.color_w, max_v, w, out_cols * h);
            let num = (h * v) as u32;
            for r in 0..c.v {
                let d = (out0 + r) * c.main_w;
                for x in 0..out_cols {
                    let mut sum = 0u32;
                    for dy in 0..v {
                        let s = (r * v + dy) * c.color_w + x * h;
                        for dx in 0..h {
                            sum += u32::from(c.color[s + dx]);
                        }
                    }
                    c.main[d + x] = ((sum + num / 2) / num) as u8;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn encode(p: DctParams, data: &[u8]) -> Vec<u8> {
        let mut st = DctEncodeState::new(p);
        let mut out = Vec::new();
        let step = st
            .process(data, &mut out, usize::MAX / 4, true, None)
            .unwrap();
        assert!(!step.full);
        out
    }

    #[test]
    fn a_flat_grey_block_is_one_dc_and_an_eob() {
        let mut p = DctParams::defaults(8, 8, 1);
        p.set_linear_quality(100);
        let out = encode(p, &[128; 64]);
        // DC diff 0 (code 00, 2 bits), EOB (1010), padded with 1s: 0x2b? no:
        // 00 1010 11 = 0x2b.
        assert_eq!(&out[out.len() - 3..], &[0x2b, 0xff, 0xd9]);
        assert_eq!(&out[..2], &[0xff, 0xd8]);
    }

    #[test]
    fn the_reciprocal_quantiser_rounds_as_division() {
        for q in [1u16, 2, 3, 7, 16, 99, 255] {
            let mut t = [0u16; 64];
            t.fill(q);
            let d = divisors(&t);
            for v in -2048i32..=2048 {
                let mut ws = [0i32; 64];
                ws[0] = v;
                let mut out = [0i16; 64];
                quantize(&ws, &d, &mut out);
                let div = i32::from(q) * 8;
                let want = (v.abs() + div / 2) / div * v.signum();
                assert_eq!(i32::from(out[0]), want, "q {q} v {v}");
            }
        }
    }
}
