//! The encode filters (#1685): `NullEncode`, `ASCIIHexEncode`,
//! `ASCII85Encode`, `RunLengthEncode` and `LZWEncode`, byte for byte as
//! Ghostscript 10.07.1 writes them.
//!
//! `tests/data/encode_cases.txt` holds the cases, written by
//! `scripts/gen_encode_cases.py`: each is a program and everything gs 10.07.1
//! wrote to `%stdout` running it (CI has an older gs, so the values are
//! pinned, never measured live). They cover every size around the buffer and
//! line boundaries, writes of one byte and of odd chunks with `flushfile`
//! between, output interleaved with `print` (where the filter's buffer and
//! `%stdout`'s decide what comes out when), chains of filters, string and
//! disk targets, ASCII85's `%%` and `%!` line starts, and the operand checks.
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

#[test]
fn a_string_written_to_itself_through_a_filter_does_not_panic() {
    let out = run(
        "/S 20 string def S 0 (abc) putinterval S /NullEncode filter dup S writestring closefile S 0 3 getinterval print",
        "unused",
    );
    assert_eq!(out, b"abc");
}

#[test]
fn flate_dct_and_ccitt_encode_are_still_undefined() {
    for name in ["FlateEncode", "DCTEncode", "CCITTFaxEncode"] {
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
