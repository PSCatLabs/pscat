//! The predictors `LZWDecode` and `FlateDecode` put above themselves when
//! their dictionary has a `Predictor` (#1704): 2 is Ghostscript's
//! `PixelDifferenceDecode` (`base/spdiff.c`), 10 to 15 its
//! `PNGPredictorDecode` (`base/spngp.c`). As in gs, the predictor is a filter
//! of its own reading the decompressor's output.
//!
//! - `PixelDifferenceDecode` is a port of gs 10.07.1's decode cases, quirks
//!   included: each row starts from a previous pixel of zero; the bits past
//!   a row's last pixel are copied through from the encoded byte; at the end
//!   of the data a partial pixel is decoded (8 bits a component: the
//!   leftover bytes one at a time) or, at 16 bits a component, dropped.
//!   One difference, where gs has no answer: when a row is not a whole
//!   number of pixel-sized byte groups (4 bits and 5 colours, say), gs
//!   decodes the row's tail only at the end of the data and otherwise
//!   stops for good (it loops forever on 5000 bytes of 4-bit, 5-colour
//!   data). Here a row's tail is decoded as soon as all of it is in, as gs
//!   decodes it at the end, so the output is gs's wherever gs finishes.
//! - `PNGPredictorDecode` undoes each row by the tag byte that starts it
//!   (the dictionary's 10 to 15 picks nothing when decoding); a tag of 5 or
//!   more is an `ioerror`, after the bytes before it. A partial last row
//!   comes out as far as it goes.

use crate::PsError;
use crate::limits::DecodeBudget;

/// gs's `s_PDiff_max_Colors`.
pub(crate) const PDIFF_MAX_COLORS: i64 = 60;
/// gs's `s_PNG_max_Colors`.
pub(crate) const PNG_MAX_COLORS: i64 = 256;

/// About the most a decompressor hands out at once (FlateDecode's 32 KiB
/// chunk on top of a part-filled 2 KiB buffer): what a pull copies in, and
/// makes, at most.
const PULL_RUN: usize = 34 * 1024;

/// A decoding predictor and the input it has not used yet.
pub struct PredictState {
    kind: Kind,
    /// Input bytes held back: less than a pixel (`PixelDifferenceDecode`),
    /// copied out of the source so the source's buffer can refill.
    pending: Vec<u8>,
    /// The data is bad (a PNG tag past 4): what came before it has been
    /// handed out, and every pull from now on is the `ioerror`.
    failed: bool,
}

enum Kind {
    Diff(Box<PixelDiffDecode>),
    Png(Box<PngDecode>),
}

impl PredictState {
    /// `PixelDifferenceDecode`; `None` when a row's bits pass gs's `int`
    /// (its `rangecheck`). `colors` is 1 to 60, `bpc` 1, 2, 4, 8 or 16, and
    /// `columns` 1 or more, as the operator checked.
    pub(crate) fn pixel_difference(colors: u32, bpc: u32, columns: u32) -> Option<Self> {
        Some(Self::new(Kind::Diff(PixelDiffDecode::new(
            colors, bpc, columns,
        )?)))
    }

    /// `PNGPredictorDecode`; `None` when a row has more bits than gs takes
    /// (7 x 2^32, its `ERRC`). The operator checked `colors` (1 to 256),
    /// `bpc` (1, 2, 4, 8, 16) and `columns` (1 or more).
    pub(crate) fn png(colors: u32, bpc: u32, columns: u32) -> Option<Self> {
        Some(Self::new(Kind::Png(PngDecode::new(colors, bpc, columns)?)))
    }

    fn new(kind: Kind) -> Self {
        PredictState {
            kind,
            pending: Vec::new(),
            failed: false,
        }
    }

    /// The heap a filter takes besides the PNG predictor's previous row
    /// (which grows later, asked of the memory cap as it does): its state,
    /// and the input it holds and the output it makes in one pull, each at
    /// most the run a decompressor hands out at once.
    pub(crate) fn heap_bytes(&self) -> usize {
        std::mem::size_of::<Self>()
            + 2 * PULL_RUN
            + match &self.kind {
                Kind::Diff(_) => std::mem::size_of::<PixelDiffDecode>(),
                Kind::Png(p) => std::mem::size_of::<PngDecode>() + p.bpp,
            }
    }

    /// Decode what the source has now into `out`, or set `eod` at its end.
    /// Reads until it has made a byte or the data ends, so the caller's
    /// loop always moves. `budget` is asked before the previous row grows.
    pub(crate) fn pull(
        &mut self,
        source: &crate::file::FileHandle,
        out: &mut std::collections::VecDeque<u8>,
        eod: &mut bool,
        budget: Option<&DecodeBudget>,
    ) -> Result<(), PsError> {
        if self.failed {
            return Err(PsError::Io);
        }
        let mut made = Vec::new();
        loop {
            // The source's decoded run, taken whole: what is not used yet
            // (a partial pixel) waits in `pending`.
            let at_end = source.borrow_mut().with_input(|input| {
                self.pending.extend_from_slice(input);
                (input.len(), input.is_empty())
            })?;
            let result = match &mut self.kind {
                Kind::Diff(d) => {
                    let used = d.process(&self.pending, &mut made, at_end);
                    self.pending.drain(..used);
                    Ok(())
                }
                Kind::Png(p) => {
                    let (used, r) = p.process(&self.pending, &mut made, budget);
                    // A refused row keeps the input it did not decode.
                    self.pending.drain(..used);
                    r
                }
            };
            out.extend(&made);
            match result {
                // Bad data stays bad (gs's stream keeps its error): this
                // read hands out what came before it, every later one is
                // the `ioerror`.
                Err(PsError::Io) => {
                    self.failed = true;
                    if made.is_empty() {
                        return Err(PsError::Io);
                    }
                    return Ok(());
                }
                Err(e) => return Err(e),
                Ok(()) => {}
            }
            if at_end {
                // What is left (16-bit leftovers) is dropped, as in gs.
                self.pending.clear();
                *eod = true;
                return Ok(());
            }
            if !made.is_empty() {
                return Ok(());
            }
        }
    }
}

/// The state of a `PixelDifferenceDecode` filter (`stream_PDiff_state`).
struct PixelDiffDecode {
    colors: usize,
    bpc: u32,
    row_count: u64,
    end_mask: u8,
    row_left: u64,
    /// gs's `prev[s_PDiff_prev_size]`: the previous samples, unmasked
    /// (only their low bits reach the output).
    prev: [u32; 120],
}

impl PixelDiffDecode {
    /// `s_PDiffD_init`.
    fn new(colors: u32, bpc: u32, columns: u32) -> Option<Box<Self>> {
        let bits = i32::try_from(colors * bpc)
            .ok()?
            .checked_mul(i32::try_from(columns).ok()?)?;
        Some(Box::new(PixelDiffDecode {
            colors: colors as usize,
            bpc,
            row_count: (bits as u64).div_ceil(8),
            end_mask: ((1u32 << (bits.wrapping_neg() & 7)) - 1) as u8,
            row_left: 0,
            prev: [0; 120],
        }))
    }

    /// `s_PDiff_process` for decoding, with room for all the output:
    /// decodes `input` into `out` and says how many bytes it used. `last`
    /// says the data ends after `input`.
    fn process(&mut self, input: &[u8], out: &mut Vec<u8>, last: bool) -> usize {
        let nb = (self.colors * self.bpc as usize) >> 3;
        let mut ip = 0usize;
        let mut s0 = self.prev[0];
        loop {
            // `row:`
            if self.row_left == 0 {
                self.row_left = self.row_count;
                s0 = 0;
                self.prev[1..PDIFF_MAX_COLORS as usize].fill(0);
            }
            let mut count = ((input.len() - ip) as u64).min(self.row_left) as usize;
            // gs's `final`: whole pixels only until the data ends. The rest
            // of a row, all in, is decoded too (see the module comment).
            let whole_row = count as u64 == self.row_left;
            let fin = if last || whole_row { 1 } else { nb };
            self.row_left -= count as u64;
            let start = out.len();
            self.decode_run(input, &mut ip, out, &mut count, &mut s0, fin, last);
            self.row_left += count as u64;
            if self.row_left == 0 {
                if self.end_mask != 0 && out.len() > start && ip > 0 {
                    let q = out.len() - 1;
                    out[q] = (out[q] & !self.end_mask) | (input[ip - 1] & self.end_mask);
                }
                if ip < input.len() {
                    continue;
                }
            }
            break;
        }
        self.prev[0] = s0;
        ip
    }

    /// The decode cases of `s_PDiff_process`'s `switch`: what is left of
    /// `count` goes back on the row.
    #[allow(clippy::too_many_arguments)]
    fn decode_run(
        &mut self,
        input: &[u8],
        ip: &mut usize,
        out: &mut Vec<u8>,
        count: &mut usize,
        s0: &mut u32,
        fin: usize,
        last: bool,
    ) {
        let colors = self.colors;
        let nb = (colors * self.bpc as usize) >> 3;
        let prev = &mut self.prev;
        // `DECODE1_LOOP(te, de)`: a byte at a time; `te` makes `t` from the
        // input byte and `s0`, `de` the output (which `s0` takes).
        let mut by_byte = |te: &dyn Fn(u8, u32) -> u8,
                           de: &dyn Fn(u8, u32) -> u8,
                           count: &mut usize,
                           s0: &mut u32| {
            while *count >= 1 {
                *count -= 1;
                let t = te(input[*ip], *s0);
                *ip += 1;
                let q = de(t, *s0);
                out.push(q);
                *s0 = u32::from(q);
            }
        };
        // gs's ADD4X2 and ADD2X4 (and ADD2X4R4), kept to a byte as gs's
        // `byte` stores keep them.
        let add4x2 = |a: u32, b: u32| (((a & b & 0x55) << 1) ^ a ^ b) as u8;
        let add2x4 = |a: u32, b: u32| {
            ((a.wrapping_add(b) & 0xf)
                .wrapping_add(a & 0xf0)
                .wrapping_add(b & 0xf0)) as u8
        };
        match (self.bpc, if colors > 4 { 0 } else { colors }) {
            (1, 0) => {
                if colors < 8 {
                    let cshift = 8 - colors as u32;
                    let colors = colors as u32;
                    by_byte(
                        &|p, s0| (u32::from(p) ^ (s0 << cshift)) as u8,
                        &|t, _| t ^ (t >> colors),
                        count,
                        s0,
                    );
                } else if colors & 7 != 0 {
                    let shift = (colors & 7) as u32;
                    unaligned(
                        input,
                        ip,
                        out,
                        count,
                        s0,
                        prev,
                        fin,
                        nb,
                        shift,
                        8 - shift,
                        &|p, t| p ^ t,
                    );
                } else {
                    aligned(input, ip, out, count, s0, prev, fin, nb, &|t, pv| {
                        (u32::from(t) ^ pv) as u8
                    });
                }
            }
            (1, 1) => by_byte(
                &|p, s0| (u32::from(p) ^ (s0 << 7)) as u8,
                &|t, _| {
                    let t = t ^ (t >> 1);
                    let t = t ^ (t >> 2);
                    t ^ (t >> 4)
                },
                count,
                s0,
            ),
            (1, 2) => by_byte(
                &|p, s0| (u32::from(p) ^ (s0 << 6)) as u8,
                &|t, _| {
                    let t = t ^ (t >> 2);
                    t ^ (t >> 4)
                },
                count,
                s0,
            ),
            (1, 3) => by_byte(
                &|p, s0| (u32::from(p) ^ (s0 << 5)) as u8,
                &|t, _| t ^ (t >> 3) ^ (t >> 6),
                count,
                s0,
            ),
            (1, _) => by_byte(
                &|p, s0| (u32::from(p) ^ (s0 << 4)) as u8,
                &|t, _| t ^ (t >> 4),
                count,
                s0,
            ),
            (2, 0) => {
                if colors & 7 != 0 {
                    let shift = ((colors & 3) << 1) as u32;
                    unaligned(
                        input,
                        ip,
                        out,
                        count,
                        s0,
                        prev,
                        fin,
                        nb,
                        shift,
                        8 - shift,
                        &|p, t| add4x2(u32::from(p), u32::from(t)),
                    );
                } else {
                    aligned(input, ip, out, count, s0, prev, fin, nb, &|t, pv| {
                        add4x2(u32::from(t), pv)
                    });
                }
            }
            (2, 1) => by_byte(
                &|p, s0| u32::from(p).wrapping_add(s0 << 6) as u8,
                &|t, _| {
                    let t = add4x2(u32::from(t >> 2), u32::from(t));
                    add4x2(u32::from(t >> 4), u32::from(t))
                },
                count,
                s0,
            ),
            (2, 2) => by_byte(
                &|p, _| p,
                &|t, s0| {
                    let t = add4x2(u32::from(t), s0 << 4);
                    add4x2(u32::from(t >> 4), u32::from(t))
                },
                count,
                s0,
            ),
            (2, 3) => by_byte(
                &|p, _| p,
                &|t, s0| {
                    let t = add4x2(u32::from(t), s0 << 2);
                    add4x2(u32::from(t >> 6), u32::from(t))
                },
                count,
                s0,
            ),
            (2, _) => by_byte(&|p, _| p, &|t, s0| add4x2(u32::from(t), s0), count, s0),
            (4, 0 | 2) => dec4(input, ip, out, count, s0, prev, fin, nb, colors, add2x4),
            (4, 1) => by_byte(
                &|p, s0| u32::from(p).wrapping_add(s0 << 4) as u8,
                // ADD2X4R4
                &|t, _| {
                    let a = u32::from(t);
                    ((a.wrapping_add(a >> 4) & 0xf) + (a & 0xf0)) as u8
                },
                count,
                s0,
            ),
            (4, 3) => {
                let mut s1 = prev[1];
                while *count >= 1 {
                    *count -= 1;
                    let t = (s0.wrapping_shl(4).wrapping_add(s1 >> 4)) as u8;
                    *s0 = s1;
                    let q = add2x4(u32::from(input[*ip]), u32::from(t));
                    *ip += 1;
                    out.push(q);
                    s1 = u32::from(q);
                }
                prev[1] = s1;
            }
            (4, _) => {
                let mut s1 = prev[1];
                while *count >= 2 {
                    *count -= 2;
                    let q = add2x4(*s0, u32::from(input[*ip]));
                    out.push(q);
                    *s0 = u32::from(q);
                    let q = add2x4(s1, u32::from(input[*ip + 1]));
                    out.push(q);
                    s1 = u32::from(q);
                    *ip += 2;
                }
                prev[1] = s1;
                dec4(input, ip, out, count, s0, prev, fin, nb, colors, add2x4);
            }
            (8, k) => {
                let n = if k == 0 || k == 2 { 0 } else { k };
                if n == 0 {
                    prev[0] = *s0;
                    while *count >= colors {
                        *count -= colors;
                        for pv in prev.iter_mut().take(colors) {
                            *pv = pv.wrapping_add(u32::from(input[*ip]));
                            *ip += 1;
                            out.push(*pv as u8);
                        }
                    }
                    *s0 = prev[0];
                } else {
                    // Colors 1, 3 and 4 keep the samples in locals.
                    let mut s = [*s0, prev[1], prev[2], prev[3]];
                    while *count >= n {
                        *count -= n;
                        for sv in s.iter_mut().take(n) {
                            *sv = sv.wrapping_add(u32::from(input[*ip]));
                            *ip += 1;
                            out.push(*sv as u8);
                        }
                    }
                    *s0 = s[0];
                    if n == 1 {
                        return;
                    }
                    prev[..n].copy_from_slice(&s[..n]);
                }
                // `dec8:` the leftover bytes, at the end of the data. gs
                // does not take them off `count`.
                if last {
                    for pv in prev.iter_mut().take(*count) {
                        *pv = pv.wrapping_add(u32::from(input[*ip]));
                        *ip += 1;
                        out.push(*pv as u8);
                    }
                }
            }
            (16, k) => {
                let n = if k == 0 || k == 2 { 0 } else { k };
                if n == 0 {
                    prev[0] = *s0;
                    while *count >= colors * 2 {
                        *count -= colors * 2;
                        for pv in prev.iter_mut().take(colors) {
                            let ti = (u32::from(input[*ip]) << 8) + u32::from(input[*ip + 1]);
                            *ip += 2;
                            *pv = pv.wrapping_add(ti);
                            out.push((*pv >> 8) as u8);
                            out.push(*pv as u8);
                        }
                    }
                    *s0 = prev[0];
                } else {
                    let mut s = [*s0, prev[1], prev[2], prev[3]];
                    while *count >= 2 * n {
                        *count -= 2 * n;
                        for sv in s.iter_mut().take(n) {
                            let ti = (u32::from(input[*ip]) << 8) + u32::from(input[*ip + 1]);
                            *ip += 2;
                            *sv = 0xffff & sv.wrapping_add(ti);
                            out.push((*sv >> 8) as u8);
                            out.push(*sv as u8);
                        }
                    }
                    *s0 = s[0];
                    if n > 1 {
                        prev[1..n].copy_from_slice(&s[1..n]);
                    }
                }
                // `dec16:` leftover bytes are not used.
            }
            _ => unreachable!("BitsPerComponent is 1, 2, 4, 8 or 16"),
        }
    }
}

/// `dec4:` 4-bit components, an odd number of colours unaligned.
#[allow(clippy::too_many_arguments)]
fn dec4(
    input: &[u8],
    ip: &mut usize,
    out: &mut Vec<u8>,
    count: &mut usize,
    s0: &mut u32,
    prev: &mut [u32; 120],
    fin: usize,
    nb: usize,
    colors: usize,
    add2x4: impl Fn(u32, u32) -> u8,
) {
    if colors & 1 != 0 {
        unaligned(input, ip, out, count, s0, prev, fin, nb, 4, 4, &|p, t| {
            add2x4(u32::from(p), u32::from(t))
        });
    } else {
        aligned(input, ip, out, count, s0, prev, fin, nb, &|t, pv| {
            add2x4(u32::from(t), pv)
        });
    }
}

/// `DECODE_ALIGNED_LOOP(de)`: whole pixels of `nb` bytes (a partial one
/// when `fin` is 1), each byte against the pixel before's.
#[allow(clippy::too_many_arguments)]
fn aligned(
    input: &[u8],
    ip: &mut usize,
    out: &mut Vec<u8>,
    count: &mut usize,
    s0: &mut u32,
    prev: &mut [u32; 120],
    fin: usize,
    nb: usize,
    de: &dyn Fn(u8, u32) -> u8,
) {
    prev[0] = *s0;
    // `fin` is 1 or `nb`, and `nb` is at least 1 on every path here; a
    // zero would loop forever in gs and is refused here.
    while *count >= fin.max(1) {
        let ndone = (*count).min(nb);
        for pv in prev.iter_mut().take(ndone) {
            let t = input[*ip];
            *ip += 1;
            let q = de(t, *pv);
            out.push(q);
            *pv = u32::from(q);
        }
        *count -= ndone;
    }
    *s0 = prev[0];
}

/// `DECODE_UNALIGNED_LOOP(shift, cshift, de)`: pixels that do not fill
/// whole bytes; `t` is the byte of the pixel before, `de(*p, t)` the output.
#[allow(clippy::too_many_arguments)]
fn unaligned(
    input: &[u8],
    ip: &mut usize,
    out: &mut Vec<u8>,
    count: &mut usize,
    s0: &mut u32,
    prev: &mut [u32; 120],
    fin: usize,
    nb: usize,
    shift: u32,
    cshift: u32,
    de: &dyn Fn(u8, u8) -> u8,
) {
    while *count >= fin.max(1) {
        let ndone = (*count).min(nb);
        for pv in &mut prev[1..=ndone] {
            let p = input[*ip];
            *ip += 1;
            let t = (s0.wrapping_shl(cshift) | (*pv >> shift)) as u8;
            *s0 = *pv;
            let q = de(p, t);
            out.push(q);
            *pv = u32::from(q);
        }
        *count -= ndone;
    }
}

/// PNG's Paeth predictor as gs writes it.
fn paeth(a: i32, b: i32, c: i32) -> i32 {
    // gs's `ac` and `bc` (named so in gs, not a typo).
    let ac = b - c;
    let bc = a - c;
    let abcc = ac + bc;
    let (pa, pb, pc) = (ac.abs(), bc.abs(), abcc.abs());
    if pa <= pb && pa <= pc {
        a
    } else if pb <= pc {
        b
    } else {
        c
    }
}

/// The state of a `PNGPredictorDecode` filter.
struct PngDecode {
    /// Bytes a row (its tag byte not counted).
    row_count: u64,
    /// Bytes a pixel, at least 1: how far back `Sub` looks.
    bpp: usize,
    /// Bytes of the current row still to come; 0 before its tag byte.
    row_left: u64,
    /// The current row's tag: 0 None, 1 Sub, 2 Up, 3 Average, 4 Paeth.
    tag: u8,
    /// The rows, decoded: up to the current column the current row's
    /// bytes, past it the row above's. Grown as the first row is written
    /// (what is past its end is zero, as above the first row), each step
    /// asked of the memory cap.
    row: Vec<u8>,
    /// The row above's bytes the current row has written over in the last
    /// `bpp` columns, for Paeth's upper left: column `i`'s at `i % bpp`.
    above: Vec<u8>,
}

impl PngDecode {
    /// `s_PNGPD_init`.
    fn new(colors: u32, bpc: u32, columns: u32) -> Option<Box<Self>> {
        let bits_per_pixel = u64::from(colors * bpc);
        let bits_per_row = bits_per_pixel * u64::from(columns);
        if bits_per_row > u64::from(u32::MAX) * 7 || bits_per_row < 1 {
            return None;
        }
        let bpp = (bits_per_pixel as usize).div_ceil(8);
        Some(Box::new(PngDecode {
            row_count: bits_per_row.div_ceil(8),
            bpp,
            row_left: 0,
            tag: 0,
            row: Vec::new(),
            above: vec![0; bpp],
        }))
    }

    /// Grow `row` to hold column `at`, doubling up to the whole row, each
    /// step asked of the memory cap for exactly what it allocates.
    fn grow(&mut self, at: usize, budget: Option<&DecodeBudget>) -> Result<(), PsError> {
        if at < self.row.capacity() {
            return Ok(());
        }
        let whole = usize::try_from(self.row_count).unwrap_or(usize::MAX);
        let want = (at + 1)
            .max(self.row.capacity().saturating_mul(2))
            .max(64)
            .min(whole);
        if let Some(b) = budget {
            b.check_alloc(want)?;
        }
        self.row.reserve_exact(want - self.row.len());
        Ok(())
    }

    /// `s_PNGPD_process`, with room for all the output: decode `input`
    /// into `out`, and say how much of it was used. A bad tag byte is an
    /// `ioerror` with what came before it in `out`; a row the memory cap
    /// refuses leaves the input from that row's bytes on unused.
    fn process(
        &mut self,
        input: &[u8],
        out: &mut Vec<u8>,
        budget: Option<&DecodeBudget>,
    ) -> (usize, Result<(), PsError>) {
        let mut ip = 0usize;
        let r = self.process_from(input, &mut ip, out, budget);
        (ip, r)
    }

    fn process_from(
        &mut self,
        input: &[u8],
        ip: &mut usize,
        out: &mut Vec<u8>,
        budget: Option<&DecodeBudget>,
    ) -> Result<(), PsError> {
        let bpp = self.bpp;
        while *ip < input.len() {
            if self.row_left == 0 {
                // The start of a row: its tag byte.
                let tag = input[*ip];
                if tag >= 5 {
                    return Err(PsError::Io);
                }
                *ip += 1;
                self.tag = tag;
                self.row_left = self.row_count;
                continue;
            }
            // This row's bytes in this input, and where they start.
            let n = ((input.len() - *ip) as u64).min(self.row_left) as usize;
            let col0 = (self.row_count - self.row_left) as usize;
            if self.row.len() < col0 + n {
                self.grow(col0 + n - 1, budget)?;
                self.row.resize(col0 + n, 0);
            }
            for (k, &x) in input[*ip..*ip + n].iter().enumerate() {
                let i = col0 + k;
                let up = self.row[i];
                let (left, upleft) = if i >= bpp {
                    (self.row[i - bpp], self.above[i % bpp])
                } else {
                    (0, 0)
                };
                self.above[i % bpp] = up;
                let pred = match self.tag {
                    1 => left,
                    2 => up,
                    3 => ((u32::from(left) + u32::from(up)) >> 1) as u8,
                    4 => paeth(i32::from(left), i32::from(up), i32::from(upleft)) as u8,
                    _ => 0,
                };
                let q = x.wrapping_add(pred);
                self.row[i] = q;
                out.push(q);
            }
            *ip += n;
            self.row_left -= n as u64;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// PNG `Sub`/`Up`/`Average`/`Paeth` filtering, the textbook way, for
    /// a check that does not lean on the decoder's own reading of gs.
    fn png_filter(rows: &[Vec<u8>], tags: &[u8], bpp: usize) -> Vec<u8> {
        let mut out = Vec::new();
        let zero = vec![0u8; rows[0].len()];
        for (r, row) in rows.iter().enumerate() {
            let above = if r == 0 { &zero } else { &rows[r - 1] };
            out.push(tags[r]);
            for i in 0..row.len() {
                let a = if i >= bpp { row[i - bpp] } else { 0 };
                let b = above[i];
                let c = if i >= bpp { above[i - bpp] } else { 0 };
                let p = match tags[r] {
                    1 => a,
                    2 => b,
                    3 => ((u32::from(a) + u32::from(b)) / 2) as u8,
                    4 => paeth(i32::from(a), i32::from(b), i32::from(c)) as u8,
                    _ => 0,
                };
                out.push(row[i].wrapping_sub(p));
            }
        }
        out
    }

    #[test]
    fn png_rows_decode_whatever_the_chunks() {
        let mut x = 7u32;
        let mut rnd = || {
            x = x.wrapping_mul(1_103_515_245).wrapping_add(12_345);
            (x >> 16) as u8
        };
        for bpp in [1usize, 2, 3, 4, 6] {
            let width = 37 * bpp;
            let rows: Vec<Vec<u8>> = (0..9)
                .map(|_| (0..width).map(|_| rnd()).collect())
                .collect();
            let tags: Vec<u8> = (0..9).map(|r| (r % 5) as u8).collect();
            let enc = png_filter(&rows, &tags, bpp);
            let want: Vec<u8> = rows.concat();
            for chunk in [1usize, 2, 5, 64, 10_000] {
                let mut p = PngDecode::new(bpp as u32, 8, 37).unwrap();
                let mut out = Vec::new();
                for c in enc.chunks(chunk) {
                    let (used, r) = p.process(c, &mut out, None);
                    r.unwrap();
                    assert_eq!(used, c.len());
                }
                assert_eq!(out, want, "bpp {bpp} chunk {chunk}");
            }
        }
    }

    #[test]
    fn pixel_difference_8_bit_decodes_whatever_the_chunks() {
        for colors in [1usize, 2, 3, 4, 5, 7] {
            let columns = 11;
            let data: Vec<u8> = (0..colors * columns * 3)
                .map(|i| (i * 37 % 251) as u8)
                .collect();
            // TIFF predictor 2: each sample less the one a pixel before.
            let enc: Vec<u8> = data
                .chunks(colors * columns)
                .flat_map(|row| {
                    (0..row.len()).map(move |i| {
                        row[i].wrapping_sub(if i >= colors { row[i - colors] } else { 0 })
                    })
                })
                .collect();
            for chunk in [1usize, 2, 3, 7, 1000] {
                let mut d = PixelDiffDecode::new(colors as u32, 8, columns as u32).unwrap();
                let mut out = Vec::new();
                let mut pending = Vec::new();
                let mut chunks = enc.chunks(chunk).peekable();
                while let Some(c) = chunks.next() {
                    pending.extend_from_slice(c);
                    let used = d.process(&pending, &mut out, chunks.peek().is_none());
                    pending.drain(..used);
                }
                assert_eq!(out, data, "colors {colors} chunk {chunk}");
            }
        }
    }

    /// Rows that are not whole pixel groups (see the module comment): the
    /// output is the same however the input is cut, all of it comes out,
    /// and less than a pixel is ever held back.
    #[test]
    fn rows_of_partial_pixel_groups_decode_whatever_the_chunks() {
        let mut x = 11u32;
        let data: Vec<u8> = (0..5000)
            .map(|_| {
                x = x.wrapping_mul(1_103_515_245).wrapping_add(12_345);
                (x >> 16) as u8
            })
            .collect();
        for (bpc, colors) in [(4u32, 5u32), (2, 9), (1, 17), (4, 7), (2, 13)] {
            let nb = (colors * bpc / 8) as usize;
            let whole = {
                let mut d = PixelDiffDecode::new(colors, bpc, 3).unwrap();
                let mut out = Vec::new();
                assert_eq!(d.process(&data, &mut out, true), data.len());
                out
            };
            assert_eq!(whole.len(), data.len(), "b{bpc} c{colors}");
            for chunk in [1usize, 2, 3, 7, 2048] {
                let mut d = PixelDiffDecode::new(colors, bpc, 3).unwrap();
                let mut out = Vec::new();
                let mut pending = Vec::new();
                let mut chunks = data.chunks(chunk).peekable();
                while let Some(c) = chunks.next() {
                    pending.extend_from_slice(c);
                    let last = chunks.peek().is_none();
                    let used = d.process(&pending, &mut out, last);
                    pending.drain(..used);
                    if !last {
                        assert!(
                            pending.len() < nb,
                            "b{bpc} c{colors} held {}",
                            pending.len()
                        );
                    }
                }
                assert_eq!(out, whole, "b{bpc} c{colors} chunk {chunk}");
            }
        }
    }
}
