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
//! Where the source stands after a consumer stops reading early is pinned
//! only where gs's stop does not depend on the size of the read: the
//! terminator at the 2048-byte buffer boundary (#1625,
//! `notes/1625-subfiledecode-buffer-boundary.md`).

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

/// The names a leftover of the source can run as, each printing itself, so
/// a byte the filter should have taken shows up in the output (#1625).
const LEFTOVER_NAMES: &[&str] = &["EOD", "EO", "E", "OD", "D", "x", "xEOD", "yEOD"];

/// A program that reads `k` bytes through `currentfile count (EOD)
/// /SubFileDecode filter` from `n` bytes of `a` followed by `tail`, prints
/// the length read, and then runs whatever the filter left in the source.
fn boundary_program(n: usize, tail: &str, count: u32, k: usize) -> String {
    let defs: String = LEFTOVER_NAMES
        .iter()
        .map(|n| format!("/{n} {{({n}) =}} def "))
        .collect();
    format!(
        "{defs}\n{{ currentfile {count} (EOD) /SubFileDecode filter {k} string \
         readstring pop length == }} exec\n{}{tail} (end) =\n",
        "a".repeat(n)
    )
}

/// `n` bytes of `a`, `EOD` and `zz`, as hex under `currentfile
/// /ASCIIHexDecode filter`, read through `count (EOD) /SubFileDecode`: the
/// inner filter's 2048-byte buffers cut the `EOD` at n = 2046 and 2047 (and
/// 4094, 4095), and at n = 2048 or 4096 the outer filter's look-ahead makes
/// the inner one refill. The byte after the `EOD` (`z`, 122) is the next
/// one the inner filter gives.
fn split_program(n: usize, count: u32) -> String {
    let data: String = format!("{}EODzz", "a".repeat(n))
        .bytes()
        .map(|b| format!("{b:02x}"))
        .collect();
    format!(
        "{{ /in currentfile /ASCIIHexDecode filter def in {count} (EOD) \
         /SubFileDecode filter {n} string readstring pop length == in read pop == }} \
         exec\n{data}>\n(end) =\n"
    )
}

/// What gs 10.07.1 does when the filter's output fills its 2048-byte buffer
/// with the EODString next, or a prefix of it (#1625). A full buffer takes
/// on the bytes that go on matching and stops at the first that does not
/// (`EEOD` leaves `EOD`). Rows where gs's stop depends on the size of the
/// read (a `readstring` of the whole data reads on past a partial match)
/// are not pinned: see `notes/1625-subfiledecode-buffer-boundary.md`.
fn boundary_cases() -> Vec<(String, String, String)> {
    let mut cases = Vec::new();
    let mut add = |what: String, src: String, want: String| cases.push((what, src, want));
    for count in [0, 1] {
        // The terminator right at, before and after the boundary, and at
        // the second boundary; the leftover `EOD` must not run.
        for n in [2047, 2048, 2049, 4095, 4096, 4097] {
            add(
                format!("{n} bytes then EOD, count {count}, read all"),
                boundary_program(n, "EOD", count, n),
                format!("{n}\nend\n"),
            );
        }
        // A short read: the read-ahead fills the buffer all the same.
        for (tail, left) in [
            ("EOD", ""),
            ("EOx", "x\n"),
            ("ExEOD", "xEOD\n"),
            ("EOEOD", "EOD\n"),
            ("EEOD", "EOD\n"),
        ] {
            add(
                format!("2048 bytes then {tail}, count {count}, read 100"),
                boundary_program(2048, tail, count, 100),
                format!("100\n{left}end\n"),
            );
        }
        for n in [2046, 2047, 2048, 2049, 4094, 4095, 4096, 4097] {
            add(
                format!("{n} bytes then EOD under ASCIIHexDecode, count {count}"),
                split_program(n, count),
                format!("{n}\n122\nend\n"),
            );
        }
    }
    // A count of 2: the match at the boundary passes and the filter goes on
    // to the second.
    add(
        "count 2, the first EOD at the boundary, read 100".into(),
        boundary_program(2048, "EODyEOD", 2, 100),
        "100\nyEOD\nend\n".into(),
    );
    add(
        "count 2, the first EOD at the boundary, read all".into(),
        boundary_program(2048, "EODyEOD", 2, 8000).replace(
            "length ==",
            "dup length == dup length 7 sub 7 getinterval ==",
        ),
        "2055\n(EODyEOD)\nend\n".into(),
    );
    // An empty EODString has no terminator: it passes its byte count, or
    // the whole source, across the boundary.
    for n in [2047, 2048, 2049, 4096, 4097] {
        add(
            format!("an empty string with a count of {n}"),
            boundary_program(n, "EOD", 0, n).replace("0 (EOD)", &format!("{n} ()")),
            format!("{n}\nEOD\nend\n"),
        );
    }
    for (count, n) in [(0, 3000), (3000, 3000), (0, 4096)] {
        add(
            format!("an empty string with a count of {count} over a string of {n}"),
            format!(
                "/s {n} string def s {count} () /SubFileDecode filter 8000 string \
                 readstring pop length ==\n"
            ),
            format!("{n}\n"),
        );
    }
    // No names defined: a leftover `EOD` would be `undefined`.
    for k in [100, 2048] {
        add(
            format!("2048 bytes then EOD, nothing defined, read {k}"),
            format!(
                "{{ currentfile 0 (EOD) /SubFileDecode filter {k} string readstring pop \
                 length == }} exec\n{}EOD (end) =\n",
                "a".repeat(2048)
            ),
            format!("{k}\nend\n"),
        );
    }
    cases
}

#[test]
fn the_terminator_at_the_buffer_boundary_is_taken() {
    for (what, src, want) in boundary_cases() {
        let mut it = Interp::with_page(100, 100).expect("test page");
        it.capture_stdout();
        let ran = it.run_source(src.as_bytes());
        let got = String::from_utf8_lossy(it.captured_stdout()).into_owned();
        assert!(ran.is_ok(), "{what}: {ran:?}, printed {got:?}");
        assert_eq!(got, want, "{what}");
    }
}

#[test]
fn ghostscript_takes_the_terminator_at_the_buffer_boundary() {
    if !common::gs_available() {
        return;
    }
    let dir = common::scratch_dir("pscat-subfiledecode-boundary-gs");
    for (i, (what, src, want)) in boundary_cases().into_iter().enumerate() {
        let got = gs_output(&dir, &format!("b{i}.ps"), &src);
        assert_eq!(got, want, "gs, {what}");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// The look-ahead at a full buffer is charged as it scans: a source whose
/// first 2048 bytes are data and whose next 5 MB go on matching a 5 MB
/// EODString stops a step cap inside the first `read`.
#[test]
fn the_look_ahead_at_a_full_buffer_is_charged() {
    let dir = common::scratch_dir("pscat-subfiledecode-lookahead");
    let mut eod = vec![b'b'; 5_000_000];
    eod.push(b'c');
    let mut src = vec![b'a'; 2048];
    src.extend(vec![b'b'; 5_000_000]);
    src.push(b'x');
    let eod_path = dir.join("eod.bin");
    let src_path = dir.join("src.bin");
    std::fs::write(&eod_path, &eod).expect("write");
    std::fs::write(&src_path, &src).expect("write");
    let setup = format!(
        "/e 5000001 string def ({}) (r) file e readstring pop pop \
         /src ({}) (r) file def",
        common::ps_path(&eod_path),
        common::ps_path(&src_path)
    );
    // As in `bytes_held_in_a_partial_match_are_charged`: building the
    // filter costs 29296 steps, the 5 MB the look-ahead takes on 4883.
    let (err, steps) = stops_with(
        Limits::none().with_max_steps(32_000),
        &setup,
        "src << /EODString e >> /SubFileDecode filter read",
    );
    assert_eq!(err, PsError::StepsExceeded);
    assert!(steps > 0);
    // Uncapped, the read passes the first `a`, and the source stands at the
    // `x` that broke the match.
    let mut it = Interp::new();
    it.capture_stdout();
    it.run_str(&setup).expect("setup");
    it.run_str("src << /EODString e >> /SubFileDecode filter read = = src read pop =")
        .expect("read");
    assert_eq!(it.captured_stdout(), b"true\n97\n120\n");
    let _ = std::fs::remove_dir_all(&dir);
}

/// A match the look-ahead passes (an EODCount above 0) is charged as it is
/// passed, on top of the scan: the same 5 MB string, matched in full with a
/// count of 1, stops a cap that the scan alone stays under.
#[test]
fn a_match_the_look_ahead_passes_is_charged() {
    let dir = common::scratch_dir("pscat-subfiledecode-lookahead-pass");
    let mut eod = vec![b'b'; 5_000_000];
    eod.push(b'c');
    let mut src = vec![b'a'; 2048];
    src.extend(&eod);
    src.push(b'x');
    let eod_path = dir.join("eod.bin");
    let src_path = dir.join("src.bin");
    std::fs::write(&eod_path, &eod).expect("write");
    std::fs::write(&src_path, &src).expect("write");
    let setup = format!(
        "/e 5000001 string def ({}) (r) file e readstring pop pop \
         /src ({}) (r) file def",
        common::ps_path(&eod_path),
        common::ps_path(&src_path)
    );
    // Building the filter 29297 steps, the scan 4883, passing the match
    // 4883 more: the cap lies between the first two and all three.
    let (err, steps) = stops_with(
        Limits::none().with_max_steps(36_500),
        &setup,
        "src << /EODString e /EODCount 1 >> /SubFileDecode filter read",
    );
    assert_eq!(err, PsError::StepsExceeded);
    assert!(steps > 0);
    // Uncapped, the filter passes the data and the match, and the source
    // stands at the `x` after it.
    let mut it = Interp::new();
    it.capture_stdout();
    it.run_str(&setup).expect("setup");
    it.run_str(
        "src << /EODString e /EODCount 1 >> /SubFileDecode filter \
         dup 2048 string readstring pop length = \
         dup 6000000 string readstring pop length = pop src read pop =",
    )
    .expect("read");
    assert_eq!(it.captured_stdout(), b"2048\n5000001\n120\n");
    let _ = std::fs::remove_dir_all(&dir);
}
