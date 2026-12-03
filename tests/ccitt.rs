//! `CCITTFaxDecode` (#1277): the T.4 and T.6 decoder, as Ghostscript 10.07.1 runs it.
//!
//! `tests/data/ccitt_cases.txt` holds the cases, written by
//! `scripts/gen_ccitt_cases.py`: images encoded by gs's `CCITTFaxEncode` and by
//! libtiff, streams with a bit flipped or a byte cut, and short ones written
//! by hand, each with what gs 10.07.1 gave for it. A `D` line decodes a
//! string and reads the filter to its end (the bytes, and the error that
//! stopped it); an `F` line gives the filter the program's own file and says
//! what the program reads after the data, so that a filter that takes a byte
//! too many or too few shows. `the_cases_agree_with_ghostscript` re-measures a
//! sample with `gs` when it is installed.
//!
//! `DEVIATIONS` are the cases where pscat answers differently on purpose;
//! `notes/1277-ccittfaxdecode.md` says why.

mod common;

use pscat::{Interp, PsError};

const PRELUDE: &str = r"
/drain { /f exch def /o 400000 string def /n 0 def
  { { f read not {exit} if o n 3 -1 roll put /n n 1 add def } loop } stopped
  { $error /errorname get } { /none } ifelse
  o 0 n getinterval exch } def
/hexs { /s exch def /r s length 2 mul string def
  0 1 s length 1 sub { /i exch def s i get 16 2 string cvrs /h exch def
    h length 1 eq { r i 2 mul 48 put r i 2 mul 1 add h 0 get put }
                  { r i 2 mul h 0 get put r i 2 mul 1 add h 1 get put } ifelse } for r } def
/tk { currentfile token pop } def
";

struct Case {
    kind: char,
    params: String,
    data: String,
    want: Vec<String>,
}

fn cases() -> Vec<Case> {
    let path = format!("{}/tests/data/ccitt_cases.txt", env!("CARGO_MANIFEST_DIR"));
    std::fs::read_to_string(&path)
        .unwrap_or_else(|e| panic!("read {path}: {e}"))
        .lines()
        .filter(|l| !l.starts_with('#') && !l.is_empty())
        .map(|l| {
            let f: Vec<&str> = l.split('\t').collect();
            Case {
                kind: f[0].chars().next().unwrap(),
                params: f[1].to_string(),
                data: f[2].to_string(),
                want: f[3..].iter().map(|s| s.to_string()).collect(),
            }
        })
        .collect()
}

/// What pscat gives for a case, in the form the file records.
fn pscat_answer(c: &Case) -> Vec<String> {
    let mut it = Interp::with_page(10, 10).expect("test page");
    match c.kind {
        'D' | 'H' => {
            let source = if c.kind == 'H' {
                format!("({}>) /ASCIIHexDecode filter", c.data)
            } else {
                format!("<{}>", c.data)
            };
            let src = format!(
                "{PRELUDE} {source} << {} >> /CCITTFaxDecode filter drain exch hexs",
                c.params
            );
            it.run_str(&src)
                .unwrap_or_else(|e| panic!("{}: {}", c.params, it.error_report(&e)));
            let hex = it.pop().unwrap().repr();
            let err = it.pop().unwrap().repr();
            // `hexs` leaves the string on top, the error name under it.
            let hex = hex.trim_matches(|ch| ch == '(' || ch == ')').to_string();
            vec![
                if hex.is_empty() { "-".into() } else { hex },
                err.trim_start_matches('/').into(),
            ]
        }
        'R' => {
            // Read `n` bytes of output, then count what is left of the
            // program's file: the data and 16 bytes of text came after the
            // `exec`, and nothing else.
            let n = &c.want[0];
            let mut prog = format!(
                "{{ currentfile << {} >> /CCITTFaxDecode filter {n} string readstring pop pop \
                 currentfile 100000 string readstring pop length }} exec\n",
                c.params
            )
            .into_bytes();
            prog.extend(hex_bytes(&c.data));
            prog.extend(b"TRAILERTRAILERxx");
            it.run_source(&prog).expect("the read runs");
            vec![n.clone(), it.pop().unwrap().repr()]
        }
        _ => {
            let mut prog = format!(
                "{PRELUDE}currentfile << {} >> /CCITTFaxDecode filter drain\n",
                c.params
            )
            .into_bytes();
            prog.extend(hex_bytes(&c.data));
            prog.extend(b"tk\nNEXT\n");
            let r = it.run_source(&prog);
            match r {
                Ok(()) => vec![it.pop().map(|o| o.repr()).unwrap_or_default()],
                Err(PsError::Undefined(_)) => vec!["error:undefined".into()],
                Err(e) => vec![format!("error:{}", e.name())],
            }
        }
    }
}

fn hex_bytes(h: &str) -> Vec<u8> {
    (0..h.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&h[i..i + 2], 16).unwrap())
        .collect()
}

/// `(params, data, what pscat gives)` for the cases where pscat answers
/// differently from gs on purpose (the file holds gs's answer). Each is a
/// damaged stream, where gs decodes something and pscat stops with an
/// `ioerror` or the other way about:
///
/// * a vertical code that lands left of the last change, or left of the row
///   (a corrupt 2D row; gs gives a row of no particular meaning);
/// * the mixed one- and two-dimensional mode (`K > 0`) with its rows damaged
///   so that an EOL and a tag bit cannot be told from data.
const DEVIATIONS: &[(&str, &str, &[&str])] = &[
    (
        "/K -1 /Columns 7 /Rows 4",
        "26b6466aa0020020",
        &["1F01", "ioerror"],
    ),
    (
        "/K 3 /Columns 1 /Rows 8",
        "1d50eb9aac006003001800c0060030",
        &["FF7F", "ioerror"],
    ),
    (
        "/K 3 /Columns 31 /Rows 8 /EncodedByteAlign true",
        "1a8026b91c330035069098720c0ff943c0c32e181800c006003001800c",
        &[
            "FFFFFFFFFFFFFFFF20000001000000011000040110000501F83FFFFFFFFFFFFFFFFFFFFF",
            "none",
        ],
    ),
    (
        "/K 3 /Columns 10 /Rows 8",
        "35e6a471ca1c25a226a133514751800c006003001800c006",
        &["3FFF", "ioerror"],
    ),
];

#[test]
fn the_cases_give_what_gs_gives() {
    let mut bad = Vec::new();
    let all = cases();
    assert!(all.len() > 500, "the case file is read");
    for c in &all {
        let got = pscat_answer(c);
        let want: Vec<String> = match DEVIATIONS
            .iter()
            .find(|(p, d, _)| *p == c.params && *d == c.data)
        {
            Some((_, _, own)) => own.iter().map(|s| s.to_string()).collect(),
            None => c.want.clone(),
        };
        if got != want {
            bad.push(format!(
                "{} {} data {}\n  gs    {:?}\n  pscat {:?}",
                c.kind, c.params, c.data, want, got
            ));
        }
    }
    assert!(
        bad.is_empty(),
        "{} cases differ:\n{}",
        bad.len(),
        bad.join("\n")
    );
}

/// Run `src` and say how it ended: `ok`, or the error name.
fn ends(src: &str) -> String {
    let mut it = Interp::with_page(10, 10).expect("test page");
    match it.run_str(src) {
        Ok(()) => "ok".into(),
        Err(e) => e.name().into(),
    }
}

#[test]
fn the_parameter_dictionary_is_checked_as_gs_checks_it() {
    // (the entries, what gs 10.07.1 does making the filter); each key is
    // checked for its type and its range before the filter is made.
    let table: &[(&str, &str)] = &[
        ("/Columns 1", "ok"),
        ("/Columns 54613333", "ok"),
        ("/Columns 54613334", "rangecheck"),
        ("/Columns -1", "rangecheck"),
        ("/Columns 1.5", "typecheck"),
        ("/Columns 8.0", "typecheck"),
        ("/Columns (a)", "typecheck"),
        ("/Columns 2000000000", "rangecheck"),
        ("/K 1000000", "ok"),
        ("/K -1000000", "ok"),
        ("/K -5", "ok"),
        ("/K 1000001", "rangecheck"),
        ("/K -1000001", "rangecheck"),
        ("/K 1.5", "typecheck"),
        ("/K 2.0", "typecheck"),
        ("/K (a)", "typecheck"),
        ("/Rows 1000000", "ok"),
        ("/Rows 1000001", "rangecheck"),
        ("/Rows -1", "rangecheck"),
        ("/Rows 1.5", "typecheck"),
        ("/Rows (a)", "typecheck"),
        ("/EndOfLine 1", "typecheck"),
        ("/EndOfLine (a)", "typecheck"),
        ("/BlackIs1 1", "typecheck"),
        ("/EncodedByteAlign null", "typecheck"),
        ("/EndOfBlock 0", "typecheck"),
        ("/DamagedRowsBeforeError 3", "ok"),
        ("/DamagedRowsBeforeError 1000000", "ok"),
        ("/DamagedRowsBeforeError 1000001", "rangecheck"),
        ("/DamagedRowsBeforeError -3", "rangecheck"),
        ("/DamagedRowsBeforeError (a)", "typecheck"),
        ("/Uncompressed true", "ok"),
        ("/Foo 3", "ok"),
        ("", "ok"),
        // gs says `dictfull` here, which no operator of the language raises.
        ("/Columns 0", "rangecheck"),
    ];
    for (entries, want) in table {
        let got = ends(&format!(
            "<8000> << {entries} >> /CCITTFaxDecode filter pop"
        ));
        assert_eq!(&got, want, "<< {entries} >>");
    }
    // The dictionary is optional (the defaults: 1728 columns, G3 1D), and
    // the source must be a file or a string.
    assert_eq!(ends("<8000> /CCITTFaxDecode filter pop"), "ok");
    assert_eq!(ends("1 /CCITTFaxDecode filter pop"), "typecheck");
    assert_eq!(ends("/CCITTFaxDecode filter"), "stackunderflow");
    // A refused call leaves its operands where they were.
    let mut it = Interp::with_page(10, 10).expect("test page");
    it.run_str("{ <8000> << /Columns 1.5 >> /CCITTFaxDecode filter } stopped pop count")
        .unwrap();
    assert_eq!(it.pop().unwrap().repr(), "3");
}

#[test]
fn a_filter_without_a_dictionary_decodes_1728_columns_of_one_dimensional_rows() {
    // One white row: the make-up code of the run 1728 (010011011) and the
    // terminating code of the run 0 (00110101), 17 bits, 4D 9A 80.
    let mut it = Interp::with_page(10, 10).unwrap();
    it.run_str("<4D9A80> /CCITTFaxDecode filter 300 string readstring pop length")
        .unwrap();
    assert_eq!(it.pop().unwrap().repr(), "216");
}

/// What gs gives for a sample of the cases, when it is installed.
#[test]
fn the_cases_agree_with_ghostscript() {
    if !common::gs_available() {
        return;
    }
    let version = std::process::Command::new("gs")
        .arg("--version")
        .output()
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
        .unwrap_or_default();
    if version != "10.07.1" {
        eprintln!("skipped: the cases are gs 10.07.1's, this is gs {version}");
        return;
    }
    let all = cases();
    let mut prog = String::from(PRELUDE);
    let sample: Vec<&Case> = all
        .iter()
        .filter(|c| matches!(c.kind, 'D' | 'H'))
        .step_by(9)
        .collect();
    for (i, c) in sample.iter().enumerate() {
        let source = if c.kind == 'H' {
            format!("({}>) /ASCIIHexDecode filter", c.data)
        } else {
            format!("<{}>", c.data)
        };
        prog.push_str(&format!(
            "(#{i} ) print {source} << {} >> /CCITTFaxDecode filter drain exch hexs print ( ) print =\n",
            c.params
        ));
    }
    let dir = common::scratch_dir("pscat-ccitt-gs");
    let file = dir.join("c.ps");
    std::fs::write(&file, prog).unwrap();
    let out = std::process::Command::new("gs")
        .args(["-q", "-dNODISPLAY", "-dNOSAFER", "-dBATCH", "-dNOPAUSE"])
        .arg(&file)
        .output()
        .expect("gs runs");
    let _ = std::fs::remove_dir_all(&dir);
    let text = String::from_utf8_lossy(&out.stdout);
    for (i, c) in sample.iter().enumerate() {
        let line = text
            .lines()
            .find(|l| l.starts_with(&format!("#{i} ")))
            .unwrap_or_else(|| panic!("gs printed nothing for case {i}"));
        let rest = &line[format!("#{i} ").len()..];
        let (hex, err) = rest.rsplit_once(' ').unwrap();
        let hex = if hex.trim().is_empty() {
            "-"
        } else {
            hex.trim()
        };
        assert_eq!(
            vec![hex.to_string(), err.to_string()],
            c.want,
            "{} {}",
            c.params,
            c.data
        );
    }
}

#[test]
fn a_one_bit_scan_drawn_through_the_filter_has_the_pixels_gs_decodes() {
    // The acceptance check of #1277: the filter as the data source of an
    // `image`. Each case gs decodes cleanly is drawn 1 pixel to a sample, and
    // every pixel of the page must be the sample gs gave (0 black, 1 white,
    // whatever `BlackIs1` says about which colour of the scan is the bit).
    let mut drawn = 0;
    for c in cases() {
        let deviates = DEVIATIONS
            .iter()
            .any(|(p, d, _)| *p == c.params && *d == c.data);
        if c.kind != 'D' || c.want[1] != "none" || c.want[0] == "-" || deviates {
            continue;
        }
        let params: Vec<&str> = c.params.split_whitespace().collect();
        let cols: usize = params
            .iter()
            .position(|t| *t == "/Columns")
            .map_or(1728, |i| params[i + 1].parse().unwrap());
        if cols > 100 {
            continue;
        }
        let bytes = hex_bytes(&c.want[0]);
        let bpr = cols.div_ceil(8);
        let rows = bytes.len() / bpr;
        let mut it = Interp::with_page(cols as u32, rows as u32).expect("page");
        let src = format!(
            "/DeviceGray setcolorspace << /ImageType 1 /Width {cols} /Height {rows} \
             /BitsPerComponent 1 /Decode [0 1] /ImageMatrix [1 0 0 -1 0 {rows}] \
             /DataSource <{}> << {} >> /CCITTFaxDecode filter >> image",
            c.data, c.params
        );
        it.run_str(&src)
            .unwrap_or_else(|e| panic!("{}: {}", c.params, it.error_report(&e)));
        for y in 0..rows {
            for x in 0..cols {
                let bit = (bytes[y * bpr + x / 8] >> (7 - x % 8)) & 1;
                let p = it.gfx().pixmap.pixel(x as u32, y as u32).expect("in page");
                let want = if bit == 1 { 255 } else { 0 };
                assert_eq!(
                    (p.red(), p.green(), p.blue()),
                    (want, want, want),
                    "{} {} at ({x}, {y})",
                    c.params,
                    c.data
                );
            }
        }
        drawn += 1;
    }
    assert!(drawn > 100, "scans drawn: {drawn}");
}

#[test]
fn a_zero_length_read_leaves_the_source_alone() {
    // `readreals` asks the file for no bytes before it reads: the filter
    // must not decode, or the data after the filter's own would be missed.
    use pscat::file::{Decoder, PsFile};
    let src = PsFile::from_bytes(vec![0xff, 0xff, 0xff, 0xff]);
    let params = pscat::ccitt::FaxParams {
        k: -1,
        columns: 8,
        ..Default::default()
    };
    let f = PsFile::filtered(src.clone(), Decoder::ccitt_fax(params));
    let mut buf = Vec::new();
    assert_eq!(f.borrow_mut().read_into(&mut buf, 0), Ok(0));
    assert_eq!(src.borrow().pos(), 0, "no byte of the source was taken");
    // One byte of output asked for: the buffer fills (2049 bytes is more
    // than four rows) and takes the four bytes.
    assert_eq!(f.borrow_mut().read_into(&mut buf, 1), Ok(1));
    assert_eq!(src.borrow().pos(), 4);
}
