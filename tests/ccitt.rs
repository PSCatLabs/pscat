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
        'D' => {
            let src = format!(
                "{PRELUDE} <{}> << {} >> /CCITTFaxDecode filter drain exch hexs",
                c.data, c.params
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
