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
        let mut got = run(f[1], &out);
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
