//! Entry points for the fuzz targets in `fuzz/` (issue #604), kept in the
//! library so `tests/fuzz_corpus.rs` can replay the committed seeds and
//! crash regressions on every `cargo test`, with no nightly toolchain.
//!
//! Each function takes arbitrary bytes and must never panic, hang, or use
//! unbounded memory; what a fuzzer reports is a bug in pscat.

use std::time::Duration;

use crate::{Interp, Limits, lexer::Lexer};

/// Tokens read from one input before the lexer target stops.
const MAX_TOKENS: usize = 100_000;

/// Scan `data` as PostScript source, token by token.
pub fn lexer(data: &[u8]) {
    let mut lexer = Lexer::new(data.to_vec());
    for _ in 0..MAX_TOKENS {
        // An error ends the scan, as it ends a program.
        match lexer.next_token() {
            // A binary object sequence is only framed by the lexer; decode
            // it too, since the decoder reads untrusted bytes (#733).
            Ok(Some(crate::lexer::Token::BinarySeq(bytes))) => {
                let _ =
                    crate::binobj::decode(&bytes, None, &mut |_| Ok(crate::object::Object::int(0)));
            }
            Ok(Some(_)) => {}
            Ok(None) | Err(_) => break,
        }
    }
}

/// Limits for [`interpreter`]: tight, so a fuzzer finds crashes rather than
/// reporting every `{ } loop` as a timeout or an out-of-memory.
pub fn fuzz_limits() -> Limits {
    Limits::none()
        .with_max_steps(200_000)
        .with_max_time(Duration::from_secs(2))
        .with_max_memory(256 << 20)
}

/// For the fuzz targets' `init:`: let a panic that starts inside a
/// third-party crate, while pscat is catching it (`guard::catch`), pass
/// libFuzzer's abort-on-panic hook.
///
/// pscat catches panics from `ttf-parser` and `zune-jpeg` at the places it
/// calls them on untrusted bytes and turns them into a refused font or an
/// `ioerror`; libFuzzer's hook aborts before that unwinding can happen, so
/// without this every run would stop on the same known dependency bug (an
/// offset `debug_assert!`, a `u16` index that overflows only with overflow
/// checks on, a NEON `assert!`). A panic in pscat's own code, or outside a
/// guard, still goes to the previous hook and still aborts.
pub fn tolerate_dependency_panics() {
    let previous = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let in_dependency = info
            .location()
            .is_some_and(|l| l.file().replace('\\', "/").contains("/registry/src/"));
        if !(in_dependency && crate::guard::active()) {
            previous(info);
        }
    }));
}

/// A tiny page under [`fuzz_limits`], stdout captured. The memory cap
/// applies only where the binary installs
/// [`TrackingAllocator`](crate::TrackingAllocator) (the fuzz targets and
/// `tests/fuzz_corpus.rs` do); without it the step and time caps stay.
fn limited_interp() -> Option<Interp> {
    let mut interp = Interp::with_page(64, 64)?;
    let limits = fuzz_limits();
    if interp.set_limits(limits).is_err() {
        let _ = interp.set_limits(Limits {
            max_memory: None,
            ..limits
        });
    }
    // Keep `print` and `=` out of the fuzzer's stdout.
    interp.capture_stdout();
    Some(interp)
}

/// `interp.run_source(data)`, panicking again on a panic the interpreter
/// contained (#1560): a panic is what a fuzzer looks for, and the replay
/// in `tests/fuzz_corpus.rs` would otherwise see an ordinary error. (Under
/// libFuzzer its hook aborts at the panic itself, before any containment.)
fn run(interp: &mut Interp, data: &[u8]) -> Result<(), crate::PsError> {
    match interp.run_source(data) {
        Err(crate::PsError::Panicked(message)) => panic!("pscat panicked: {message}"),
        other => other,
    }
}

/// Run `data` as a PostScript program on a tiny page, under
/// [`fuzz_limits`].
pub fn interpreter(data: &[u8]) {
    let _ = interpreter_result(data);
}

/// [`interpreter`], returning how the program ended, so a replay test can
/// check that a seed which would run forever (`(/dev/zero) (r) file`) is
/// stopped by a limit and not by luck.
pub fn interpreter_result(data: &[u8]) -> Result<(), crate::PsError> {
    match limited_interp() {
        Some(mut interp) => run(&mut interp, data),
        None => Ok(()),
    }
}

/// Run `data` as a PostScript program under [`fuzz_limits`], then show text
/// in every font the program defined. For the `type1_font` target, whose
/// seeds are complete Type 1 font programs: the program does the parsing
/// (`eexec`, `RD`, `definefont`), the epilogue makes the charstring
/// interpreter and the width and outline code run on whatever it built.
pub fn type1_font(data: &[u8]) {
    let Some(mut interp) = limited_interp() else {
        return;
    };
    // The program may have defined its font and then failed on trailing
    // junk; the epilogue runs on whatever exists either way.
    let _ = run(&mut interp, data);
    let _ = run(
        &mut interp,
        b"\n\n FontDirectory { exch pop { 12 scalefont setfont 5 20 moveto \
          (AaBb Zz\\000\\377) show (Aa) stringwidth pop pop newpath 5 20 moveto \
          (Ab) false charpath pathbbox pop pop pop pop (a) true charpath } stopped \
          { clear } if } forall",
    );
}

/// One Type 1 charstring and the subroutines it can call, as plain
/// (already decrypted) bytes, straight into the charstring interpreter.
/// Layout: `[n_subrs, n_named, (len, bytes)*n_subrs, (len, bytes)*n_named,
/// code...]`; `seac` fetches named charstrings by hashing the name.
pub fn type1_charstring(data: &[u8]) {
    let mut cur = Cursor::new(data);
    // Up to 32: a call tree needs one subroutine per level to reach the
    // depth limit (30), and a tree that wide is the interesting shape.
    let n_subrs = usize::from(cur.u8() % 33);
    let n_named = usize::from(cur.u8() % 5);
    let take = |cur: &mut Cursor| {
        let len = usize::from(cur.u8() % 96);
        cur.bytes(len).to_vec()
    };
    let subrs: Vec<Vec<u8>> = (0..n_subrs).map(|_| take(&mut cur)).collect();
    let named: Vec<Vec<u8>> = (0..n_named).map(|_| take(&mut cur)).collect();
    let code = cur.rest();
    let by_name = |name: &str| -> Option<Vec<u8>> {
        if named.is_empty() {
            return None;
        }
        let h = name
            .bytes()
            .fold(0usize, |h, b| h.wrapping_mul(31) ^ usize::from(b));
        Some(named[h % named.len()].clone())
    };
    let subr = |n: usize| subrs.get(n).map(|s| std::rc::Rc::from(s.as_slice()));
    let _ = crate::type1::run(
        code,
        &crate::type1::FontData {
            subr: &subr,
            charstring_by_name: &by_name,
        },
    );
}

/// A font file's bytes (TrueType, OpenType/CFF, a collection, a variable
/// font) through the loader `findfont` and `addFont` use, then every glyph
/// path. Registers nothing, so a long run does not grow the process.
pub fn truetype(data: &[u8]) {
    let Some(mut interp) = limited_interp() else {
        return;
    };
    crate::font::fuzz_exercise_face(interp.gfx_mut(), data, "FuzzFace");
}

/// Output bytes read from a filter chain before the target stops: a
/// Flate or LZW bomb is endless to a fuzzer's patience, not to ours.
const MAX_FILTER_OUTPUT: usize = 1 << 20;

/// The decode filters on arbitrary bytes. Byte 0 picks the chain: its low
/// three bits the first decoder, the next three an optional second one
/// reading the first's output. Decoders: ASCIIHex, ASCII85, RunLength,
/// eexec, Flate, LZW and DCT (the JPEG marker scanner is pscat's own),
/// SubFileDecode and, when the payload's first byte has bit 5 set,
/// CCITTFaxDecode (#1277).
///
/// The chain is built twice and read two ways (#896): one `read_byte` at a
/// time, and in bulk with `read_into`, in chunks whose size the top two
/// bits of byte 0 pick. Both must give the same bytes, the same error, and
/// leave every layer with the same byte and line counts (the bottom file's
/// position included); a difference panics, so the fuzzer reports it.
pub fn filters(data: &[u8]) {
    use crate::error::PsError;
    use crate::file::{Decoder, FileHandle, PsFile};
    let Some((&sel, payload)) = data.split_first() else {
        return;
    };
    // Code 7 is "no second decoder"; as the first (bottom) decoder it was
    // never a chain, so it is SubFileDecode (#1603) without moving any
    // other seed. Its EODCount is the low three bits of the payload's first
    // byte and its EODString the next `byte >> 6` bytes.
    let decoder = |code: u8, bottom: bool| match code % 8 {
        0 => Some(Decoder::ascii_hex()),
        1 => Some(Decoder::ascii85()),
        2 => Some(Decoder::RunLength),
        3 => Some(Decoder::eexec()),
        4 => Some(Decoder::flate()),
        5 => Some(Decoder::lzw()),
        6 => Some(Decoder::dct()),
        #[cfg(not(feature = "slim"))]
        _ if bottom && payload.first().is_some_and(|h| h & 0x20 != 0) => {
            // CCITTFaxDecode (#1277): the head byte's spare bit 5 picks it
            // over SubFileDecode; the next three bytes are its parameters
            // (K, the flags, the columns, the rows), and the whole payload
            // is the data, those bytes included.
            let b = |i: usize| payload.get(i).copied().unwrap_or(0);
            Some(Decoder::ccitt_fax(crate::ccitt::FaxParams {
                k: [-1, 0, 1, 3][usize::from(b(1) & 3)],
                end_of_line: b(1) & 4 != 0,
                encoded_byte_align: b(1) & 8 != 0,
                end_of_block: b(1) & 16 != 0,
                black_is_1: b(1) & 32 != 0,
                columns: 1 + usize::from(b(2)) * if b(1) & 64 != 0 { 40 } else { 1 },
                rows: usize::from(b(3) & 15),
            }))
        }
        _ if bottom => {
            let head = payload.first().copied().unwrap_or(0);
            let rest = payload.get(1..).unwrap_or(&[]);
            let eod = &rest[..usize::from(head >> 6).min(rest.len())];
            Some(Decoder::subfile(eod.to_vec(), u64::from(head & 7)))
        }
        _ => None,
    };
    // Every layer, bottom (the raw bytes) first, top (what is read) last.
    let build = || -> Option<Vec<FileHandle>> {
        let mut layers = vec![PsFile::from_bytes(payload.to_vec())];
        layers.push(PsFile::filtered(layers[0].clone(), decoder(sel, true)?));
        if let Some(second) = decoder(sel >> 3, false) {
            layers.push(PsFile::filtered(layers[1].clone(), second));
        }
        Some(layers)
    };
    let Some(by_byte) = build() else { return };
    let Some(in_bulk) = build() else { return };
    let top = |layers: &[FileHandle]| layers[layers.len() - 1].clone();

    let (mut bytes_a, mut err_a): (Vec<u8>, Option<PsError>) = (Vec::new(), None);
    let a = top(&by_byte);
    while bytes_a.len() < MAX_FILTER_OUTPUT {
        match a.borrow_mut().read_byte() {
            Ok(Some(b)) => bytes_a.push(b),
            Ok(None) => break,
            Err(e) => {
                err_a = Some(e);
                break;
            }
        }
    }

    let base = [1usize, 7, 64, 4096][usize::from(sel >> 6)];
    let (mut bytes_b, mut err_b): (Vec<u8>, Option<PsError>) = (Vec::new(), None);
    let b = top(&in_bulk);
    for round in 0.. {
        if bytes_b.len() >= MAX_FILTER_OUTPUT {
            break;
        }
        // Alternate two sizes so chunk edges fall at varied offsets.
        let size = if round % 2 == 0 { base } else { base * 3 + 1 };
        let want = size.min(MAX_FILTER_OUTPUT - bytes_b.len());
        match b.borrow_mut().read_into(&mut bytes_b, want) {
            Ok(got) if got < want => break,
            Ok(_) => {}
            Err(e) => {
                err_b = Some(e);
                break;
            }
        }
    }

    assert!(
        bytes_a == bytes_b,
        "filter output differs between byte and bulk reads"
    );
    assert_eq!(
        err_a, err_b,
        "filter error differs between byte and bulk reads"
    );
    for (x, y) in by_byte.iter().zip(&in_bulk) {
        let (x, y) = (x.borrow(), y.borrow());
        assert_eq!(
            (x.pos(), x.line()),
            (y.pos(), y.line()),
            "layer counts differ"
        );
    }
    let position = |layers: &[FileHandle]| layers[0].borrow_mut().file_position();
    assert_eq!(
        position(&by_byte),
        position(&in_bulk),
        "bottom file position differs"
    );
}

/// Image data paths. A program that starts with `%!` is run as PostScript
/// (the seeds are the `selftest/drivers/image_*.ps` programs). Anything
/// else is a recipe: the first bytes choose an operator form (`image`,
/// `imagemask`, `colorimage` single and multi-source, the dictionary forms,
/// `ImageType 3` in all three interleavings, `ImageType 4`), a colour space, sample depth (1 to 16 bits), dimensions,
/// a Decode array and how the samples arrive (a string, a procedure, an
/// inline `currentfile`, or any decode filter), and the rest is sample data.
pub fn image(data: &[u8]) {
    let Some(mut interp) = limited_interp() else {
        return;
    };
    if data.starts_with(b"%!") {
        let _ = run(&mut interp, data);
    } else {
        let _ = run(&mut interp, &image_recipe(data));
    }
}

/// Reads fuzz input as a stream of choices; an exhausted input reads as
/// zeros, so every input is a valid recipe.
struct Cursor<'a> {
    data: &'a [u8],
}

impl<'a> Cursor<'a> {
    fn new(data: &'a [u8]) -> Self {
        Cursor { data }
    }
    fn u8(&mut self) -> u8 {
        match self.data.split_first() {
            Some((&b, rest)) => {
                self.data = rest;
                b
            }
            None => 0,
        }
    }
    fn u16(&mut self) -> u16 {
        u16::from(self.u8()) << 8 | u16::from(self.u8())
    }
    fn bytes(&mut self, n: usize) -> &'a [u8] {
        let n = n.min(self.data.len());
        let (head, rest) = self.data.split_at(n);
        self.data = rest;
        head
    }
    fn rest(&mut self) -> &'a [u8] {
        self.bytes(self.data.len())
    }
}

fn hex(bytes: &[u8]) -> String {
    use std::fmt::Write;
    let mut s = String::with_capacity(bytes.len() * 2 + 2);
    s.push('<');
    for b in bytes {
        let _ = write!(s, "{b:02x}");
    }
    s.push('>');
    s
}

/// Bytes of sample data a recipe passes on: more than this is only a
/// longer program.
const MAX_RECIPE_DATA: usize = 1 << 16;

fn image_recipe(data: &[u8]) -> Vec<u8> {
    use std::fmt::Write;
    let mut c = Cursor::new(data);
    let form = c.u8() % 11;
    let bits = [1u32, 2, 4, 8, 12, 16][usize::from(c.u8() % 6)];
    let space = c.u8() % 8;
    let big = c.u8() & 1 == 1;
    let (w, h) = if big {
        // Up to 255 square: past every row and plane buffer boundary the
        // small recipes reach, but one input never allocates hundreds of MB
        // (with the full 16-bit range, and then with 2047, the runs peaked at
        // 1.1 to 1.7 GB RSS). The memory limit's checks are `interp`'s.
        (u32::from(c.u16() % 256), u32::from(c.u16() % 256))
    } else {
        (u32::from(c.u8() % 40), u32::from(c.u8() % 40))
    };
    let (mw, mh) = (u32::from(c.u8() % 16), u32::from(c.u8() % 16));
    let decode = c.u8() % 5;
    let matrix = c.u8() % 6;
    let filter = c.u8() % 11;
    let payload = c.bytes(MAX_RECIPE_DATA);
    let ncomp = match space {
        0 | 3 | 4 => 1,
        1 | 5 | 6 => 3,
        _ => 4,
    };

    let mut p = String::from("%!\n20 20 translate 24 24 scale\n");
    p.push_str(match space {
        0 => "/DeviceGray setcolorspace\n",
        1 => "/DeviceRGB setcolorspace\n",
        2 => "/DeviceCMYK setcolorspace\n",
        3 => "[/Indexed /DeviceRGB 3 <ff0000 00ff00 0000ff ffffff>] setcolorspace\n",
        4 => "[/Separation /Spot /DeviceRGB {dup dup}] setcolorspace\n",
        5 => "[/CIEBasedABC << /RangeABC [0 1 0 1 0 1] /WhitePoint [0.9642 1 0.8249] >>] setcolorspace\n",
        // #1274: the table spaces, their grids built at `setcolorspace`.
        6 => "[/CIEBasedDEF << /WhitePoint [0.9642 1 0.8249] /RangeDEF [0 1 0 2 0 1] \
              /Table [2 2 2 [<000000 0000ff 00ff00 00ffff> <ff0000 ff00ff ffff00 ffffff>]] >>] setcolorspace\n",
        _ => "[/CIEBasedDEFG << /WhitePoint [0.9642 1 0.8249] /Table [2 2 2 2 \
              [[<000000 0000ff 00ff00 00ffff> <ff0000 ff00ff ffff00 ffffff>] \
              [<101010 1010ff 10ff10 10ffff> <ff1010 ff10ff ffff10 808080>]]] >>] setcolorspace\n",
    });
    let (iw, ih) = (w.max(1), h.max(1));
    let image_matrix = match matrix {
        0 => format!("[{iw} 0 0 -{ih} 0 {ih}]"),
        1 => format!("[{iw} 0 0 {ih} 0 0]"),
        2 => format!("[0 {ih} {iw} 0 0 0]"),
        3 => "[0 0 0 0 0 0]".to_string(),
        4 => format!("[{iw} {ih} {ih} {iw} 1 1]"),
        _ => format!("[-{iw} 0 0 -{ih} {iw} {ih}]"),
    };
    let decode_arr = match decode {
        0 => String::new(),
        1 => "/Decode [1 0 ".to_string() + &"1 0 ".repeat(ncomp - 1) + "]",
        2 => "/Decode [0 1]".to_string(),
        3 => "/Decode [0.5 0.25 2 -1 100 0]".to_string(),
        _ => "/Decode [".to_string() + &"0 1 ".repeat(ncomp) + "]",
    };
    // How the samples arrive. `parts` is the number of independent sources
    // (one per component for the multi-source forms).
    let multi = matches!(form, 3 | 5);
    let parts = if multi { ncomp } else { 1 };
    let chunk = payload.len().div_ceil(parts).max(1);
    let mut inline = Vec::new();
    let mut sources = Vec::new();
    for part in 0..parts {
        let lo = (part * chunk).min(payload.len());
        let bytes = &payload[lo..(lo + chunk).min(payload.len())];
        sources.push(match filter {
            0 => hex(bytes),
            1 => format!("{{ {} }}", hex(bytes)),
            2 => format!("{{ {} }} bind", hex(bytes)),
            3 => {
                // Inline after the operator, through ASCIIHex.
                inline.extend(bytes.iter().flat_map(|b| format!("{b:02x}").into_bytes()));
                inline.push(b'>');
                "currentfile /ASCIIHexDecode filter".to_string()
            }
            4 => {
                // Raw bytes straight after the operator.
                inline.extend_from_slice(bytes);
                "currentfile".to_string()
            }
            n => {
                let name = [
                    "ASCIIHexDecode",
                    "ASCII85Decode",
                    "RunLengthDecode",
                    "FlateDecode",
                    "LZWDecode",
                    "DCTDecode",
                ][usize::from(n - 5)];
                format!("{} /{name} filter", hex(bytes))
            }
        });
    }
    let first = sources[0].clone();
    let dict_sources = if multi && form == 5 {
        format!(
            "/MultipleDataSources true /DataSource [ {} ]",
            sources.join(" ")
        )
    } else {
        format!("/DataSource {first}")
    };
    let dict = format!(
        "<< /ImageType 1 /Width {w} /Height {h} /BitsPerComponent {bits} \
         /ImageMatrix {image_matrix} {decode_arr} {dict_sources} >>"
    );
    match form {
        0 => {
            let _ = write!(p, "{w} {h} {bits} {image_matrix} {first} image");
        }
        1 => {
            let pol = if decode & 1 == 0 { "true" } else { "false" };
            let _ = write!(p, "{w} {h} {pol} {image_matrix} {first} imagemask");
        }
        2 | 3 => {
            let srcs = if multi {
                sources.join(" ")
            } else {
                first.clone()
            };
            let _ = write!(
                p,
                "{w} {h} {bits} {image_matrix} {srcs} {multi} {ncomp} colorimage"
            );
        }
        4 | 5 => {
            let _ = write!(p, "{dict} image");
        }
        6 => {
            let mask_decode = if decode & 1 == 0 { "[1 0]" } else { "[0 1]" };
            let mask_src = hex(&payload[..payload.len().min(64)]);
            let _ = write!(
                p,
                "<< /ImageType 3 /InterleaveType 3 /DataDict {dict} \
                 /MaskDict << /ImageType 1 /Width {mw} /Height {mh} /BitsPerComponent 1 \
                 /Decode {mask_decode} /ImageMatrix [{} 0 0 -{} 0 {}] /DataSource {mask_src} >> >> image",
                mw.max(1),
                mh.max(1),
                mh.max(1),
            );
        }
        // `InterleaveType 1` and 2 (#765): the mask rides in the image's own data. The mask
        // dictionary is the image's size (type 1, at the image's depth) or any width over
        // the image's height or a multiple of it (type 2, 1 bit).
        8 => {
            let _ = write!(
                p,
                "<< /ImageType 3 /InterleaveType 1 /DataDict {dict} /MaskDict << /ImageType 1 \
                 /Width {w} /Height {h} /BitsPerComponent {bits} /ImageMatrix {image_matrix} >> >> image"
            );
        }
        9 => {
            let mh = ih * u32::from(mh % 3 + 1);
            let _ = write!(
                p,
                "<< /ImageType 3 /InterleaveType 2 /DataDict {dict} /MaskDict << /ImageType 1 \
                 /Width {mw} /Height {mh} /BitsPerComponent 1 /ImageMatrix {image_matrix} >> >> image"
            );
        }
        // `ImageType 4` (#765): a colour key, one value a component or a range each.
        10 => {
            let key = if decode & 1 == 0 {
                "1 ".repeat(ncomp)
            } else {
                "0 1 ".repeat(ncomp)
            };
            let _ = write!(
                p,
                "{} /MaskColor [{key}] >> image",
                dict.replace("/ImageType 1", "/ImageType 4")
                    .trim_end_matches(">>")
            );
        }
        _ => {
            let _ = write!(
                p,
                "<< /ImageType 1 /Width {w} /Height {h} /BitsPerComponent 1 /ImageMatrix {image_matrix} \
                 {decode_arr} {dict_sources} >> imagemask"
            );
        }
    }
    let mut out = p.into_bytes();
    out.push(b'\n');
    out.extend(inline);
    out
}
