//! The predictors `LZWEncode` puts above itself (#1685): `Predictor` 2 is
//! gs's `PixelDifferenceEncode` (`base/spdiff.c`), 10 to 15 its
//! `PNGPredictorEncode` (`base/spngp.c`). Ports of gs 10.07.1's stream
//! procedures, byte for byte, quirks included:
//!
//! - `PixelDifferenceEncode` takes whole pixels only until the data ends,
//!   when it takes a partial one too (8 and 16 bits a component then
//!   difference the leftover bytes one at a time, a 16-bit one as a byte).
//!   The bits past the last pixel of a row are copied through. A row resets
//!   the previous pixel to zero.
//! - `PNGPredictorEncode` writes each row's tag byte, then the row; 15
//!   (optimum) is always Sub. It does nothing at the end of the data, so a
//!   partial last row stays partial.

use crate::PsError;
use crate::limits::DecodeBudget;

use super::Step;

/// gs's `s_PDiff_max_Colors`.
pub(crate) const PDIFF_MAX_COLORS: i64 = 60;
/// gs's `s_PNG_max_Colors`.
pub(crate) const PNG_MAX_COLORS: i64 = 256;

/// The state of a `PixelDifferenceEncode` filter (`stream_PDiff_state`).
pub(crate) struct PixelDiffState {
    colors: usize,
    bpc: u32,
    row_count: u64,
    end_mask: u8,
    row_left: u64,
    /// gs's `prev[s_PDiff_prev_size]`: the previous samples.
    prev: [u32; 120],
}

impl PixelDiffState {
    /// `s_PDiffE_init`; `None` when a row's bits pass gs's `int` (its
    /// `rangecheck`). `colors` is 1 to 60, `bpc` 1, 2, 4, 8 or 16, and
    /// `columns` 1 or more, as the operator checked.
    pub(crate) fn new(colors: u32, bpc: u32, columns: u32) -> Option<Box<Self>> {
        let bits = i32::try_from(colors * bpc)
            .ok()?
            .checked_mul(i32::try_from(columns).ok()?)?;
        Some(Box::new(PixelDiffState {
            colors: colors as usize,
            bpc,
            row_count: (bits as u64).div_ceil(8),
            end_mask: ((1u32 << (bits.wrapping_neg() & 7)) - 1) as u8,
            row_left: 0,
            prev: [0; 120],
        }))
    }

    /// `s_PDiff_process` for encoding.
    pub(crate) fn process(
        &mut self,
        input: &[u8],
        out: &mut Vec<u8>,
        room: usize,
        last: bool,
    ) -> Step {
        let colors = self.colors;
        let nb = (colors * self.bpc as usize) >> 3;
        // gs's cursors: `ip` is the next input byte (`p + 1`), and the
        // output goes on the end of `out` (`q + 1`).
        let start = out.len();
        let mut ip = 0usize;
        let mut s0 = self.prev[0];
        let mut status = false;
        loop {
            // `row:`
            if self.row_left == 0 {
                self.row_left = self.row_count;
                s0 = 0;
                self.prev[1..PDIFF_MAX_COLORS as usize].fill(0);
            }
            let rcount = ((input.len() - ip) as u64).min(self.row_left);
            let wcount = (room - (out.len() - start)) as u64;
            let mut count = if wcount < rcount {
                status = true;
                wcount
            } else {
                rcount
            } as usize;
            let fin = if last && !status { 1 } else { nb };
            self.row_left -= count as u64;
            self.encode_run(
                input,
                &mut ip,
                out,
                &mut count,
                &mut s0,
                fin,
                last && !status,
            );
            self.row_left += count as u64;
            if self.row_left == 0 {
                if self.end_mask != 0 && out.len() > start && ip > 0 {
                    let q = out.len() - 1;
                    out[q] = (out[q] & !self.end_mask) | (input[ip - 1] & self.end_mask);
                }
                if ip < input.len() && out.len() - start < room {
                    continue;
                }
            }
            break;
        }
        self.prev[0] = s0;
        Step {
            consumed: ip,
            full: status,
        }
    }

    /// The `switch` of `s_PDiff_process` (encode cases): what is left of
    /// `count` goes back on the row.
    #[allow(clippy::too_many_arguments)]
    fn encode_run(
        &mut self,
        input: &[u8],
        ip: &mut usize,
        out: &mut Vec<u8>,
        count: &mut usize,
        s0: &mut u32,
        fin: usize,
        leftovers: bool,
    ) {
        let colors = self.colors;
        let nb = (colors * self.bpc as usize) >> 3;
        let prev = &mut self.prev;
        // `ENCODE1_LOOP(ee)`: a byte at a time, `t` the byte, `s0` the last.
        let mut by_byte =
            |f: &mut dyn FnMut(u8, &mut u32) -> u8, count: &mut usize, s0: &mut u32| {
                while *count >= 1 {
                    *count -= 1;
                    let t = input[*ip];
                    *ip += 1;
                    let q = f(t, s0);
                    out.push(q);
                    *s0 = u32::from(t);
                }
            };
        let sub4x2 = |a: u32, b: u32| (((!a & b & 0x55) << 1) ^ a ^ b) as u8;
        let sub2x4 = |a: u32, b: u32| {
            (((a.wrapping_sub(b)) & 0xf)
                .wrapping_add(a & 0xf0)
                .wrapping_sub(b & 0xf0)) as u8
        };
        match (self.bpc, if colors > 4 { 0 } else { colors }) {
            (1, 0 | 2) => {
                if colors < 8 {
                    let cshift = 8 - colors as u32;
                    by_byte(
                        &mut |t, s0| {
                            let t = u32::from(t);
                            (t ^ ((*s0 << cshift) | (t >> colors))) as u8
                        },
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
            (1, k) => {
                // Colors 1, 3, 4: the row's previous bits shifted in.
                let k = k as u32;
                by_byte(
                    &mut |t, s0| {
                        let t = u32::from(t);
                        (t ^ ((*s0 << (8 - k)) | (t >> k))) as u8
                    },
                    count,
                    s0,
                );
            }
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
                        &|p, t| sub4x2(u32::from(p), u32::from(t)),
                    );
                } else {
                    aligned(input, ip, out, count, s0, prev, fin, nb, &|t, pv| {
                        sub4x2(u32::from(t), pv)
                    });
                }
            }
            (2, k) => {
                // `s0 = (s0 << (8 - 2k)) | (t >> 2k)`, then SUB4X2(t, s0);
                // for 4 colours the previous byte itself.
                let k = k as u32;
                by_byte(
                    &mut |t, s0| {
                        let t32 = u32::from(t);
                        if k < 4 {
                            *s0 = (*s0 << (8 - 2 * k)) | (t32 >> (2 * k));
                        }
                        sub4x2(t32, *s0)
                    },
                    count,
                    s0,
                );
            }
            (4, 0 | 2) => enc4(input, ip, out, count, s0, prev, fin, nb, colors, sub2x4),
            (4, 1) => by_byte(
                &mut |t, s0| {
                    let t = u32::from(t);
                    ((t.wrapping_sub(*s0 << 4) & 0xf0) | (t.wrapping_sub(t >> 4) & 0xf)) as u8
                },
                count,
                s0,
            ),
            (4, 3) => {
                let mut s1 = prev[1];
                while *count >= 1 {
                    *count -= 1;
                    let t = u32::from(input[*ip]);
                    *ip += 1;
                    out.push(
                        ((t.wrapping_sub(*s0 << 4) & 0xf0) | (t.wrapping_sub(s1 >> 4) & 0xf)) as u8,
                    );
                    *s0 = s1;
                    s1 = t;
                }
                prev[1] = s1;
            }
            (4, _) => {
                let mut s1 = prev[1];
                while *count >= 2 {
                    *count -= 2;
                    let t = u32::from(input[*ip]);
                    out.push(sub2x4(t, *s0));
                    *s0 = t;
                    let t = u32::from(input[*ip + 1]);
                    out.push(sub2x4(t, s1));
                    s1 = t;
                    *ip += 2;
                }
                prev[1] = s1;
                enc4(input, ip, out, count, s0, prev, fin, nb, colors, sub2x4);
            }
            (8, k) => {
                let n = if k == 0 || k == 2 { 0 } else { k };
                if n == 0 {
                    prev[0] = *s0;
                    while *count >= colors {
                        *count -= colors;
                        for pv in prev.iter_mut().take(colors) {
                            let t = input[*ip];
                            *ip += 1;
                            out.push(t.wrapping_sub(*pv as u8));
                            *pv = u32::from(t);
                        }
                    }
                    *s0 = prev[0];
                } else {
                    // Colors 1, 3 and 4 keep the samples in locals.
                    let mut s = [*s0, prev[1], prev[2], prev[3]];
                    while *count >= n {
                        *count -= n;
                        for sv in s.iter_mut().take(n) {
                            let t = input[*ip];
                            *ip += 1;
                            out.push(t.wrapping_sub(*sv as u8));
                            *sv = u32::from(t);
                        }
                    }
                    *s0 = s[0];
                    if n == 1 {
                        return;
                    }
                    prev[..n].copy_from_slice(&s[..n]);
                }
                // `enc8:` the leftover bytes, at the end of the data.
                if leftovers {
                    byte_leftovers(input, ip, out, *count, prev);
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
                            let k = ti.wrapping_sub(*pv);
                            out.push((k >> 8) as u8);
                            out.push(k as u8);
                            *pv = ti;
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
                            let d = ti.wrapping_sub(*sv);
                            out.push((d >> 8) as u8);
                            out.push(d as u8);
                            *sv = ti;
                        }
                    }
                    *s0 = s[0];
                    if n == 1 {
                        return;
                    }
                    prev[..n].copy_from_slice(&s[..n]);
                }
                // `enc16:` leftover bytes are differenced a byte at a time.
                if leftovers {
                    byte_leftovers(input, ip, out, *count, prev);
                }
            }
            _ => unreachable!("BitsPerComponent is 1, 2, 4, 8 or 16"),
        }
    }
}

/// `enc8`/`enc16`: each leftover byte less `prev[ci]`, which takes the
/// byte. `count` is not used up (gs puts it back on the row).
fn byte_leftovers(
    input: &[u8],
    ip: &mut usize,
    out: &mut Vec<u8>,
    count: usize,
    prev: &mut [u32; 120],
) {
    for pv in prev.iter_mut().take(count) {
        let t = input[*ip];
        *ip += 1;
        out.push(t.wrapping_sub(*pv as u8));
        *pv = u32::from(t);
    }
}

/// `enc4:` 4-bit components, an odd number of colours unaligned.
#[allow(clippy::too_many_arguments)]
fn enc4(
    input: &[u8],
    ip: &mut usize,
    out: &mut Vec<u8>,
    count: &mut usize,
    s0: &mut u32,
    prev: &mut [u32; 120],
    fin: usize,
    nb: usize,
    colors: usize,
    sub2x4: impl Fn(u32, u32) -> u8,
) {
    if colors & 1 != 0 {
        unaligned(input, ip, out, count, s0, prev, fin, nb, 4, 4, &|p, t| {
            sub2x4(u32::from(p), u32::from(t))
        });
    } else {
        aligned(input, ip, out, count, s0, prev, fin, nb, &|t, pv| {
            sub2x4(u32::from(t), pv)
        });
    }
}

/// `ENCODE_ALIGNED_LOOP(ee)`: whole pixels of `nb` bytes (a partial one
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
    ee: &dyn Fn(u8, u32) -> u8,
) {
    prev[0] = *s0;
    while *count >= fin {
        let ndone = (*count).min(nb);
        for pv in prev.iter_mut().take(ndone) {
            let t = input[*ip];
            *ip += 1;
            out.push(ee(t, *pv));
            *pv = u32::from(t);
        }
        *count -= ndone;
    }
    *s0 = prev[0];
}

/// `ENCODE_UNALIGNED_LOOP(shift, cshift, de)`: pixels that do not fill whole
/// bytes; `t` is the byte of the pixel before, `de(*p, t)` the output.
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
    while *count >= fin {
        let ndone = (*count).min(nb);
        for pv in &mut prev[1..=ndone] {
            let p = input[*ip];
            *ip += 1;
            let t = ((*s0 << cshift) | (*pv >> shift)) as u8;
            out.push(de(p, t));
            *s0 = *pv;
            *pv = u32::from(p);
        }
        *count -= ndone;
    }
}

/// The PNG predictor bytes: `Sub` is the byte less the one `bpp` before,
/// `Up` less the one above, `Average` and `Paeth` as PNG has them.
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

/// The state of a `PNGPredictorEncode` filter (`stream_PNGP_state`).
pub(crate) struct PngPredictState {
    /// 10 to 15.
    predictor: u8,
    /// The predictor of the current row (15 is Sub).
    case: u8,
    row_count: u64,
    bpp: usize,
    row_left: u64,
    /// gs's `prev[]`: the `bpp` bytes before the current position.
    prev: Vec<u8>,
    /// gs's `prev_row` (Up, Average and Paeth only), `bpp + row_count`
    /// bytes, grown as the row is written: what is past its end is zero.
    prev_row: Option<Vec<u8>>,
}

impl PngPredictState {
    /// `s_PNGPE_init`; `None` when a row has no bits or more than gs takes
    /// (gs's `ERRC`). The operator checked `colors` (1 to 256), `bpc` (1, 2,
    /// 4, 8, 16) and `columns` (1 or more).
    pub(crate) fn new(predictor: u8, colors: u32, bpc: u32, columns: u32) -> Option<Box<Self>> {
        let bits_per_pixel = u64::from(colors * bpc);
        let bits_per_row = bits_per_pixel * u64::from(columns);
        if bits_per_row > u64::from(u32::MAX) * 7 || bits_per_row < 1 {
            return None;
        }
        let bpp = (bits_per_pixel as usize).div_ceil(8);
        let need_prev = matches!(predictor, 12..=14);
        Some(Box::new(PngPredictState {
            predictor,
            case: predictor,
            row_count: bits_per_row.div_ceil(8),
            bpp,
            row_left: 0,
            prev: vec![0; bpp],
            prev_row: need_prev.then(Vec::new),
        }))
    }

    /// `prev_row[at..at + n]`, zero past what was written.
    fn row_bytes(&self, at: u64, n: usize) -> Vec<u8> {
        let row = self.prev_row.as_deref().unwrap_or(&[]);
        (0..n as u64)
            .map(|i| {
                usize::try_from(at + i)
                    .ok()
                    .and_then(|k| row.get(k))
                    .copied()
                    .unwrap_or(0)
            })
            .collect()
    }

    /// Write `bytes` to `prev_row` at `at`, growing it (asked of the memory
    /// cap first).
    fn put_row(
        &mut self,
        at: u64,
        bytes: &[u8],
        budget: Option<&DecodeBudget>,
    ) -> Result<(), PsError> {
        let Some(row) = self.prev_row.as_mut() else {
            return Ok(());
        };
        let at = usize::try_from(at).map_err(|_| PsError::Limitcheck)?;
        let end = at + bytes.len();
        if row.len() < end {
            // Doubling, up to the whole row, each step asked of the memory
            // cap for exactly what it allocates (`reserve_exact`).
            if row.capacity() < end {
                let whole = usize::try_from(self.bpp as u64 + self.row_count).unwrap_or(usize::MAX);
                let want = end
                    .max(row.capacity().saturating_mul(2))
                    .min(whole.max(end));
                if let Some(b) = budget {
                    b.check_alloc(want)?;
                }
                row.reserve_exact(want - row.len());
            }
            row.resize(end, 0);
        }
        row[at..end].copy_from_slice(bytes);
        Ok(())
    }

    /// `s_pngp_process` for encoding: `count` bytes of input from `ip`, with
    /// `dprev` the bytes `bpp` before, `up` the bytes above and `upprev` the
    /// bytes before those.
    fn predict(
        &mut self,
        input: &[u8],
        ip: &mut usize,
        out: &mut Vec<u8>,
        dprev: &[u8],
        upprev: &[u8],
        up: &[u8],
    ) {
        let count = dprev.len();
        self.row_left -= count as u64;
        for i in 0..count {
            let p = input[*ip + i];
            let q = match self.case {
                11 => p.wrapping_sub(dprev[i]),
                12 => p.wrapping_sub(up[i]),
                13 => p.wrapping_sub(((i32::from(dprev[i]) + i32::from(up[i])) >> 1) as u8),
                14 => p.wrapping_sub(paeth(
                    i32::from(dprev[i]),
                    i32::from(up[i]),
                    i32::from(upprev[i]),
                ) as u8),
                _ => p,
            };
            out.push(q);
        }
        *ip += count;
    }

    /// `s_PNGPE_process` (`last` is not used).
    pub(crate) fn process(
        &mut self,
        input: &[u8],
        out: &mut Vec<u8>,
        room: usize,
        budget: Option<&DecodeBudget>,
    ) -> Result<Step, PsError> {
        let bpp = self.bpp;
        let start = out.len();
        let mut ip = 0usize;
        let mut status = false;
        while ip < input.len() {
            let wleft = room - (out.len() - start);
            if self.row_left == 0 {
                if wleft == 0 {
                    status = true;
                    break;
                }
                // 15 (optimum) always picks Sub.
                let predictor = if self.predictor == 15 {
                    11
                } else {
                    self.predictor
                };
                out.push(predictor - 10);
                self.case = predictor;
                self.row_left = self.row_count;
                self.prev.fill(0);
                continue;
            }
            let count = ((input.len() - ip) as u64)
                .min(wleft as u64)
                .min(self.row_left) as usize;
            if count == 0 {
                status = true;
                break;
            }
            let up = bpp as u64 + self.row_count - self.row_left;
            let n = count.min(bpp);
            // The bytes whose predecessors are in `prev`.
            let dprev = self.prev[..n].to_vec();
            let upprev = self.row_bytes(up - bpp as u64, n);
            let above = self.row_bytes(up, n);
            self.predict(input, &mut ip, out, &dprev, &upprev, &above);
            if self.row_left == 0 {
                let prev = self.prev.clone();
                self.put_row(up - bpp as u64, &prev, budget)?;
                self.put_row(up, &input[ip - n..ip], budget)?;
                continue;
            }
            let prev_n = self.prev[..n].to_vec();
            self.put_row(up - bpp as u64, &prev_n, budget)?;
            if n < bpp {
                // Not enough input and room to use up `prev`: shift the
                // new bytes in and stop.
                self.prev.copy_within(n.., 0);
                let left = bpp - n;
                self.prev[left..].copy_from_slice(&input[ip - n..ip]);
                if room - (out.len() - start) == 0 && ip < input.len() {
                    status = true;
                }
                break;
            }
            // The bytes whose predecessors are in the input.
            let count = count - bpp;
            let dprev = input[ip - bpp..ip - bpp + count].to_vec();
            let upprev = self.row_bytes(up, count);
            let above = self.row_bytes(up + bpp as u64, count);
            self.predict(input, &mut ip, out, &dprev, &upprev, &above);
            self.prev.copy_from_slice(&input[ip - bpp..ip]);
            if self.prev_row.is_some() {
                self.put_row(up, &input[ip - bpp - count..ip - bpp], budget)?;
                if self.row_left == 0 {
                    let prev = self.prev.clone();
                    self.put_row(up + count as u64, &prev, budget)?;
                }
            }
        }
        Ok(Step {
            consumed: ip,
            full: status,
        })
    }
}
