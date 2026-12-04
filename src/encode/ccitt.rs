//! `CCITTFaxEncode` (#1685), a port of Ghostscript 10.07.1's `s_CFE_process`
//! (`base/scfe.c`), byte for byte.
//!
//! What gs writes depends on its buffers as well as on the image, so they
//! are modelled as gs has them:
//!
//! - **The row buffers.** A row is copied into a buffer of `raster` bytes
//!   with 4 bytes of slack on each side, and its end is rewritten so that two
//!   colour changes follow the last pixel. A 2-D row reads the previous row's
//!   buffer, sentinels included, to find `b1` and `b2`, so a change just past
//!   the end decides some codes at the end of a row (a `b1` one pixel past
//!   it gives `VR1`, where a T.6 encoder would give `V0`). The first reference
//!   row is all white with its own sentinel, which differs when `Columns` is
//!   a multiple of 8. The buffers swap after each 2-D row, as gs swaps them.
//! - **`raster`** is the row's bytes rounded up to `DecodedByteAlign`, and gs
//!   encodes every bit of it but the last `-Columns & 7`: a padded row is
//!   wider than `Columns`.
//! - **The code word.** Codes collect in a 32-bit word that is written out
//!   four bytes at a time; what is left is written at the end of the data.
//! - **The output.** A row's codes go straight to the target when it has room
//!   for the longest row, else to a side buffer copied out as room comes.
//!   A row not complete when the data ends is dropped.

use std::cell::Cell;

use crate::PsError;
use crate::limits::DecodeBudget;

use super::Step;

/// gs's `cfe_max_width`: the widest row the encoder takes.
pub(crate) const MAX_COLUMNS: i64 = 2560 * 32000 * 2 / 3;

/// The parameters gs reads for `CCITTFaxEncode` (`s_CF_param_items`).
#[derive(Clone, Debug)]
pub(crate) struct FaxEncodeParams {
    pub k: i32,
    pub end_of_line: bool,
    pub encoded_byte_align: bool,
    pub columns: u32,
    pub end_of_block: bool,
    pub black_is_1: bool,
    pub first_bit_low_order: bool,
    /// 1, 2, 4, 8 or 16.
    pub decoded_byte_align: u32,
}

impl Default for FaxEncodeParams {
    fn default() -> Self {
        FaxEncodeParams {
            k: 0,
            end_of_line: false,
            encoded_byte_align: false,
            columns: 1728,
            end_of_block: true,
            black_is_1: false,
            first_bit_low_order: false,
            decoded_byte_align: 1,
        }
    }
}

impl FaxEncodeParams {
    /// gs's `raster`: the bytes of a row, rounded up to `DecodedByteAlign`.
    fn raster(&self) -> usize {
        let bytes = (self.columns as usize).div_ceil(8);
        let align = self.decoded_byte_align as usize;
        bytes.div_ceil(align) * align
    }

    /// gs's `max_code_bytes`: the most a row's codes can take (14 bits for
    /// two pixels in 2-D, 9 in 1-D, and slop).
    fn max_code_bytes(&self) -> usize {
        let per = if self.k == 0 { 9 } else { 14 };
        ((self.columns as usize * per + 15) >> 4) + 20
    }

    /// What the encoder holds for these parameters, in bytes: the row
    /// buffers and the side buffer for a row's codes, asked of the memory
    /// cap before the filter is made.
    pub(crate) fn heap_bytes(&self) -> usize {
        let rows = if self.k == 0 { 1 } else { 2 };
        (self.raster() + 8) * rows + self.max_code_bytes()
    }
}

/// A code: its value in the low `len` bits.
#[derive(Clone, Copy)]
struct Code {
    value: u16,
    len: u8,
}

/// gs's `cf_runs`: the termination codes for runs 0 to 63 and the make-up
/// codes for 64 to 2560 (index `run / 64`; index 0 is unused).
struct Runs {
    term: [Code; 64],
    make_up: [Code; 41],
}

fn code_of(bits: &str) -> Code {
    Code {
        value: u16::from_str_radix(bits, 2).expect("a code is binary"),
        len: bits.len() as u8,
    }
}

fn runs(term: &[(&str, u16)], make_up: &[(&str, u16)]) -> Runs {
    use crate::ccitt::EXT_MAKEUP;
    let mut r = Runs {
        term: [Code { value: 0, len: 0 }; 64],
        make_up: [Code { value: 0, len: 0 }; 41],
    };
    for &(bits, run) in term {
        r.term[usize::from(run)] = code_of(bits);
    }
    for &(bits, run) in make_up.iter().chain(EXT_MAKEUP.iter()) {
        r.make_up[usize::from(run / 64)] = code_of(bits);
    }
    r
}

fn tables() -> &'static (Runs, Runs) {
    use crate::ccitt::{BLACK_MAKEUP, BLACK_TERM, WHITE_MAKEUP, WHITE_TERM};
    static T: std::sync::OnceLock<(Runs, Runs)> = std::sync::OnceLock::new();
    T.get_or_init(|| {
        (
            runs(&WHITE_TERM, &WHITE_MAKEUP),
            runs(&BLACK_TERM, &BLACK_MAKEUP),
        )
    })
}

/// The EOL code (`0000 0000 0001`).
const EOL: Code = Code { value: 1, len: 12 };
/// Group 3 2-D EOLs: an EOL and a tag bit, 1 for a 1-D row next.
const EOL_1D: Code = Code { value: 3, len: 13 };
const EOL_2D: Code = Code { value: 2, len: 13 };
const PASS: Code = Code { value: 1, len: 4 };
const HORIZONTAL: Code = Code { value: 1, len: 3 };
/// `cf2_run_vertical`, indexed by `b1 - a1 + 3`.
const VERTICAL: [Code; 7] = [
    Code { value: 3, len: 7 },
    Code { value: 3, len: 6 },
    Code { value: 3, len: 3 },
    Code { value: 1, len: 1 },
    Code { value: 2, len: 3 },
    Code { value: 2, len: 6 },
    Code { value: 2, len: 7 },
];

/// Bytes of a row scanned between two charges to the limits.
const CHARGE_EVERY: usize = 4096;

/// gs's code word (`stream_hc_state`): `bits_left` unused low bits of
/// `bits`; a full word goes out as four bytes.
struct Words<'a> {
    out: &'a mut Vec<u8>,
    bits: u32,
    bits_left: i32,
    reverse: bool,
}

impl Words<'_> {
    fn byte(&mut self, b: u8) {
        self.out
            .push(if self.reverse { b.reverse_bits() } else { b });
    }

    /// `hc_put_value`.
    fn put(&mut self, c: Code) {
        let len = i32::from(c.len);
        let value = u32::from(c.value);
        self.bits_left -= len;
        if self.bits_left >= 0 {
            self.bits = self.bits.wrapping_add(value << self.bits_left);
        } else {
            let word = self.bits.wrapping_add(value >> -self.bits_left);
            for b in word.to_be_bytes() {
                self.byte(b);
            }
            self.bits_left += 32;
            self.bits = value << self.bits_left;
        }
    }

    /// `hc_put_last_bits`: what is left of the word, a byte at a time.
    fn put_last(&mut self) {
        while self.bits_left < 32 {
            self.byte((self.bits >> 24) as u8);
            self.bits <<= 8;
            self.bits_left += 8;
        }
    }
}

/// One row buffer: `raster` bytes and gs's 4 bytes of slack each side.
struct Row {
    buf: Vec<u8>,
    /// The last scan over each colour of raw bit (0, 1): from `.0`, every
    /// pixel up to `.1` is that colour. gs rescans the reference row from
    /// `a0` for every code, which is quadratic in a wide row with many
    /// changes over a long run; a scan that starts inside the last one of
    /// its colour ends where it did, so it is not done again.
    last_scan: [Cell<(usize, usize)>; 2],
}

/// No scan yet: a start past its end.
const NO_SCAN: (usize, usize) = (1, 0);

impl Row {
    fn new(raster: usize, fill: u8) -> Row {
        Row {
            buf: vec![fill; raster + 8],
            last_scan: [Cell::new(NO_SCAN), Cell::new(NO_SCAN)],
        }
    }

    /// The row's byte `i` (gs's `lbuf[i]`, `i` from -4).
    fn at(&self, i: usize) -> u8 {
        self.buf[i + 4]
    }

    fn set(&mut self, i: usize, b: u8) {
        self.buf[i + 4] = b;
        self.forget_scans();
    }

    fn forget_scans(&self) {
        for c in &self.last_scan {
            c.set(NO_SCAN);
        }
    }

    /// Pixel `pos` is black in the current frame (`invert` 0: a 1 bit is
    /// black; 0xff: a 0 bit); `None` past the buffer.
    fn black(&self, pos: usize, invert: u8) -> Option<bool> {
        let b = *self.buf.get(4 + pos / 8)? ^ invert;
        Some((b >> (7 - pos % 8)) & 1 == 1)
    }

    /// The first pixel from `pos` on that is not `black` (gs's
    /// `skip_white_pixels` for `black` false, `skip_black_pixels` for true;
    /// past the buffer ends a scan), and the pixels this call looked at.
    fn skip(&self, from: usize, invert: u8, black: bool) -> (usize, usize) {
        let raw = usize::from(black) ^ usize::from(invert & 1);
        let (start, end) = self.last_scan[raw].get();
        if (start..=end).contains(&from) {
            return (end, 0);
        }
        let whole = if black { 0xff } else { 0 };
        let mut pos = from;
        loop {
            if pos.is_multiple_of(8)
                && let Some(&b) = self.buf.get(4 + pos / 8)
                && b ^ invert == whole
            {
                pos += 8;
                continue;
            }
            match self.black(pos, invert) {
                Some(c) if c == black => pos += 1,
                _ => break,
            }
        }
        self.last_scan[raw].set((from, pos));
        (pos, pos - from)
    }
}

/// The state of a `CCITTFaxEncode` filter (gs's `stream_CFE_state`).
pub(crate) struct CcittEncodeState {
    p: FaxEncodeParams,
    raster: usize,
    max_code_bytes: usize,
    lbuf: Row,
    /// The reference row (2-D only).
    lprev: Option<Row>,
    /// A row's codes waiting for room (`lcode`), and how many are left.
    lcode: Vec<u8>,
    write_count: usize,
    /// Bytes still to copy into `lbuf` before the row is complete.
    read_count: usize,
    k_left: i32,
    bits: u32,
    bits_left: i32,
}

impl CcittEncodeState {
    /// `s_CFE_init`. `columns` is 1 or more (gs loops forever on 0).
    pub(crate) fn new(p: FaxEncodeParams) -> Box<Self> {
        let raster = p.raster();
        let lprev = (p.k != 0).then(|| {
            let white = if p.black_is_1 { 0 } else { 0xff };
            let mut r = Row::new(raster, white);
            // The bytes before the row are never read; gs leaves them unset.
            let columns = p.columns as usize;
            if columns & 7 != 0 {
                let b = r.at(raster - 1) ^ (0x80 >> (columns & 7));
                r.set(raster - 1, b);
            } else {
                let b = !r.at(0);
                r.set(raster, b);
            }
            r
        });
        Box::new(CcittEncodeState {
            raster,
            max_code_bytes: p.max_code_bytes(),
            lbuf: Row::new(raster, 0),
            lprev,
            lcode: Vec::new(),
            write_count: 0,
            read_count: raster,
            k_left: if p.k > 0 { 1 } else { p.k },
            bits: 0,
            bits_left: 32,
            p,
        })
    }

    /// `s_CFE_process`.
    pub(crate) fn process(
        &mut self,
        input: &[u8],
        out: &mut Vec<u8>,
        room: usize,
        last: bool,
        budget: Option<&DecodeBudget>,
    ) -> Result<Step, PsError> {
        let start = out.len();
        let left = |out: &Vec<u8>| room.saturating_sub(out.len() - start);
        let raster = self.raster;
        let mut p = 0;
        let mut full = false;
        loop {
            if self.write_count > 0 {
                let n = left(out).min(self.write_count);
                let from = self.lcode.len() - self.write_count;
                out.extend_from_slice(&self.lcode[from..from + n]);
                self.write_count -= n;
                if self.write_count > 0 {
                    full = true;
                    break;
                }
            }
            if self.read_count > 0 {
                let rcount = input.len() - p;
                if rcount == 0 && last {
                    break;
                }
                let n = rcount.min(self.read_count);
                let at = 4 + raster - self.read_count;
                self.lbuf.buf[at..at + n].copy_from_slice(&input[p..p + n]);
                self.lbuf.forget_scans();
                p += n;
                self.read_count -= n;
                if self.read_count != 0 {
                    break;
                }
            }
            self.mark_row_end();
            // The row's codes go straight out when the target has room for
            // the longest row (gs writes into its buffer), else they wait.
            // A row padded by `DecodedByteAlign` can take more than gs's
            // longest (gs then writes past its buffer): such a row waits too.
            let direct = left(out) >= self.max_code_bytes;
            let mut code = Vec::new();
            self.encode_row(&mut code, budget)?;
            if direct && code.len() <= left(out) {
                out.extend_from_slice(&code);
            } else {
                self.write_count = code.len();
                self.lcode = code;
            }
            if self.p.k != 0
                && let Some(prev) = self.lprev.as_mut()
            {
                std::mem::swap(&mut self.lbuf, prev);
            }
            self.read_count = raster;
        }
        if last && !full {
            let (eol, n) = match (self.p.end_of_block, self.p.k) {
                (false, _) => (EOL, 0),
                (true, k) if k < 0 => (EOL, 2),
                (true, k) if k > 0 => (EOL_1D, 6),
                (true, _) => (EOL, 6),
            };
            // gs asks for room for the bits it holds and the EOLs, and
            // forgets the bits byte alignment adds (it can write a byte past
            // its limit); the room asked here counts them.
            let bits_left = if self.p.encoded_byte_align {
                self.bits_left & !7
            } else {
                self.bits_left
            };
            let need = |bits_left: i32| (32 - bits_left + n * i32::from(eol.len) + 7) >> 3;
            let need = need(self.bits_left).max(need(bits_left));
            if (left(out) as i64) < i64::from(need) {
                full = true;
            } else {
                let mut w = self.words(out);
                w.bits_left = bits_left;
                for _ in 0..n {
                    w.put(eol);
                }
                w.put_last();
                let (bits, bits_left) = (w.bits, w.bits_left);
                self.bits = bits;
                self.bits_left = bits_left;
            }
        }
        Ok(Step { consumed: p, full })
    }

    fn words<'a>(&self, out: &'a mut Vec<u8>) -> Words<'a> {
        Words {
            out,
            bits: self.bits,
            bits_left: self.bits_left,
            reverse: self.p.first_bit_low_order,
        }
    }

    /// End the row in `lbuf` with two colour changes, whatever its last
    /// pixel (gs rewrites the padding bits, or the byte after).
    fn mark_row_end(&mut self) {
        let raster = self.raster;
        let end_mask: u8 = 1 << ((self.p.columns as usize).wrapping_neg() & 7);
        let mut last = self.lbuf.at(raster - 1);
        let end_bit = last & end_mask;
        let not_bit = end_bit ^ end_mask;
        last &= end_mask.wrapping_neg();
        match end_mask {
            1 => self
                .lbuf
                .set(raster, if end_bit != 0 { 0x40 } else { 0x80 }),
            2 => {
                last |= not_bit >> 1;
                self.lbuf.set(raster, end_bit << 7);
            }
            _ => last |= (not_bit >> 1) | (end_bit >> 2),
        }
        self.lbuf.set(raster - 1, last);
    }

    /// The EOL, then the row in 1-D or 2-D as `K` says.
    fn encode_row(
        &mut self,
        out: &mut Vec<u8>,
        budget: Option<&DecodeBudget>,
    ) -> Result<(), PsError> {
        let mut w = Words {
            out,
            bits: self.bits,
            bits_left: self.bits_left,
            reverse: self.p.first_bit_low_order,
        };
        if self.p.end_of_line {
            let mut eol = if self.p.k <= 0 {
                EOL
            } else if self.k_left > 1 {
                EOL_2D
            } else {
                EOL_1D
            };
            if self.p.encoded_byte_align {
                // Zeros before the EOL so that it ends on a byte boundary
                // (gs pads by an EOL's 12 bits, so a 2-D EOL's tag bit
                // starts the next byte).
                let mut len = i32::from(eol.len) + ((w.bits_left - i32::from(EOL.len)) & 7);
                if len > 16 {
                    w.bits_left -= len & 7;
                    len = 16;
                }
                eol.len = len as u8;
            }
            w.put(eol);
        } else if self.p.encoded_byte_align {
            w.bits_left &= !7;
        }
        let two_d = if self.p.k == 0 {
            false
        } else if self.p.k < 0 {
            true
        } else {
            self.k_left -= 1;
            if self.k_left != 0 {
                true
            } else {
                self.k_left = self.p.k;
                false
            }
        };
        let mut meter = Meter { budget, since: 0 };
        match (&self.lprev, two_d) {
            (Some(prev), true) => {
                encode_2d(&self.p, self.raster, &self.lbuf, prev, &mut w, &mut meter)?
            }
            _ => encode_1d(&self.p, self.raster, &self.lbuf, &mut w, &mut meter)?,
        }
        meter.flush()?;
        self.bits = w.bits;
        self.bits_left = w.bits_left;
        Ok(())
    }
}

/// Charges the pixels a row's scan passes over to the limits, a byte for
/// eight, every [`CHARGE_EVERY`] bytes, so a row of millions of pixels looks
/// at the clock as it goes.
struct Meter<'a> {
    budget: Option<&'a DecodeBudget>,
    since: usize,
}

impl Meter<'_> {
    fn pixels(&mut self, n: usize) -> Result<(), PsError> {
        self.since += n;
        if self.since >= CHARGE_EVERY * 8 {
            self.flush()?;
        }
        Ok(())
    }

    fn flush(&mut self) -> Result<(), PsError> {
        if let Some(b) = self.budget {
            b.charge(self.since / 8)?;
        }
        self.since %= 8;
        Ok(())
    }
}

/// `CF_PUT_RUN`: make-up codes of 2560 while the run is 2624 or more, the
/// make-up code for its multiple of 64, then the termination code.
fn put_run(w: &mut Words, runs: &Runs, mut run: usize) {
    if run >= 64 {
        while run >= 2560 + 64 {
            w.put(runs.make_up[40]);
            run -= 2560;
        }
        w.put(runs.make_up[run >> 6]);
        run &= 63;
    }
    w.put(runs.term[run]);
}

/// The pixels gs encodes in a row (`raster << 3`, less the bits past
/// `Columns` in the last byte), and the frame's `invert`.
fn row_span(p: &FaxEncodeParams, raster: usize) -> (usize, u8) {
    let end = raster * 8 - ((p.columns as usize).wrapping_neg() & 7);
    (end, if p.black_is_1 { 0 } else { 0xff })
}

/// `cf_encode_1d`: white and black runs in turn.
fn encode_1d(
    p: &FaxEncodeParams,
    raster: usize,
    row: &Row,
    w: &mut Words,
    meter: &mut Meter,
) -> Result<(), PsError> {
    let (white, black) = tables();
    let (end, invert) = row_span(p, raster);
    let mut pos = 0;
    while pos != end {
        let (a, n) = row.skip(pos, invert, false);
        put_run(w, white, a - pos);
        meter.pixels(n)?;
        pos = a;
        if pos == end {
            break;
        }
        let (b, n) = row.skip(pos, invert, true);
        put_run(w, black, b - pos);
        meter.pixels(n)?;
        pos = b;
    }
    Ok(())
}

/// `cf_encode_2d`: pass, vertical and horizontal modes against the
/// reference row `prev`. Positions count from the row's start (gs counts
/// the bits left; its unsigned comparisons are kept where they differ).
fn encode_2d(
    p: &FaxEncodeParams,
    raster: usize,
    row: &Row,
    prev: &Row,
    w: &mut Words,
    meter: &mut Meter,
) -> Result<(), PsError> {
    let (white, black) = tables();
    let (end, invert_white) = row_span(p, raster);
    let total = raster * 8;
    // gs's `count` for a position: the bits left, as a 32-bit unsigned.
    let count = |pos: usize| (total as u32).wrapping_sub(pos as u32);
    let mut invert = invert_white;
    let mut pos = 0;
    let mut first = true;
    while pos != end {
        let mut a0 = pos;
        let (a1, n) = row.skip(pos, invert, false);
        meter.pixels(n)?;
        pos = a1;
        // The reference row's scans are charged too: gs rescans it from a0.
        let scan = |b: usize, black: bool, meter: &mut Meter| -> Result<usize, PsError> {
            let (b, n) = prev.skip(b, invert, black);
            meter.pixels(n)?;
            Ok(b)
        };
        // At the row's start, a0 is before the first pixel: no black at a0
        // on the reference row to skip.
        let mut b = a0;
        if !first && prev.black(b, invert) == Some(true) {
            b = scan(b, true, meter)?;
        }
        first = false;
        let horizontal = loop {
            if b != end {
                b = scan(b, false, meter)?;
            }
            let diff = b as i64 - a1 as i64;
            if diff <= -2 {
                if b != end {
                    b = scan(b, true, meter)?;
                }
                if count(b) > count(a1) {
                    w.put(PASS);
                    a0 = b;
                    continue;
                }
            }
            if (-3..=3).contains(&diff) {
                w.put(VERTICAL[(diff + 3) as usize]);
                invert = !invert;
                break false;
            }
            break true;
        };
        if !horizontal {
            continue;
        }
        let a2 = if pos != end {
            let (a2, n) = row.skip(pos, invert, true);
            meter.pixels(n)?;
            a2
        } else {
            pos
        };
        pos = a2;
        w.put(HORIZONTAL);
        let (r1, r2) = (a1 - a0, a2 - a1);
        if invert == invert_white {
            put_run(w, white, r1);
            put_run(w, black, r2);
        } else {
            put_run(w, black, r1);
            put_run(w, white, r2);
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn encode(p: FaxEncodeParams, data: &[u8]) -> Vec<u8> {
        let mut st = CcittEncodeState::new(p);
        let mut out = Vec::new();
        let step = st
            .process(data, &mut out, usize::MAX >> 2, true, None)
            .unwrap();
        assert!(!step.full);
        out
    }

    /// The tables built from the decoder's lists are gs's (`scfetab.c`).
    #[test]
    fn the_run_tables_are_ghostscripts() {
        let (white, black) = tables();
        let pairs = |c: Code| (c.value, c.len);
        assert_eq!(pairs(white.term[0]), (0x35, 8));
        assert_eq!(pairs(white.term[63]), (0x34, 8));
        assert_eq!(pairs(white.make_up[1]), (0x1b, 5));
        assert_eq!(pairs(white.make_up[27]), (0x9b, 9));
        assert_eq!(pairs(white.make_up[28]), (0x8, 11));
        assert_eq!(pairs(white.make_up[40]), (0x1f, 12));
        assert_eq!(pairs(black.term[0]), (0x37, 10));
        assert_eq!(pairs(black.term[2]), (0x3, 2));
        assert_eq!(pairs(black.make_up[1]), (0xf, 10));
        assert_eq!(pairs(black.make_up[40]), (0x1f, 12));
    }

    /// Measured with gs 10.07.1: `<< /Columns 8 >>`, rows 00 ff 0f
    /// (BlackIs1 false: 0 is black).
    #[test]
    fn one_d_matches_ghostscript() {
        let p = FaxEncodeParams {
            columns: 8,
            ..FaxEncodeParams::default()
        };
        assert_eq!(
            encode(p, &[0x00, 0xff, 0x0f]),
            [
                0x35, 0x16, 0x66, 0xae, 0xc0, 0x04, 0x00, 0x40, 0x04, 0x00, 0x40, 0x04, 0x00, 0x40
            ]
        );
    }
}
