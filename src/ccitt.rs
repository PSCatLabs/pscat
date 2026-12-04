//! `CCITTFaxDecode` (ITU-T T.4 one- and two-dimensional coding, T.6 Group 4),
//! as Ghostscript 10.07.1 runs it (#1277, `notes/1277-ccittfaxdecode.md`).
//!
//! The decoder is a streaming one: each pull decodes one row
//! and hands it over packed, most significant bit first, rows padded to a
//! byte. The memory it holds is two lists of changing elements, each at most
//! `Columns + 2` entries, which the caller has already put to the memory cap.
//!
//! Colour: with `BlackIs1` false (the default) a black pixel is a 0 bit and
//! a white pixel a 1 bit, the padding bits at the end of a row are 1s; with
//! `BlackIs1` true they are the other way about.

use crate::error::PsError;
use crate::file::FileHandle;
use crate::limits::DecodeBudget;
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
///
/// The bit reader takes one bit at a time and fetches a byte from the source
/// only when it has used the last one, so the source is left just after the
/// byte that holds the last bit of the data: an end-of-block marker is taken
/// whole and nothing after it is read (as gs does, measured with a file
/// source and the bytes after the data read back).
pub struct FaxState {
    p: FaxParams,
    /// The byte being used and how many of its bits are left.
    byte: u8,
    left: u32,
    /// Bits read ahead while telling an EOL from the start of a code, kept
    /// for the code (most significant first, at most 11).
    pre: u32,
    pre_len: u32,
    src_end: bool,
    /// Source bytes read and not yet charged to the limits.
    fetched: u32,
    /// Changing elements of the reference line, then of the line being
    /// decoded: element `j` ends run `j`, and run 0 is white.
    reference: Vec<u32>,
    cur: Vec<u32>,
    row: usize,
    done: bool,
    /// Mixed mode: 2D rows still to come before the next 1D one.
    k_left: i32,
    /// The first pull has put the line buffers to the memory cap.
    sized: bool,
    /// A source that is a procedure can run dry in the middle of a row
    /// (#1697). The row is then decoded again from its start once the
    /// procedure has run: `taken` is every byte the row has taken from the
    /// source (kept only for such a source) and `at` how many of them this
    /// attempt has used, so a failed attempt is started over with `at` at 0
    /// and reads `taken` before the source again.
    recording: bool,
    taken: Vec<u8>,
    at: usize,
}

/// The bit reader and row state a pull may change before it knows it has a
/// whole row (what a source that ran dry gives back).
#[derive(Clone, Copy)]
struct Snapshot {
    byte: u8,
    left: u32,
    pre: u32,
    pre_len: u32,
    src_end: bool,
    k_left: i32,
}

/// What a pull reads: the source and the limits.
struct Cx<'a> {
    source: &'a FileHandle,
    budget: Option<&'a DecodeBudget>,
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

pub(crate) const WHITE_TERM: [(&str, u16); 64] = [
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

pub(crate) const WHITE_MAKEUP: [(&str, u16); 27] = [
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

pub(crate) const BLACK_TERM: [(&str, u16); 64] = [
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

pub(crate) const BLACK_MAKEUP: [(&str, u16); 27] = [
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
pub(crate) const EXT_MAKEUP: [(&str, u16); 13] = [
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

/// Source bytes between two looks at the limits.
const CHARGE_EVERY: u32 = 4096;

enum RowStart {
    End,
    Bad,
    OneD,
    TwoD,
}

/// What reading the zeros at the start of a row found.
enum Scan {
    /// An EOL (11 zeros or more and a one), taken.
    Eol,
    /// The start of a code, in `pre`.
    Code,
    /// The data ends.
    End,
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

impl FaxState {
    /// A decoder for `p`. The caller has put [`FaxParams::heap_bytes`] to
    /// the memory cap.
    pub fn new(p: FaxParams) -> Self {
        FaxState {
            p,
            byte: 0,
            left: 0,
            pre: 0,
            pre_len: 0,
            src_end: false,
            fetched: 0,
            reference: Vec::new(),
            cur: Vec::new(),
            row: 0,
            done: false,
            k_left: 0,
            sized: false,
            recording: false,
            taken: Vec::new(),
            at: 0,
        }
    }

    /// The next bit, or `None` at the end of the data.
    #[inline]
    fn bit(&mut self, c: &Cx) -> Result<Option<u32>, PsError> {
        if self.pre_len > 0 {
            self.pre_len -= 1;
            return Ok(Some((self.pre >> self.pre_len) & 1));
        }
        if self.left == 0 && !self.fetch(c)? {
            return Ok(None);
        }
        self.left -= 1;
        Ok(Some(u32::from(self.byte >> self.left) & 1))
    }

    /// Take the next byte of the source into the bit reader.
    fn fetch(&mut self, c: &Cx) -> Result<bool, PsError> {
        if self.src_end {
            return Ok(false);
        }
        let next = if self.at < self.taken.len() {
            self.at += 1;
            Some(self.taken[self.at - 1])
        } else {
            let b = c.source.borrow_mut().read_byte()?;
            if let Some(b) = b
                && self.recording
            {
                if self.taken.len() == self.taken.capacity()
                    && let Some(budget) = c.budget
                {
                    // The row's bytes grow without end for a run of zero
                    // bits: asked of the cap before the buffer doubles.
                    budget.check_alloc(self.taken.capacity().max(4096))?;
                }
                self.taken.push(b);
                self.at += 1;
            }
            b
        };
        match next {
            Some(b) => {
                self.byte = b;
                self.left = 8;
                // The source below charges what it decodes, but a raw
                // string or file that is all fill costs nothing there.
                self.fetched += 1;
                if self.fetched >= CHARGE_EVERY {
                    self.fetched = 0;
                    if let Some(b) = c.budget {
                        b.charge(CHARGE_EVERY as usize)?;
                    }
                }
                Ok(true)
            }
            None => {
                self.src_end = true;
                Ok(false)
            }
        }
    }

    /// Whether at least `n` more bits are left in the data (the source is
    /// asked how many bytes it has, without taking any).
    fn bits_left_at_least(&self, c: &Cx, n: u32) -> Result<bool, PsError> {
        let have = self.pre_len + self.left;
        if have >= n {
            return Ok(true);
        }
        let bytes = ((n - have) as usize).div_ceil(8);
        // The bytes a failed attempt took come first (#1697).
        let rest = bytes.saturating_sub(self.taken.len() - self.at);
        if rest == 0 {
            return Ok(true);
        }
        Ok(c.source.borrow_mut().bytes_ahead(rest)? >= rest)
    }

    /// Read zeros up to a one, at the start of a row.
    fn scan_eol(&mut self, c: &Cx) -> Result<Scan, PsError> {
        let mut zeros = 0u32;
        loop {
            match self.bit(c)? {
                // Zeros to the end of the data are padding, however many.
                None => return Ok(Scan::End),
                Some(0) => zeros = zeros.saturating_add(1),
                Some(_) if zeros >= 11 => return Ok(Scan::Eol),
                Some(_) => {
                    self.pre = 1;
                    self.pre_len = zeros + 1;
                    return Ok(Scan::Code);
                }
            }
        }
    }

    /// A code position inside a row meets zeros no code starts with (`zeros`
    /// of them read). When the data ends within twelve bits of where they
    /// began the row so far is dropped with the data; anything else, an EOL
    /// or an EOFB inside a row included, is bad data.
    fn zeros_in_row(&mut self, c: &Cx, zeros: u32) -> Result<RowErr, PsError> {
        let mut seen = zeros;
        loop {
            match self.bit(c)? {
                None => return Ok(if seen >= 12 { RowErr::Bad } else { RowErr::Eof }),
                Some(0) => seen = seen.saturating_add(1),
                Some(_) => {
                    seen += 1;
                    while seen < 12 {
                        if self.bit(c)?.is_none() {
                            return Ok(RowErr::Eof);
                        }
                        seen += 1;
                    }
                    return Ok(RowErr::Bad);
                }
            }
        }
    }

    /// One run-length code of `white` or black, make-up codes summed with
    /// their terminating code.
    fn run(&mut self, c: &Cx, white: bool) -> Result<usize, RowErr> {
        let t = tables();
        let table = if white { &t.white } else { &t.black };
        let mut total = 0usize;
        loop {
            let mut v = 0u32;
            let mut len = 0u32;
            let e = loop {
                let Some(b) = self.bit(c)? else {
                    return Err(RowErr::Eof);
                };
                v = (v << 1) | b;
                len += 1;
                if len == 8 && v == 0 {
                    return Err(self.zeros_in_row(c, 8)?);
                }
                let e = table[(v << (PEEK - len)) as usize];
                if u32::from(e.len) == len && e.run != NO_CODE {
                    break e;
                }
                if len == PEEK {
                    return Err(RowErr::Bad);
                }
            };
            // gs looks a black code over 7 bits up in a table of 12 bits
            // (13 when it starts with six zeros) and takes fewer left in the
            // data than that for the end of it: a row whose last black code
            // is within a few bits of the end of the data is lost with it.
            if !white && len > 7 {
                let need: u32 = if v >> (len - 6) == 0 { 13 } else { 12 };
                if !self.bits_left_at_least(c, need.saturating_sub(len))? {
                    return Err(RowErr::Eof);
                }
            }
            total += usize::from(e.run);
            if e.run < 64 {
                return Ok(total);
            }
            if total > self.p.columns + 2560 {
                return Err(RowErr::Bad);
            }
        }
    }

    fn mode(&mut self, c: &Cx) -> Result<Mode, RowErr> {
        let mut v = 0u32;
        let mut len = 0u32;
        loop {
            let Some(b) = self.bit(c)? else {
                return Err(RowErr::Eof);
            };
            v = (v << 1) | b;
            len += 1;
            match (len, v) {
                (1, 1) => return Ok(Mode::Vertical(0)),
                (3, 0b011) => return Ok(Mode::Vertical(1)),
                (3, 0b010) => return Ok(Mode::Vertical(-1)),
                (3, 0b001) => return Ok(Mode::Horizontal),
                (4, 0b0001) => return Ok(Mode::Pass),
                (6, 0b000011) => return Ok(Mode::Vertical(2)),
                (6, 0b000010) => return Ok(Mode::Vertical(-2)),
                (7, 0b0000011) => return Ok(Mode::Vertical(3)),
                (7, 0b0000010) => return Ok(Mode::Vertical(-3)),
                (7, 0b0000001) => return Ok(Mode::Extension),
                (7, 0) => return Err(self.zeros_in_row(c, 7)?),
                _ => {}
            }
        }
    }

    /// Decode one row into `cur`. `Ok(true)` for a row, `Ok(false)` when the
    /// data ends (an end-of-block marker, or no more bits) before one starts.
    fn decode_row(&mut self, c: &Cx) -> Result<bool, PsError> {
        if self.p.rows > 0 && !self.p.end_of_block && self.row >= self.p.rows {
            return Ok(false);
        }
        let two_d = match self.row_start(c)? {
            RowStart::End => return Ok(false),
            RowStart::Bad => return self.damaged(),
            RowStart::OneD => false,
            RowStart::TwoD => true,
        };
        let r = if two_d {
            self.decode_2d(c)
        } else {
            self.decode_1d(c)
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

    fn row_start(&mut self, c: &Cx) -> Result<RowStart, PsError> {
        // With rows on byte boundaries, the padding is skipped before
        // anything is looked for, unless EOLs are required: then it is
        // fill, which an EOL takes whatever length it is.
        if self.p.encoded_byte_align && !self.p.end_of_line {
            self.left = 0;
        }
        let mut eols = 0usize;
        let mut tag = false;
        loop {
            match self.scan_eol(c)? {
                Scan::Eol => {
                    eols += 1;
                    if self.p.k > 0 {
                        match self.bit(c)? {
                            Some(b) => tag = b == 1,
                            None => return Ok(RowStart::End),
                        }
                    }
                    // The end-of-block marker (EOFB, RTC) is complete: read
                    // nothing after it.
                    if eols >= if self.p.k < 0 { 2 } else { 6 } {
                        return Ok(RowStart::End);
                    }
                }
                Scan::Code => break,
                Scan::End => return Ok(RowStart::End),
            }
        }
        if self.p.k >= 0 && eols > 1 {
            return Ok(RowStart::Bad);
        }
        if eols == 0 && self.p.end_of_line {
            return Ok(RowStart::Bad);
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

    fn decode_1d(&mut self, c: &Cx) -> Result<(), RowErr> {
        self.cur.clear();
        let cols = self.p.columns;
        let mut a0 = 0usize;
        let mut codes = 0usize;
        let mut white = true;
        while a0 < cols {
            let run = self.run(c, white)?;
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

    fn decode_2d(&mut self, c: &Cx) -> Result<(), RowErr> {
        self.cur.clear();
        let cols = self.p.columns as i64;
        let mut a0: i64 = -1;
        let mut pi = 0usize;
        let mut codes = 0usize;
        while a0 < cols {
            while pi < self.reference.len() && i64::from(self.reference[pi]) <= a0 {
                pi += 1;
            }
            let white = self.cur.len().is_multiple_of(2);
            let bi = if pi.is_multiple_of(2) == white {
                pi
            } else {
                pi + 1
            };
            let b1 = self.reference.get(bi).map_or(cols, |&v| i64::from(v));
            let b2 = self.reference.get(bi + 1).map_or(cols, |&v| i64::from(v));
            match self.mode(c)? {
                Mode::Pass => a0 = b2,
                Mode::Horizontal => {
                    let r1 = self.run(c, white)? as i64;
                    let r2 = self.run(c, !white)? as i64;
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
                    // A code that lands left of the last change (or of the
                    // row) is bad data: gs decodes it to a row of no
                    // particular meaning, pscat stops (a deviation).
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
    pub(crate) fn pull(
        &mut self,
        source: &FileHandle,
        out: &mut VecDeque<u8>,
        eod: &mut bool,
        budget: Option<&DecodeBudget>,
    ) -> Result<(), PsError> {
        if self.done {
            *eod = true;
            return Ok(());
        }
        let c = Cx { source, budget };
        if !self.sized {
            // The two lines of changes grow to `Columns` entries at most.
            if let Some(b) = budget {
                b.check_alloc(self.p.heap_bytes())?;
            }
            self.sized = true;
        }
        let snap = Snapshot {
            byte: self.byte,
            left: self.left,
            pre: self.pre,
            pre_len: self.pre_len,
            src_end: self.src_end,
            k_left: self.k_left,
        };
        self.recording = source.borrow().starves();
        self.at = 0;
        let row = match self.decode_row(&c) {
            Err(PsError::NeedInput) => {
                // The row starts over: what this attempt took is read again
                // before the rest of what an earlier one left.
                self.byte = snap.byte;
                self.left = snap.left;
                self.pre = snap.pre;
                self.pre_len = snap.pre_len;
                self.src_end = snap.src_end;
                // (`fetched` is not given back: the bytes this attempt took
                // are work done, and counted again when they are replayed.)
                self.k_left = snap.k_left;
                // (`at` starts at 0 again with the next pull.)
                return Err(PsError::NeedInput);
            }
            r => r?,
        };
        // Whatever a failed attempt took and this one did not use stays for
        // the next row.
        self.taken.drain(..self.at);
        self.at = 0;
        if !row {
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
        let paint = |from: usize, to: usize, out: &mut VecDeque<u8>| {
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
        let mut pos = 0usize;
        let mut is_white = true;
        for &p in &self.cur {
            let p = (p as usize).min(cols);
            if !is_white {
                paint(pos, p, out);
            }
            pos = p;
            is_white = !is_white;
        }
        if !is_white {
            paint(pos, cols, out);
        }
    }
}
