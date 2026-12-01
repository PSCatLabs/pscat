//! The DOS EPS binary header (Adobe's "EPS Interchange" form, #1572).
//!
//! A file saved by Photoshop, Illustrator and many Windows programs can start
//! with a 30-byte binary header instead of `%!PS-Adobe`. The header holds
//! little-endian offsets and lengths of up to three sections: the PostScript
//! program, a Windows Metafile preview and a TIFF preview. Only the PostScript
//! section is a program; the rest is for programs that cannot run PostScript
//! (Ghostscript runs the PostScript section alone, and so do we).
//!
//! ```text
//! bytes  0..4   C5 D0 D3 C6   magic
//!        4..8   PostScript section offset   (u32, little-endian)
//!        8..12  PostScript section length   (u32)
//!       12..16  WMF offset     16..20  WMF length
//!       20..24  TIFF offset    24..28  TIFF length
//!       28..30  checksum (0xFFFF when unused)
//! ```
//!
//! The header is untrusted input. Its offsets and lengths are checked against
//! the length of the data in hand before anything is sliced, the arithmetic is
//! done in `u64` so a huge `u32` pair cannot wrap, and nothing is allocated
//! from a header field: the only copy is of a range already known to lie inside
//! the input. A header that lies or is cut short is a [`DosEpsError`], not a
//! panic and not a guess at what was meant.
//!
//! Every way a program's bytes enter the interpreter goes through here: the
//! command line (a file, `-` for stdin, an `--interactive` prelude),
//! [`Interp::begin_source`](crate::Interp::begin_source) and so
//! [`run_source`](crate::Interp::run_source) and the Wasm entry points, and the
//! `run` operator. The `file` operator does not: it reads the bytes as they are.

use std::ops::Range;

use thiserror::Error;

/// The first four bytes of a DOS EPS file.
pub const MAGIC: [u8; 4] = [0xC5, 0xD0, 0xD3, 0xC6];

/// The length of the binary header: the PostScript section cannot start inside it.
pub const HEADER_LEN: usize = 30;

/// Why a DOS EPS header cannot be used. `Display` names the problem for a person
/// reading a terminal; the numbers are the file's, so they can be checked against
/// a hex dump.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
#[non_exhaustive]
pub enum DosEpsError {
    /// The data starts with the magic but is shorter than the 30-byte header.
    #[error(
        "DOS EPS header is truncated: the file is {len} bytes and the header needs {HEADER_LEN}"
    )]
    Truncated {
        /// The length of the data.
        len: usize,
    },
    /// The header gives the PostScript section a length of zero.
    #[error("DOS EPS header has an empty PostScript section (length 0)")]
    EmptySection,
    /// The PostScript section starts before the end of the header.
    #[error(
        "DOS EPS header puts the PostScript section at offset {offset}, inside the {HEADER_LEN}-byte header"
    )]
    InsideHeader {
        /// The offset the header gives.
        offset: u32,
    },
    /// The PostScript section runs past the end of the data.
    #[error(
        "DOS EPS header says the PostScript section is {length} bytes at offset {offset}, \
         which ends at {end} but the file is {len} bytes"
    )]
    OutOfBounds {
        /// The offset the header gives.
        offset: u32,
        /// The length the header gives.
        length: u32,
        /// `offset + length`, which can exceed `u32::MAX`.
        end: u64,
        /// The length of the data.
        len: usize,
    },
}

/// Whether `src` starts with the DOS EPS magic. A file this is true of is
/// handled as a DOS EPS file, so a bad header is an error, never PostScript.
pub fn is_dos_eps(src: &[u8]) -> bool {
    src.starts_with(&MAGIC)
}

/// The byte range of the PostScript section: `Ok(None)` when `src` is not a
/// DOS EPS file (run it whole), `Ok(Some(range))` with `range` inside `src`,
/// non-empty and past the header, or the reason the header cannot be used.
pub fn postscript_range(src: &[u8]) -> Result<Option<Range<usize>>, DosEpsError> {
    if !is_dos_eps(src) {
        return Ok(None);
    }
    let len = src.len();
    if len < HEADER_LEN {
        return Err(DosEpsError::Truncated { len });
    }
    let word = |at: usize| u32::from_le_bytes([src[at], src[at + 1], src[at + 2], src[at + 3]]);
    let (offset, length) = (word(4), word(8));
    if length == 0 {
        return Err(DosEpsError::EmptySection);
    }
    if (offset as usize) < HEADER_LEN {
        return Err(DosEpsError::InsideHeader { offset });
    }
    let end = u64::from(offset) + u64::from(length);
    if end > len as u64 {
        return Err(DosEpsError::OutOfBounds {
            offset,
            length,
            end,
            len,
        });
    }
    // `end <= len`, so both fit in `usize`.
    Ok(Some(offset as usize..end as usize))
}

/// The program in `src`: the PostScript section of a DOS EPS file, otherwise
/// `src` itself.
pub fn postscript_section(src: &[u8]) -> Result<&[u8], DosEpsError> {
    Ok(match postscript_range(src)? {
        Some(range) => &src[range],
        None => src,
    })
}

/// [`postscript_section`] for a scanner of comments (the bounding box, `%%Title:`,
/// lint directives): the PostScript section, or `src` as it is when there is no
/// header or it cannot be used. The run itself reports a bad header; a scan of
/// comments just reads what is there.
pub fn postscript_or_all(src: &[u8]) -> &[u8] {
    postscript_section(src).unwrap_or(src)
}

/// [`postscript_section`] for an owned buffer, cut down in place (no second
/// copy of the PostScript section, nothing sized from the header).
pub fn into_postscript(mut src: Vec<u8>) -> Result<Vec<u8>, DosEpsError> {
    if let Some(range) = postscript_range(&src)? {
        src.truncate(range.end);
        src.drain(..range.start);
    }
    Ok(src)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn header(offset: u32, length: u32) -> Vec<u8> {
        let mut h = MAGIC.to_vec();
        h.extend_from_slice(&offset.to_le_bytes());
        h.extend_from_slice(&length.to_le_bytes());
        h.extend_from_slice(&[0; 16]);
        h.extend_from_slice(&[0xFF, 0xFF]);
        assert_eq!(h.len(), HEADER_LEN);
        h
    }

    fn file(ps: &[u8], tail: &[u8]) -> Vec<u8> {
        let mut f = header(HEADER_LEN as u32, ps.len() as u32);
        f.extend_from_slice(ps);
        f.extend_from_slice(tail);
        f
    }

    #[test]
    fn plain_postscript_is_returned_whole() {
        assert_eq!(
            postscript_section(b"%!PS\n1 2 add\n"),
            Ok(&b"%!PS\n1 2 add\n"[..])
        );
        assert_eq!(postscript_section(b""), Ok(&b""[..]));
        // A prefix of the magic is not the magic.
        assert_eq!(postscript_section(&MAGIC[..3]), Ok(&MAGIC[..3]));
    }

    #[test]
    fn the_postscript_section_is_cut_out() {
        let f = file(b"%!PS\nshowpage\n", b"II*\0 tiff preview");
        assert_eq!(postscript_section(&f), Ok(&b"%!PS\nshowpage\n"[..]));
        assert_eq!(into_postscript(f), Ok(b"%!PS\nshowpage\n".to_vec()));
    }

    #[test]
    fn a_section_after_a_preview_is_found_by_its_offset() {
        let mut f = header(40, 4);
        f.extend_from_slice(&[7; 10]);
        f.extend_from_slice(b"1 2 ");
        assert_eq!(postscript_section(&f), Ok(&b"1 2 "[..]));
    }

    #[test]
    fn a_section_that_ends_exactly_at_the_end_is_fine() {
        let f = file(b"showpage", b"");
        assert_eq!(postscript_range(&f), Ok(Some(30..38)));
    }

    #[test]
    fn a_short_file_is_truncated_not_a_panic() {
        for n in 4..HEADER_LEN {
            let f = &header(30, 8)[..n];
            assert_eq!(postscript_range(f), Err(DosEpsError::Truncated { len: n }));
        }
        assert_eq!(
            postscript_range(&MAGIC),
            Err(DosEpsError::Truncated { len: 4 })
        );
    }

    #[test]
    fn a_lying_header_is_an_error() {
        let ps = b"showpage";
        let mut f = file(ps, b"");
        // Length past the end, by one byte.
        f[8..12].copy_from_slice(&(ps.len() as u32 + 1).to_le_bytes());
        assert_eq!(
            postscript_range(&f),
            Err(DosEpsError::OutOfBounds {
                offset: 30,
                length: 9,
                end: 39,
                len: 38
            })
        );
        // Offset past the end.
        f[4..8].copy_from_slice(&1000u32.to_le_bytes());
        f[8..12].copy_from_slice(&1u32.to_le_bytes());
        assert!(matches!(
            postscript_range(&f),
            Err(DosEpsError::OutOfBounds { offset: 1000, .. })
        ));
        // Offset inside the header, and an empty section.
        f[4..8].copy_from_slice(&29u32.to_le_bytes());
        assert_eq!(
            postscript_range(&f),
            Err(DosEpsError::InsideHeader { offset: 29 })
        );
        f[4..8].copy_from_slice(&30u32.to_le_bytes());
        f[8..12].copy_from_slice(&0u32.to_le_bytes());
        assert_eq!(postscript_range(&f), Err(DosEpsError::EmptySection));
    }

    #[test]
    fn a_huge_offset_and_length_cannot_wrap() {
        let mut f = header(u32::MAX, u32::MAX);
        f.extend_from_slice(b"showpage");
        assert_eq!(
            postscript_range(&f),
            Err(DosEpsError::OutOfBounds {
                offset: u32::MAX,
                length: u32::MAX,
                end: 2 * u64::from(u32::MAX),
                len: 38
            })
        );
        // A length of u32::MAX at a small offset is checked against the data too.
        let mut g = header(30, u32::MAX);
        g.extend_from_slice(b"showpage");
        assert!(matches!(
            postscript_range(&g),
            Err(DosEpsError::OutOfBounds { .. })
        ));
        // And no input of any shape panics.
        for len in 0..80 {
            for fill in [0u8, 0xFF, 0x1E] {
                let mut d = MAGIC.to_vec();
                d.resize(len, fill);
                let _ = postscript_section(&d);
                let _ = into_postscript(d);
            }
        }
    }

    #[test]
    fn the_messages_name_the_numbers() {
        let msg = DosEpsError::Truncated { len: 20 }.to_string();
        assert!(msg.contains("20 bytes") && msg.contains("30"), "{msg}");
        let msg = postscript_range(&{
            let mut f = header(30, 500);
            f.extend_from_slice(b"abc");
            f
        })
        .unwrap_err()
        .to_string();
        assert!(
            msg.contains("500 bytes at offset 30") && msg.contains("33 bytes"),
            "{msg}"
        );
    }
}
