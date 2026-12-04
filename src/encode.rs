//! Encode filters (#1685): `NullEncode`, `ASCIIHexEncode`, `ASCII85Encode`,
//! `RunLengthEncode`, `LZWEncode` and `FlateEncode` (with their predictors),
//! `CCITTFaxEncode` and `DCTEncode`, as Ghostscript 10.07.1 writes them
//! (`FlateEncode` by miniz rather than zlib: [`flate`]).
//!
//! Each encoder is a port of gs's own stream procedure (`s_AXE_process`,
//! `s_A85E_process`, `s_RLE_process`, `s_LZWE_process`, `s_Null_process`,
//! `s_CFE_process` in [`ccitt`], `s_PDiff_process` and `s_PNGPE_process` in
//! [`predict`]),
//! because what gs writes depends on more than the data: where it breaks
//! lines, and how a run or a code is cut, depend on the calls it is given
//! (the `last` flag) and on the room it has to write into. An encoder is
//! resumable: [`Encoder::process`] takes what it can of `input`, writes at
//! most `room` bytes, and keeps its state for the next call, exactly as gs's
//! does.
//!
//! The file object around an encoder (its 2048-byte input buffer, and what
//! `flushfile` and `closefile` do) is [`EncodeFilter`]; the driver that
//! moves the bytes down a chain of filters to their target is in
//! `src/ops/file.rs`. `notes/1685-encode-filters.md` has what was measured.

use crate::PsError;
use crate::limits::DecodeBudget;

// Not in the `slim` build (#1715): the two biggest encoders, which a
// browser program has least use for.
#[cfg(not(feature = "slim"))]
pub(crate) mod ccitt;
#[cfg(not(feature = "slim"))]
pub(crate) mod dct;
pub(crate) mod flate;
pub(crate) mod predict;

/// The input buffer of a write filter in gs (`file_default_buffer_size`):
/// written bytes wait here, and the encoder runs on them when the buffer is
/// full and another byte arrives, or on `flushfile` and `closefile`.
pub(crate) const FILTER_BUFFER: usize = 2048;

/// More room than any one run can fill (a run takes at most a buffer), so
/// the encoders' signed room arithmetic never overflows, on 32 bits too.
const UNLIMITED: usize = 1 << 30;

/// gs's `%stdout` and `%stderr` buffers (`STDOUT_BUF_SIZE`).
pub(crate) const GS_STDIO_BUFFER: usize = 128;

/// gs's buffer for a disk file opened with `file` (`file_default_buffer_size`).
pub(crate) const GS_FILE_BUFFER: usize = 2048;

/// How full a gs write buffer of `cap` bytes holding `fill` is after `n` more
/// are written to it: it is emptied when it is full and another byte comes
/// (`spputc`), so a full buffer stays full until then.
pub(crate) fn gs_buffer_fill(fill: usize, n: usize, cap: usize) -> usize {
    let total = fill + n;
    if total <= cap {
        total
    } else {
        (total - 1) % cap + 1
    }
}

/// Which encoder, with its state.
pub(crate) enum Encoder {
    Null,
    AsciiHex(AsciiHexState),
    Ascii85(Ascii85State),
    RunLength(Box<RunLengthState>),
    Lzw(Box<LzwEncodeState>),
    #[cfg(not(feature = "slim"))]
    CcittFax(Box<ccitt::CcittEncodeState>),
    Flate(Box<flate::FlateEncodeState>),
    #[cfg(not(feature = "slim"))]
    Dct(Box<dct::DctEncodeState>),
    /// `LZWEncode`'s and `FlateEncode`'s `Predictor` 2, above the encoder.
    PixelDiff(Box<predict::PixelDiffState>),
    /// `LZWEncode`'s and `FlateEncode`'s `Predictor` 10 to 15.
    PngPredict(Box<predict::PngPredictState>),
}

/// What one [`Encoder::process`] call did.
pub(crate) struct Step {
    /// Input bytes taken.
    pub consumed: usize,
    /// The encoder stopped because `room` ran out (gs's status 1): the
    /// target has to take what was written before it can go on.
    pub full: bool,
}

impl Encoder {
    /// Run the encoder over `input`, appending at most `room` bytes to `out`.
    /// `last` says the data ends with `input`: the encoder writes what it
    /// holds and its end marker (unless `full` comes back, when it is called
    /// again with `last` once there is room). The encoders whose one step can
    /// be long (`CCITTFaxEncode`'s row) or grow a buffer (the PNG predictor's
    /// previous row) charge `budget` as they go.
    pub(crate) fn process(
        &mut self,
        input: &[u8],
        out: &mut Vec<u8>,
        room: usize,
        last: bool,
        budget: Option<&DecodeBudget>,
    ) -> Result<Step, PsError> {
        Ok(match self {
            Encoder::Null => {
                let n = input.len().min(room);
                out.extend_from_slice(&input[..n]);
                Step {
                    consumed: n,
                    full: n < input.len(),
                }
            }
            Encoder::AsciiHex(st) => st.process(input, out, room, last),
            Encoder::Ascii85(st) => st.process(input, out, room, last),
            Encoder::RunLength(st) => st.process(input, out, room, last),
            Encoder::Lzw(st) => st.process(input, out, room, last),
            #[cfg(not(feature = "slim"))]
            Encoder::CcittFax(st) => st.process(input, out, room, last, budget)?,
            Encoder::Flate(st) => st.process(input, out, room, last)?,
            #[cfg(not(feature = "slim"))]
            Encoder::Dct(st) => st.process(input, out, room, last, budget)?,
            Encoder::PixelDiff(st) => st.process(input, out, room, last),
            Encoder::PngPredict(st) => st.process(input, out, room, budget)?,
        })
    }

    /// The most room one step of the encoder may need (gs's template
    /// `min_out_size`): `RunLengthEncode` writes a run of 128 and its length.
    pub(crate) fn min_out(&self) -> usize {
        match self {
            Encoder::Null => 1,
            Encoder::AsciiHex(_) => 3,
            Encoder::Ascii85(_) => 6,
            Encoder::RunLength(_) => 129,
            Encoder::Lzw(_) => 4,
            #[cfg(not(feature = "slim"))]
            Encoder::CcittFax(_) | Encoder::Dct(_) => 1,
            Encoder::Flate(_) | Encoder::PixelDiff(_) | Encoder::PngPredict(_) => 1,
        }
    }
}

// ---------------------------------------------------------------- ASCIIHex

/// `s_AXE_process`: two uppercase hex digits a byte, a newline after every
/// 32 bytes (none after the last byte of a closing call), `>` at the end.
#[derive(Default)]
pub(crate) struct AsciiHexState {
    /// Bytes since the last newline, mod 32.
    count: i64,
}

impl AsciiHexState {
    fn process(&mut self, input: &[u8], out: &mut Vec<u8>, room: usize, last: bool) -> Step {
        const HEX: &[u8; 16] = b"0123456789ABCDEF";
        let rcount = input.len() as i64;
        let mut wcount = room.min(UNLIMITED) as i64;
        let mut pos = self.count;
        let mut full = false;
        // gs's arithmetic, C's truncating division and arithmetic shift
        // included: room for the `>`, then for the newlines, then halve.
        if last {
            wcount -= 1;
        }
        wcount -= (wcount + pos * 2) / 64;
        wcount >>= 1;
        let mut count = if wcount < rcount {
            full = true;
            wcount
        } else {
            rcount
        };
        let consumed = count.max(0) as usize;
        let mut i = 0;
        loop {
            count -= 1;
            if count < 0 {
                break;
            }
            let b = input[i];
            i += 1;
            out.push(HEX[usize::from(b >> 4)]);
            out.push(HEX[usize::from(b & 15)]);
            pos += 1;
            if pos & 31 == 0 && (count != 0 || !last) {
                out.push(b'\n');
            }
        }
        if last && !full {
            out.push(b'>');
        }
        self.count = pos & 31;
        Step { consumed, full }
    }
}

// ---------------------------------------------------------------- ASCII85

/// gs's line limit for ASCII85Encode ("not 80, to satisfy Genoa FTS").
const A85_LINE_LIMIT: i64 = 79;

/// `s_A85E_process`: five characters a group of four bytes, `z` for a group
/// of zeros, lines of at most 79 characters, no line that starts `%%` or
/// `%!`, and `~>` at the end.
pub(crate) struct Ascii85State {
    /// Characters since the last newline.
    count: i64,
    /// The last character written (`\n` at the start).
    last_char: u8,
}

impl Default for Ascii85State {
    fn default() -> Self {
        Ascii85State {
            count: 0,
            last_char: b'\n',
        }
    }
}

/// gs's output cursor, as offsets from the start of one call's output: `q`
/// is the count of bytes written (gs's `q - pw->ptr`), so gs's `*++q = c` is
/// `put(c)` and its `q[k]` is `at(k)`.
struct Cursor<'a> {
    out: &'a mut Vec<u8>,
    base: usize,
    q: i64,
}

impl Cursor<'_> {
    fn put(&mut self, b: u8) {
        self.set(1, b);
        self.q += 1;
    }

    /// gs's `q[k] = b` (k >= 1).
    fn set(&mut self, k: i64, b: u8) {
        let i = self.base + (self.q + k - 1) as usize;
        if self.out.len() <= i {
            self.out.resize(i + 1, 0);
        }
        self.out[i] = b;
    }

    /// gs's `q[k]`.
    fn at(&self, k: i64) -> u8 {
        self.out[self.base + (self.q + k - 1) as usize]
    }

    /// Drop anything written past `q` (scratch bytes gs leaves beyond its
    /// cursor) and hand back the bytes written.
    fn finish(self) -> i64 {
        self.out.truncate(self.base + self.q as usize);
        self.q
    }
}

impl Ascii85State {
    fn process(&mut self, input: &[u8], out: &mut Vec<u8>, room: usize, last: bool) -> Step {
        const LL: i64 = A85_LINE_LIMIT;
        let wlimit = room.min(UNLIMITED) as i64;
        let mut c = Cursor {
            base: out.len(),
            out,
            q: 0,
        };
        let mut qn = LL - self.count;
        let mut prev = self.last_char;
        let mut full = false;
        let mut p = 0usize;
        let mut count;
        'main: {
            loop {
                count = input.len() - p;
                if count < 4 {
                    break;
                }
                let word = u32::from_be_bytes([input[p], input[p + 1], input[p + 2], input[p + 3]]);
                if word == 0 {
                    if c.q >= qn {
                        if wlimit - c.q < 2 {
                            full = true;
                            break;
                        }
                        c.put(b'\n');
                        qn = c.q + LL;
                    } else if c.q >= wlimit {
                        full = true;
                        break;
                    }
                    c.put(b'z');
                    prev = b'z';
                } else {
                    let word = u64::from(word);
                    let v4 = word / 85;
                    let v3 = v4 / 85;
                    let v2 = v3 / 85;
                    let v1 = v2 / 85;
                    loop {
                        while c.q + 5 > qn {
                            if c.q >= wlimit {
                                full = true;
                                break 'main;
                            }
                            c.put(b'\n');
                            prev = b'\n';
                            qn = c.q + LL;
                        }
                        if wlimit - c.q < 5 {
                            full = true;
                            break 'main;
                        }
                        c.set(1, v1 as u8 + b'!');
                        c.set(2, (v2 - v1 * 85) as u8 + b'!');
                        c.set(3, (v3 - v2 * 85) as u8 + b'!');
                        c.set(4, (v4 - v3 * 85) as u8 + b'!');
                        c.set(5, (word - v4 * 85) as u8 + b'!');
                        // No line may start `%%` or `%!` (document managers
                        // take it for a comment): break the line first.
                        if c.at(1) == b'%' {
                            if prev == b'%' {
                                if qn - c.q == LL - 1 {
                                    c.put(b'\n');
                                    prev = b'\n';
                                    qn = c.q + LL;
                                    continue;
                                }
                            } else if prev == b'\n' && (c.at(2) == b'%' || c.at(2) == b'!') {
                                let (q2, q3, q4, q5) = (c.at(2), c.at(3), c.at(4), c.at(5));
                                let extra: i64 = if q2 == b'!' {
                                    1
                                } else if q3 == b'!' {
                                    2
                                } else if q3 != b'%' {
                                    1
                                } else if q4 == b'!' {
                                    3
                                } else if q4 != b'%' {
                                    2
                                } else if q5 == b'!' {
                                    4
                                } else if q5 != b'%' {
                                    3
                                } else {
                                    4
                                };
                                if wlimit - c.q < 5 + extra {
                                    full = true;
                                    break 'main;
                                }
                                // gs's fall-through switch, case by case.
                                if extra == 4 {
                                    c.set(9, q5);
                                    c.set(8, b'\n');
                                }
                                if extra == 3 {
                                    c.set(8, q5);
                                }
                                if extra >= 3 {
                                    c.set(7, q4);
                                    c.set(6, b'\n');
                                }
                                if extra == 2 {
                                    c.set(7, q5);
                                    c.set(6, q4);
                                }
                                if extra >= 2 {
                                    c.set(5, q3);
                                    c.set(4, b'\n');
                                }
                                if extra == 1 {
                                    c.set(6, q5);
                                    c.set(5, q4);
                                    c.set(4, q3);
                                }
                                c.set(3, q2);
                                c.set(2, b'\n');
                                qn = c.q + 2 * extra + LL;
                                c.q += extra;
                            }
                        } else if c.at(1) == b'!' && prev == b'%' && qn - c.q == LL - 1 {
                            c.put(b'\n');
                            prev = b'\n';
                            qn = c.q + LL;
                            continue;
                        }
                        break;
                    }
                    c.q += 5;
                    prev = c.at(0);
                }
                p += 4;
            }
        }
        // gs's `end:` label: the line count, then the final partial group,
        // which may come back here after it starts a new line.
        loop {
            self.count = LL - (qn - c.q);
            if !(last && !full && count < 4) {
                break;
            }
            let nchars = if count == 0 { 2 } else { count as i64 + 3 };
            let mut buf = [0u8; 5];
            if count > 0 {
                let mut word: u64 = 0;
                for (k, &b) in input[p..p + count].iter().enumerate() {
                    word += u64::from(b) << (24 - 8 * k);
                }
                let mut divisor: u64 = 85 * 85 * 85 * 85;
                for slot in buf.iter_mut().take(count + 1) {
                    let v = word / divisor;
                    *slot = v as u8 + b'!';
                    word -= v * divisor;
                    divisor /= 85;
                }
            }
            let space = i64::from(
                count > 0
                    && buf[0] == b'%'
                    && ((prev == b'\n' && (buf[1] == b'%' || buf[1] == b'!'))
                        || (prev == b'%' && qn - c.q == LL - 1)),
            );
            if wlimit - c.q < nchars + space {
                full = true;
            } else if c.q + nchars + space > qn {
                c.put(b'\n');
                prev = b'\n';
                qn = c.q + LL;
                continue;
            } else {
                if count > 0 {
                    if space == 1 {
                        c.put(b' ');
                    }
                    for &b in &buf[..=count] {
                        c.put(b);
                    }
                    p += count;
                }
                c.put(b'~');
                c.put(b'>');
            }
            break;
        }
        let q = c.finish();
        if q > 0 {
            self.last_char = out[out.len() - 1];
        }
        Step { consumed: p, full }
    }
}

// ---------------------------------------------------------------- RunLength

/// Where an `s_RLE_process` call resumes (gs's `state_*` values).
#[derive(Clone, Copy, PartialEq, Eq)]
enum RleAt {
    /// `state_0`: the top of the loop.
    Top,
    /// `state_eq_0`: no run yet, `n0` read.
    Eq0,
    /// `state_eq_01`: no run yet, `n0` and `n1` read.
    Eq01,
    /// `state_gt_01`: in a literal run, `n0` and `n1` read.
    Gt01,
    /// `state_gt_012`: in a literal run, `n0`, `n1` and `n2` read.
    Gt012,
    /// `state_lt_01`: in a repeated run, `n0` and `n1` read.
    Lt01,
    /// After the input: flush what is held (only on the last call).
    End,
    /// `state_eod_unmarked`: the end marker is still to be written.
    EodUnmarked,
}

/// `s_RLE_process`: PLRM run-length coding (a length byte, then 1 to 128
/// literal bytes, or one byte repeated 2 to 128 times), with records of
/// `record_size` bytes never sharing a run, and the end marker 128 always
/// written (gs takes `EndOfData` and does not use it).
pub(crate) struct RunLengthState {
    record_size: u64,
    record_left: u64,
    n0: u8,
    n1: u8,
    n2: u8,
    at: RleAt,
    run_len: i32,
    literals: [u8; 128],
}

impl RunLengthState {
    /// A record size of 0 means none: gs's `max_uint`.
    pub(crate) fn new(record_size: u64) -> Self {
        let record_size = if record_size == 0 {
            u64::from(u32::MAX)
        } else {
            record_size
        };
        RunLengthState {
            record_size,
            record_left: record_size,
            n0: 0,
            n1: 0,
            n2: 0,
            at: RleAt::Top,
            run_len: 0,
            literals: [0; 128],
        }
    }

    fn process(&mut self, input: &[u8], out: &mut Vec<u8>, room: usize, last: bool) -> Step {
        let plimit = input.len() as u64;
        let mut p: u64 = 0;
        let start = out.len();
        let room = room.min(UNLIMITED) as i64;
        let left = |out: &Vec<u8>| room - (out.len() - start) as i64;
        let mut rlimit = self.record_left;
        let mut run_len = self.run_len;
        let (mut n0, mut n1, mut n2) = (self.n0, self.n1, self.n2);
        let mut at = self.at;
        let rs = self.record_size;
        // Each arm is one of gs's labels; `RleAt::Top` is the loop head.
        let full = loop {
            match at {
                RleAt::Top => {
                    if p == plimit {
                        at = RleAt::End;
                        continue;
                    }
                    let b = input[p as usize];
                    p += 1;
                    if run_len == 0 {
                        n0 = b;
                        at = RleAt::Eq0;
                    } else if run_len > 0 {
                        n1 = b;
                        at = RleAt::Gt01;
                    } else {
                        n1 = b;
                        if n0 == n1 {
                            run_len -= 1;
                        }
                        at = RleAt::Lt01;
                    }
                }
                RleAt::Eq0 => {
                    if p == rlimit || (p == plimit && last) {
                        if left(out) < 2 {
                            break true;
                        }
                        out.extend_from_slice(&[0, n0]);
                        rlimit = p + rs;
                        at = RleAt::Top;
                        continue;
                    }
                    if p == plimit {
                        break false;
                    }
                    n1 = input[p as usize];
                    p += 1;
                    at = RleAt::Eq01;
                }
                RleAt::Eq01 => {
                    if p == rlimit || (p == plimit && last) {
                        if left(out) < 3 - i64::from(n0 == n1) {
                            break true;
                        }
                        if n0 == n1 {
                            out.extend_from_slice(&[0xff, n0]);
                        } else {
                            out.extend_from_slice(&[1, n0, n1]);
                        }
                        run_len = 0;
                        rlimit = p + rs;
                        at = RleAt::Top;
                        continue;
                    }
                    if n0 == n1 {
                        run_len = -2;
                    } else {
                        run_len = 1;
                        self.literals[0] = n0;
                        n0 = n1;
                    }
                    at = RleAt::Top;
                    if p == plimit {
                        break false;
                    }
                }
                RleAt::Gt01 => {
                    if p == rlimit || run_len == 126 || (n0 == n1 && p == plimit && last) {
                        if left(out) < i64::from(run_len) + 3 {
                            break true;
                        }
                        out.push((run_len + 1) as u8);
                        out.extend_from_slice(&self.literals[..run_len as usize]);
                        out.extend_from_slice(&[n0, n1]);
                        run_len = 0;
                        if p == rlimit {
                            rlimit = p + rs;
                        }
                        at = RleAt::Top;
                        continue;
                    }
                    if n0 == n1 {
                        if p == plimit {
                            break false;
                        }
                        n2 = input[p as usize];
                        p += 1;
                        at = RleAt::Gt012;
                    } else {
                        self.literals[run_len as usize] = n0;
                        run_len += 1;
                        n0 = n1;
                        at = RleAt::Top;
                    }
                }
                RleAt::Gt012 => {
                    if p == rlimit || run_len == 125 {
                        if left(out) < i64::from(run_len) + 4 {
                            break true;
                        }
                        out.push((run_len + 2) as u8);
                        out.extend_from_slice(&self.literals[..run_len as usize]);
                        out.extend_from_slice(&[n0, n1, n2]);
                        run_len = 0;
                        if p == rlimit {
                            rlimit = p + rs;
                        }
                        at = RleAt::Top;
                        continue;
                    }
                    if n0 != n2 {
                        self.literals[run_len as usize] = n0;
                        self.literals[run_len as usize + 1] = n1;
                        run_len += 2;
                        n0 = n2;
                    } else {
                        if left(out) < i64::from(run_len) + 1 {
                            break true;
                        }
                        out.push((run_len - 1) as u8);
                        out.extend_from_slice(&self.literals[..run_len as usize]);
                        run_len = -3;
                    }
                    at = RleAt::Top;
                }
                RleAt::Lt01 => {
                    if n0 != n1 || p == rlimit || run_len == -128 {
                        if left(out) < 2 {
                            break true;
                        }
                        out.extend_from_slice(&[(257 + run_len) as u8, n0]);
                        run_len = 0;
                        if p == rlimit {
                            rlimit = p + rs;
                        }
                        if n0 != n1 {
                            n0 = n1;
                            at = RleAt::Eq0;
                            continue;
                        }
                    }
                    at = RleAt::Top;
                }
                RleAt::End => {
                    if !last {
                        at = RleAt::Top;
                        break false;
                    }
                    // gs resumes a call that ran out of room here at
                    // `state_0`, which comes straight back to this flush.
                    if run_len == 0 {
                        if left(out) < 1 {
                            at = RleAt::Top;
                            break true;
                        }
                    } else if run_len > 0 {
                        if left(out) < i64::from(run_len) + 2 {
                            at = RleAt::Top;
                            break true;
                        }
                        out.push(run_len as u8);
                        out.extend_from_slice(&self.literals[..run_len as usize]);
                        out.push(n0);
                    } else {
                        if left(out) < 3 {
                            at = RleAt::Top;
                            break true;
                        }
                        out.extend_from_slice(&[(257 + run_len) as u8, n0]);
                    }
                    at = RleAt::EodUnmarked;
                }
                RleAt::EodUnmarked => {
                    if left(out) < 1 {
                        break true;
                    }
                    out.push(128);
                    run_len = 0;
                    at = RleAt::Top;
                    break false;
                }
            }
        };
        self.run_len = run_len;
        self.n0 = n0;
        self.n1 = n1;
        self.n2 = n2;
        self.at = at;
        self.record_left = rlimit - p;
        Step {
            consumed: p as usize,
            full,
        }
    }
}

// ---------------------------------------------------------------- LZW

const LZW_RESET: u16 = 256;
const LZW_EOD: u16 = 257;
const LZW_FIRST: u16 = 258;
/// gs's `encode_max`: the most codes, after which the table is reset.
const LZW_MAX: u16 = 4095;
const LZW_HASH: usize = LZW_MAX as usize + LZW_MAX as usize / 4;

fn lzw_hash(code: u16, c: u8) -> usize {
    (usize::from(code) * 59 + usize::from(c) * ((LZW_HASH / 256) | 1)) % LZW_HASH
}

/// `s_LZWE_process`: LZW with 9- to 12-bit codes, most significant bit
/// first, a reset code first and whenever the table fills, and the code
/// width growing one code early unless `EarlyChange` is 0. The table and its
/// hash are gs's, so a lookup walks the same slots.
pub(crate) struct LzwEncodeState {
    early_change: u16,
    first: bool,
    bits: u32,
    bits_left: i32,
    next_code: u16,
    code_size: u32,
    prev_code: u16,
    datum: [u8; LZW_MAX as usize],
    prefix: [u16; LZW_MAX as usize],
    hashed: [u16; LZW_HASH],
}

impl LzwEncodeState {
    pub(crate) fn new(early_change: bool) -> Box<Self> {
        let mut st = Box::new(LzwEncodeState {
            early_change: u16::from(early_change),
            first: true,
            bits: 0,
            bits_left: 8,
            next_code: LZW_FIRST,
            code_size: 9,
            prev_code: LZW_EOD,
            datum: [0; LZW_MAX as usize],
            prefix: [0; LZW_MAX as usize],
            hashed: [LZW_EOD; LZW_HASH],
        });
        st.reset();
        st
    }

    fn reset(&mut self) {
        self.next_code = LZW_FIRST;
        self.code_size = 9;
        self.prev_code = LZW_EOD;
        self.hashed.fill(LZW_EOD);
        for c in 0..=255u8 {
            let mut t = lzw_hash(LZW_EOD, c);
            while self.hashed[t] != LZW_EOD {
                t += 1;
                if t == LZW_HASH {
                    t = 0;
                }
            }
            self.hashed[t] = u16::from(c);
            self.datum[usize::from(c)] = c;
            self.prefix[usize::from(c)] = LZW_EOD;
        }
        // No lookup ever matches the end code's slot.
        self.prefix[usize::from(LZW_EOD)] = LZW_RESET;
    }

    fn limit_code(&self) -> u16 {
        ((1u16 << self.code_size) - self.early_change).min(LZW_MAX)
    }

    fn put_code(&mut self, out: &mut Vec<u8>, code: u16) {
        let size = self.code_size as i32;
        let cb =
            (self.bits << self.bits_left).wrapping_add(u32::from(code) >> (size - self.bits_left));
        out.push(cb as u8);
        self.bits_left += 8 - size;
        if self.bits_left <= 0 {
            out.push((u32::from(code) >> -self.bits_left) as u8);
            self.bits_left += 8;
        }
        self.bits = u32::from(code);
    }

    fn process(&mut self, input: &[u8], out: &mut Vec<u8>, room: usize, last: bool) -> Step {
        let start = out.len();
        let room = room.min(UNLIMITED) as i64;
        let left = |out: &Vec<u8>| room - (out.len() - start) as i64;
        let mut code = self.prev_code;
        let mut limit = self.limit_code();
        let mut full = false;
        let mut p = 0;
        if self.first {
            if left(out) < 2 {
                return Step {
                    consumed: 0,
                    full: true,
                };
            }
            self.put_code(out, LZW_RESET);
            self.first = false;
        }
        'input: while p < input.len() {
            let c = input[p];
            let mut t = lzw_hash(code, c);
            loop {
                let slot = self.hashed[t];
                if self.prefix[usize::from(slot)] == code && self.datum[usize::from(slot)] == c {
                    code = slot;
                    p += 1;
                    break;
                } else if slot != LZW_EOD {
                    t += 1;
                    if t == LZW_HASH {
                        t = 0;
                    }
                } else {
                    // The end of a recognized sequence.
                    if left(out) <= 4 {
                        full = true;
                        break 'input;
                    }
                    self.put_code(out, code);
                    if self.next_code == limit {
                        if self.next_code == LZW_MAX {
                            self.put_code(out, LZW_RESET);
                            self.reset();
                            limit = self.limit_code();
                            code = LZW_EOD;
                            break;
                        }
                        self.code_size += 1;
                        limit = self.limit_code();
                    }
                    self.hashed[t] = self.next_code;
                    let n = usize::from(self.next_code);
                    self.next_code += 1;
                    self.datum[n] = c;
                    self.prefix[n] = code;
                    code = LZW_EOD;
                    break;
                }
            }
        }
        if last && !full {
            if left(out) < 4 {
                full = true;
            } else {
                if code != LZW_EOD {
                    self.put_code(out, code);
                    if self.next_code == limit && self.next_code != LZW_MAX {
                        self.code_size += 1;
                    }
                }
                self.put_code(out, LZW_EOD);
                if self.bits_left < 8 {
                    out.push((self.bits << self.bits_left) as u8);
                }
            }
        }
        self.prev_code = code;
        Step { consumed: p, full }
    }
}

// ---------------------------------------------------------------- the filter

/// The state of an encode filter file: the encoder, its input buffer, and
/// whether `CloseTarget` was given.
///
/// The buffer is gs's: `buf[..start]` are bytes the encoder took that are
/// still in place, `buf[start..]` the bytes it has not taken. gs moves the
/// untaken bytes to the front (`stream_compact`) only at set points: after a
/// filter written to directly has run, and before a filter that is the
/// target of another runs. In between, the room a writer sees is what is
/// left at the end, which decides where the writer's encoder breaks off and
/// so what the target takes when it next runs.
pub(crate) struct EncodeFilter {
    pub enc: Encoder,
    buf: Vec<u8>,
    start: usize,
    /// The buffer's size: [`FILTER_BUFFER`], or less for the buffer gs puts
    /// between an encoder and a target whose buffer is too small for it.
    cap: usize,
    /// That buffer (gs's `is_temp`): closed with the filter above it.
    pub temp: bool,
    pub close_target: bool,
    /// The encoder wrote its end marker (gs's EOFC): nothing more is taken.
    pub ended: bool,
}

impl EncodeFilter {
    pub(crate) fn new(enc: Encoder, close_target: bool) -> Self {
        EncodeFilter {
            enc,
            buf: Vec::new(),
            start: 0,
            cap: FILTER_BUFFER,
            temp: false,
            close_target,
            ended: false,
        }
    }

    /// The buffer gs's `filter_ensure_buf` puts between an encoder needing
    /// `min_out` bytes of room and a file whose buffer is smaller (`%stdout`
    /// under `RunLengthEncode`): a `NullEncode` of `min_out` + 2 bytes.
    pub(crate) fn between(min_out: usize, close_target: bool) -> Self {
        EncodeFilter {
            cap: min_out + 2,
            temp: true,
            ..EncodeFilter::new(Encoder::Null, close_target)
        }
    }

    /// Room left at the end of the buffer.
    pub(crate) fn room(&self) -> usize {
        self.cap - self.buf.len()
    }

    /// Append `bytes` (at most [`Self::room`]).
    pub(crate) fn push(&mut self, bytes: &[u8]) {
        debug_assert!(bytes.len() <= self.room());
        self.buf.extend_from_slice(bytes);
    }

    /// The buffer is full and its encoder took none of it: nothing above
    /// can be written until the data ends.
    pub(crate) fn stuck(&self) -> bool {
        self.room() == 0 && self.start == 0 && !self.ended
    }

    /// Move the untaken bytes to the front of the buffer.
    pub(crate) fn compact(&mut self) {
        self.buf.drain(..self.start);
        self.start = 0;
    }

    /// Drop the buffer (the filter is closed).
    pub(crate) fn clear(&mut self) {
        self.buf = Vec::new();
        self.start = 0;
    }

    /// Run the encoder once over the untaken bytes, writing at most `room`
    /// bytes to `out`. Returns whether it stopped for want of room, and how
    /// many bytes it took.
    pub(crate) fn run(
        &mut self,
        out: &mut Vec<u8>,
        room: usize,
        last: bool,
        budget: Option<&DecodeBudget>,
    ) -> Result<(bool, usize), PsError> {
        let step = self
            .enc
            .process(&self.buf[self.start..], out, room, last, budget)?;
        self.start += step.consumed;
        if last && !step.full {
            self.ended = true;
        }
        Ok((step.full, step.consumed))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn encode(mut enc: Encoder, data: &[u8]) -> Vec<u8> {
        let mut out = Vec::new();
        let step = enc.process(data, &mut out, usize::MAX, true, None).unwrap();
        assert!(!step.full);
        out
    }

    #[test]
    fn ascii_hex_breaks_lines_like_ghostscript() {
        assert_eq!(
            encode(Encoder::AsciiHex(AsciiHexState::default()), b"ab"),
            b"6162>"
        );
        let out = encode(Encoder::AsciiHex(AsciiHexState::default()), &[0u8; 32]);
        assert_eq!(out.len(), 65, "no newline after the last byte");
        let out = encode(Encoder::AsciiHex(AsciiHexState::default()), &[0u8; 33]);
        assert_eq!(out[64], b'\n');
    }

    #[test]
    fn ascii85_encodes_groups_and_the_tail() {
        let a85 = || Encoder::Ascii85(Ascii85State::default());
        assert_eq!(encode(a85(), b"hi"), b"BP@~>");
        assert_eq!(encode(a85(), &[0; 4]), b"z~>");
        assert_eq!(encode(a85(), b""), b"~>");
        assert_eq!(encode(a85(), b"hello world"), b"BOu!rD]j7BEbo7~>");
    }

    #[test]
    fn run_length_matches_the_plrm_form() {
        let rl = || Encoder::RunLength(Box::new(RunLengthState::new(0)));
        assert_eq!(encode(rl(), b"aaab"), [0xfe, b'a', 0, b'b', 128]);
        assert_eq!(encode(rl(), b""), [128]);
        let rec = Encoder::RunLength(Box::new(RunLengthState::new(3)));
        assert_eq!(encode(rec, b"aaaaaa"), [0xfe, b'a', 0xfe, b'a', 128]);
    }

    #[test]
    fn lzw_starts_with_a_reset_and_ends_with_eod() {
        let out = encode(Encoder::Lzw(LzwEncodeState::new(true)), b"aaaaaaaaaa");
        assert_eq!(out, [0x80, 0x18, 0x60, 0x50, 0x38, 0x24, 0x04]);
    }
}
