//! The FontSetInit procedure set and the Level 3 resource categories around it
//! (#1740). pscat cannot load a CFF font set (`src/ops/fontsetinit.rs` says
//! why), so what is pinned here is what it does instead: `StartData` and
//! `ReadData` read exactly the bytes gs reads and stop with `invalidfont`,
//! leaving the program's text where gs leaves it. The names and errors of the
//! categories themselves are in `tests/resource_categories.rs`, which runs gs
//! too; this file has the parts that are pscat's own.

use std::process::Command;

mod common;

use common::CommandDeadline as _;
use pscat::{Interp, Limits, PsError};

/// A valid CFF font set holding one font, `TestCFF` with two glyphs (made
/// with fontTools; gs 10.07.1 loads it as a FontType 2 font).
const CFF: [u8; 81] = [
    0x01, 0x00, 0x04, 0x01, 0x00, 0x01, 0x01, 0x01, 0x08, 0x54, 0x65, 0x73, 0x74, 0x43, 0x46, 0x46,
    0x00, 0x01, 0x01, 0x01, 0x12, 0xf8, 0x1b, 0x02, 0xef, 0x8b, 0xf8, 0x88, 0xf9, 0x50, 0x05, 0xbf,
    0x0f, 0x8b, 0xdc, 0x12, 0xc2, 0x11, 0x00, 0x01, 0x01, 0x01, 0x08, 0x54, 0x65, 0x73, 0x74, 0x43,
    0x46, 0x46, 0x00, 0x00, 0x00, 0x00, 0x22, 0x00, 0x02, 0x01, 0x01, 0x0b, 0x15, 0xf8, 0x88, 0xef,
    0x16, 0xf8, 0x24, 0xf9, 0x50, 0x06, 0x0e, 0xf8, 0xec, 0xef, 0x16, 0xf8, 0x24, 0xf9, 0x50, 0x06,
    0x0e,
];

/// A program file: the header, the bytes `data`, then what follows them. It
/// is run as a file object under `stopped`, so an error ends that run and the
/// main program can run the file again from where the scanner stopped.
fn program(header: &str, data: &[u8], rest: &str) -> Vec<u8> {
    let mut p = header.as_bytes().to_vec();
    p.extend_from_slice(data);
    p.extend_from_slice(rest.as_bytes());
    p
}

/// The driver: run the file once under `stopped`, print whether it stopped
/// and why, and run what is left of it a second time (a file that ran to its
/// end is finished, and the second run is an error `stopped` catches).
fn driver(path: &str) -> String {
    format!(
        "/f ({path}) (r) file def \
         f cvx stopped {{ $error /errorname get = }} {{ (ran) = }} ifelse clear \
         {{ countdictstack 3 le {{ exit }} if end }} loop \
         f cvx stopped pop\n"
    )
}

fn run_pscat(prog: &[u8], tag: &str) -> String {
    let dir = common::scratch_dir(tag);
    let path = dir.join("prog.ps");
    std::fs::write(&path, prog).expect("write the program");
    let mut it = Interp::new();
    it.capture_stdout();
    let r = it.run_str(&driver(&common::ps_path(&path)));
    let out = String::from_utf8_lossy(it.captured_stdout()).into_owned();
    let _ = std::fs::remove_dir_all(&dir);
    r.unwrap_or_else(|e| panic!("run failed: {}", it.error_report(&e)));
    out
}

fn run_gs(prog: &[u8], tag: &str) -> Option<String> {
    if !common::gs_available() {
        return None;
    }
    let dir = common::scratch_dir(tag);
    let path = dir.join("prog.ps");
    std::fs::write(&path, prog).expect("write the program");
    let main = dir.join("main.ps");
    std::fs::write(&main, driver(&common::ps_path(&path))).expect("write the driver");
    let out = Command::new("gs")
        .args(["-q", "-dNOSAFER", "-dNODISPLAY", "-dBATCH"])
        .arg(&main)
        .output_deadline()
        .expect("run gs");
    let _ = std::fs::remove_dir_all(&dir);
    assert!(out.status.success(), "gs failed");
    Some(String::from_utf8_lossy(&out.stdout).into_owned())
}

const BEGIN: &str = "/FontSetInit /ProcSet findresource begin (MySet) 81 StartData ";
const AFTER: &str = "\n(resumed) =\n";

#[test]
fn start_data_reads_exactly_the_bytes_of_the_font_set_and_the_program_resumes() {
    let prog = program(BEGIN, &CFF, AFTER);
    // gs loads the font and the file runs on (so `resumed` comes before the
    // driver's `ran`); pscat stops at `StartData` and the second run scans on
    // from the same place. Either way the text after the font set is run once,
    // as a program, and nothing of the bytes is.
    let got = run_pscat(&prog, "fontsetinit_resume");
    assert_eq!(got, "invalidfont\nresumed\n");
    if let Some(gs) = run_gs(&prog, "fontsetinit_resume_gs") {
        assert_eq!(gs, "resumed\nran\n");
    }
}

#[test]
fn start_data_takes_what_the_length_says_and_no_more() {
    // Six bytes of text a scanner would choke on (an unbalanced string and a
    // procedure close), then a marker. gs stops with `rangecheck` on these
    // (they are not a CFF); the bytes are consumed all the same.
    let prog = program(
        "/FontSetInit /ProcSet findresource begin (MySet) 6 StartData ",
        b"((}}}}",
        "\n(resumed) =\n",
    );
    assert_eq!(
        run_pscat(&prog, "fontsetinit_six"),
        "invalidfont\nresumed\n"
    );
    if let Some(gs) = run_gs(&prog, "fontsetinit_six_gs") {
        assert_eq!(gs, "rangecheck\nresumed\n");
    }
}

#[test]
fn start_data_with_no_length_reads_nothing() {
    for n in ["0", "-5"] {
        let prog = program(
            &format!("/FontSetInit /ProcSet findresource begin (MySet) {n} StartData "),
            b"",
            "(resumed) =\n",
        );
        assert_eq!(
            run_pscat(&prog, "fontsetinit_none"),
            "invalidfont\nresumed\n",
            "length {n}"
        );
        // gs reads nothing either, then its parser says `rangecheck`.
        if let Some(gs) = run_gs(&prog, "fontsetinit_none_gs") {
            assert_eq!(gs, "rangecheck\nresumed\n", "gs, length {n}");
        }
    }
}

#[test]
fn start_data_past_the_end_of_the_file_reads_to_the_end_and_stops() {
    let prog = program(
        "/FontSetInit /ProcSet findresource begin (MySet) 99999 StartData ",
        b"short",
        "",
    );
    assert_eq!(run_pscat(&prog, "fontsetinit_eof"), "invalidfont\n");
}

#[test]
fn start_data_leaves_its_operands_and_the_dictionary_stack_when_it_stops() {
    let mut it = Interp::new();
    it.capture_stdout();
    it.run_str("countdictstack = /FontSetInit /ProcSet findresource begin")
        .expect("run");
    // `abc` are the 3 bytes; the error puts back the operands the call took.
    assert_eq!(
        it.run_source(b"(X) 3 StartData abc"),
        Err(PsError::InvalidFont)
    );
    it.run_str("countdictstack = count = pstack").expect("run");
    let out = String::from_utf8_lossy(it.captured_stdout()).into_owned();
    assert_eq!(out, "3\n4\n2\n3\n(X)\n", "one dictionary begun, (X) 3 back");
}

#[test]
fn read_data_reads_its_file_to_the_end_and_stops() {
    let mut it = Interp::new();
    it.capture_stdout();
    it.run_str(
        "/FontSetInit /ProcSet findresource begin \
         /f (0102 0304>) /ASCIIHexDecode filter def \
         { (MySet) f false false ReadData } stopped { $error /errorname get = } if clear \
         f read == end",
    )
    .expect("run");
    assert_eq!(it.captured_stdout(), b"invalidfont\nfalse\n");
}

#[test]
fn a_font_set_is_not_loaded_and_no_font_or_resource_is_left_behind() {
    let mut it = Interp::new();
    it.capture_stdout();
    it.run_str(&format!(
        "/FontSetInit /ProcSet findresource begin \
         /f ({}) /ASCIIHexDecode filter def \
         {{ (MySet) f false false ReadData }} stopped pop clear end \
         /MySet /FontSet resourcestatus == /TestCFF FontDirectory exch known ==",
        CFF.iter().map(|b| format!("{b:02x}")).collect::<String>() + ">"
    ))
    .expect("run");
    assert_eq!(it.captured_stdout(), b"false\nfalse\n");
}

#[test]
fn start_data_is_charged_for_the_bytes_it_reads_and_stops_at_the_step_limit() {
    // 4 MiB is 4096 steps at a step per KiB; the cap is 1000.
    let mut prog = b"/FontSetInit /ProcSet findresource begin (MySet) 4194304 StartData ".to_vec();
    prog.resize(prog.len() + (4 << 20), b' ');
    let mut it = Interp::new();
    it.set_limits(Limits::none().with_max_steps(1000))
        .expect("no memory limit");
    let err = it.run_source(&prog).expect_err("the cap stops it");
    assert_eq!(err, PsError::StepsExceeded);
    assert!(it.steps_used() > 0, "the bytes were counted");
    assert!(
        it.error_report(&err)
            .contains("OffendingCommand: StartData;"),
        "stopped inside StartData: {}",
        it.error_report(&err)
    );
}

#[test]
fn start_data_under_a_cap_that_fits_reads_on_to_invalidfont() {
    let mut prog = b"/FontSetInit /ProcSet findresource begin (MySet) 65536 StartData ".to_vec();
    prog.resize(prog.len() + 65536, b' ');
    let mut it = Interp::new();
    it.set_limits(Limits::none().with_max_steps(100_000))
        .expect("no memory limit");
    assert_eq!(it.run_source(&prog), Err(PsError::InvalidFont));
    assert!(it.steps_used() >= 64, "a step per KiB of the 64 read");
}

/// A program run through an `ASCIIHexDecode` filter whose data comes from a
/// procedure, in 1000-character pieces: `StartData` for 20000 bytes runs dry
/// many times, and each retry must carry on where the last stopped. What the
/// scanner finds next is `RESUMED` (Codex's round 1 finding on PR #1834).
fn chunked_filter_program() -> String {
    let mut text = b"/FontSetInit /ProcSet findresource begin (MySet) 20000 StartData ".to_vec();
    text.extend((0..20000u32).map(|i| (i % 251) as u8));
    text.extend_from_slice(b"RESUMED");
    let hex: String = text.iter().map(|b| format!("{b:02x}")).collect();
    let chunks: Vec<String> = hex
        .as_bytes()
        .chunks(1000)
        .map(|c| format!("({})", std::str::from_utf8(c).unwrap()))
        .collect();
    format!(
        "/chunks [ {} ] def /i 0 def \
         /F {{ i chunks length lt {{ chunks i get /i i 1 add def }} {{ () }} ifelse }} \
         /ASCIIHexDecode filter def \
         countdictstack /d0 exch def \
         {{ F cvx exec }} stopped {{ $error /errorname get = }} {{ (ran) = }} ifelse clear \
         {{ countdictstack d0 le {{ exit }} if end }} loop \
         F 7 string readstring pop =\n",
        chunks.join(" ")
    )
}

#[test]
fn start_data_through_a_procedure_filter_keeps_its_count_across_retries() {
    let prog = chunked_filter_program();
    let mut it = Interp::new();
    it.capture_stdout();
    it.run_str(&prog)
        .unwrap_or_else(|e| panic!("{}", it.error_report(&e)));
    let out = String::from_utf8_lossy(it.captured_stdout()).into_owned();
    assert_eq!(out, "invalidfont\nRESUMED\n");
    if common::gs_available() {
        let dir = common::scratch_dir("fontsetinit_chunked");
        let main = dir.join("main.ps");
        std::fs::write(&main, &prog).expect("write the program");
        let g = Command::new("gs")
            .args(["-q", "-dNOSAFER", "-dNODISPLAY", "-dBATCH"])
            .arg(&main)
            .output_deadline()
            .expect("run gs");
        let _ = std::fs::remove_dir_all(&dir);
        // gs says `rangecheck` for bytes that are not a CFF (the deviations
        // table in the notes); where the scanner resumes is the same.
        let g = String::from_utf8_lossy(&g.stdout).into_owned();
        assert_eq!(g, "rangecheck\nRESUMED\n", "gs");
    }
}

#[test]
fn the_empty_categories_are_empty_here() {
    // gs 10.07.1 lists 354 `OutputDevice` instances (one per device it was
    // built with) and two `IdiomSet` files. pscat has no device to select and
    // no idiom recognition, so both are empty; `findresource` says so.
    let mut it = Interp::new();
    it.capture_stdout();
    it.run_str(
        "[/IdiomSet /ControlLanguage /OutputDevice /Localization /PDL /HWOptions /FontSet] \
         { /lc exch def 0 (*) { pop 1 add } 40 string lc resourceforall = } forall \
         /pdfwrite /OutputDevice resourcestatus = \
         /Pscript5Idiom /IdiomSet resourcestatus =",
    )
    .expect("run");
    assert_eq!(it.captured_stdout(), b"0\n0\n0\n0\n0\n0\n0\nfalse\nfalse\n");
}
