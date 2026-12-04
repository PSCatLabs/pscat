//! Decode filters whose data source is a procedure (#1697): PLRM 3.13.1 lets
//! a filter's source be a file, a string or a procedure that the filter calls
//! each time it runs out of data, an empty string ending it. Byte for byte
//! (and call for call) as Ghostscript 10.07.1 does it.
//!
//! `tests/data/proc_source_cases.txt` holds the cases, written by
//! `scripts/gen_proc_source_cases.py`: each is a program that leaves a
//! filter, made over a procedure handing out its data in pieces, on the
//! stack; what gs 10.07.1 read from it and how many times it called the
//! procedure are pinned (CI has an older gs, so they are never measured
//! live). `notes/1697-decode-procedure-source.md` says what was measured.

mod common;

use pscat::Interp;

/// Keep in step with `PROLOGUE` in `scripts/gen_proc_source_cases.py`.
const PROLOGUE: &str = "/h (0123456789abcdef) def /RS 4096 def /ci 0 def /pos 0 def /szs [ 1 ] def \
/P { /ci ci 1 add def /left src length pos sub def left 0 le { () } { \
szs ci 1 sub szs length mod get left 2 copy gt { exch } if pop /k exch def \
src pos k getinterval /pos pos k add def } ifelse } def ";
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

/// What the cases file records for `data`, what followed it (`%ERR name`)
/// and the call count.
fn record(data: &[u8], printed: &str) -> String {
    let (err, calls) = printed
        .rsplit_once("|c=")
        .expect("the call count is printed");
    let body: String = if data.len() <= 120 {
        data.iter().map(|b| format!("{b:02x}")).collect()
    } else {
        format!("len:{}:fnv:{:016x}", data.len(), fnv(data))
    };
    let body = if body.is_empty() { "-".into() } else { body };
    format!("{body}{err}|c={calls}")
}

/// Run a case: what it decoded (written to `out` as it went, so the bytes
/// before an error are there too) and what it printed.
fn run(prog: &str, out: &std::path::Path) -> String {
    let _ = std::fs::remove_file(out);
    let mut it = Interp::new();
    it.capture_stdout();
    it.set_write_roots(&[out.parent().unwrap()]).unwrap();
    let src = format!(
        "/OUT ({}) def {{ {PROLOGUE}{prog}{EPILOGUE} }} stopped \
         {{ (%ERR ) print $error /errorname get 40 string cvs print \
         /o where {{ pop o closefile }} if }} if (|c=) print ci 20 string cvs print flush",
        out.display().to_string().replace('\\', "\\\\")
    );
    it.run_str(&src)
        .unwrap_or_else(|e| panic!("{prog}: {}", it.error_report(&e)));
    let data = std::fs::read(out).unwrap_or_default();
    record(&data, &String::from_utf8_lossy(it.captured_stdout()))
}

/// An `out` case: the program prints what it means to show; the record is
/// the printed text, anything but printable ASCII escaped as `\xNN`.
fn run_out(prog: &str) -> String {
    let mut it = Interp::new();
    it.capture_stdout();
    let src = format!(
        "{{ {PROLOGUE}{prog} }} stopped \
         {{ (%ERR ) print $error /errorname get 40 string cvs print }} if \
         (|c=) print ci 20 string cvs print flush"
    );
    it.run_str(&src)
        .unwrap_or_else(|e| panic!("{prog}: {}", it.error_report(&e)));
    let printed = it.captured_stdout();
    let (text, calls) = printed.split_at(
        printed
            .windows(3)
            .rposition(|w| w == b"|c=")
            .expect("the call count is printed"),
    );
    let mut esc = String::new();
    for &b in text {
        if (32..127).contains(&b) {
            esc.push(b as char);
        } else {
            esc.push_str(&format!("\\x{b:02x}"));
        }
    }
    format!("{esc}{}", String::from_utf8_lossy(calls))
}

#[test]
fn every_case_decodes_as_ghostscript_decodes() {
    let path = format!(
        "{}/tests/data/proc_source_cases.txt",
        env!("CARGO_MANIFEST_DIR")
    );
    let text = std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("read {path}: {e}"));
    let dir = common::scratch_dir("proc-source");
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
        let mut got = if f[0].starts_with("out ") {
            run_out(f[1])
        } else {
            run(f[1], &out)
        };
        let mut want = f[2].to_string();
        if f[0].starts_with("dct") {
            // The pixels are pscat's decoder's, not gs's: length and calls.
            for r in [&mut got, &mut want] {
                if let Some(at) = r.find(":fnv:") {
                    let end = r.find('|').unwrap();
                    r.replace_range(at..end, "");
                }
            }
        }
        if got != want {
            let prog: String = f[1].chars().take(300).collect();
            failed.push(format!(
                "{}\n  program: {prog}\n  gs:    {want}\n  pscat: {got}",
                f[0]
            ));
        }
    }
    let _ = std::fs::remove_dir_all(&dir);
    assert!(n > 300, "only {n} cases");
    assert!(
        failed.is_empty(),
        "{} of {n} cases differ from gs 10.07.1:\n{}",
        failed.len(),
        failed.join("\n")
    );
}

/// What `prog` printed, or its error's name after what it printed.
fn printed(prog: &str) -> String {
    let mut it = Interp::new();
    it.capture_stdout();
    let src = format!(
        "{{ {PROLOGUE}{prog} }} stopped \
         {{ (%ERR ) print $error /errorname get 40 string cvs print }} if flush"
    );
    it.run_str(&src)
        .unwrap_or_else(|e| panic!("{prog}: {}", it.error_report(&e)));
    String::from_utf8_lossy(it.captured_stdout()).into_owned()
}

fn hex(data: &[u8]) -> String {
    data.iter().map(|b| format!("{b:02x}")).collect()
}

fn zlib(data: &[u8]) -> Vec<u8> {
    use std::io::Write as _;
    let mut z = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::default());
    z.write_all(data).expect("compress in memory");
    z.finish().expect("compress in memory")
}

/// The bytes a filter yields, read to its end and printed as hex: made over a
/// string, and over a procedure handing the same data out in pieces.
fn decoded(source: &str, filter: &str, pieces: &str) -> (String, String) {
    let tail = " /f exch def /buf 4096 string def \
         { f buf readstring exch { dup -4 bitshift h exch 1 getinterval print \
         15 and h exch 1 getinterval print } forall not { exit } if } loop";
    let from_string = printed(&format!("{source} {filter} {tail}"));
    let from_proc = printed(&format!(
        "{pieces} {source} /src exch def {{ P }} {filter} {tail}"
    ));
    (from_string, from_proc)
}

/// A JPEG is decoded by pscat's decoder from a procedure source exactly as it
/// is from a string (the procedure-source cases compare its length with gs's,
/// not its pixels, since the two decoders round differently). Also the
/// decoders whose procedure-source cases are pinned against gs, here against
/// pscat's own string-source reads, over every piece size from 1 to 9.
#[test]
fn a_procedure_source_gives_the_bytes_a_string_source_does() {
    let jpeg = std::fs::read(format!(
        "{}/tests/data/sphere.jpg",
        env!("CARGO_MANIFEST_DIR")
    ))
    .unwrap();
    let plain: Vec<u8> = (0..700u32).map(|i| (i * 7 % 251) as u8).collect();
    let sources = [
        (format!("<{}>", hex(&jpeg)), "/DCTDecode filter".to_string()),
        (
            format!("<{}>", hex(&zlib(&plain))),
            "/FlateDecode filter".to_string(),
        ),
        (
            format!("<{}>", hex(&zlib(&plain))),
            "<< /Predictor 12 /Colors 1 /Columns 20 >> /FlateDecode filter".to_string(),
        ),
        (
            "(4a4B 4c>)".to_string(),
            "/ASCIIHexDecode filter".to_string(),
        ),
    ];
    for (source, filter) in &sources {
        for size in 1..=9 {
            let (s, p) = decoded(source, filter, &format!("/szs [ {size} ] def"));
            assert!(
                !s.is_empty() || filter.contains("Hex"),
                "{filter} decoded nothing"
            );
            assert_eq!(s, p, "{filter} in pieces of {size}");
        }
    }
}

/// `image`, `imagemask` and `colorimage` read their data from a filter whose
/// source is a procedure, a piece at a time, as they do from one over a
/// string: the same pixels. The step of the image frame that finds the source
/// dry is run again after the procedure, so no sample is lost or read twice.
#[test]
fn images_read_a_procedure_source_like_a_string_source() {
    let rows: Vec<u8> = (0..16 * 16u32).map(|i| (i * 5 % 256) as u8).collect();
    // The filter reads hex digits as text: a string of them.
    let hex_data = format!("({}>)", hex(&rows));
    let flate = format!("<{}>", hex(&zlib(&rows)));
    let render = |setup: &str, body: &str| -> Vec<u8> {
        let mut it = Interp::with_page(60, 60).expect("test page");
        it.run_str(&format!(
            "{PROLOGUE} {setup} 2 2 translate 56 56 scale {body}"
        ))
        .unwrap_or_else(|e| panic!("{body}: {}", it.error_report(&e)));
        it.gfx().pixmap.data().to_vec()
    };
    for (src, filter) in [(&hex_data, "/ASCIIHexDecode"), (&flate, "/FlateDecode")] {
        // Each image has a source of its own: the procedure starts its data
        // over before each filter is made.
        let image = |source: &str, again: &str| {
            format!(
                "16 16 8 [16 0 0 -16 0 16] {again} {source} {filter} filter image \
                 16 16 true [16 0 0 -16 0 16] {again} {source} {filter} filter imagemask \
                 16 16 8 [16 0 0 -16 0 16] {again} {source} {filter} filter false 1 colorimage"
            )
        };
        let by_string = render("", &image(src, ""));
        assert!(
            by_string.iter().any(|&b| b != 255),
            "{filter} painted nothing"
        );
        for size in [1, 3, 7, 100] {
            let by_proc = render(
                &format!("/szs [ {size} ] def /src {src} def"),
                &image("{ P }", "/pos 0 def"),
            );
            let differing = by_string
                .iter()
                .zip(&by_proc)
                .filter(|(a, b)| a != b)
                .count();
            assert_eq!(differing, 0, "{filter} in pieces of {size}");
        }
    }
}

/// Consumers that cannot start over when the source runs dry (`readreals`,
/// `eexec`, a mesh's `DataSource`, ...) raise `ioerror`, and the signal that
/// asks the interpreter to run the procedure never reaches the program.
#[test]
fn a_reader_that_cannot_start_over_says_ioerror() {
    let make = "/szs [ 3 ] def /src (abcdefghijklmnopqrstuvwxyz) def { P } 0 () /SubFileDecode filter /f exch def ";
    for read in ["f 4 readreals pop", "f eexec"] {
        let out = printed(&format!("{make} {read}"));
        assert_eq!(out, "%ERR ioerror", "{read}");
    }
    // The same readers over a string source are unaffected: `readreals`
    // reads its four numbers.
    let out = printed(
        "(abcdefghijklmnopqrstuvwxyzabcdefghijklmnopqrstuv) 0 () /SubFileDecode filter \
         4 readreals length =",
    );
    assert_eq!(out, "4\n");
}

/// A program that catches the error a procedure's result raises can read
/// again; the signal for "run the procedure" is never an error to it.
#[test]
fn stopped_never_sees_the_request_for_the_procedure() {
    let out = printed(
        "/szs [ 2 ] def /src (abcdef) def { P } 0 () /SubFileDecode filter /f exch def \
         { f 5 string readstring pop == } stopped { (stopped) = } if \
         { f 5 string readstring pop == } stopped { (stopped) = } if",
    );
    assert_eq!(out, "(abcde)\n(f)\n");
}
