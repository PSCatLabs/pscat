//! The `SubFileDecode` filter (#1603): `EODCount` and `EODString`, as a
//! dictionary or as two operands, over a string, over a filter and over
//! `currentfile`. Ghostscript 10.07.1 is the reference: every case was run
//! through it first and its output pinned here as a literal, so the suite
//! checks them with no `gs`, and `ghostscript_prints_the_pinned_output`
//! runs the same programs through gs where it is installed.
//!
//! One rule to know, as gs 10.07.1 has it (the PLRM passage was not read
//! for this): with an `EODCount` of n above 0 the filter does not skip n
//! matches and end at the next. It passes the first n and ends right after
//! the n-th (so `(xabzabyabw)` with `(ab)` and a count of 1 is `xab`, not
//! `xabz`).
//! Not covered: where the source stands after a consumer stops reading
//! early, which gs decides by how much it read ahead (see
//! `notes/1603-subfiledecode.md`).

use pscat::{Interp, Limits, PsError};

mod common;

/// `slurp` reads a file to its end; `T` runs a procedure and prints what
/// it leaves (`==`), or the name of the error it raised.
const PRELUDE: &str = "/slurp { 4096 string readstring pop } def\n\
    /T { stopped { $error /errorname get == clear $error /newerror false put } \
    { == } ifelse } def\n";

/// (what, a program that leaves one object, what `==` prints for it)
type Case = (&'static str, &'static str, &'static str);

const CASES: &[Case] = &[
    (
        "EODString alone ends at the first match, which is not passed",
        r#"(abcEODdefEODghi) << /EODString (EOD) >> /SubFileDecode filter slurp"#,
        r#"(abc)"#,
    ),
    (
        "EODCount 0 is the same",
        r#"(abcEODdefEODghi) << /EODString (EOD) /EODCount 0 >> /SubFileDecode filter slurp"#,
        r#"(abc)"#,
    ),
    (
        "EODCount 1 passes the first match and ends right after it",
        r#"(abcEODdefEODghi) << /EODString (EOD) /EODCount 1 >> /SubFileDecode filter slurp"#,
        r#"(abcEOD)"#,
    ),
    (
        "EODCount 2",
        r#"(abcEODdefEODghi) << /EODString (EOD) /EODCount 2 >> /SubFileDecode filter slurp"#,
        r#"(abcEODdefEOD)"#,
    ),
    (
        "more EODCount than matches passes the source to its end",
        r#"(abcEODdefEODghi) << /EODString (EOD) /EODCount 3 >> /SubFileDecode filter slurp"#,
        r#"(abcEODdefEODghi)"#,
    ),
    (
        "a string that never matches passes everything",
        r#"(abcdefghij) << /EODString (zzz) >> /SubFileDecode filter slurp"#,
        r#"(abcdefghij)"#,
    ),
    (
        "the operand form: count then string",
        r#"(abcEODdefEODghi) 0 (EOD) /SubFileDecode filter slurp"#,
        r#"(abc)"#,
    ),
    (
        "the operand form with a count of 1",
        r#"(abcEODdefEODghi) 1 (EOD) /SubFileDecode filter slurp"#,
        r#"(abcEOD)"#,
    ),
    (
        "an empty string and no count passes the source to its end",
        r#"(abcdefghij) 0 () /SubFileDecode filter slurp"#,
        r#"(abcdefghij)"#,
    ),
    (
        "an empty string counts bytes",
        r#"(abcdefghij) 4 () /SubFileDecode filter slurp"#,
        r#"(abcd)"#,
    ),
    (
        "an empty string in a dictionary, count 0",
        r#"(abcdefghij) << /EODString () /EODCount 0 >> /SubFileDecode filter slurp"#,
        r#"(abcdefghij)"#,
    ),
    (
        "an empty string in a dictionary, count 3",
        r#"(abcdefghij) << /EODString () /EODCount 3 >> /SubFileDecode filter slurp"#,
        r#"(abc)"#,
    ),
    (
        "a byte count past the end of the source",
        r#"(abcdefghij) << /EODString () /EODCount 50 >> /SubFileDecode filter slurp"#,
        r#"(abcdefghij)"#,
    ),
    (
        "the largest count, 2^31-1",
        r#"(abcdefghij) << /EODString () /EODCount 2147483647 >> /SubFileDecode filter slurp"#,
        r#"(abcdefghij)"#,
    ),
    (
        "a count of 2^31 is out of range",
        r#"(abcdefghij) << /EODString () /EODCount 2147483648 >> /SubFileDecode filter slurp"#,
        r#"/rangecheck"#,
    ),
    (
        "an integral real count in a dictionary is taken",
        r#"(abcdefghij) << /EODString () /EODCount 3.0 >> /SubFileDecode filter slurp"#,
        r#"(abc)"#,
    ),
    (
        "a real count of 2^31-1 is a rangecheck, though the integer is taken",
        r#"(abc) << /EODString (a) /EODCount 2147483647.0 >> /SubFileDecode filter slurp"#,
        r#"/rangecheck"#,
    ),
    (
        "a fractional real count is a rangecheck",
        r#"(abcdefghij) << /EODString (EOD) /EODCount 1.5 >> /SubFileDecode filter slurp"#,
        r#"/rangecheck"#,
    ),
    (
        "a negative count is a rangecheck",
        r#"(abcdefghij) << /EODString (EOD) /EODCount -1 >> /SubFileDecode filter slurp"#,
        r#"/rangecheck"#,
    ),
    (
        "a negative count in the operand form is a rangecheck",
        r#"(abcdefghij) -1 () /SubFileDecode filter slurp"#,
        r#"/rangecheck"#,
    ),
    (
        "a string for the count is a typecheck",
        r#"(abcdefghij) << /EODString (a) /EODCount (x) >> /SubFileDecode filter slurp"#,
        r#"/typecheck"#,
    ),
    (
        "a name for the count is a typecheck",
        r#"(abcdefghij) << /EODString (a) /EODCount /x >> /SubFileDecode filter slurp"#,
        r#"/typecheck"#,
    ),
    (
        "a real count in the operand form is a typecheck",
        r#"(abcdefghij) 3.0 () /SubFileDecode filter slurp"#,
        r#"/typecheck"#,
    ),
    (
        "a dictionary without EODString is a rangecheck",
        r#"(abcdefghij) << /EODCount 5 >> /SubFileDecode filter slurp"#,
        r#"/rangecheck"#,
    ),
    (
        "an empty dictionary is a rangecheck",
        r#"(abcdefghij) << >> /SubFileDecode filter slurp"#,
        r#"/rangecheck"#,
    ),
    (
        "a name for EODString is a rangecheck",
        r#"(abcdefghij) << /EODString /abc >> /SubFileDecode filter slurp"#,
        r#"/rangecheck"#,
    ),
    (
        "an integer for EODString is a rangecheck",
        r#"(abcdefghij) << /EODString 5 >> /SubFileDecode filter slurp"#,
        r#"/rangecheck"#,
    ),
    (
        "a name for the string in the operand form is a typecheck",
        r#"(abcdefghij) 0 /abc /SubFileDecode filter slurp"#,
        r#"/typecheck"#,
    ),
    (
        "a lone count is a typecheck",
        r#"(abcdefghij) 4 /SubFileDecode filter slurp"#,
        r#"/typecheck"#,
    ),
    (
        "a lone string is a typecheck",
        r#"(abcdefghij) (def) /SubFileDecode filter slurp"#,
        r#"/typecheck"#,
    ),
    (
        "a dictionary on the wrong side of the count is a typecheck",
        r#"(abcdefghij) 3 << /EODString () >> /SubFileDecode filter slurp"#,
        r#"/typecheck"#,
    ),
    (
        "a name is not a source",
        r#"/abc 0 () /SubFileDecode filter slurp"#,
        r#"/typecheck"#,
    ),
    (
        "other keys in the dictionary are ignored",
        r#"(abcEODdef) << /EODString (EOD) /Foo 1 >> /SubFileDecode filter slurp"#,
        r#"(abc)"#,
    ),
    (
        "a match at the very start leaves nothing",
        r#"(EODabc) << /EODString (EOD) >> /SubFileDecode filter slurp"#,
        r#"()"#,
    ),
    (
        "a match at the very end",
        r#"(abcEOD) << /EODString (EOD) >> /SubFileDecode filter slurp"#,
        r#"(abc)"#,
    ),
    (
        "a partial match restarts inside itself",
        r#"(aaabaaabaab) << /EODString (aab) >> /SubFileDecode filter slurp"#,
        r#"(a)"#,
    ),
    (
        "a partial match that is a border of the string",
        r#"(abababcab) << /EODString (ababc) >> /SubFileDecode filter slurp"#,
        r#"(ab)"#,
    ),
    (
        "a partial match when the source ends is dropped",
        r#"(abcEO) << /EODString (EOD) >> /SubFileDecode filter slurp"#,
        r#"(abc)"#,
    ),
    (
        "a source shorter than the string loses its partial match",
        r#"(abc) << /EODString (abcdef) >> /SubFileDecode filter slurp"#,
        r#"()"#,
    ),
    (
        "a source that is the string",
        r#"(abc) << /EODString (abc) >> /SubFileDecode filter slurp"#,
        r#"()"#,
    ),
    (
        "a source that is the string, count 1",
        r#"(abc) << /EODString (abc) /EODCount 1 >> /SubFileDecode filter slurp"#,
        r#"(abc)"#,
    ),
    (
        "a NUL byte is an ordinary string byte",
        r#"(a\000b\000c) << /EODString (\000) >> /SubFileDecode filter slurp"#,
        r#"(a)"#,
    ),
    (
        "matches do not overlap: count 0",
        r#"(xaaay) << /EODString (aa) >> /SubFileDecode filter slurp"#,
        r#"(x)"#,
    ),
    (
        "matches do not overlap: count 1 ends after the first",
        r#"(xaaay) << /EODString (aa) /EODCount 1 >> /SubFileDecode filter slurp"#,
        r#"(xaa)"#,
    ),
    (
        "matches do not overlap: count 2 finds no second",
        r#"(xaaay) << /EODString (aa) /EODCount 2 >> /SubFileDecode filter slurp"#,
        r#"(xaaay)"#,
    ),
    (
        "matches do not overlap: three in six",
        r#"(xaaaaaay) << /EODString (aa) /EODCount 3 >> /SubFileDecode filter slurp"#,
        r#"(xaaaaaa)"#,
    ),
    (
        "matches do not overlap: no fourth",
        r#"(xaaaaaay) << /EODString (aa) /EODCount 4 >> /SubFileDecode filter slurp"#,
        r#"(xaaaaaay)"#,
    ),
    (
        "count 1 stops right after the match, dropping the rest",
        r#"(xabzabyabw) << /EODString (ab) /EODCount 1 >> /SubFileDecode filter slurp"#,
        r#"(xab)"#,
    ),
    (
        "count 2",
        r#"(xabzabyabw) << /EODString (ab) /EODCount 2 >> /SubFileDecode filter slurp"#,
        r#"(xabzab)"#,
    ),
    (
        "count 3",
        r#"(xabzabyabw) << /EODString (ab) /EODCount 3 >> /SubFileDecode filter slurp"#,
        r#"(xabzabyab)"#,
    ),
    (
        "read after the end stays at the end",
        r#"(abcEODdef) << /EODString (EOD) >> /SubFileDecode filter dup slurp pop read"#,
        r#"false"#,
    ),
    (
        "bytesavailable of a filter is -1",
        r#"(abcEODdef) << /EODString (EOD) >> /SubFileDecode filter bytesavailable"#,
        r#"-1"#,
    ),
    (
        "under ASCIIHexDecode",
        r#"(616263454F4464656666>) /ASCIIHexDecode filter << /EODString (EOD) >> /SubFileDecode filter slurp"#,
        r#"(abc)"#,
    ),
    (
        "over SubFileDecode",
        r#"(abcdefEODghi) 0 (EOD) /SubFileDecode filter 0 (cd) /SubFileDecode filter slurp"#,
        r#"(ab)"#,
    ),
];

/// (what, a whole program, what it prints)
type FileCase = (&'static str, &'static str, &'static str);

/// Programs that read their own text through `currentfile`.
const FILE_CASES: &[FileCase] = &[
    (
        "count 0 ends at the first EOD, which the filter consumes",
        r#"currentfile 0 (EOD) /SubFileDecode filter slurp
abcEOD == (next) ==
"#,
        "(abc)\n(next)\n",
    ),
    (
        "count 1 ends right after the first EOD, which it passes",
        r#"currentfile 1 (EOD) /SubFileDecode filter slurp
abcEOD == (next) ==
"#,
        "(abcEOD)\n(next)\n",
    ),
    (
        "count 2 over two lines",
        r#"currentfile 2 (EOD) /SubFileDecode filter slurp
abcEOD
defEOD == (next) ==
"#,
        "(abcEOD\\ndefEOD)\n(next)\n",
    ),
    (
        "a byte count with an empty string reads exactly that many bytes",
        r#"currentfile 5 () /SubFileDecode filter slurp
01234== (next) ==
"#,
        "(01234)\n(next)\n",
    ),
    (
        "the filter is a program source: it runs to its EOD",
        r#"currentfile 0 (EOD) /SubFileDecode filter cvx exec
(in filter) =
3 4 add =
EOD
(after) =
"#,
        "in filter\n7\nafter\n",
    ),
    (
        "flushfile skips through the first marker, as a PDF prolog does",
        r#"currentfile 1 (%%EOF) /SubFileDecode filter flushfile
some ((( unbalanced garbage
%%EOF
(after) =
"#,
        "after\n",
    ),
    (
        "a filter on a filter being executed",
        r#"currentfile 0 (END) /SubFileDecode filter cvx exec
currentfile 0 (~>) /SubFileDecode filter slurp
abc~> == (still in the stream) =
END
(after) =
"#,
        "(abc)\nstill in the stream\nafter\n",
    ),
    (
        "an inline image through it: the drain stops at the SubFileDecode, so the stream goes on",
        r#"currentfile 0 (END) /SubFileDecode filter cvx exec
1 1 true [1 0 0 -1 0 1] currentfile 0 (~>) /SubFileDecode filter /ASCII85Decode filter imagemask
!!~>
(after the image) =
(and more) =
END
(after) =
"#,
        "after the image\nand more\nafter\n",
    ),
    (
        "an inline image through it, the program is its own source",
        r#"1 1 true [1 0 0 -1 0 1] currentfile 0 (~>) /SubFileDecode filter /ASCII85Decode filter imagemask
!!~>
(after the image) =
"#,
        "after the image\n",
    ),
    (
        "an inline image through ASCIIHexDecode inside an executed stream: the stream is not drained",
        r#"currentfile 0 (END) /SubFileDecode filter cvx exec
1 1 true [1 0 0 -1 0 1] currentfile /ASCIIHexDecode filter imagemask
80>
(after the image) =
(and more) =
END
(after) =
"#,
        "after the image\nand more\nafter\n",
    ),
    (
        "an inline image straight from the executed stream",
        r#"currentfile 0 (END) /SubFileDecode filter cvx exec
1 1 true [1 0 0 -1 0 1] currentfile imagemask A
(after the image) =
END
(after) =
"#,
        "after the image\nafter\n",
    ),
    (
        "a SubFileDecode over ASCII85Decode under an image: the drain reaches the ~>",
        r#"1 1 true [1 0 0 -1 0 1] currentfile /ASCII85Decode filter 1 () /SubFileDecode filter imagemask
!!!!!~>
(after the image) =
"#,
        "after the image\n",
    ),
    (
        "the same inside an executed stream",
        r#"currentfile 0 (END) /SubFileDecode filter cvx exec
1 1 true [1 0 0 -1 0 1] currentfile /ASCII85Decode filter 1 () /SubFileDecode filter imagemask
!!!!!~>
(after the image) =
END
(after) =
"#,
        "after the image\nafter\n",
    ),
    (
        "an image through ASCIIHexDecode on the program, no SubFileDecode (the drain is unchanged)",
        r#"1 1 true [1 0 0 -1 0 1] currentfile /ASCIIHexDecode filter imagemask
80>
(after the image) =
"#,
        "after the image\n",
    ),
];

fn pscat_output(src: &str) -> String {
    let mut it = Interp::with_page(100, 100).expect("test page");
    it.capture_stdout();
    it.run_source(src.as_bytes())
        .unwrap_or_else(|e| panic!("run failed: {e}\n{src}"));
    String::from_utf8_lossy(it.captured_stdout()).into_owned()
}

fn gs_output(dir: &std::path::Path, name: &str, src: &str) -> String {
    let file = dir.join(name);
    std::fs::write(&file, src).expect("write");
    let out = std::process::Command::new("gs")
        .args(["-q", "-dNOSAFER", "-dNODISPLAY", "-dBATCH", "-dNOPAUSE"])
        .arg(&file)
        .stdin(std::process::Stdio::null())
        .output()
        .expect("run gs");
    assert!(
        out.status.success(),
        "gs rejected {name}: {}",
        String::from_utf8_lossy(&out.stdout)
    );
    String::from_utf8_lossy(&out.stdout).into_owned()
}

fn case_program(src: &str) -> String {
    format!("{PRELUDE}{{ {src} }} T\n")
}

#[test]
fn the_pinned_cases_run_as_gs_ran_them() {
    for (what, src, want) in CASES {
        assert_eq!(
            pscat_output(&case_program(src)),
            format!("{want}\n"),
            "{what}: {src}"
        );
    }
}

#[test]
fn the_pinned_file_cases_run_as_gs_ran_them() {
    for (what, src, want) in FILE_CASES {
        assert_eq!(
            pscat_output(&format!("{PRELUDE}{src}")),
            *want,
            "{what}: {src}"
        );
    }
}

#[test]
fn ghostscript_prints_the_pinned_output() {
    if !common::gs_available() {
        return;
    }
    let dir = common::scratch_dir("pscat-subfiledecode-gs");
    // One gs run for all the string cases, one line each.
    let all: String = CASES
        .iter()
        .map(|(_, src, _)| case_program_body(src))
        .collect();
    let got = gs_output(&dir, "cases.ps", &format!("{PRELUDE}{all}"));
    let got: Vec<&str> = got.lines().collect();
    assert_eq!(got.len(), CASES.len(), "one line a case: {got:?}");
    for ((what, src, want), got) in CASES.iter().zip(got) {
        // A missing or mistyped EODString is a rangecheck in gs 10.07.1 and
        // a typecheck in the older gs a Linux runner installs: not pinned.
        let older_gs = *want == "/rangecheck"
            && got == "/typecheck"
            && ["EODString", "empty dictionary"]
                .iter()
                .any(|k| what.contains(k));
        assert!(got == *want || older_gs, "gs, {what}: {src}\ngot {got}");
    }
    for (i, (what, src, want)) in FILE_CASES.iter().enumerate() {
        let got = gs_output(&dir, &format!("f{i}.ps"), &format!("{PRELUDE}{src}"));
        assert_eq!(got, *want, "gs, {what}: {src}");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

fn case_program_body(src: &str) -> String {
    format!("{{ {src} }} T\n")
}

/// A refusal leaves the operands as they were, the filter name included
/// (the operand ledger).
#[test]
fn a_refused_filter_leaves_its_operands() {
    for (src, depth) in [
        ("(abc) << /EODString 5 >> /SubFileDecode filter", 3),
        ("(abc) 4 /SubFileDecode filter", 3),
        ("(abc) -1 () /SubFileDecode filter", 4),
        ("/x 0 () /SubFileDecode filter", 4),
    ] {
        let mut it = Interp::with_page(100, 100).expect("test page");
        let err = it.run_str(src).expect_err(src);
        assert!(
            matches!(err, PsError::Rangecheck | PsError::Typecheck),
            "{src}: {err}"
        );
        assert_eq!(it.operand_stack().len(), depth, "{src}");
    }
}

fn stops_with(limits: Limits, setup: &str, src: &str) -> (PsError, u64) {
    let mut it = Interp::new();
    it.run_str(setup).expect("setup");
    it.set_limits(limits).expect("limits");
    let err = it.run_str(src).expect_err("a limit stops it");
    (err, it.steps_used())
}

#[test]
fn a_long_eod_string_is_charged_before_it_is_copied() {
    // A 16 MB string costs the filter 6 bytes of heap a byte and a step a
    // KiB of that: about 94000 steps, far past this cap, before the copy.
    let (err, steps) = stops_with(
        Limits::none().with_max_steps(60_000),
        "/e 16000000 string def",
        "(abc) << /EODString e >> /SubFileDecode filter",
    );
    assert_eq!(err, PsError::StepsExceeded);
    assert!(steps > 0);
    // The three-operand form too.
    let (err, steps) = stops_with(
        Limits::none().with_max_steps(60_000),
        "/e 16000000 string def",
        "(abc) 0 e /SubFileDecode filter",
    );
    assert_eq!(err, PsError::StepsExceeded);
    assert!(steps > 0);
}

#[test]
fn a_string_source_is_charged_before_it_is_copied() {
    // The snapshot a string source makes, for any filter (it was not
    // charged before #1603).
    let (err, steps) = stops_with(
        Limits::none().with_max_steps(10_000),
        "/s 16000000 string def",
        "s /ASCIIHexDecode filter",
    );
    assert_eq!(err, PsError::StepsExceeded);
    assert!(steps > 0);
}

/// 100 MiB: a 16 MB string fits; its filter's copy, table and release
/// buffer (96 MB more) does not. Nothing is built and the operands stay.
#[test]
fn a_long_eod_string_asks_the_memory_cap_first() {
    use common::CommandDeadline as _;
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_pscat"))
        .args([
            "--headless",
            "--max-memory",
            "100",
            "--pstack-on-error",
            "-e",
            "/e 16000000 string def (abc) << /EODString e >> /SubFileDecode filter",
        ])
        .output_deadline()
        .expect("run pscat");
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(text.contains("limitexceeded (memory)"), "{text}");
    assert!(text.contains("OffendingCommand: filter;"), "{text}");
    assert!(text.contains("Operand stack (3)"), "{text}");
}

/// The bytes a partial match holds back are scanned, and charged as they
/// are, though none has passed yet: a source that keeps matching all but
/// the last byte of its string stops a step cap in the first read.
#[test]
fn bytes_held_in_a_partial_match_are_charged() {
    let dir = common::scratch_dir("pscat-subfiledecode-held");
    // 5,000,000 `a` then `b` is the string; the source is 6,000,000 `a`.
    let mut eod = vec![b'a'; 5_000_000];
    eod.push(b'b');
    let eod_path = dir.join("eod.bin");
    let src_path = dir.join("src.bin");
    std::fs::write(&eod_path, &eod).expect("write");
    std::fs::write(&src_path, vec![b'a'; 6_000_000]).expect("write");
    let setup = format!(
        "/e 5000001 string def ({}) (r) file e readstring pop pop \
         /src ({}) (r) file def",
        common::ps_path(&eod_path),
        common::ps_path(&src_path)
    );
    // Building the filter costs 6 bytes of heap a byte of string, 29296
    // steps; scanning the 5 MB the string holds back costs 4883 more. The
    // cap lies between the two sums.
    let (err, steps) = stops_with(
        Limits::none().with_max_steps(32_000),
        &setup,
        "src << /EODString e >> /SubFileDecode filter read",
    );
    assert_eq!(err, PsError::StepsExceeded);
    assert!(steps > 0);
    // Uncapped, the same read passes the first byte: the partial match
    // fell back and released `a`.
    let mut it = Interp::new();
    it.capture_stdout();
    it.run_str(&setup).expect("setup");
    it.run_str("src << /EODString e >> /SubFileDecode filter read = =")
        .expect("read");
    assert_eq!(it.captured_stdout(), b"true\n97\n");
    let _ = std::fs::remove_dir_all(&dir);
}
