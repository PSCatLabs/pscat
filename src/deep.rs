//! A 16-bit shadow of the page for fills that composite (#731 part 2).
//!
//! The page is tiny-skia's 8-bit premultiplied RGBA [`Pixmap`], and every
//! reader (PNG, the window, WebAssembly, sheets, bands) keeps reading it.
//! An 8-bit page cannot hold a stack of faint layers: once
//! `(target - current) * alpha` falls under half a level a layer changes
//! nothing, so 1000 fills of white at 0.002 over black stalled at 128 where
//! the arithmetic gives 221. [`Deep`] keeps a 16-bit copy of each pixel a
//! fill composites, composites in f32 with the exact `setalpha`, and writes
//! both the 16-bit value and the 8-bit pixel each time, so the page stays
//! current and nothing downstream changes.
//!
//! Only `fill` and glyphs composite here; strokes, images and `shfill` still
//! write the 8-bit page through tiny-skia. Each 16-bit pixel checks itself
//! against the 8-bit one before use: if another writer moved the 8-bit
//! pixel out of the 16-bit value's rounding bucket, the 16-bit value is
//! taken from the 8-bit pixel again. So nothing has to tell the shadow
//! what the other writers did, and the shadow can be wrong by at most the
//! half level the 8-bit page itself rounds to.
//!
//! A single blend over a pixel the shadow had not seen gives tiny-skia's f32
//! pipeline's bytes exactly when the alpha is 1 (same inputs, same float
//! operations, round to nearest even); a test pins that, so edges and
//! glyphs of opaque art render as before. Below alpha 1 the result can
//! move by a level, because the alpha is exact where tiny-skia's paint
//! carries it as a byte.
//!
//! Memory: 8 bytes a pixel, allocated a row at a time when a fill first
//! composites into it. Under `--max-memory` the shadow is used only when
//! a whole page of it would take at most a quarter of the cap, decided
//! from the page size and the cap alone so a render never depends on how
//! much heap happens to be free ([`Deep::allowed`]).

use tiny_skia::{Pixmap, PremultipliedColorU8};

/// Tolerance of the bucket check, in 16-bit units: a pixel's 16-bit value
/// `d` and its 8-bit value `p` agree when `|d - 257 p| <= BUCKET`. Half a
/// level is 128.5 units; a tie rounds either way, so 129.
const BUCKET: i32 = 129;

/// tiny-skia's byte-to-float factor (`load_8888`), kept identical so a
/// pixel loaded from the 8-bit page composites exactly as tiny-skia would.
const FROM_U8: f32 = 1.0 / 255.0;
const FROM_U16: f32 = 1.0 / 65535.0;

/// How a composited fill blends with the page.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Blend {
    Normal,
    Multiply,
}

/// The source of a composite: a flat colour (each channel the byte tiny-skia
/// would get, as a float, unpremultiplied), its exact alpha, and the blend.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Source {
    rgb: [f32; 3],
    alpha: f32,
    blend: Blend,
}

impl Source {
    pub(crate) fn new(rgb8: [u8; 3], alpha: f32, blend: Blend) -> Self {
        Source {
            // As tiny-skia's `Color::from_rgba8` (`NormalizedF32::new_u8`).
            rgb: rgb8.map(|c| f32::from(c) / 255.0),
            // A NaN alpha paints nothing, as its byte (0) did.
            alpha: if alpha.is_nan() {
                0.0
            } else {
                alpha.clamp(0.0, 1.0)
            },
            blend,
        }
    }
}

/// The 16-bit shadow: one premultiplied RGBA `u16` quadruple per pixel, a
/// row allocated when first composited into (an empty row is not yet
/// allocated).
#[derive(Default)]
pub(crate) struct Deep {
    width: usize,
    rows: Vec<Vec<u16>>,
}

impl Deep {
    /// Whether a `width` x `height` page may have a shadow under a memory
    /// cap of `max_memory` bytes (`None`: no cap): a whole page of it at
    /// most a quarter of the cap.
    pub(crate) fn allowed(width: u32, height: u32, max_memory: Option<usize>) -> bool {
        match max_memory {
            None => true,
            Some(max) => {
                (width as usize)
                    .saturating_mul(height as usize)
                    .saturating_mul(8)
                    <= max / 4
            }
        }
    }

    /// The bytes compositing into `rows` (half-open row ranges, which may
    /// overlap) of a `width` x `height` page would allocate: each row not
    /// yet allocated, and the row table if the shadow does not fit the page
    /// yet. `fresh`: count as if the shadow were cleared first (a pending
    /// showpage erase), less what that clear frees, since the old shadow is
    /// dropped before the new rows are allocated (Codex round 2). For the
    /// memory preflight (#731, Codex round 1).
    pub(crate) fn new_bytes(
        &self,
        width: u32,
        height: u32,
        fresh: bool,
        rows: impl Iterator<Item = (u32, u32)>,
    ) -> usize {
        let (w, h) = (width as usize, height as usize);
        let fitted = !fresh && self.width == w && self.rows.len() == h;
        let mut seen = vec![false; h];
        let mut count = 0_usize;
        for (y0, y1) in rows {
            let (y0, y1) = ((y0 as usize).min(h), (y1 as usize).min(h));
            for (y, seen) in seen.iter_mut().enumerate().take(y1).skip(y0) {
                let have = fitted && !self.rows[y].is_empty();
                if !*seen && !have {
                    count += 1;
                }
                *seen = true;
            }
        }
        let table = if fitted {
            0
        } else {
            h.saturating_mul(std::mem::size_of::<Vec<u16>>())
        };
        let need = count
            .saturating_mul(w)
            .saturating_mul(4 * std::mem::size_of::<u16>())
            .saturating_add(table);
        if fresh {
            need.saturating_sub(self.held_bytes())
        } else {
            need
        }
    }

    /// The heap the shadow holds now: its row table and allocated rows.
    fn held_bytes(&self) -> usize {
        let rows: usize = self
            .rows
            .iter()
            .map(|r| r.capacity() * std::mem::size_of::<u16>())
            .sum();
        rows.saturating_add(self.rows.capacity() * std::mem::size_of::<Vec<u16>>())
    }

    /// Forget everything: the page was erased or replaced.
    pub(crate) fn clear(&mut self) {
        self.width = 0;
        self.rows = Vec::new();
    }

    /// Fit the shadow to `pixmap`, clearing it if the size changed.
    fn fit(&mut self, pixmap: &Pixmap) {
        let (w, h) = (pixmap.width() as usize, pixmap.height() as usize);
        if self.width != w || self.rows.len() != h {
            self.width = w;
            self.rows = Vec::new();
            self.rows.resize_with(h, Vec::new);
        }
    }

    /// Record that an opaque fill set pixels `x0..x1` of row `y` to `color`
    /// in the 8-bit page (tiny-skia's fill, which this does not repeat).
    /// Only a row already allocated is touched; a row that is not reads the
    /// 8-bit page when it is first composited into.
    pub(crate) fn note_opaque(
        &mut self,
        pixmap: &Pixmap,
        y: usize,
        x0: usize,
        x1: usize,
        color: PremultipliedColorU8,
    ) {
        self.fit(pixmap);
        let Some(row) = self.rows.get_mut(y) else {
            return;
        };
        if row.is_empty() {
            return;
        }
        let q =
            [color.red(), color.green(), color.blue(), color.alpha()].map(|c| u16::from(c) * 257);
        let x1 = x1.min(self.width);
        for px in row[x0.min(x1) * 4..x1 * 4]
            .as_chunks_mut::<4>()
            .0
            .iter_mut()
        {
            px.copy_from_slice(&q);
        }
    }

    /// Row `y` of the shadow, if `pixmap`-sized and allocated: what a
    /// transparency group's layer (#1406) holds at 16 bits.
    pub(crate) fn row(&self, pixmap: &Pixmap, y: usize) -> Option<&[u16]> {
        let fits =
            self.width == pixmap.width() as usize && self.rows.len() == pixmap.height() as usize;
        self.rows
            .get(y)
            .filter(|r| fits && r.len() == self.width * 4)
            .map(Vec::as_slice)
    }

    /// Composite row `y` of a transparency group's layer (#1406) into row
    /// `y` of `pixmap` and this shadow, at group alpha `g`, source-over or
    /// (`multiply`) Multiply, in f32. The source is the layer's own shadow
    /// (`layer16`) where it still agrees with the layer's 8-bit pixel, so a
    /// stack of faint marks inside the group keeps its precision; the
    /// destination is this shadow where it agrees with the page. Like a
    /// fill's composite, each result is written at 16 bits and rounded to
    /// the page, so a stack of faint groups reaches the colour the
    /// arithmetic gives rather than stalling at 8 bits.
    ///
    /// Only pixels `x0..x1` are composited: the caller passes the span of
    /// the row the layer painted, since a pixel outside it is transparent
    /// and would be skipped untouched anyway (#1495).
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn composite_layer(
        &mut self,
        pixmap: &mut Pixmap,
        y: usize,
        layer8: &[u8],
        layer16: Option<&[u16]>,
        g: f32,
        multiply: bool,
        span: (usize, usize),
    ) {
        self.fit(pixmap);
        let w = self.width;
        if y >= self.rows.len() || layer8.len() != w * 4 {
            return;
        }
        let row = &mut self.rows[y];
        if row.is_empty() {
            row.resize(w * 4, 0);
        }
        let (x0, x1) = (span.0.min(w), span.1.min(w));
        if x0 >= x1 {
            return;
        }
        let page = &mut pixmap.data_mut()[(y * w + x0) * 4..(y * w + x1) * 4];
        let deep = &mut row[x0 * 4..x1 * 4];
        let l8 = &layer8[x0 * 4..x1 * 4];
        // One loop per case, so the compiler drops the branches it does not
        // need from each (#1495). The arithmetic is the same in every one.
        match (layer16.filter(|l| l.len() == w * 4), multiply) {
            (Some(l), false) => layer_span::<true, false>(deep, page, l8, &l[x0 * 4..x1 * 4], g),
            (Some(l), true) => layer_span::<true, true>(deep, page, l8, &l[x0 * 4..x1 * 4], g),
            (None, false) => layer_span::<false, false>(deep, page, l8, &[], g),
            (None, true) => layer_span::<false, true>(deep, page, l8, &[], g),
        }
    }

    /// The composite [`composite_layer`](Self::composite_layer) did before
    /// #1495, one pixel at a time with a branch per case: kept as the oracle
    /// the faster loop is held to, bit for bit.
    #[cfg(test)]
    fn composite_layer_reference(
        &mut self,
        pixmap: &mut Pixmap,
        y: usize,
        layer8: &[u8],
        layer16: Option<&[u16]>,
        g: f32,
        multiply: bool,
    ) {
        self.fit(pixmap);
        let w = self.width;
        if y >= self.rows.len() || layer8.len() != w * 4 {
            return;
        }
        let row = &mut self.rows[y];
        if row.is_empty() {
            row.resize(w * 4, 0);
        }
        let page = &mut pixmap.data_mut()[y * w * 4..(y + 1) * w * 4];
        let fresh = |d16: &[u16; 4], p8: &[u8; 4]| {
            (0..4).all(|c| (i32::from(d16[c]) - i32::from(p8[c]) * 257).abs() <= BUCKET)
        };
        let layer16 = layer16.filter(|l| l.len() == w * 4);
        for (x, (d16, p8)) in row
            .as_chunks_mut::<4>()
            .0
            .iter_mut()
            .zip(page.as_chunks_mut::<4>().0.iter_mut())
            .enumerate()
        {
            let l8: [u8; 4] = [
                layer8[x * 4],
                layer8[x * 4 + 1],
                layer8[x * 4 + 2],
                layer8[x * 4 + 3],
            ];
            let s: [f32; 4] = match layer16 {
                Some(l) => {
                    let l16 = [l[x * 4], l[x * 4 + 1], l[x * 4 + 2], l[x * 4 + 3]];
                    if fresh(&l16, &l8) {
                        l16.map(|v| f32::from(v) * FROM_U16 * g)
                    } else {
                        l8.map(|v| f32::from(v) * FROM_U8 * g)
                    }
                }
                None => l8.map(|v| f32::from(v) * FROM_U8 * g),
            };
            let sa = s[3];
            if sa <= 0.0 {
                continue;
            }
            let d: [f32; 4] = if fresh(d16, p8) {
                d16.map(|v| f32::from(v) * FROM_U16)
            } else {
                p8.map(|v| f32::from(v) * FROM_U8)
            };
            let da = d[3];
            let out_a = sa + da * (1.0 - sa);
            let a16 = (out_a.clamp(0.0, 1.0) * 65535.0).round() as u32;
            for c in 0..4 {
                let v = if c == 3 {
                    a16
                } else {
                    let o = if multiply {
                        s[c] * (1.0 - da) + d[c] * (1.0 - sa) + s[c] * d[c]
                    } else {
                        s[c] + d[c] * (1.0 - sa)
                    };
                    ((o.clamp(0.0, 1.0) * 65535.0).round() as u32).min(a16)
                };
                d16[c] = v as u16;
                p8[c] = ((v + 128) / 257) as u8;
            }
        }
    }

    /// Composite `src` into pixels `x0..x1` of row `y`, each with coverage
    /// `cov[x - x0]` out of 255 (`None`: full coverage), into both the
    /// shadow and `pixmap`.
    pub(crate) fn composite(
        &mut self,
        pixmap: &mut Pixmap,
        y: usize,
        x0: usize,
        x1: usize,
        cov: Option<&[u8]>,
        src: &Source,
    ) {
        self.fit(pixmap);
        let w = self.width;
        if y >= self.rows.len() || x0 >= x1.min(w) {
            return;
        }
        let x1 = x1.min(w);
        let row = &mut self.rows[y];
        if row.is_empty() {
            // Zeros: every pixel that is not transparent black reads as
            // changed behind the shadow, so it loads from the page.
            row.resize(w * 4, 0);
        }
        let deep = &mut row[x0 * 4..x1 * 4];
        let page = &mut pixmap.data_mut()[(y * w + x0) * 4..(y * w + x1) * 4];
        // The source, premultiplied in f32 as tiny-skia's `premultiply`.
        let sa = src.alpha;
        let s = [src.rgb[0] * sa, src.rgb[1] * sa, src.rgb[2] * sa, sa];
        // One loop per case, so the compiler drops the branches it does not
        // need from each.
        match (cov, src.blend) {
            // Translucent source-over: the integer loop.
            (None, Blend::Normal) if sa < 1.0 => over_span::<false>(deep, page, &[], s),
            (Some(c), Blend::Normal) if sa < 1.0 => over_span::<true>(deep, page, c, s),
            // The rest: tiny-skia's float operations (its bytes when opaque).
            (None, Blend::Normal) => blend_span::<false, false>(deep, page, &[], s),
            (None, Blend::Multiply) => blend_span::<false, true>(deep, page, &[], s),
            (Some(c), Blend::Normal) => blend_span::<true, false>(deep, page, c, s),
            (Some(c), Blend::Multiply) => blend_span::<true, true>(deep, page, c, s),
        }
    }
}

/// Whether a 16-bit value still stands for its 8-bit pixel (the bucket
/// check, every channel).
#[inline(always)]
fn agrees(d16: &[u16; 4], p8: &[u8; 4]) -> bool {
    let mut ok = true;
    for c in 0..4 {
        ok &= (i32::from(d16[c]) - i32::from(p8[c]) * 257).abs() <= BUCKET;
    }
    ok
}

/// Composite a span of a group's layer (`l8`, and its shadow `l16` when
/// `L16`) into the same span of the page (`page`, and its shadow `deep`) at
/// group alpha `g`, source-over or (`MUL`) Multiply: the loop of
/// [`Deep::composite_layer`]. Each float operation is the one the reference
/// loop (`composite_layer_reference`) does, in its order, so the bytes and
/// 16-bit values are the same; only the branches and bounds checks are gone
/// (#1495). `1 - sa` and `1 - da` are computed once a pixel rather than once
/// a channel, which is the same value.
#[inline(always)]
fn layer_span<const L16: bool, const MUL: bool>(
    deep: &mut [u16],
    page: &mut [u8],
    l8: &[u8],
    l16: &[u16],
    g: f32,
) {
    let src8 = l8.as_chunks::<4>().0;
    let src16 = l16.as_chunks::<4>().0;
    for (i, (d16, p8)) in deep
        .as_chunks_mut::<4>()
        .0
        .iter_mut()
        .zip(page.as_chunks_mut::<4>().0.iter_mut())
        .enumerate()
    {
        let Some(ls8) = src8.get(i) else {
            break;
        };
        let s: [f32; 4] = if L16 {
            let Some(ls16) = src16.get(i) else {
                break;
            };
            if agrees(ls16, ls8) {
                ls16.map(|v| f32::from(v) * FROM_U16 * g)
            } else {
                ls8.map(|v| f32::from(v) * FROM_U8 * g)
            }
        } else {
            if ls8[3] == 0 {
                // `0 * FROM_U8 * g` is 0: the reference skips it below.
                continue;
            }
            ls8.map(|v| f32::from(v) * FROM_U8 * g)
        };
        let sa = s[3];
        if sa <= 0.0 {
            continue;
        }
        let d: [f32; 4] = if agrees(d16, p8) {
            d16.map(|v| f32::from(v) * FROM_U16)
        } else {
            p8.map(|v| f32::from(v) * FROM_U8)
        };
        let da = d[3];
        let inv_sa = 1.0 - sa;
        let inv_da = 1.0 - da;
        // Source-over is the same expression for the alpha as for a colour
        // (`sa + da (1 - sa)`), so all four lanes run one formula, which the
        // compiler can do four at a time. Multiply's alpha is source-over's.
        let mut o = [0.0_f32; 4];
        for c in 0..4 {
            o[c] = if MUL && c < 3 {
                s[c] * inv_da + d[c] * inv_sa + s[c] * d[c]
            } else {
                s[c] + d[c] * inv_sa
            };
        }
        let mut v = [0_u32; 4];
        for c in 0..4 {
            v[c] = (o[c].clamp(0.0, 1.0) * 65535.0).round() as u32;
        }
        // Premultiplied: no channel above the alpha (the alpha is itself).
        let a16 = v[3];
        for c in 0..4 {
            let q = v[c].min(a16);
            d16[c] = q as u16;
            p8[c] = ((q + 128) / 257) as u8;
        }
    }
}

/// Source-over of premultiplied `s` (translucent) into every pixel of
/// `page` and its shadow `deep` in 16-bit integers, with coverage `cov` when
/// `COV` folded into the source and its alpha (source-over is linear in the
/// source, so that is the same as blending and then interpolating by
/// coverage). The case a page-sized translucent wash runs, about twice
/// as fast as the float loop. There are no tiny-skia bytes to match here
/// (its alpha was a byte), only the 16-bit precision. (Multiply's three
/// products came out slower in integers than in floats.)
fn over_span<const COV: bool>(deep: &mut [u16], page: &mut [u8], cov: &[u8], s: [f32; 4]) {
    let s16 = s.map(|v| (v * 65535.0).round() as u32);
    for (i, (d16, p8)) in deep
        .as_chunks_mut::<4>()
        .0
        .iter_mut()
        .zip(page.as_chunks_mut::<4>().0.iter_mut())
        .enumerate()
    {
        let sc = if COV {
            let m = u32::from(cov[i]);
            if m == 0 {
                continue;
            }
            s16.map(|v| (v * m + 127) / 255)
        } else {
            s16
        };
        let sa = sc[3];
        let mut stale = false;
        for c in 0..4 {
            stale |= (i32::from(d16[c]) - i32::from(p8[c]) * 257).abs() > BUCKET;
        }
        let mut d = [0_u32; 4];
        for c in 0..4 {
            d[c] = if stale {
                u32::from(p8[c]) * 257
            } else {
                u32::from(d16[c])
            };
        }
        // 1 - alpha in Q16.
        let inv = 65536 - ((sa << 16) + 32767) / 65535;
        let mut q = [0_u32; 4];
        for c in 0..4 {
            q[c] = (sc[c] + ((d[c] * inv + 32768) >> 16)).min(65535);
        }
        for c in 0..4 {
            let v = if c < 3 { q[c].min(q[3]) } else { q[3] };
            d16[c] = v as u16;
            // Nearest level: within 128 of 257 times it.
            p8[c] = ((v + 128) / 257) as u8;
        }
    }
}

/// Blend premultiplied source `s` into every pixel of `page` (8-bit RGBA)
/// and `deep` (its 16-bit shadow), with coverage `cov` when `COV`,
/// source-over or (`MUL`) multiply. The float operations are tiny-skia's
/// f32 pipeline's, in its order (`source_over`/`multiply`, then `lerp_u8`
/// for a masked fill, then `store_8888`), so a pixel loaded from the page
/// comes out as tiny-skia would write it.
#[inline(always)]
fn blend_span<const COV: bool, const MUL: bool>(
    deep: &mut [u16],
    page: &mut [u8],
    cov: &[u8],
    s: [f32; 4],
) {
    let sa = s[3];
    let inv_sa = 1.0 - sa;
    // The colour's bytes when the source is opaque source-over.
    let opaque = (!MUL && sa >= 1.0).then(|| s.map(|v| (v * 255.0).round() as u8));
    for (i, (d16, p8)) in deep
        .as_chunks_mut::<4>()
        .0
        .iter_mut()
        .zip(page.as_chunks_mut::<4>().0.iter_mut())
        .enumerate()
    {
        let k = if COV {
            let m = cov[i];
            if m == 0 {
                // tiny-skia's lerp by 0 stores the pixel unchanged.
                continue;
            }
            if m == 255
                && let Some(px) = opaque
            {
                // An opaque source-over at full coverage is the colour
                // (tiny-skia's `(s - d) * 1 + d` rounds back to its byte):
                // the inside of a clipped opaque fill.
                p8.copy_from_slice(&px);
                for c in 0..4 {
                    d16[c] = u16::from(px[c]) * 257;
                }
                continue;
            }
            // As tiny-skia's `lerp_u8`.
            f32::from(m) / 255.0
        } else {
            1.0
        };
        let mut stale = false;
        for c in 0..4 {
            stale |= (i32::from(d16[c]) - i32::from(p8[c]) * 257).abs() > BUCKET;
        }
        let mut d = [0.0_f32; 4];
        for c in 0..4 {
            // A value that is exactly the 8-bit one loads as tiny-skia
            // loads that byte, so a first blend matches its bytes.
            let from8 = f32::from(p8[c]) * FROM_U8;
            let from16 = f32::from(d16[c]) * FROM_U16;
            d[c] = if stale | (d16[c] == u16::from(p8[c]) * 257) {
                from8
            } else {
                from16
            };
        }
        let inv_da = 1.0 - d[3];
        let mut b = [0_u8; 4];
        let mut q = [0_u16; 4];
        for c in 0..4 {
            let r = if MUL {
                s[c] * inv_da + d[c] * inv_sa + s[c] * d[c]
            } else {
                d[c] * inv_sa + s[c]
            };
            let out = if COV { (r - d[c]) * k + d[c] } else { r };
            let v = out.clamp(0.0, 1.0);
            b[c] = (v * 255.0).round_ties_even() as u8;
            q[c] = (v * 65535.0).round_ties_even() as u16;
        }
        // Premultiplied: no channel above alpha (each is rounded on its own).
        for c in 0..3 {
            p8[c] = b[c].min(b[3]);
            d16[c] = q[c].min(q[3]);
        }
        p8[3] = b[3];
        d16[3] = q[3];
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tiny_skia::{BlendMode, Mask, Paint, Rect, Transform};

    /// tiny-skia's f32 pipeline filling a 1x1 pixel of `backdrop` with
    /// `rgb`/`alpha8` through a mask of coverage `m`, or with no mask (a solid
    /// run) when `m` is 0, as `fill_coverage` did before.
    fn skia(backdrop: [u8; 4], rgb: [u8; 3], alpha8: u8, blend: BlendMode, m: u8) -> [u8; 4] {
        let mut pm = Pixmap::new(1, 1).unwrap();
        pm.pixels_mut()[0] =
            PremultipliedColorU8::from_rgba(backdrop[0], backdrop[1], backdrop[2], backdrop[3])
                .unwrap();
        let mut paint = Paint::default();
        paint.set_color_rgba8(rgb[0], rgb[1], rgb[2], alpha8);
        paint.blend_mode = blend;
        paint.anti_alias = false;
        paint.force_hq_pipeline = true;
        let mut mask = Mask::new(1, 1).unwrap();
        mask.data_mut()[0] = m;
        let rect = Rect::from_ltrb(0.0, 0.0, 1.0, 1.0).unwrap();
        let mask = if m == 0 { None } else { Some(&mask) };
        pm.fill_rect(rect, &paint, Transform::identity(), mask);
        let p = pm.pixels()[0];
        [p.red(), p.green(), p.blue(), p.alpha()]
    }

    fn deep(backdrop: [u8; 4], rgb: [u8; 3], alpha: f32, blend: Blend, m: u8) -> [u8; 4] {
        let mut pm = Pixmap::new(1, 1).unwrap();
        pm.pixels_mut()[0] =
            PremultipliedColorU8::from_rgba(backdrop[0], backdrop[1], backdrop[2], backdrop[3])
                .unwrap();
        let mut deep = Deep::default();
        let src = Source::new(rgb, alpha, blend);
        let cov = [m];
        let cov = if m == 0 { None } else { Some(&cov[..]) };
        deep.composite(&mut pm, 0, 0, 1, cov, &src);
        let p = pm.pixels()[0];
        [p.red(), p.green(), p.blue(), p.alpha()]
    }

    /// A small deterministic generator, so the sweep is the same each run.
    fn lcg(state: &mut u32) -> u8 {
        *state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (*state >> 24) as u8
    }

    /// At alpha 1 a first blend gives tiny-skia's bytes exactly, for both
    /// blend modes, any coverage and a solid run, over opaque and
    /// translucent backdrops: the
    /// shadow changes only what stacking changes.
    #[test]
    fn a_first_opaque_blend_matches_tiny_skia() {
        let mut seed = 731;
        for _ in 0..20_000 {
            let a = lcg(&mut seed);
            let a = if a < 128 { 255 } else { a };
            let backdrop = [0, 0, 0].map(|_: u8| lcg(&mut seed).min(a));
            let backdrop = [backdrop[0], backdrop[1], backdrop[2], a];
            let rgb = [lcg(&mut seed), lcg(&mut seed), lcg(&mut seed)];
            let m = lcg(&mut seed);
            for (sk, dp) in [
                (BlendMode::SourceOver, Blend::Normal),
                (BlendMode::Multiply, Blend::Multiply),
            ] {
                assert_eq!(
                    deep(backdrop, rgb, 1.0, dp, m),
                    skia(backdrop, rgb, 255, sk, m),
                    "{dp:?} {rgb:?} over {backdrop:?} at coverage {m}"
                );
            }
        }
    }

    /// Every coverage over every grey backdrop, for a few colours: the
    /// sampled test above, made exhaustive where ties are likeliest.
    #[test]
    fn every_coverage_over_every_grey_matches_tiny_skia() {
        for rgb in [[0, 0, 0], [255, 255, 255], [128, 64, 200], [1, 254, 127]] {
            for m in 0..=255_u8 {
                for g in 0..=255_u8 {
                    for (sk, dp) in [
                        (BlendMode::SourceOver, Blend::Normal),
                        (BlendMode::Multiply, Blend::Multiply),
                    ] {
                        assert_eq!(
                            deep([g, g, g, 255], rgb, 1.0, dp, m),
                            skia([g, g, g, 255], rgb, 255, sk, m),
                            "{dp:?} {rgb:?} over grey {g} at coverage {m}"
                        );
                    }
                }
            }
        }
    }

    /// Below alpha 1 a first blend is within a level of tiny-skia's (whose
    /// alpha is a byte).
    #[test]
    fn a_first_translucent_blend_is_within_a_level() {
        let mut seed = 1731;
        for _ in 0..20_000 {
            let backdrop = [lcg(&mut seed), lcg(&mut seed), lcg(&mut seed), 255];
            let rgb = [lcg(&mut seed), lcg(&mut seed), lcg(&mut seed)];
            let alpha8 = lcg(&mut seed);
            let m = lcg(&mut seed);
            for (sk, dp) in [
                (BlendMode::SourceOver, Blend::Normal),
                (BlendMode::Multiply, Blend::Multiply),
            ] {
                let got = deep(backdrop, rgb, f32::from(alpha8) / 255.0, dp, m);
                let want = skia(backdrop, rgb, alpha8, sk, m);
                for c in 0..4 {
                    assert!(got[c].abs_diff(want[c]) <= 1, "{dp:?} {got:?} vs {want:?}");
                }
            }
        }
    }

    /// A pixel another writer changed is read from the 8-bit page again.
    #[test]
    fn a_pixel_changed_behind_the_shadow_is_reloaded() {
        let mut pm = Pixmap::new(1, 1).unwrap();
        pm.fill(tiny_skia::Color::BLACK);
        let mut deep = Deep::default();
        let white = Source::new([255, 255, 255], 0.002, Blend::Normal);
        for _ in 0..1000 {
            deep.composite(&mut pm, 0, 0, 1, None, &white);
        }
        assert!(pm.pixels()[0].red() > 200);
        // As a stroke would: the 8-bit pixel set to black behind its back.
        pm.fill(tiny_skia::Color::BLACK);
        deep.composite(&mut pm, 0, 0, 1, None, &white);
        assert_eq!(
            pm.pixels()[0].red(),
            1,
            "one layer over black, not over the old grey"
        );
    }

    /// A random premultiplied pixel: transparent, opaque or between, about a
    /// third each, so the skip, the opaque and the general cases all come up.
    fn pixel(seed: &mut u32) -> [u8; 4] {
        let a = match lcg(seed) % 3 {
            0 => 0,
            1 => 255,
            _ => lcg(seed),
        };
        [lcg(seed).min(a), lcg(seed).min(a), lcg(seed).min(a), a]
    }

    /// A 16-bit value for an 8-bit pixel: within its bucket (it agrees),
    /// faint (a mark the 8-bit pixel rounded away), or moved behind its back
    /// (another writer), about a third each.
    fn shadow_of(p: [u8; 4], seed: &mut u32) -> [u16; 4] {
        let kind = lcg(seed) % 3;
        let a = match kind {
            0 => (u32::from(p[3]) * 257).saturating_sub(128) + u32::from(lcg(seed)),
            1 => u32::from(lcg(seed) % 129),
            _ => u32::from(lcg(seed)) * 257,
        }
        .min(65535);
        let mut q = [0_u16; 4];
        for c in 0..3 {
            let v = match kind {
                0 => (u32::from(p[c]) * 257).saturating_sub(128) + u32::from(lcg(seed)),
                _ => u32::from(lcg(seed)) * 257,
            };
            q[c] = v.min(a) as u16;
        }
        q[3] = a as u16;
        q
    }

    /// The group composite's faster loop (#1495) gives the reference loop's
    /// 8-bit and 16-bit values bit for bit: both blends, with and without the
    /// layer's shadow, fresh and stale shadows on both sides, faint marks,
    /// and group alphas from tiny to 1; and a span leaves the pixels outside
    /// it as they were, as the reference leaves transparent ones.
    #[test]
    fn the_group_composite_matches_the_reference_loop() {
        const W: usize = 61;
        let mut seed = 1495;
        let alphas = [1.0, 0.5, 0.999, 0.001, 0.3, 1.0 / 3.0, 0.75];
        for round in 0..400 {
            let mut page = Pixmap::new(W as u32, 1).unwrap();
            let mut layer = vec![0_u8; W * 4];
            let mut page16 = vec![0_u16; W * 4];
            let mut layer16 = vec![0_u16; W * 4];
            for x in 0..W {
                let p = pixel(&mut seed);
                page.data_mut()[x * 4..x * 4 + 4].copy_from_slice(&p);
                page16[x * 4..x * 4 + 4].copy_from_slice(&shadow_of(p, &mut seed));
                // Leave a transparent margin on most rounds, for the span.
                let l = if round % 4 != 0 && !(7..=W - 9).contains(&x) {
                    [0; 4]
                } else {
                    pixel(&mut seed)
                };
                layer[x * 4..x * 4 + 4].copy_from_slice(&l);
                let s = if l[3] == 0 && lcg(&mut seed).is_multiple_of(2) {
                    [0; 4]
                } else {
                    shadow_of(l, &mut seed)
                };
                layer16[x * 4..x * 4 + 4].copy_from_slice(&s);
            }
            // The span the scan would give: every pixel not transparent at
            // 8 or 16 bits.
            let lit = |x: usize| layer[x * 4 + 3] != 0 || layer16[x * 4 + 3] != 0;
            let x0 = (0..W).find(|&x| lit(x)).unwrap_or(0);
            let x1 = (0..W).rev().find(|&x| lit(x)).map_or(x0, |x| x + 1);
            let g = alphas[round % alphas.len()];
            for multiply in [false, true] {
                for with16 in [false, true] {
                    let l16 = with16.then_some(&layer16[..]);
                    let (mut pa, mut pb) = (page.clone(), page.clone());
                    let (mut da, mut db) = (Deep::default(), Deep::default());
                    for d in [&mut da, &mut db] {
                        d.fit(&page);
                        d.rows[0] = page16.clone();
                    }
                    da.composite_layer_reference(&mut pa, 0, &layer, l16, g, multiply);
                    db.composite_layer(&mut pb, 0, &layer, l16, g, multiply, (x0, x1));
                    let what = format!("round {round} g {g} multiply {multiply} shadow {with16}");
                    assert_eq!(pa.data(), pb.data(), "8-bit, {what}");
                    assert_eq!(da.rows[0], db.rows[0], "16-bit, {what}");
                }
            }
        }
    }

    #[test]
    fn the_memory_rule_depends_only_on_page_and_cap() {
        assert!(Deep::allowed(10_000, 10_000, None));
        assert!(Deep::allowed(1000, 1000, Some(32_000_000)));
        assert!(!Deep::allowed(1000, 1000, Some(31_999_999)));
    }
}
