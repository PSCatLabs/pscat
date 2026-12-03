//! `CCITTFaxDecode` (ITU-T T.4 one- and two-dimensional coding, T.6 Group 4),
//! as Ghostscript 10.07.1 runs it (#1277, `notes/1277-ccittfaxdecode.md`).
//!
//! The decoder is a streaming one: each [`FaxState::pull`] decodes one row
//! and hands it over packed, most significant bit first, rows padded to a
//! byte. The memory it holds is two lists of changing elements, each at most
//! `Columns + 2` entries, which the caller has already put to the memory cap.
//!
//! Colour: with `BlackIs1` false (the default) a black pixel is a 0 bit and
//! a white pixel a 1 bit, the padding bits at the end of a row are 1s; with
//! `BlackIs1` true they are the other way about.

use crate::error::PsError;
use crate::file::FileHandle;
use std::collections::VecDeque;
use std::sync::OnceLock;

/// The parameters of a `CCITTFaxDecode` filter (PLRM 3.13.6, Table 3.14).
#[derive(Clone, Debug)]
pub struct FaxParams {
    /// `< 0` pure two-dimensional (Group 4), `0` pure one-dimensional,
    /// `> 0` mixed (each row's tag bit says which).
    pub k: i32,
    /// Pixels per row.
    pub columns: usize,
    /// Rows, honoured when there is no end-of-block marker to wait for.
    pub rows: usize,
    /// EOL codes are present (K >= 0).
    pub end_of_line: bool,
    /// Each row starts on a byte boundary in the encoded data.
    pub encoded_byte_align: bool,
    /// The data ends with RTC / EOFB.
    pub end_of_block: bool,
    /// Black pixels are 1 bits in the output.
    pub black_is_1: bool,
}

impl Default for FaxParams {
    fn default() -> Self {
        FaxParams {
            k: 0,
            columns: 1728,
            rows: 0,
            end_of_line: false,
            encoded_byte_align: false,
            end_of_block: true,
            black_is_1: false,
        }
    }
}

impl FaxParams {
    /// What the filter holds for these parameters, in bytes: the packed
    /// output row and the two changing-element lists at their longest.
    pub fn heap_bytes(&self) -> usize {
        self.columns
            .div_ceil(8)
            .saturating_add((self.columns.saturating_add(4)).saturating_mul(8))
    }
}

/// A decode state: the bit reader, the reference line and the row count.
pub struct FaxState {
    p: FaxParams,
    acc: u64,
    nbits: u32,
    /// The source has no more bytes.
    src_end: bool,
    /// Changing elements of the reference line, then of the line being
    /// decoded: element `j` ends run `j`, and run 0 is white.
    reference: Vec<u32>,
    cur: Vec<u32>,
    row: usize,
    done: bool,
    /// Mixed mode: 2D rows still to come before the next 1D one.
    k_left: i32,
}

/// One entry of a Huffman decoding table indexed by the next 13 bits.
#[derive(Clone, Copy, Default)]
struct Entry {
    len: u8,
    /// Run length, or `u16::MAX` for no such code.
    run: u16,
}

const NO_CODE: u16 = u16::MAX;

struct Tables {
    white: Vec<Entry>,
    black: Vec<Entry>,
}

const WHITE_TERM: [(&str, u16); 64] = [
    ("00110101", 0),
    ("000111", 1),
    ("0111", 2),
    ("1000", 3),
    ("1011", 4),
    ("1100", 5),
    ("1110", 6),
    ("1111", 7),
    ("10011", 8),
    ("10100", 9),
    ("00111", 10),
    ("01000", 11),
    ("001000", 12),
    ("000011", 13),
    ("110100", 14),
    ("110101", 15),
    ("101010", 16),
    ("101011", 17),
    ("0100111", 18),
    ("0001100", 19),
    ("0001000", 20),
    ("0010111", 21),
    ("0000011", 22),
    ("0000100", 23),
    ("0101000", 24),
    ("0101011", 25),
    ("0010011", 26),
    ("0100100", 27),
    ("0011000", 28),
    ("00000010", 29),
    ("00000011", 30),
    ("00011010", 31),
    ("00011011", 32),
    ("00010010", 33),
    ("00010011", 34),
    ("00010100", 35),
    ("00010101", 36),
    ("00010110", 37),
    ("00010111", 38),
    ("00101000", 39),
    ("00101001", 40),
    ("00101010", 41),
    ("00101011", 42),
    ("00101100", 43),
    ("00101101", 44),
    ("00000100", 45),
    ("00000101", 46),
    ("00001010", 47),
    ("00001011", 48),
    ("01010010", 49),
    ("01010011", 50),
    ("01010100", 51),
    ("01010101", 52),
    ("00100100", 53),
    ("00100101", 54),
    ("01011000", 55),
    ("01011001", 56),
    ("01011010", 57),
    ("01011011", 58),
    ("01001010", 59),
    ("01001011", 60),
    ("00110010", 61),
    ("00110011", 62),
    ("00110100", 63),
];

const WHITE_MAKEUP: [(&str, u16); 27] = [
    ("11011", 64),
    ("10010", 128),
    ("010111", 192),
    ("0110111", 256),
    ("00110110", 320),
    ("00110111", 384),
    ("01100100", 448),
    ("01100101", 512),
    ("01101000", 576),
    ("01100111", 640),
    ("011001100", 704),
    ("011001101", 768),
    ("011010010", 832),
    ("011010011", 896),
    ("011010100", 960),
    ("011010101", 1024),
    ("011010110", 1088),
    ("011010111", 1152),
    ("011011000", 1216),
    ("011011001", 1280),
    ("011011010", 1344),
    ("011011011", 1408),
    ("010011000", 1472),
    ("010011001", 1536),
    ("010011010", 1600),
    ("011000", 1664),
    ("010011011", 1728),
];

const BLACK_TERM: [(&str, u16); 64] = [
    ("0000110111", 0),
    ("010", 1),
    ("11", 2),
    ("10", 3),
    ("011", 4),
    ("0011", 5),
    ("0010", 6),
    ("00011", 7),
    ("000101", 8),
    ("000100", 9),
    ("0000100", 10),
    ("0000101", 11),
    ("0000111", 12),
    ("00000100", 13),
    ("00000111", 14),
    ("000011000", 15),
    ("0000010111", 16),
    ("0000011000", 17),
    ("0000001000", 18),
    ("00001100111", 19),
    ("00001101000", 20),
    ("00001101100", 21),
    ("00000110111", 22),
    ("00000101000", 23),
    ("00000010111", 24),
    ("00000011000", 25),
    ("000011001010", 26),
    ("000011001011", 27),
    ("000011001100", 28),
    ("000011001101", 29),
    ("000001101000", 30),
    ("000001101001", 31),
    ("000001101010", 32),
    ("000001101011", 33),
    ("000011010010", 34),
    ("000011010011", 35),
    ("000011010100", 36),
    ("000011010101", 37),
    ("000011010110", 38),
    ("000011010111", 39),
    ("000001101100", 40),
    ("000001101101", 41),
    ("000011011010", 42),
    ("000011011011", 43),
    ("000001010100", 44),
    ("000001010101", 45),
    ("000001010110", 46),
    ("000001010111", 47),
    ("000001100100", 48),
    ("000001100101", 49),
    ("000001010010", 50),
    ("000001010011", 51),
    ("000000100100", 52),
    ("000000110111", 53),
    ("000000111000", 54),
    ("000000100111", 55),
    ("000000101000", 56),
    ("000001011000", 57),
    ("000001011001", 58),
    ("000000101011", 59),
    ("000000101100", 60),
    ("000001011010", 61),
    ("000001100110", 62),
    ("000001100111", 63),
];

const BLACK_MAKEUP: [(&str, u16); 27] = [
    ("0000001111", 64),
    ("000011001000", 128),
    ("000011001001", 192),
    ("000001011011", 256),
    ("000000110011", 320),
    ("000000110100", 384),
    ("000000110101", 448),
    ("0000001101100", 512),
    ("0000001101101", 576),
    ("0000001001010", 640),
    ("0000001001011", 704),
    ("0000001001100", 768),
    ("0000001001101", 832),
    ("0000001110010", 896),
    ("0000001110011", 960),
    ("0000001110100", 1024),
    ("0000001110101", 1088),
    ("0000001110110", 1152),
    ("0000001110111", 1216),
    ("0000001010010", 1280),
    ("0000001010011", 1344),
    ("0000001010100", 1408),
    ("0000001010101", 1472),
    ("0000001011010", 1536),
    ("0000001011011", 1600),
    ("0000001100100", 1664),
    ("0000001100101", 1728),
];

/// The make-up codes both colours share, for runs from 1792 to 2560.
const EXT_MAKEUP: [(&str, u16); 13] = [
    ("00000001000", 1792),
    ("00000001100", 1856),
    ("00000001101", 1920),
    ("000000010010", 1984),
    ("000000010011", 2048),
    ("000000010100", 2112),
    ("000000010101", 2176),
    ("000000010110", 2240),
    ("000000010111", 2304),
    ("000000011100", 2368),
    ("000000011101", 2432),
    ("000000011110", 2496),
    ("000000011111", 2560),
];

const PEEK: u32 = 13;

fn build(lists: &[&[(&str, u16)]]) -> Vec<Entry> {
    let mut t = vec![
        Entry {
            len: 0,
            run: NO_CODE
        };
        1 << PEEK
    ];
    for list in lists {
        for (code, run) in list.iter() {
            let len = code.len() as u32;
            let v = u32::from_str_radix(code, 2).expect("a code is binary");
            let lo = (v << (PEEK - len)) as usize;
            let hi = lo + (1usize << (PEEK - len));
            for e in &mut t[lo..hi] {
                debug_assert_eq!(e.run, NO_CODE, "the codes are a prefix code");
                *e = Entry {
                    len: len as u8,
                    run: *run,
                };
            }
        }
    }
    t
}

fn tables() -> &'static Tables {
    static T: OnceLock<Tables> = OnceLock::new();
    T.get_or_init(|| Tables {
        white: build(&[&WHITE_TERM, &WHITE_MAKEUP, &EXT_MAKEUP]),
        black: build(&[&BLACK_TERM, &BLACK_MAKEUP, &EXT_MAKEUP]),
    })
}

/// The 2D mode a code names.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Mode {
    Pass,
    Horizontal,
    Vertical(i32),
    Extension,
}

impl FaxState {
    /// A decoder for `p`. The caller has put [`FaxParams::heap_bytes`] to
    /// the memory cap.
    pub fn new(p: FaxParams) -> Self {
        FaxState {
            p,
            acc: 0,
            nbits: 0,
            src_end: false,
            reference: Vec::new(),
            cur: Vec::new(),
            row: 0,
            done: false,
            k_left: 0,
        }
    }

    /// Make `want` bits available if the source has them; `false` when the
    /// source ends first (the bits that remain are still in `acc`).
    fn fill(&mut self, source: &FileHandle, want: u32) -> Result<bool, PsError> {
        while self.nbits < want {
            if self.src_end {
                return Ok(false);
            }
            match source.borrow_mut().read_byte()? {
                Some(b) => {
                    self.acc = (self.acc << 8) | u64::from(b);
                    self.nbits += 8;
                }
                None => {
                    self.src_end = true;
                    return Ok(false);
                }
            }
        }
        Ok(true)
    }

    /// The next `n` (at most 24) bits without taking them, zero-padded past
    /// the end of the data.
    fn peek(&mut self, source: &FileHandle, n: u32) -> Result<u32, PsError> {
        self.fill(source, n)?;
        let have = self.nbits.min(n);
        let v = if have == 0 {
            0
        } else {
            ((self.acc >> (self.nbits - have)) & ((1u64 << have) - 1)) as u32
        };
        Ok(v << (n - have))
    }

    fn skip(&mut self, n: u32) {
        debug_assert!(n <= self.nbits);
        self.nbits -= n;
        self.acc &= (1u64 << self.nbits) - 1;
    }

    /// Bits the source can still supply, `want` at most.
    fn available(&mut self, source: &FileHandle, want: u32) -> Result<u32, PsError> {
        self.fill(source, want)?;
        Ok(self.nbits.min(want))
    }

    /// One run-length code of `white` or black, make-up codes summed with
    /// their terminating code.
    fn run(&mut self, source: &FileHandle, white: bool) -> Result<usize, RowErr> {
        let t = tables();
        let table = if white { &t.white } else { &t.black };
        let mut total = 0usize;
        loop {
            let bits = self.peek(source, PEEK)? as usize;
            let e = table[bits];
            let avail = self.available(source, PEEK)?;
            if e.run == NO_CODE {
                if bits >> (PEEK - 8) == 0 {
                    return Err(self.zeros_in_row(source)?);
                }
                return Err(if avail < PEEK {
                    RowErr::Eof
                } else {
                    RowErr::Bad
                });
            }
            if u32::from(e.len) > avail {
                return Err(RowErr::Eof);
            }
            // gs looks a black code over 7 bits up in a table of 12 bits
            // (13 when it starts with six zeros) and takes fewer left in
            // the data for the end of it: a row whose last black code is
            // within a few bits of the end of the data is lost with it.
            if !white && e.len > 7 && avail < if bits >> (PEEK - 6) == 0 { 13 } else { 12 } {
                return Err(RowErr::Eof);
            }
            self.skip(u32::from(e.len));
            total += usize::from(e.run);
            if e.run < 64 {
                return Ok(total);
            }
            if total > self.p.columns + 2560 {
                return Err(RowErr::Bad);
            }
        }
    }

    fn mode(&mut self, source: &FileHandle) -> Result<Mode, RowErr> {
        let bits = self.peek(source, 7)?;
        let avail = self.available(source, 7)?;
        let (len, m) = if bits >> 6 == 1 {
            (1, Mode::Vertical(0))
        } else if bits >> 4 == 0b011 {
            (3, Mode::Vertical(1))
        } else if bits >> 4 == 0b010 {
            (3, Mode::Vertical(-1))
        } else if bits >> 4 == 0b001 {
            (3, Mode::Horizontal)
        } else if bits >> 3 == 0b0001 {
            (4, Mode::Pass)
        } else if bits >> 1 == 0b000011 {
            (6, Mode::Vertical(2))
        } else if bits >> 1 == 0b000010 {
            (6, Mode::Vertical(-2))
        } else if bits == 0b0000011 {
            (7, Mode::Vertical(3))
        } else if bits == 0b0000010 {
            (7, Mode::Vertical(-3))
        } else if bits == 0b0000001 {
            (7, Mode::Extension)
        } else if bits == 0 {
            return Err(self.zeros_in_row(source)?);
        } else {
            return Err(if avail < 7 { RowErr::Eof } else { RowErr::Bad });
        };
        if len > avail {
            return Err(RowErr::Eof);
        }
        self.skip(len);
        Ok(m)
    }

    /// A code position inside a row meets a run of zeros no code starts
    /// with. When the data ends in them (or in a few bits that could still
    /// be the start of an EOL) it ends there and the row so far is dropped;
    /// anything else is bad data, EOL and EOFB inside a row included.
    fn zeros_in_row(&mut self, source: &FileHandle) -> Result<RowErr, PsError> {
        Ok(match self.eol_ahead(source)? {
            Eol::End => RowErr::Eof,
            Eol::No if self.available(source, 12)? < 12 => RowErr::Eof,
            Eol::Yes | Eol::No | Eol::Bad => RowErr::Bad,
        })
    }

    /// Decode one row into `cur`. `Ok(true)` for a row, `Ok(false)` when the
    /// data ends (an end-of-block marker, or no more bits) before one starts.
    fn decode_row(&mut self, source: &FileHandle) -> Result<bool, PsError> {
        if self.p.rows > 0 && !self.p.end_of_block && self.row >= self.p.rows {
            return Ok(false);
        }
        let two_d = match self.row_start(source)? {
            RowStart::End => return Ok(false),
            RowStart::Bad => return self.damaged(),
            RowStart::OneD => false,
            RowStart::TwoD => true,
        };
        let r = if two_d {
            self.decode_2d(source)
        } else {
            self.decode_1d(source)
        };
        match r {
            Ok(()) => Ok(true),
            // The data ended inside the row: it is dropped, and so is
            // the rest.
            Err(RowErr::Eof) => Ok(false),
            Err(RowErr::Bad) => self.damaged(),
            Err(RowErr::Ps(e)) => Err(e),
        }
    }

    /// Bad data where a row should be: an `ioerror`, unless more rows than
    /// `Rows` have been decoded already, when gs takes it for the end.
    fn damaged(&self) -> Result<bool, PsError> {
        if self.p.rows > 0 && self.row > self.p.rows {
            Ok(false)
        } else {
            Err(PsError::Io)
        }
    }

    /// Whether the next bits are an EOL (11 zeros and a one; more zeros
    /// before them are fill), and how many bits it takes. Zero fill that
    /// runs to the end of the data is `End`.
    fn eol_ahead(&mut self, source: &FileHandle) -> Result<Eol, PsError> {
        let mut skipped = false;
        loop {
            let avail = self.available(source, 12)?;
            let v = self.peek(source, 12)?;
            if v == 1 && avail == 12 {
                return Ok(Eol::Yes);
            }
            if v != 0 {
                return Ok(Eol::No);
            }
            if avail < 12 {
                // Only zeros are left: fewer than 12 are the padding of the
                // last byte or two, 12 or more a fill that never ends in the
                // 1 of an EOL.
                return Ok(if skipped { Eol::Bad } else { Eol::End });
            }
            // 12 zeros at least: fill. Drop one bit and look again.
            self.skip(1);
            skipped = true;
        }
    }

    fn row_start(&mut self, source: &FileHandle) -> Result<RowStart, PsError> {
        // With rows on byte boundaries, the padding is skipped before
        // anything is looked for, unless EOLs are required: then it is
        // fill, which an EOL takes whatever length it is.
        if self.p.encoded_byte_align && !self.p.end_of_line {
            let drop = self.nbits % 8;
            self.skip(drop);
        }
        let mut eols = 0usize;
        let mut tag = false;
        loop {
            match self.eol_ahead(source)? {
                Eol::Yes => {
                    self.skip(12);
                    eols += 1;
                    if self.p.k > 0 {
                        if self.available(source, 1)? == 0 {
                            return Ok(RowStart::End);
                        }
                        tag = self.peek(source, 1)? == 1;
                        self.skip(1);
                    }
                }
                Eol::No => break,
                Eol::End => return Ok(RowStart::End),
                Eol::Bad => return Ok(RowStart::Bad),
            }
        }
        if self.p.k < 0 {
            // EOFB is two EOLs.
            if eols >= 2 {
                return Ok(RowStart::End);
            }
        } else if eols >= 6 {
            // RTC.
            return Ok(RowStart::End);
        } else if eols > 1 {
            return Ok(RowStart::Bad);
        }
        if eols == 0 {
            if self.available(source, 1)? == 0 {
                return Ok(RowStart::End);
            }
            if self.p.end_of_line {
                return Ok(RowStart::Bad);
            }
        }
        if self.p.k < 0 {
            return Ok(RowStart::TwoD);
        }
        if self.p.k == 0 {
            return Ok(RowStart::OneD);
        }
        // Mixed: a tag bit after an EOL says which; without one the rows
        // go one 1D to K - 1 2D.
        let one_d = if eols == 1 { tag } else { self.k_left == 0 };
        if one_d {
            self.k_left = self.p.k - 1;
            Ok(RowStart::OneD)
        } else {
            self.k_left = self.k_left.saturating_sub(1);
            Ok(RowStart::TwoD)
        }
    }

    /// Record a change of colour at `at`. Two at one place cancel, as in
    /// gs: a run of no length (a vertical code that lands where the last
    /// change was, a horizontal code with a zero run) leaves no trace in
    /// the line the next row is coded against.
    fn change(&mut self, at: u32) {
        if self.cur.last() == Some(&at) {
            self.cur.pop();
        } else {
            self.cur.push(at);
        }
    }

    fn decode_1d(&mut self, source: &FileHandle) -> Result<(), RowErr> {
        self.cur.clear();
        let cols = self.p.columns;
        let mut a0 = 0usize;
        let mut codes = 0usize;
        let mut white = true;
        while a0 < cols {
            let run = self.run(source, white)?;
            white = !white;
            a0 += run;
            if a0 > cols {
                return Err(RowErr::Bad);
            }
            self.change(a0 as u32);
            codes += 1;
            if codes > 2 * cols + 8 {
                return Err(RowErr::Bad);
            }
        }
        Ok(())
    }

    fn decode_2d(&mut self, source: &FileHandle) -> Result<(), RowErr> {
        self.cur.clear();
        let cols = self.p.columns as i64;
        let mut a0: i64 = -1;
        let mut pi = 0usize;
        let mut codes = 0usize;
        while a0 < cols {
            while pi < self.reference.len() && i64::from(self.reference[pi]) <= a0 {
                pi += 1;
            }
            let white = self.cur.len() % 2 == 0;
            let bi = if (pi % 2 == 0) == white { pi } else { pi + 1 };
            let b1 = self.reference.get(bi).map_or(cols, |&v| i64::from(v));
            let b2 = self.reference.get(bi + 1).map_or(cols, |&v| i64::from(v));
            match self.mode(source)? {
                Mode::Pass => a0 = b2,
                Mode::Horizontal => {
                    let r1 = self.run(source, white)? as i64;
                    let r2 = self.run(source, !white)? as i64;
                    let p1 = a0.max(0) + r1;
                    let p2 = p1 + r2;
                    if p2 > cols {
                        return Err(RowErr::Bad);
                    }
                    self.change(p1 as u32);
                    self.change(p2 as u32);
                    a0 = p2;
                }
                Mode::Vertical(d) => {
                    let a1 = b1 + i64::from(d);
                    if a1 < a0 || a1 < 0 || a1 > cols {
                        return Err(RowErr::Bad);
                    }
                    self.change(a1 as u32);
                    a0 = a1;
                }
                Mode::Extension => return Err(RowErr::Bad),
            }
            codes += 1;
            if codes > 2 * self.p.columns + 8 {
                return Err(RowErr::Bad);
            }
        }
        Ok(())
    }

    /// Decode one row and append it to `out`, or set `eod`.
    pub fn pull(
        &mut self,
        source: &FileHandle,
        out: &mut VecDeque<u8>,
        eod: &mut bool,
    ) -> Result<(), PsError> {
        if self.done {
            *eod = true;
            return Ok(());
        }
        if !self.decode_row(source)? {
            self.done = true;
            *eod = true;
            return Ok(());
        }
        self.render(out);
        self.row += 1;
        std::mem::swap(&mut self.reference, &mut self.cur);
        Ok(())
    }

    /// Append `cur` as one packed row.
    fn render(&self, out: &mut VecDeque<u8>) {
        let cols = self.p.columns;
        let bytes = cols.div_ceil(8);
        let start = out.len();
        let (white, black) = if self.p.black_is_1 {
            (0x00u8, 0xffu8)
        } else {
            (0xffu8, 0x00u8)
        };
        out.resize(start + bytes, white);
        let mut pos = 0usize;
        let mut is_white = true;
        let paint = |from: usize, to: usize, out: &mut VecDeque<u8>| {
            // Black runs only: the row starts all white.
            if from >= to {
                return;
            }
            let mut x = from;
            while x < to {
                let byte = x / 8;
                let bit = x % 8;
                let n = (8 - bit).min(to - x);
                let mask = (0xffu8 >> bit) & (0xffu8 << (8 - bit - n));
                let b = &mut out[start + byte];
                *b = (*b & !mask) | (black & mask);
                x += n;
            }
        };
        for &p in &self.cur {
            let p = p as usize;
            if !is_white {
                paint(pos, p.min(cols), out);
            }
            pos = p;
            is_white = !is_white;
        }
        if !is_white {
            paint(pos, cols, out);
        }
    }
}

enum RowStart {
    End,
    Bad,
    OneD,
    TwoD,
}

enum Eol {
    Yes,
    No,
    End,
    /// Zero fill that runs to the end of the data.
    Bad,
}

/// Why a row could not be decoded.
enum RowErr {
    /// The data ended inside it.
    Eof,
    /// The bits are not a valid row.
    Bad,
    Ps(PsError),
}

impl From<PsError> for RowErr {
    fn from(e: PsError) -> Self {
        RowErr::Ps(e)
    }
}
