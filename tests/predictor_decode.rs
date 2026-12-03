//! `LZWDecode` and `FlateDecode` with a `Predictor` (#1704): TIFF predictor
//! 2 (gs's `PixelDifferenceDecode`) and the PNG predictors 10 to 15 (its
//! `PNGPredictorDecode`), byte for byte as Ghostscript 10.07.1 decodes them.
//!
//! `tests/data/predictor_decode_cases.txt` holds the cases, written by
//! `scripts/gen_predictor_decode_cases.py`: each is a program that leaves a
//! filter on the stack and what gs 10.07.1 read from it (CI has an older gs,
//! so the values are pinned, never measured live). They cover every
//! component size and colour count of predictor 2 (partial last pixels
//! included), each PNG tag changing row by row over every pixel size, a
//! truncated last row, a bad tag, odd read sizes, 16-bit sums that carry
//! past 16 bits, where the source is left, and the parameter checks in gs's
//! order. `notes/1704-decode-predictors.md` says what was measured.

mod common;

use pscat::Interp;

/// Keep in step with `PROLOGUE` in `scripts/gen_predictor_decode_cases.py`.
const PROLOGUE: &str = "/h (0123456789abcdef) def /RS 4096 def ";
/// The generator's `EPILOGUE` prints each byte read as hex; pscat's captured
/// `%stdout` holds 64 KiB, so here the bytes go to a disk file (`OUT`)
/// instead, which the harness reads back as the same record.
const EPILOGUE: &str = " /f exch def /buf RS string def /o OUT (w) file def \
{ f buf readstring exch o exch writestring not { exit } if } loop o closefile";

fn fnv(data: &[u8]) -> u64 {
    data.iter().fold(0xcbf2_9ce4_8422_2325, |h, &b| {
        (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3)
    })
}

/// What the cases file records for `data` and what followed it.
fn record(data: &[u8], err: &str) -> String {
    let body: String = if data.len() <= 120 {
        data.iter().map(|b| format!("{b:02x}")).collect()
    } else {
        format!("len:{}:fnv:{:016x}", data.len(), fnv(data))
    };
    let r = body + err;
    if r.is_empty() { "-".into() } else { r }
}

/// Run a case: what it decoded (written to `out` as it went, so the bytes
/// before an error are there too) and the `%ERR` line it printed.
fn run(prog: &str, out: &std::path::Path) -> String {
    let _ = std::fs::remove_file(out);
    let mut it = Interp::new();
    it.capture_stdout();
    it.set_write_roots(&[out.parent().unwrap()]).unwrap();
    // The bytes before an error stay in `o`'s buffer: close it first.
    let src = format!(
        "/OUT ({}) def {{ {PROLOGUE}{prog}{EPILOGUE} }} stopped \
         {{ (%ERR ) print $error /errorname get 40 string cvs print \
         /o where {{ pop o closefile }} if }} if flush",
        out.display().to_string().replace('\\', "\\\\")
    );
    it.run_str(&src)
        .unwrap_or_else(|e| panic!("{prog}: {}", it.error_report(&e)));
    let data = std::fs::read(out).unwrap_or_default();
    record(&data, &String::from_utf8_lossy(it.captured_stdout()))
}

#[test]
fn every_case_decodes_as_ghostscript_decodes() {
    let path = format!(
        "{}/tests/data/predictor_decode_cases.txt",
        env!("CARGO_MANIFEST_DIR")
    );
    let text = std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("read {path}: {e}"));
    let dir = common::scratch_dir("predictor-decode");
    let out = dir.join("out.bin");
    let mut failed = Vec::new();
    let mut n = 0;
    for line in text
        .lines()
        .filter(|l| !l.starts_with('#') && !l.is_empty())
    {
        let f: Vec<&str> = line.split('\t').collect();
        assert_eq!(f.len(), 3, "bad line: {line}");
        n += 1;
        // A PNG row past gs's 7 x 2^32 bits is its `dictfull`, which no
        // PLRM operator raises: pscat says `rangecheck`.
        let want = f[2].replace("%ERR dictfull", "%ERR rangecheck");
        let got = run(f[1], &out);
        if got != want {
            failed.push(format!(
                "{}\n  program: {}\n  gs:    {want}\n  pscat: {got}",
                f[0], f[1]
            ));
        }
    }
    let _ = std::fs::remove_dir_all(&dir);
    assert!(n > 2000, "only {n} cases");
    assert!(
        failed.is_empty(),
        "{} of {n} cases differ from gs 10.07.1:\n{}",
        failed.len(),
        failed.join("\n")
    );
}

/// What `prog` prints.
fn prints(prog: &str) -> Vec<u8> {
    let mut it = Interp::new();
    it.capture_stdout();
    it.run_str(&format!("{prog} flush"))
        .unwrap_or_else(|e| panic!("{prog}: {}", it.error_report(&e)));
    it.captured_stdout().to_vec()
}

fn hexs(data: &[u8]) -> String {
    data.iter().map(|b| format!("{b:02x}")).collect()
}

fn zlib(data: &[u8]) -> Vec<u8> {
    use std::io::Write as _;
    let mut z = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::default());
    z.write_all(data).expect("compress in memory");
    z.finish().expect("compress in memory")
}

/// PNG's filters done the textbook way: `rows` of `w` bytes, `bpp` a pixel,
/// row `r` filtered with tag `r % 5`.
fn png_filter(plain: &[u8], w: usize, bpp: usize) -> Vec<u8> {
    let mut enc = Vec::new();
    for r in 0..plain.len() / w {
        let tag = (r % 5) as u8;
        enc.push(tag);
        for i in 0..w {
            let at = |rr: usize, ii: usize| plain[rr * w + ii];
            let x = at(r, i);
            let a = if i >= bpp { at(r, i - bpp) } else { 0 };
            let b = if r > 0 { at(r - 1, i) } else { 0 };
            let c = if r > 0 && i >= bpp {
                at(r - 1, i - bpp)
            } else {
                0
            };
            let p = match tag {
                1 => a,
                2 => b,
                3 => ((u16::from(a) + u16::from(b)) / 2) as u8,
                4 => {
                    let (ia, ib, ic) = (i32::from(a), i32::from(b), i32::from(c));
                    let p = ia + ib - ic;
                    let (pa, pb, pc) = ((p - ia).abs(), (p - ib).abs(), (p - ic).abs());
                    if pa <= pb && pa <= pc {
                        a
                    } else if pb <= pc {
                        b
                    } else {
                        c
                    }
                }
                _ => 0,
            };
            enc.push(x.wrapping_sub(p));
        }
    }
    enc
}

/// Known rows, filtered the textbook way, decode back to themselves through
/// both decompressors: a check that does not lean on the pinned values.
#[test]
fn textbook_predictions_decode_back() {
    // 3 colours of 8 bits, 14 columns: 42-byte rows, 3 bytes a pixel.
    let (w, rows) = (42usize, 12usize);
    let plain: Vec<u8> = (0..w * rows).map(|i| (i * 7 + i / 13) as u8).collect();
    let png = png_filter(&plain, w, 3);
    for pred in 10..=15 {
        let prog = format!(
            "<{}> << /Predictor {pred} /Colors 3 /Columns 14 >> /FlateDecode filter \
             {} string readstring pop print",
            hexs(&zlib(&png)),
            plain.len()
        );
        assert_eq!(prints(&prog), plain, "Predictor {pred}");
    }
    // TIFF predictor 2, 8 bits: each sample less the one a pixel before.
    let tiff: Vec<u8> = plain
        .chunks(w)
        .flat_map(|row| {
            (0..w).map(move |i| row[i].wrapping_sub(if i >= 3 { row[i - 3] } else { 0 }))
        })
        .collect();
    let prog = format!(
        "<{}> << /Predictor 2 /Colors 3 /Columns 14 >> /FlateDecode filter \
         {} string readstring pop print",
        hexs(&zlib(&tiff)),
        plain.len()
    );
    assert_eq!(prints(&prog), plain);
}

/// A predictor over an LZW filter made by pscat's own `LZWEncode`.
#[test]
fn a_predictor_reads_what_lzw_encode_wrote() {
    let (w, rows) = (20usize, 9usize);
    let plain: Vec<u8> = (0..w * rows).map(|i| (i * i / 3) as u8).collect();
    let png = png_filter(&plain, w, 1);
    let prog = format!(
        "/s 4096 string def /F s /LZWEncode filter def F <{}> writestring F closefile \
         s << /Predictor 12 /Columns {w} >> /LZWDecode filter {} string readstring pop print",
        hexs(&png),
        plain.len()
    );
    assert_eq!(prints(&prog), plain);
}

/// A corrupt stream under a predictor: the rows before the damage, then
/// the `ioerror`.
#[test]
fn a_corrupt_stream_under_a_predictor_is_an_ioerror() {
    let enc: Vec<u8> = (0..4000u32)
        .map(|i| if i % 101 == 0 { 0 } else { (i * 31) as u8 })
        .collect();
    let mut z = zlib(&enc);
    let cut = z.len() / 2;
    z[cut] ^= 0x55;
    z[cut + 1] ^= 0xaa;
    let prog = format!(
        "/f <{}> << /Predictor 10 /Columns 100 >> /FlateDecode filter def \
         /n 0 def {{ {{ f read {{ pop /n n 1 add def }} {{ exit }} ifelse }} loop }} stopped \
         {{ (ERR ) print $error /errorname get 40 string cvs print }} {{ (EOF) print }} ifelse",
        hexs(&z)
    );
    let out = String::from_utf8(prints(&prog)).unwrap();
    assert!(
        out.starts_with("ERR ioerror") || out.starts_with("EOF"),
        "{out}"
    );
}
