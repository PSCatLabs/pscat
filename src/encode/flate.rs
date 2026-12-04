//! `FlateEncode` (#1685): a zlib stream (RFC 1950) around a deflate stream
//! (RFC 1951), as gs 10.07.1's `s_zlibE_process` writes one, but deflated
//! by miniz_oxide (through flate2) rather than by madler's zlib.
//!
//! gs's bytes are the bytes of the zlib it links, so no other deflater
//! matches them, and nobody reads a deflate stream but an inflater. What is
//! kept from gs (`notes/1685-encode-filters.md`, "FlateEncode"):
//!
//! - the zlib header gs writes for each `Effort` (`78 01`, `78 5E`, `78 9C`,
//!   `78 DA`), and the Adler-32 trailer;
//! - nothing is flushed until the data ends: gs always calls `deflate` with
//!   `Z_NO_FLUSH`, so `flushfile` writes nothing new; `closefile` finishes;
//! - the size: miniz's level for each `Effort` ([`miniz_level`]) was chosen
//!   so that the output stays within about 2 % of gs's on the corpus in
//!   `tests/data/flate_dct_cases.txt`.
//!
//! The deflate stream is raw (no header from miniz): the header and the
//! trailer are written here, so they are gs's whatever level miniz runs at.

use flate2::{Compress, Compression, FlushCompress, Status};

use super::Step;
use crate::PsError;

/// What the deflater holds (miniz_oxide 0.9.1's `CompressorOxide`, measured
/// with a counting allocator: 319 326 bytes, and nothing more while it
/// runs), asked of the memory cap before a filter is made.
pub(crate) const FLATE_STATE_BYTES: usize = 320 * 1024;

/// The most one call hands the deflater as room at once, so a large string
/// target does not make `out` reserve all of its room up front.
const ROOM_CHUNK: usize = 64 * 1024;

/// The miniz level for a gs `Effort` (-1, gs's default, is zlib's 6).
///
/// miniz's levels 1 and 2 are a faster, weaker matcher than zlib's
/// `deflate_fast` (up to 20 % longer on rendered rasters), so `Effort` 1 to 3
/// all run at miniz's 3, which stays within 2 % of zlib's 1 to 3. From 4 up
/// miniz's level is zlib's within 2 % on the corpus (9 is within 6 % on
/// sparse data, and level for level better in the aggregate).
fn miniz_level(effort: i32) -> u32 {
    match effort {
        -1 => 6,
        0 => 0,
        1..=3 => 3,
        e => e as u32,
    }
}

/// The second byte of gs's zlib header for `Effort` (zlib's `deflate`:
/// `FLEVEL` from the level, then `FCHECK` so the pair is a multiple of 31).
fn header_flags(effort: i32) -> u8 {
    let level = if effort < 0 { 6 } else { effort };
    let flevel: u16 = match level {
        0 | 1 => 0,
        2..=5 => 1,
        6 => 2,
        _ => 3,
    };
    let flg = flevel << 6;
    let check = 31 - ((0x78u16 << 8) | flg) % 31;
    (flg | (check % 31)) as u8
}

/// Adler-32 (RFC 1950), resumed from `a`.
fn adler32(a: u32, data: &[u8]) -> u32 {
    const MOD: u32 = 65521;
    let (mut lo, mut hi) = (a & 0xffff, a >> 16);
    // 5552 is the most bytes before `hi` can pass 2^32 (zlib's `NMAX`).
    for chunk in data.chunks(5552) {
        for &b in chunk {
            lo += u32::from(b);
            hi += lo;
        }
        lo %= MOD;
        hi %= MOD;
    }
    (hi << 16) | lo
}

/// The state of a `FlateEncode` filter.
pub(crate) struct FlateEncodeState {
    z: Compress,
    /// The zlib header still to write (its bytes from `head_at`).
    head: [u8; 2],
    head_at: usize,
    adler: u32,
    /// The deflate stream ended; then the trailer, from `tail_at`.
    finished: bool,
    tail_at: usize,
}

impl FlateEncodeState {
    /// `effort` is gs's `Effort`, -1 to 9, as the operator checked it.
    pub(crate) fn new(effort: i32) -> Box<Self> {
        Box::new(FlateEncodeState {
            z: Compress::new(Compression::new(miniz_level(effort)), false),
            head: [0x78, header_flags(effort)],
            head_at: 0,
            adler: 1,
            finished: false,
            tail_at: 0,
        })
    }

    /// Take what fits of `input`, write at most `room` bytes; `last` ends the
    /// stream. Until then nothing is flushed, as in gs.
    pub(crate) fn process(
        &mut self,
        input: &[u8],
        out: &mut Vec<u8>,
        room: usize,
        last: bool,
    ) -> Result<Step, PsError> {
        let mut room = room;
        let mut consumed = 0;
        while self.head_at < 2 {
            if room == 0 {
                return Ok(Step {
                    consumed,
                    full: true,
                });
            }
            out.push(self.head[self.head_at]);
            self.head_at += 1;
            room -= 1;
        }
        let flush = if last {
            FlushCompress::Finish
        } else {
            FlushCompress::None
        };
        while !self.finished {
            let chunk = room.min(ROOM_CHUNK);
            if chunk == 0 {
                return Ok(Step {
                    consumed,
                    full: true,
                });
            }
            let at = out.len();
            out.resize(at + chunk, 0);
            let (in0, out0) = (self.z.total_in(), self.z.total_out());
            let status = self.z.compress(&input[consumed..], &mut out[at..], flush);
            let took = (self.z.total_in() - in0) as usize;
            let wrote = (self.z.total_out() - out0) as usize;
            out.truncate(at + wrote);
            self.adler = adler32(self.adler, &input[consumed..consumed + took]);
            consumed += took;
            room -= wrote;
            match status {
                Ok(Status::StreamEnd) => self.finished = true,
                // Room ran out: there may be more held back to write.
                _ if wrote == chunk => {}
                // The deflater took everything and has written what it will
                // without a flush.
                Ok(_) if !last && consumed == input.len() => {
                    return Ok(Step {
                        consumed,
                        full: false,
                    });
                }
                // Nothing moved with room to spare: the deflater is stuck,
                // and asking again would loop.
                _ if took == 0 && wrote == 0 => return Err(PsError::Io),
                _ => {}
            }
        }
        let tail = self.adler.to_be_bytes();
        while self.tail_at < 4 {
            if room == 0 {
                return Ok(Step {
                    consumed,
                    full: true,
                });
            }
            out.push(tail[self.tail_at]);
            self.tail_at += 1;
            room -= 1;
        }
        Ok(Step {
            consumed,
            full: false,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn encode(effort: i32, data: &[u8], piece: usize, room: usize) -> Vec<u8> {
        let mut st = FlateEncodeState::new(effort);
        let mut out = Vec::new();
        let mut at = 0;
        loop {
            let end = (at + piece).min(data.len());
            let last = end == data.len();
            let step = st.process(&data[at..end], &mut out, room, last).unwrap();
            at += step.consumed;
            if last && at == data.len() && !step.full {
                return out;
            }
        }
    }

    fn inflate(data: &[u8]) -> Vec<u8> {
        use std::io::Read;
        let mut v = Vec::new();
        flate2::read::ZlibDecoder::new(data)
            .read_to_end(&mut v)
            .unwrap();
        v
    }

    #[test]
    fn the_header_is_zlibs_for_each_effort() {
        for (effort, flg) in [
            (-1, 0x9c),
            (0, 0x01),
            (1, 0x01),
            (3, 0x5e),
            (6, 0x9c),
            (9, 0xda),
        ] {
            assert_eq!(header_flags(effort), flg, "Effort {effort}");
        }
    }

    #[test]
    fn the_empty_stream_is_zlibs() {
        assert_eq!(
            encode(-1, b"", 1, 1000),
            [0x78, 0x9c, 0x03, 0x00, 0x00, 0x00, 0x00, 0x01]
        );
    }

    #[test]
    fn any_room_and_any_pieces_inflate_back() {
        let data: Vec<u8> = (0..70000u32)
            .map(|i| {
                (i.wrapping_mul(2_654_435_761) >> 13) as u8 & if i % 3 == 0 { 0xff } else { 7 }
            })
            .collect();
        for effort in [-1, 0, 1, 9] {
            let whole = encode(effort, &data, data.len(), usize::MAX / 4);
            assert_eq!(inflate(&whole), data, "Effort {effort}");
            for (piece, room) in [(7, 1), (2048, 128), (1, 3)] {
                let got = encode(effort, &data, piece, room);
                assert_eq!(got, whole, "Effort {effort} piece {piece} room {room}");
            }
        }
    }

    #[test]
    fn adler32_matches_the_rfc_example() {
        assert_eq!(adler32(1, b"Wikipedia"), 0x11e6_0398);
    }
}
