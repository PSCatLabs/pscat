//! `FlateEncode` and `DCTEncode` (#1685), against what Ghostscript 10.07.1
//! wrote.
//!
//! `FlateEncode` is miniz, not gs's zlib, so its bytes are not gs's: each case
//! in `tests/data/flate_cases.txt` pins gs's size, zlib header and what its
//! stream inflates to, and pscat's must inflate (through an independent
//! inflater) to the same bytes, start with the same header and be at most
//! the case's limit times gs's size. `DCTEncode` ports libjpeg's baseline
//! encoder, and `tests/data/dct_cases.txt` pins gs's bytes.
//! `scripts/gen_flate_dct_cases.py` writes both files (CI's gs is older, so
//! the values are pinned, never measured live).

mod common;

use std::io::Read;
use std::path::Path;

use pscat::Interp;

/// Keep in step with `PRELUDE` in `scripts/gen_flate_dct_cases.py`.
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
/WL [(the) (of) (and) (to) (in) (a) (is) (that) (for) (it) (as) (was) (with) (be) (by) \
(on) (not) (he) (this) (are) (or) (his) (from) (at) (which) (but) (have) (an) (they) \
(you) (were) (her) (she) (there) (would) (their) (we) (him) (been) (has) (when) (who) \
(will) (more) (no) (if) (out) (so) (said) (what) (up) (its) (about) (into) (than) \
(them) (can) (only) (other) (new) (some) (could) (time) (these) (two) (may) (then) \
(do) (first) (any) (my) (now) (such) (like) (our) (over) (man) (me) (even) (most) \
(made) (after) (also) (did) (many) (before) (must) (through) (back) (years) (where) \
(much) (your) (way) (well) (down) (should) (because) (each) (just) (those) (people)] def \
/words { /seed exch def /n exch def /s n string def /i 0 def \
{ WL rnd 7 bitshift rnd add WL length mod get /w exch def \
i w length add 2 add n gt { exit } if s i w putinterval /i i w length add def \
rnd 20 lt { s i (.\\n) putinterval /i i 2 add def } { s i 32 put /i i 1 add def } ifelse \
} loop s 0 i getinterval } def \
/tri { 512 mod 256 sub abs } def \
/ras { /seed exch def /noise exch def /h exch def /w exch def /s w h mul 3 mul string def \
0 1 h 1 sub { /y exch def 0 1 w 1 sub { /x exch def /p y w mul x add 3 mul def \
s p x 255 mul w 1 sub idiv noise 0 gt { rnd noise 2 mul 1 add mod noise sub add } if \
0 max 255 min put \
s p 1 add x 3 mul tri y 2 mul tri add 2 idiv 255 min put \
s p 2 add y 255 mul h 1 sub idiv x y add 5 idiv 7 mod add 255 min put } for } for s } def \
/rd { /n exch def (r) file n string readstring pop } def \
/img { /kind exch def /c exch def /h exch def /w exch def /s w h mul c mul string def \
0 1 h 1 sub { /y exch def 0 1 w 1 sub { /x exch def 0 1 c 1 sub { /k exch def \
s y w mul x add c mul k add \
kind 0 eq { x 255 mul w idiv k 40 mul add y add 255 min } if \
kind 1 eq { rnd } if \
kind 2 eq { x y mul k 7 mul add 3 idiv 256 mod } if \
kind 3 eq { x 8 idiv y 8 idiv add 2 mod 200 mul k 30 mul add 255 min x 7 mul y 3 mul add 32 mod add 255 min } if \
put } for } for } for s } def ";

const FIXTURES: [&str; 3] = ["oils", "blueprint", "chalk"];

fn fnv(data: &[u8]) -> u64 {
    data.iter().fold(0xcbf2_9ce4_8422_2325, |h, &b| {
        (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3)
    })
}

/// What the case files record for `data`.
fn record(data: &[u8]) -> String {
    if data.is_empty() {
        "-".into()
    } else if data.len() <= 300 {
        data.iter().map(|b| format!("{b:02x}")).collect()
    } else {
        format!("len:{}:fnv:{:016x}", data.len(), fnv(data))
    }
}

/// A scratch directory holding the raster fixtures as raw RGB, as the
/// generator writes them for gs.
struct Scratch {
    dir: std::path::PathBuf,
}

impl Scratch {
    fn new(tag: &str) -> Self {
        let dir = common::scratch_dir(tag);
        for name in FIXTURES {
            let png = format!("{}/tests/data/flate/{name}.png", env!("CARGO_MANIFEST_DIR"));
            let bytes = std::fs::read(&png).unwrap_or_else(|e| panic!("read {png}: {e}"));
            let pix = tiny_skia::Pixmap::decode_png(&bytes).expect("fixture decodes");
            // Opaque, so the premultiplied samples are the samples.
            let rgb: Vec<u8> = pix
                .data()
                .chunks(4)
                .flat_map(|p| {
                    assert_eq!(p[3], 255, "{name} is opaque");
                    [p[0], p[1], p[2]]
                })
                .collect();
            std::fs::write(dir.join(format!("{name}.raw")), rgb).unwrap();
        }
        Scratch { dir }
    }

    /// `prog` with its placeholders filled.
    fn program(&self, prog: &str) -> String {
        let path = |p: &Path| p.to_str().unwrap().replace('\\', "\\\\");
        let mut prog = prog
            .replace(
                "ROOT/",
                &format!("{}/", path(Path::new(env!("CARGO_MANIFEST_DIR")))),
            )
            .replace("OUTFILE", &path(&self.dir.join("out.bin")));
        for name in FIXTURES {
            prog = prog.replace(
                &format!("FIXTURE({name})"),
                &path(&self.dir.join(format!("{name}.raw"))),
            );
        }
        prog
    }

    /// What `prog` writes to `%stdout` and to `OUTFILE`.
    fn run(&self, prog: &str) -> (Vec<u8>, Vec<u8>) {
        let out = self.dir.join("out.bin");
        let _ = std::fs::remove_file(&out);
        let mut it = Interp::new();
        it.capture_stdout();
        it.set_write_roots(&[&self.dir]).unwrap();
        let src = format!(
            "{PRELUDE}\n{{ {} }} stopped {{ (\\n%ERR ) print $error /errorname get 40 string cvs print }} if flush",
            self.program(prog)
        );
        it.run_str(&src)
            .unwrap_or_else(|e| panic!("{prog}: {}", it.error_report(&e)));
        (
            it.captured_stdout().to_vec(),
            std::fs::read(&out).unwrap_or_default(),
        )
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn inflate(data: &[u8]) -> Result<Vec<u8>, String> {
    let mut v = Vec::new();
    flate2::read::ZlibDecoder::new(data)
        .read_to_end(&mut v)
        .map_err(|e| e.to_string())?;
    Ok(v)
}

fn cases(file: &str, fields: usize) -> Vec<Vec<String>> {
    let path = format!("{}/tests/data/{file}", env!("CARGO_MANIFEST_DIR"));
    let text = std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("read {path}: {e}"));
    text.lines()
        .filter(|l| !l.starts_with('#') && !l.is_empty())
        .map(|l| {
            let f: Vec<String> = l.split('\t').map(str::to_string).collect();
            assert_eq!(f.len(), fields, "bad line: {l}");
            f
        })
        .collect()
}

/// Every Flate case: pscat's stream inflates to what gs's did, has gs's
/// header, and is within the case's limit of gs's size. The aggregate size
/// over each Effort is within 2 % of gs's too.
#[test]
fn flate_output_inflates_to_gss_and_is_as_small() {
    let scratch = Scratch::new("flate");
    let mut failed = Vec::new();
    // Effort -> (pscat bytes, gs bytes) over every case at that Effort.
    let mut totals: std::collections::BTreeMap<String, (usize, usize)> = Default::default();
    let mut report = Vec::new();
    let all = cases("flate_cases.txt", 6);
    for f in &all {
        let (name, prog, gs_len, header, inflated, limit) = (
            &f[0],
            &f[1],
            f[2].parse::<usize>().unwrap(),
            &f[3],
            &f[4],
            f[5].parse::<f64>().unwrap(),
        );
        let (stdout, got) = scratch.run(prog);
        if !stdout.is_empty() {
            failed.push(format!(
                "{name}: printed {}",
                String::from_utf8_lossy(&stdout)
            ));
            continue;
        }
        let plain = match inflate(&got) {
            Ok(p) => p,
            Err(e) => {
                failed.push(format!("{name}: does not inflate: {e}"));
                continue;
            }
        };
        let plain = format!("len:{}:fnv:{:016x}", plain.len(), fnv(&plain));
        if &plain != inflated {
            failed.push(format!("{name}: inflates to {plain}, gs's to {inflated}"));
        }
        let head: String = got.iter().take(2).map(|b| format!("{b:02x}")).collect();
        if &head != header {
            failed.push(format!("{name}: header {head}, gs's {header}"));
        }
        let ratio = got.len() as f64 / gs_len.max(1) as f64;
        report.push(format!("{name}: {} / {gs_len} = {ratio:.4}", got.len()));
        if got.len() as f64 > gs_len as f64 * limit + 16.0 {
            failed.push(format!(
                "{name}: {} bytes, gs {gs_len} (ratio {ratio:.4} over {limit})",
                got.len()
            ));
        }
        if name.contains("effort ") {
            let effort = name.rsplit("effort ").next().unwrap_or("-1").to_string();
            let t = totals.entry(effort).or_default();
            t.0 += got.len();
            t.1 += gs_len;
        }
    }
    for (effort, (ours, theirs)) in &totals {
        let ratio = *ours as f64 / *theirs as f64;
        report.push(format!(
            "aggregate effort {effort}: {ours} / {theirs} = {ratio:.4}"
        ));
        if ratio > 1.02 {
            failed.push(format!("aggregate effort {effort}: ratio {ratio:.4}"));
        }
    }
    if std::env::var_os("PSCAT_FLATE_REPORT").is_some() {
        eprintln!("{}", report.join("\n"));
    }
    assert!(all.len() > 100, "only {} cases", all.len());
    assert!(failed.is_empty(), "{}", failed.join("\n"));
}

/// pscat's own Flate bytes for a few inputs, so a change of deflater (a
/// miniz_oxide release, or flate2 moving to its zlib-rs backend) is a
/// deliberate change, seen here first.
#[test]
fn flate_output_is_pinned_to_pscats_own_bytes() {
    let scratch = Scratch::new("flate-golden");
    for (data, params, want) in [
        ("300000 7 words", "", "len:92837:fnv:4511dcfa6727c6c8"),
        (
            "(FIXTURE(oils)) 230400 rd",
            "<< /Effort 9 >>",
            "len:162974:fnv:3bdba2d99e36c67b",
        ),
        (
            "200000 3 17 gen",
            "<< /Effort 1 >>",
            "len:26230:fnv:342c13d1d5e62570",
        ),
        (
            "(FIXTURE(chalk)) 230400 rd",
            "<< /Predictor 12 /Colors 3 /Columns 320 >>",
            "len:33310:fnv:5ba7da8c45c7dbf8",
        ),
    ] {
        let (_, got) = scratch.run(&format!(
            "/d {data} def /O (OUTFILE) (w) file def /F O {params} /FlateEncode filter def \
             F d writestring F closefile O closefile"
        ));
        assert_eq!(record(&got), want, "{data} {params}");
    }
}

/// pscat's `FlateDecode` reads pscat's `FlateEncode` back, from a string
/// target, written in pieces with `flushfile` between.
#[test]
fn flate_round_trips_through_flatedecode() {
    let scratch = Scratch::new("flate-rt");
    for (n, kind) in [(0, 0), (1, 2), (5000, 1), (70000, 0), (70000, 3)] {
        for effort in [-1, 0, 1, 9] {
            let prog = format!(
                "/FL true def /d {n} {kind} 3 gen def /S {n} 2 mul 64 add string def \
                 /F S << /Effort {effort} >> /FlateEncode filter def F d 999 W F closefile \
                 /G S /FlateDecode filter def /r {n} 1 add string def \
                 G r readstring pop d eq {{ (ok) }} {{ (BAD) }} ifelse print"
            );
            let (out, _) = scratch.run(&prog);
            assert_eq!(out, b"ok", "n {n} kind {kind} Effort {effort}");
        }
    }
}

/// `flushfile` writes nothing new from the deflater (gs calls `deflate` with
/// `Z_NO_FLUSH`): only the header can have come out before `closefile`.
#[test]
fn flate_flushfile_writes_nothing_new() {
    let scratch = Scratch::new("flate-flush");
    let (out, _) = scratch.run(
        "/F (%stdout) (w) file /FlateEncode filter def F 3000 2 5 gen writestring F flushfile \
         (|) print F closefile",
    );
    assert_eq!(&out[..3], b"\x78\x9c|", "{out:02x?}");
    // An empty filter flushed twice, then closed: the empty stream.
    let (empty, _) = scratch
        .run("/F (%stdout) (w) file /FlateEncode filter def F flushfile F flushfile F closefile");
    assert_eq!(empty, [0x78, 0x9c, 0x03, 0x00, 0x00, 0x00, 0x00, 0x01]);
    assert!(inflate(&out[3..]).is_err());
    let mut whole = vec![0x78, 0x9c];
    whole.extend_from_slice(&out[3..]);
    assert_eq!(inflate(&whole).unwrap().len(), 3000);
}

#[test]
fn flate_parameters_are_checked_as_gs_checks_them() {
    let scratch = Scratch::new("flate-params");
    for (params, want) in [
        ("<< /Effort 10 >>", "rangecheck"),
        ("<< /Effort -2 >>", "rangecheck"),
        ("<< /Effort 6.5 >>", "rangecheck"),
        ("<< /Effort (6) >>", "typecheck"),
        ("<< /Predictor 3 >>", "rangecheck"),
        ("<< /Predictor 12 /BitsPerComponent 3 >>", "rangecheck"),
    ] {
        let (out, _) = scratch.run(&format!("(%stdout) (w) file {params} /FlateEncode filter"));
        assert_eq!(
            String::from_utf8_lossy(&out),
            format!("\n%ERR {want}"),
            "{params}"
        );
    }
    let (out, _) = scratch.run(
        "/F (%stdout) (w) file << /Effort 6.0 >> /FlateEncode filter def F (abc) writestring F closefile",
    );
    assert_eq!(
        out,
        [
            0x78, 0x9c, 0x4b, 0x4c, 0x4a, 0x06, 0x00, 0x02, 0x4d, 0x01, 0x27
        ]
    );
}

/// Every DCT case writes gs's bytes, to `%stdout` and to `OUTFILE`.
#[test]
fn dct_output_is_gss_byte_for_byte() {
    let scratch = Scratch::new("dct");
    let mut failed = Vec::new();
    let all = cases("dct_cases.txt", 4);
    for f in &all {
        let (stdout, file) = scratch.run(&f[1]);
        let (so, fo) = (record(&stdout), record(&file));
        if so != f[2] || fo != f[3] {
            failed.push(format!(
                "{}\n  program: {}\n  gs:    {} / {}\n  pscat: {so} / {fo}",
                f[0], f[1], f[2], f[3]
            ));
        }
    }
    assert!(all.len() > 300, "only {} cases", all.len());
    assert!(
        failed.is_empty(),
        "{} of {} cases differ from gs 10.07.1:\n{}",
        failed.len(),
        all.len(),
        failed.join("\n")
    );
}

/// The Annex K tables, in the PLRM's `HuffTables` layout (16 counts, then
/// the symbols): DC luminance, AC luminance, DC chrominance, AC chrominance.
const STD_HUFF: [&str; 4] = [
    "<00010501010101010100000000000000000102030405060708090A0B>",
    "<0002010303020403050504040000017D01020300041105122131410613516107 \
     227114328191A1082342B1C11552D1F02433627282090A161718191A25262728 \
     292A3435363738393A434445464748494A535455565758595A63646566676869 \
     6A737475767778797A838485868788898A92939495969798999AA2A3A4A5A6A7 \
     A8A9AAB2B3B4B5B6B7B8B9BAC2C3C4C5C6C7C8C9CAD2D3D4D5D6D7D8D9DAE1E2 \
     E3E4E5E6E7E8E9EAF1F2F3F4F5F6F7F8F9FA>",
    "<00030101010101010101010000000000000102030405060708090A0B>",
    "<0002010204040304070504040001027700010203110405213106124151076171 \
     1322328108144291A1B1C109233352F0156272D10A162434E125F11718191A26 \
     2728292A35363738393A434445464748494A535455565758595A636465666768 \
     696A737475767778797A82838485868788898A92939495969798999AA2A3A4A5 \
     A6A7A8A9AAB2B3B4B5B6B7B8B9BAC2C3C4C5C6C7C8C9CAD2D3D4D5D6D7D8D9DA \
     E2E3E4E5E6E7E8E9EAF2F3F4F5F6F7F8F9FA>",
];

/// `HuffTables` takes the PLRM's layout: the Annex K tables given
/// explicitly write the same bytes as the defaults (gs copies the counts one
/// byte off and refuses them: `notes/1685-encode-filters.md`).
#[test]
fn dct_huff_tables_take_the_plrm_layout() {
    let scratch = Scratch::new("dct-huff");
    let enc = |params: &str| {
        scratch
            .run(&format!(
                "/d 40 24 3 1 img def /O (OUTFILE) (w) file def /F O << /Columns 40 /Rows 24 /Colors 3 \
                 {params} >> /DCTEncode filter def F d writestring F closefile O closefile"
            ))
            .1
    };
    let plain = enc("");
    assert!(plain.len() > 500);
    let tables = format!(
        "/HuffTables [ {0} {1} {2} {3} {2} {3} ]",
        STD_HUFF[0], STD_HUFF[1], STD_HUFF[2], STD_HUFF[3]
    );
    assert_eq!(enc(&tables), plain);
    // As arrays of integers too.
    let arrays: Vec<String> = STD_HUFF
        .iter()
        .map(|h| {
            let hex: String = h.chars().filter(|c| c.is_ascii_hexdigit()).collect();
            let v: Vec<String> = (0..hex.len() / 2)
                .map(|i| {
                    u8::from_str_radix(&hex[2 * i..2 * i + 2], 16)
                        .unwrap()
                        .to_string()
                })
                .collect();
            format!("[{}]", v.join(" "))
        })
        .collect();
    let tables = format!(
        "/HuffTables [ {0} {1} {2} {3} {2} {3} ]",
        arrays[0], arrays[1], arrays[2], arrays[3]
    );
    assert_eq!(enc(&tables), plain);
}

/// What `DCTEncode` wrote decodes with pscat's `DCTDecode` to close to the
/// samples: a peak signal-to-noise ratio floor for each colour mode,
/// sampling and quality, and custom Huffman tables decode to the same
/// pixels as the standard ones.
#[test]
fn dct_round_trips_through_dctdecode() {
    let scratch = Scratch::new("dct-rt");
    let decode = |w: usize, h: usize, c: usize, kind: u32, params: &str| -> (Vec<u8>, Vec<u8>) {
        let n = w * h * c;
        let (out, _) = scratch.run(&format!(
            "/d {w} {h} {c} {kind} img def /S {n} 4 mul 2000 add string def \
             /F S << /Columns {w} /Rows {h} /Colors {c} {params} >> /DCTEncode filter def \
             F d writestring F closefile /r {n} string def S /DCTDecode filter r readstring pop pop \
             d print r print"
        ));
        assert_eq!(
            out.len(),
            2 * n,
            "{params}: {}",
            String::from_utf8_lossy(&out)
        );
        (out[..n].to_vec(), out[n..].to_vec())
    };
    let mse = |a: &[u8], b: &[u8]| {
        a.iter()
            .zip(b)
            .map(|(&x, &y)| (f64::from(x) - f64::from(y)).powi(2))
            .sum::<f64>()
            / a.len() as f64
    };
    // The floor as the mean squared error at that PSNR: 255^2 / 10^(dB/10)
    // (40 dB 6.50, 35 dB 20.6, 33 dB 32.6, 25 dB 206, 20 dB 650).
    for (c, kind, params, db, max_mse) in [
        (1, 0, "", 40, 6.50),
        (1, 3, "", 25, 206.0),
        (3, 0, "", 35, 20.6),
        (3, 3, "", 20, 650.0),
        (3, 0, "/ColorTransform 0", 35, 20.6),
        (3, 0, "/HSamples [2 1 1] /VSamples [2 1 1]", 33, 32.6),
        (3, 0, "/QFactor 0.25", 40, 6.50),
        (4, 0, "", 35, 20.6),
        // YCCK reads back since #1728.
        (4, 0, "/ColorTransform 1", 35, 20.6),
        (1, 0, "/Resync 2", 40, 6.50),
    ] {
        let (d, r) = decode(64, 48, c, kind, params);
        let e = mse(&d, &r);
        assert!(
            e <= max_mse,
            "colors {c} kind {kind} {params}: mean squared error {e:.2}, under {db} dB"
        );
    }
    // A DC table with every category at 4 bits, and the chrominance AC
    // table for luminance: other codes, the same coefficients.
    let custom = format!(
        "/HuffTables [ <000000 0C000000000000000000000000 000102030405060708090A0B> {} ]",
        STD_HUFF[3]
    );
    let (_, std) = decode(40, 24, 1, 1, "");
    let (_, other) = decode(40, 24, 1, 1, &custom);
    assert_eq!(std, other);
}

/// `FlateEncode` with a predictor reads back through `FlateDecode` with the
/// same parameters (#1704 made `FlateDecode` undo them).
#[test]
fn predicted_flate_round_trips_through_flatedecode() {
    let scratch = Scratch::new("flate-pred");
    for params in [
        "/Predictor 2 /Colors 3 /Columns 320",
        "/Predictor 11 /Colors 3 /Columns 320",
        "/Predictor 12 /Colors 3 /Columns 320",
        "/Predictor 15 /Colors 3 /Columns 320",
        "/Predictor 14 /Colors 1 /Columns 960 /BitsPerComponent 8",
    ] {
        let (out, _) = scratch.run(&format!(
            "/d (FIXTURE(chalk)) 230400 rd def /S 300000 string def \
             /F S << {params} >> /FlateEncode filter def F d writestring F closefile \
             /G S << {params} >> /FlateDecode filter def /r 230401 string def \
             G r readstring pop d eq {{ (ok) }} {{ (BAD) }} ifelse print"
        ));
        assert_eq!(out, b"ok", "{params}: {}", String::from_utf8_lossy(&out));
    }
}

/// A `QuantTables` value that is infinite as a C `float`, times a `QFactor`
/// of 0, is NaN: taken as 1, not a table entry of 0 (Codex, PR #1721).
#[test]
fn dct_a_nan_quant_value_is_one() {
    let scratch = Scratch::new("dct-nan");
    let (out, file) = scratch.run(
        "/O (OUTFILE) (w) file def /F O << /Columns 8 /Rows 8 /Colors 1 /QFactor 0 \
         /QuantTables [ [ 1e100 63 { 1 } repeat ] ] >> /DCTEncode filter def \
         F 64 string writestring F closefile O closefile",
    );
    assert_eq!(out, b"");
    // The DQT entries: all 1.
    let dqt = file
        .windows(5)
        .position(|w| w == [0xff, 0xdb, 0, 67, 0])
        .unwrap();
    assert!(file[dqt + 5..dqt + 69].iter().all(|&q| q == 1));
}
