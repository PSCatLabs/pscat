//! Where a decoding filter leaves its source (#1576). Ghostscript's filters
//! read their source a buffer ahead, up to their end marker, so a program
//! that takes fewer bytes than the data holds (a `readstring` of one row, a
//! `closefile` before the `>`) still finds the file after the marker. GIMP's
//! PostScript plug-in writes images that way: three data procedures, each
//! `currentfile /ASCII85Decode filter /RunLengthDecode filter rstr
//! readstring pop`, and the 100th byte of a row comes before the run-length
//! EOD and the `~>` that follow it. Every expectation here was read off
//! gs 10.07.1 running the same program.

use pscat::Interp;

fn run(src: &str) -> Interp {
    let mut it = Interp::with_page(100, 100).expect("test page");
    it.run_str(src)
        .unwrap_or_else(|e| panic!("run failed: {}", it.error_report(&e)));
    it
}

fn top_repr(it: &mut Interp) -> String {
    it.pop().expect("operand").repr()
}

/// `tk` reads the next token of the program, so what it returns says where
/// the data left the file.
const TK: &str = "/tk {currentfile token pop} def\n";

/// Nine lines of GIMP's logo: three scanlines of red, green and blue, each
/// a row of 100 bytes as run-length data in ASCII85 that ends `~>`. The
/// decoded rows are 53, 29 and 28 bytes of run-length data, so the last
/// ASCII85 group is partial in all but the last: a filter that stopped at the
/// 100th byte would leave `~>` behind.
const GIMP_ROWS: [&str; 9] = [
    r##""PRmFIW57+!.Oofs*b#iIX_-6s+1&f"+G9;K`,omG^j]2EWCRfErURjEdN7[qJtHmJ,~>"##,
    r##""PRmFIW57+!.4]c"Fb]<H[bg3s*OW`"+,'6H2VabG^FE.EWCIcErURjEd3%XqJtHmJ,~>"##,
    r##""PRmFIW57+!.4]c"Fb]<H[bg3s*OW`"+,'6H2VabG^FE.EWCIcErURjEd3%XqJtHmJ,~>"##,
    r##"!SVShIK>aZomQn'o6palIY[`J!-\$a!-6rrJ,~>"##,
    r##"!SVShIK>+HomQpnHh;agH[^PAIK4QaIK4EFs*t~>"##,
    r##"!SVShIK>+HomQpnHh;agH[^PAIK4QaIK4EFs*t~>"##,
    r##"!SVnqIK>4HomQppGk6CaJba`pG4g:aEo-hH~>"##,
    r##"!SVhnIK4NcIKY"HH[L)1IKFeAHhi*jG4g:aEo-hH~>"##,
    r##"!SVhnIK4NcIKY"HH[L)1IKFeAHhi*jG4g:aEo-hH~>"##,
];

#[test]
fn a_row_read_from_ascii85_and_run_length_leaves_the_file_after_its_marker() {
    // One `rd` per row: ASCII85 over run-length over the program, 100 bytes
    // asked for. Each leaves `~>` read, so the next row starts clean and the
    // program resumes at NEXT.
    let mut src = String::from(TK);
    src.push_str(
        "/s 100 string def
         /rd {currentfile /ASCII85Decode filter /RunLengthDecode filter s readstring pop pop} def\n",
    );
    for row in GIMP_ROWS {
        src.push_str("rd\n");
        src.push_str(row);
        src.push('\n');
    }
    src.push_str("tk\nNEXT\n");
    let mut it = run(&src);
    assert_eq!(top_repr(&mut it), "NEXT");
}

#[test]
fn closing_a_filter_before_its_end_marker_reads_on_to_it() {
    // gs: the `>` is read, and the program resumes at NEXT.
    let mut it = run(&format!(
        "{TK}/s 3 string def
         /rd {{currentfile /ASCIIHexDecode filter dup s readstring pop pop closefile}} def
         rd
         414243 444546>
         tk
         NEXT\n"
    ));
    assert_eq!(top_repr(&mut it), "NEXT");
}

/// Sixteen bytes a line of hex digits a to f, so every line is a name when
/// the program reads it as code. `n` bytes, then `>`, then `tk` and NEXT.
fn hex_program(n: usize) -> String {
    let digits: Vec<u8> = (10..16u8)
        .flat_map(|h| (10..16u8).map(move |l| (h << 4) | l))
        .collect();
    let data: Vec<u8> = (0..n).map(|i| digits[(i * 5) % digits.len()]).collect();
    let mut src = format!(
        "{TK}/s 10 string def
         /rd {{currentfile /ASCIIHexDecode filter s readstring pop pop}} def\nrd\n"
    );
    for line in data.chunks(16) {
        for b in line {
            src.push_str(&format!("{b:02x}"));
        }
        src.push('\n');
    }
    src.push_str(">\ntk\nNEXT\n");
    src
}

#[test]
fn data_that_ends_inside_the_buffer_is_read_to_its_marker() {
    // Ten bytes asked of 1000: all the data and the `>` are read.
    let mut it = run(&hex_program(1000));
    assert_eq!(top_repr(&mut it), "NEXT");
}

#[test]
fn data_that_ends_exactly_at_the_buffer_is_read_to_its_marker() {
    // 2048 bytes: the buffer is full when the data ends, and gs has taken
    // the `>` too.
    let mut it = run(&hex_program(2048));
    assert_eq!(top_repr(&mut it), "NEXT");
}

#[test]
fn a_filter_reads_a_buffer_ahead_no_further() {
    // 3000 bytes of data, ten read: gs has taken the first 2048 bytes (128
    // lines of 16) and left the rest to the program, which runs line 129 as
    // code. It is the first name the program meets.
    let src = hex_program(3000);
    let mut it = Interp::with_page(100, 100).expect("test page");
    let err = it.run_str(&src).expect_err("the data runs as code");
    let report = it.error_report(&err);
    let digits: Vec<u8> = (10..16u8)
        .flat_map(|h| (10..16u8).map(move |l| (h << 4) | l))
        .collect();
    let line: String = (2048..2064)
        .map(|i| format!("{:02x}", digits[(i * 5) % digits.len()]))
        .collect();
    assert!(
        report.contains(&format!("OffendingCommand: {line};")),
        "{report}"
    );
}

#[test]
fn one_byte_past_the_buffer_is_left_to_the_program() {
    // 2049 bytes: the 2049th byte is not read ahead. gs runs "ce" as code.
    let src = hex_program(2049);
    let mut it = Interp::with_page(100, 100).expect("test page");
    let err = it.run_str(&src).expect_err("the data runs as code");
    assert!(
        it.error_report(&err).contains("OffendingCommand: ce;"),
        "{}",
        it.error_report(&err)
    );
}

/// ASCII85 text of `data`, ended by `~>`.
fn ascii85(data: &[u8]) -> String {
    let mut out = String::new();
    for group in data.chunks(4) {
        let mut word = [0u8; 4];
        word[..group.len()].copy_from_slice(group);
        let mut v = u32::from_be_bytes(word);
        let mut digits = [0u8; 5];
        for d in digits.iter_mut().rev() {
            *d = (v % 85) as u8 + b'!';
            v /= 85;
        }
        out.extend(digits[..group.len() + 1].iter().map(|&d| d as char));
    }
    out.push_str("~>");
    out
}

#[test]
fn a_limit_met_while_reading_ahead_stops_the_operator_at_once() {
    // Run-length data over ASCII85, 40 literal runs of 128 bytes, in a
    // string; ten bytes asked of it. The read-ahead decodes a buffer, and the
    // ASCII85 layer meets the step cap while it does, with decoded bytes
    // already waiting. The `readstring` that asked must be the one stopped.
    let mut rl = Vec::new();
    for run in 0..40u8 {
        rl.push(127);
        rl.extend((0..128u8).map(|i| i.wrapping_add(run)));
    }
    rl.push(128);
    let setup = format!(
        "/f <{}> /ASCII85Decode filter /RunLengthDecode filter def",
        ascii85(&rl)
            .bytes()
            .map(|b| format!("{b:02x}"))
            .collect::<String>()
    );
    // Caps from 3 up (the program's own steps come first): with a cap of 4
    // the ASCII85 layer meets it with run-length bytes waiting, and an error
    // parked behind them is noticed an operator late (`pop`).
    for cap in 3..=5 {
        let mut it = Interp::new();
        it.run_str(&setup).expect("the setup runs");
        it.set_limits(pscat::Limits::none().with_max_steps(cap))
            .expect("limits without memory always apply");
        let r = it.run_str("f 10 string readstring pop pop 1 pop");
        let err = r.expect_err("the step cap stops it");
        let report = it.error_report(&err);
        assert_eq!(err, pscat::PsError::StepsExceeded, "cap {cap}: {report}");
        assert!(
            report.contains("OffendingCommand: readstring;"),
            "cap {cap}: stopped after readstring returned, not inside it: {report}"
        );
        assert!(it.steps_used() > 0, "cap {cap}: no step was charged");
    }
}
