//! The encode filters (#1685): `NullEncode`, `ASCIIHexEncode`,
//! `ASCII85Encode`, `RunLengthEncode`, `LZWEncode` (with its predictors) and
//! `CCITTFaxEncode`, byte for byte as Ghostscript 10.07.1 writes them.
//!
//! `tests/data/encode_cases.txt` holds the cases, written by
//! `scripts/gen_encode_cases.py`: each is a program and everything gs 10.07.1
//! wrote to `%stdout` running it (CI has an older gs, so the values are
//! pinned, never measured live). They cover every size around the buffer and
//! line boundaries, writes of one byte and of odd chunks with `flushfile`
//! between, output interleaved with `print` (where the filter's buffer and
//! `%stdout`'s decide what comes out when), chains of filters, string and
//! disk targets, ASCII85's `%%` and `%!` line starts, `CCITTFaxEncode`'s
//! modes and flags, its run tables and 2-D codes at the row's end, every
//! predictor over every component size, and the operand checks.
//! `notes/1685-encode-filters.md` says what was measured.

mod common;

use pscat::{Interp, PsError};

/// Keep in step with `PRELUDE` in `scripts/gen_encode_cases.py`.
const PRELUDE: &str = "/seed 1 def \
/rnd { /seed seed 1103515245 mul 12345 add 2147483648 mod def seed -16 bitshift 255 and } def \
/gen { /seed exch def /kind exch def /n exch def /s n string def /i 0 def \
{ i n ge { exit } if \
kind 0 eq { s i rnd put /i i 1 add def } if \
kind 1 eq { rnd /b exch def rnd 3 mod 0 eq { rnd 1 add } { rnd 7 mod 1 add } ifelse \
{ i n ge { exit } if s i b put /i i 1 add def } repeat } if \
kind 2 eq { s i rnd 3 and 97 add put /i i 1 add def } if \
kind 3 eq { s i rnd 23 mod 0 eq { rnd } { 0 } ifelse put /i i 1 add def } if \
} loop s } def \
/FL false def \
/W { /c exch def /d exch def /f exch def /o 0 def \
{ o d length ge { exit } if d length o sub c 2 copy gt { exch } if pop /k exch def \
f d o k getinterval writestring /o o k add def FL { f flushfile } if } loop } def \
/dots { { (.) print } repeat } def ";

fn fnv(data: &[u8]) -> u64 {
    data.iter().fold(0xcbf2_9ce4_8422_2325, |h, &b| {
        (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3)
    })
}

/// What the file records for `data`.
fn record(data: &[u8]) -> String {
    if data.is_empty() {
        "-".into()
    } else if data.len() <= 300 {
        data.iter().map(|b| format!("{b:02x}")).collect()
    } else {
        format!("len:{}:fnv:{:016x}", data.len(), fnv(data))
    }
}

/// Everything `prog` writes to `%stdout`, run as the generator runs it.
fn run(prog: &str, outfile: &str) -> Vec<u8> {
    let mut it = Interp::new();
    it.capture_stdout();
    if let Some(dir) = std::path::Path::new(outfile)
        .parent()
        .filter(|d| !d.as_os_str().is_empty())
    {
        it.set_write_roots(&[dir]).unwrap();
    }
    let src = format!(
        "{PRELUDE}\n{{ {} }} stopped {{ (\\n%ERR ) print $error /errorname get 40 string cvs print }} if flush",
        // In a PostScript string a backslash escapes: a Windows path's must
        // be doubled.
        prog.replace("OUTFILE", &outfile.replace('\\', "\\\\"))
    );
    it.run_str(&src)
        .unwrap_or_else(|e| panic!("{prog}: {}", it.error_report(&e)));
    it.captured_stdout().to_vec()
}

#[test]
fn every_case_writes_what_ghostscript_wrote() {
    let path = format!("{}/tests/data/encode_cases.txt", env!("CARGO_MANIFEST_DIR"));
    let text = std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("read {path}: {e}"));
    let dir = common::scratch_dir("encode");
    let outfile = dir.join("out.bin");
    let outfile = outfile.to_str().unwrap();
    let mut failed = Vec::new();
    let mut n = 0;
    for line in text
        .lines()
        .filter(|l| !l.starts_with('#') && !l.is_empty())
    {
        let f: Vec<&str> = line.split('\t').collect();
        assert_eq!(f.len(), 3, "bad line: {line}");
        n += 1;
        let got = record(&run(f[1], outfile));
        if got != f[2] {
            failed.push(format!(
                "{}\n  program: {}\n  gs:    {}\n  pscat: {got}",
                f[0], f[1], f[2]
            ));
        }
    }
    let _ = std::fs::remove_dir_all(&dir);
    assert!(n > 1000, "only {n} cases");
    assert!(
        failed.is_empty(),
        "{} of {n} cases differ from gs 10.07.1:\n{}",
        failed.len(),
        failed.join("\n")
    );
}

/// Each encoder's output decodes, with pscat's own decode filters, to what
/// was written: a check that does not lean on the pinned values.
#[test]
fn what_is_encoded_decodes_back() {
    for (enc, dec) in [
        ("/ASCIIHexEncode", "/ASCIIHexDecode"),
        ("/ASCII85Encode", "/ASCII85Decode"),
        ("0 /RunLengthEncode", "/RunLengthDecode"),
        ("5 /RunLengthEncode", "/RunLengthDecode"),
        ("/LZWEncode", "/LZWDecode"),
    ] {
        for kind in 0..4 {
            for n in [0, 1, 5, 127, 128, 129, 4099, 30000] {
                let prog = format!(
                    "/d {n} {kind} 9 gen def /S {n} 3 mul 64 add string def \
                     /F S {enc} filter def F d writestring F closefile \
                     S {dec} filter /G exch def /r {n} 1 add string def \
                     G r readstring pop d eq {{ (ok) }} {{ (BAD) }} ifelse print"
                );
                let out = run(&prog, "unused");
                assert_eq!(
                    out,
                    b"ok",
                    "{enc} kind {kind} n {n}: {}",
                    String::from_utf8_lossy(&out)
                );
            }
        }
    }
}

/// `data` as `<hex>`, a PostScript string.
fn hex(data: &[u8]) -> String {
    let h: String = data.iter().map(|b| format!("{b:02x}")).collect();
    format!("<{h}>")
}

/// The test's own copy of the generator's random data (`gen`).
fn random_bytes(n: usize, kind: u32, seed: i64) -> Vec<u8> {
    let out = run(&format!("{n} {kind} {seed} gen print"), "unused");
    assert_eq!(out.len(), n);
    out
}

/// `CCITTFaxEncode` decodes back with pscat's `CCITTFaxDecode` (#1277),
/// row for row, in every mode. The bits past `Columns` in a row's last byte
/// are not encoded, so they are masked off on both sides. `FirstBitLowOrder`
/// is undone here (the decoder does not take it), and a row padded by
/// `DecodedByteAlign` decodes as a row that wide, which is what gs encodes.
#[test]
fn ccitt_encoded_decodes_back() {
    let mut cases = 0;
    for columns in [1usize, 7, 8, 9, 17, 61, 100, 1728, 2600] {
        for k in [0, -1, 1, 3] {
            for (eol, eba, eob, black) in [
                (false, false, true, false),
                (true, false, true, false),
                (true, true, true, true),
                (false, true, false, false),
                (false, false, false, true),
            ] {
                if k > 0 && !eol {
                    continue;
                }
                for (kind, rows) in [(1, 9), (3, 5), (0, 2)] {
                    let raster = columns.div_ceil(8);
                    let data = random_bytes(raster * rows, kind, (columns + rows) as i64);
                    let params = format!(
                        "/Columns {columns} /K {k} /EndOfLine {eol} /EncodedByteAlign {eba} \
                         /EndOfBlock {eob} /BlackIs1 {black}"
                    );
                    let encoded = run(
                        &format!(
                            "/F (%stdout) (w) file << {params} >> /CCITTFaxEncode filter def \
                             F {} writestring F closefile",
                            hex(&data)
                        ),
                        "unused",
                    );
                    let decoded = run(
                        &format!(
                            "{} << {params} >> /CCITTFaxDecode filter \
                             {{ dup 4096 string readstring exch print not {{ exit }} if }} loop pop",
                            hex(&encoded)
                        ),
                        "unused",
                    );
                    let mask = |d: &[u8]| -> Vec<u8> {
                        let pad = (8 - columns % 8) % 8;
                        d.chunks(raster)
                            .flat_map(|r| {
                                let mut r = r.to_vec();
                                if let Some(last) = r.last_mut() {
                                    *last &= 0xffu8 << pad;
                                }
                                r
                            })
                            .collect()
                    };
                    assert_eq!(
                        mask(&decoded),
                        mask(&data),
                        "{params} kind {kind}: encoded {}",
                        hex(&encoded)
                    );
                    cases += 1;
                }
            }
        }
    }
    assert!(cases > 350, "{cases}");
    // FirstBitLowOrder reverses each byte; DecodedByteAlign 2 with 12
    // columns encodes rows 12 bits wide (raster 2), 4 a row of 28 bits.
    for (params, width) in [
        ("/Columns 50 /K -1 /FirstBitLowOrder true", 50),
        (
            "/Columns 50 /K 0 /FirstBitLowOrder true /EncodedByteAlign true /EndOfLine true",
            50,
        ),
        ("/Columns 12 /K -1 /DecodedByteAlign 2", 12),
        ("/Columns 12 /K 0 /DecodedByteAlign 4", 28),
        ("/Columns 17 /K -1 /DecodedByteAlign 4", 25),
    ] {
        let raster = (width as usize).div_ceil(8);
        let data = random_bytes(raster * 20, 1, 3);
        let mut encoded = run(
            &format!(
                "/F (%stdout) (w) file << {params} >> /CCITTFaxEncode filter def \
                 F {} writestring F closefile",
                hex(&data)
            ),
            "unused",
        );
        if params.contains("FirstBitLowOrder") {
            encoded.iter_mut().for_each(|b| *b = b.reverse_bits());
        }
        let decode_params = params.replace("/FirstBitLowOrder true", "").replace(
            &format!("/Columns {}", params.split_whitespace().nth(1).unwrap()),
            &format!("/Columns {width}"),
        );
        let decoded = run(
            &format!(
                "{} << {decode_params} >> /CCITTFaxDecode filter \
                 {{ dup 4096 string readstring exch print not {{ exit }} if }} loop pop",
                hex(&encoded)
            ),
            "unused",
        );
        let pad = (8 - width % 8) % 8;
        let mask = |d: &[u8]| -> Vec<u8> {
            d.chunks(raster)
                .flat_map(|r| {
                    let mut r = r.to_vec();
                    if let Some(last) = r.last_mut() {
                        *last &= 0xffu8 << pad;
                    }
                    r
                })
                .collect()
        };
        assert_eq!(mask(&decoded), mask(&data), "{params}");
    }
}

/// The pinned run-table rows and 2-D row-end patterns (where gs's
/// sentinel bits decide the codes at a row's end) decode back too: the
/// bytes gs wrote for them, through pscat's `CCITTFaxDecode`.
#[test]
fn pinned_ccitt_patterns_decode_back() {
    let path = format!("{}/tests/data/encode_cases.txt", env!("CARGO_MANIFEST_DIR"));
    let text = std::fs::read_to_string(&path).unwrap();
    let mut n = 0;
    for line in text.lines() {
        let f: Vec<&str> = line.split('\t').collect();
        if !(f[0].starts_with("ccitt runs") || f[0].starts_with("ccitt 2d")) {
            continue;
        }
        let prog = f[1];
        let dict = &prog[prog.find("<< ").unwrap() + 3..prog.find(" >>").unwrap()];
        let at = prog.find("F <").unwrap() + 3;
        let hexdata = &prog[at..at + prog[at..].find('>').unwrap()];
        let data: Vec<u8> = (0..hexdata.len())
            .step_by(2)
            .map(|i| u8::from_str_radix(&hexdata[i..i + 2], 16).unwrap())
            .collect();
        let columns: usize = dict
            .split_whitespace()
            .skip_while(|w| *w != "/Columns")
            .nth(1)
            .unwrap()
            .parse()
            .unwrap();
        let encoded = run(prog, "unused");
        assert_eq!(record(&encoded), f[2], "{}", f[0]);
        let decoded = run(
            &format!(
                "{} << {dict} >> /CCITTFaxDecode filter \
                 {{ dup 4096 string readstring exch print not {{ exit }} if }} loop pop",
                hex(&encoded)
            ),
            "unused",
        );
        let raster = columns.div_ceil(8);
        let pad = (8 - columns % 8) % 8;
        let mask = |d: &[u8]| -> Vec<u8> {
            d.chunks(raster)
                .flat_map(|r| {
                    let mut r = r.to_vec();
                    if let Some(last) = r.last_mut() {
                        *last &= 0xffu8 << pad;
                    }
                    r
                })
                .collect()
        };
        assert_eq!(mask(&decoded), mask(&data), "{}", f[0]);
        n += 1;
    }
    assert!(n > 100, "{n}");
}

/// Undo `Predictor` 2 (TIFF): each sample less the one a pixel before, per
/// row, modulo its size.
fn undo_tiff(data: &[u8], colors: usize, bpc: usize, columns: usize) -> Vec<u8> {
    let row = (colors * bpc * columns).div_ceil(8);
    let mut out = Vec::new();
    for r in data.chunks(row) {
        let mut r = r.to_vec();
        let samples = colors * columns;
        let get = |r: &[u8], i: usize| -> u32 {
            match bpc {
                16 => u32::from(r[2 * i]) << 8 | u32::from(r[2 * i + 1]),
                8 => u32::from(r[i]),
                _ => {
                    let bit = i * bpc;
                    u32::from(r[bit / 8] >> (8 - bpc - bit % 8)) & ((1 << bpc) - 1)
                }
            }
        };
        let set = |r: &mut [u8], i: usize, v: u32| match bpc {
            16 => {
                r[2 * i] = (v >> 8) as u8;
                r[2 * i + 1] = v as u8;
            }
            8 => r[i] = v as u8,
            _ => {
                let bit = i * bpc;
                let shift = 8 - bpc - bit % 8;
                let m = (((1u32 << bpc) - 1) << shift) as u8;
                r[bit / 8] = (r[bit / 8] & !m) | (((v << shift) as u8) & m);
            }
        };
        if r.len() == row {
            for i in colors..samples {
                let v = (get(&r, i) + get(&r, i - colors)) & ((1u32 << bpc) - 1);
                set(&mut r, i, v);
            }
        }
        out.extend(r);
    }
    out
}

/// Undo the PNG predictors: each row a tag byte and the row.
fn undo_png(data: &[u8], colors: usize, bpc: usize, columns: usize) -> Vec<u8> {
    let row = (colors * bpc * columns).div_ceil(8);
    let bpp = (colors * bpc).div_ceil(8);
    let mut prev = vec![0u8; row];
    let mut out = Vec::new();
    for r in data.chunks(row + 1) {
        let (tag, r) = (r[0], &r[1..]);
        let mut cur = vec![0u8; r.len()];
        for i in 0..r.len() {
            let a = if i >= bpp { i32::from(cur[i - bpp]) } else { 0 };
            let b = i32::from(prev[i]);
            let c = if i >= bpp {
                i32::from(prev[i - bpp])
            } else {
                0
            };
            let pred = match tag {
                0 => 0,
                1 => a,
                2 => b,
                3 => (a + b) / 2,
                4 => {
                    let p = a + b - c;
                    let (pa, pb, pc) = ((p - a).abs(), (p - b).abs(), (p - c).abs());
                    if pa <= pb && pa <= pc {
                        a
                    } else if pb <= pc {
                        b
                    } else {
                        c
                    }
                }
                t => panic!("tag {t}"),
            };
            cur[i] = r[i].wrapping_add(pred as u8);
        }
        prev[..cur.len()].copy_from_slice(&cur);
        out.extend(cur);
    }
    out
}

/// `LZWEncode` with a predictor decodes back two ways: pscat's plain
/// `LZWDecode` with the prediction undone here, and `LZWDecode` with the same
/// `Predictor` (#1704), which must give the data itself. Whole rows,
/// written in pieces of every size, so the predictors' state across calls is
/// what is checked.
#[test]
fn predicted_lzw_decodes_back() {
    let mut cases = 0;
    for bpc in [1usize, 2, 4, 8, 16] {
        for colors in [1usize, 2, 3, 4, 5, 8, 9, 60] {
            for columns in [1usize, 7, 40] {
                let row = (colors * bpc * columns).div_ceil(8);
                let rows = (3000 / row).clamp(2, 40);
                let data = random_bytes(row * rows, 0, (bpc + colors + columns) as i64);
                // Predictor 2 takes a pixel of `nb` bytes at a time; a row
                // that is not whole such pixels keeps its last bytes until
                // the data ends, so more than a buffer would not drain (gs
                // hangs, pscat says `ioerror`): such rows are tested within
                // one buffer.
                let nb = colors * bpc / 8;
                let stuck = nb >= 2 && row % nb != 0;
                let short = &data[..data.len().min(2048 / row * row)];
                for (pred, chunk) in [
                    (2, 65536),
                    (2, 3),
                    (10, 7),
                    (11, 1),
                    (12, 999),
                    (13, 2),
                    (14, 65536),
                    (15, 5),
                ] {
                    let data = if pred == 2 && stuck { short } else { &data[..] };
                    let prog = format!(
                        "/F (%stdout) (w) file << /Predictor {pred} /BitsPerComponent {bpc} \
                         /Colors {colors} /Columns {columns} >> /LZWEncode filter def \
                         F {} {chunk} W F closefile",
                        hex(data)
                    );
                    let encoded = run(&prog, "unused");
                    let lzw = run(
                        &format!(
                            "{} /LZWDecode filter {{ dup 4096 string readstring exch print not {{ exit }} if }} loop pop",
                            hex(&encoded)
                        ),
                        "unused",
                    );
                    let back = if pred == 2 {
                        undo_tiff(&lzw, colors, bpc, columns)
                    } else {
                        undo_png(&lzw, colors, bpc, columns)
                    };
                    assert_eq!(back, data, "{prog}");
                    let predicted = run(
                        &format!(
                            "{} << /Predictor {pred} /BitsPerComponent {bpc} /Colors {colors} \
                             /Columns {columns} >> /LZWDecode filter \
                             {{ dup 4096 string readstring exch print not {{ exit }} if }} loop pop",
                            hex(&encoded)
                        ),
                        "unused",
                    );
                    assert_eq!(predicted, data, "decoding with the predictor: {prog}");
                    cases += 1;
                }
            }
        }
    }
    assert_eq!(cases, 5 * 8 * 3 * 8);
}

/// Where gs 10.07.1 is not followed, because what it does is a hang or
/// a memory error (`notes/1685-encode-filters.md`, "Deviations").
#[test]
fn where_ghostscript_hangs_or_overruns_pscat_stops() {
    let err = |prog: &str| {
        let mut it = Interp::new();
        it.capture_stdout();
        it.run_str(prog).err()
    };
    // gs takes Columns 0 and loops forever on the first write.
    assert_eq!(
        err("(%stdout) (w) file << /Columns 0 >> /CCITTFaxEncode filter"),
        Some(PsError::Rangecheck)
    );
    // A PNG row past 7 x 2^32 bits: gs's init fails with ERRC (`dictfull`).
    assert_eq!(
        err(
            "(%stdout) (w) file << /Predictor 12 /Columns 4294967295 /Colors 2 >> /LZWEncode filter"
        ),
        Some(PsError::Rangecheck)
    );
    // A row of pixels that are not whole bytes, whose last byte is not a
    // whole pixel: the encoder takes it only at the end of the data, so a
    // full buffer cannot drain. gs loops forever; pscat says `ioerror`.
    assert_eq!(
        err(
            "(%stdout) (w) file << /Predictor 2 /Colors 5 /BitsPerComponent 4 /Columns 33 >> \
             /LZWEncode filter 3000 string writestring"
        ),
        Some(PsError::Io)
    );
    // The same row under another filter: the filter above finds its target
    // full and untaken, where gs loops forever.
    assert_eq!(
        err(
            "/F (%stdout) (w) file << /Predictor 2 /Colors 5 /BitsPerComponent 4 /Columns 33 >> \
             /LZWEncode filter def /H F /NullEncode filter def H 6000 string writestring"
        ),
        Some(PsError::Io)
    );
    assert_eq!(
        err(
            "/F (%stdout) (w) file << /Predictor 2 /Colors 5 /BitsPerComponent 4 /Columns 33 >> \
             /LZWEncode filter def /H F /NullEncode filter def H 2000 string writestring H closefile"
        ),
        None
    );
    // A row padded by DecodedByteAlign to many times Columns: gs writes its
    // codes past its buffer; pscat keeps them and writes what fits.
    let mut it = Interp::new();
    it.capture_stdout();
    let r = it.run_str(
        "/S 40 string def /F S << /Columns 5 /DecodedByteAlign 16 /K 0 >> /CCITTFaxEncode filter def \
         { F 300 string writestring F closefile } stopped pop \
         /G (%stdout) (w) file << /Columns 5 /DecodedByteAlign 16 >> /CCITTFaxEncode filter def \
         G 3000 string writestring G closefile",
    );
    assert_eq!(r, Ok(()));
}

#[test]
fn a_string_written_to_itself_through_a_filter_does_not_panic() {
    let out = run(
        "/S 20 string def S 0 (abc) putinterval S /NullEncode filter dup S writestring closefile S 0 3 getinterval print",
        "unused",
    );
    assert_eq!(out, b"abc");
}

#[test]
fn flate_and_dct_encode_are_still_undefined() {
    for name in ["FlateEncode", "DCTEncode"] {
        let mut it = Interp::new();
        let r = it.run_str(&format!("(%stdout) (w) file << >> /{name} filter"));
        assert_eq!(r, Err(PsError::Undefined(name.into())), "{name}");
    }
}

#[test]
fn a_procedure_target_is_not_done_yet() {
    let mut it = Interp::new();
    let r = it.run_str("{ pop } /ASCIIHexEncode filter");
    assert_eq!(r, Err(PsError::Typecheck));
}

#[test]
fn reading_an_encode_filter_is_an_ioerror() {
    let mut it = Interp::new();
    let r = it.run_str("(%stdout) (w) file /ASCIIHexEncode filter read");
    assert_eq!(r, Err(PsError::Io));
}

/// gs's `%stdout` buffer is modelled per run: a host that runs the same
/// program twice on one interpreter gets the same bytes.
#[test]
fn the_stdout_model_starts_empty_each_run() {
    let prog = "5 { (.) print } repeat (%stdout) (w) file /ASCIIHexEncode filter \
                dup 1000 string writestring closefile";
    let mut it = Interp::new();
    it.capture_stdout();
    it.run_str(prog).unwrap();
    let first = it.captured_stdout().to_vec();
    it.run_str(prog).unwrap();
    let both = it.captured_stdout().to_vec();
    assert_eq!(&both[first.len()..], &first[..]);
}
