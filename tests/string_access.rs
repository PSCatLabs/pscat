//! Access on strings (issue #1499, follow-up of #1362): `noaccess` strings
//! cannot be read by `cvi`, `cvr`, `cvn`, `get` or `getinterval`, `rcheck`
//! and `wcheck` say so, `readonly` and `executeonly` strings cannot be written
//! (the `cvs` and `cvrs` buffer, `put`, `putinterval`, `copy`, `readstring`,
//! `readline`, `readhexstring`), and `cvs` and `cvrs` check their operands in
//! gs's order. Each program is checked against the output below, which is what
//! Ghostscript 10.07.1 prints for it
//! (`gs -q -dNODISPLAY -dNOSAFER -dBATCH -dNOPAUSE -c '<wrapped program>'`);
//! when `gs` is installed it is run on every program too.

mod common;

use std::path::Path;

use common::CommandDeadline as _;
use pscat::Interp;

/// The stack, bottom first, one `==` per object.
const SHOW: &str = "count 1 sub -1 0 { index == } for";

/// What is left after an error: an integer by value and anything else by
/// type, so a `noaccess` string (gs prints it as `-string-`, pscat as its
/// text) is compared too, and an operand lost or moved shows.
const LEFT: &str =
    "count 1 sub -1 0 { index dup type /integertype eq { == } { type == } ifelse } for";

/// `prog` under `stopped`: an error prints its name, the depth the stack is
/// left at and what is on it (then clears it), so the operands an error
/// leaves behind are compared too.
fn stopped(prog: &str) -> String {
    format!(
        "{{ {prog} }} stopped {{ $error /errorname get == count == {LEFT} clear }} {{ {SHOW} }} ifelse"
    )
}

fn pscat(prog: &str) -> String {
    let mut it = Interp::with_page(50, 50).expect("page");
    it.capture_stdout();
    it.run_str(prog)
        .unwrap_or_else(|e| panic!("pscat: {prog}: {e}"));
    String::from_utf8_lossy(it.captured_stdout()).into_owned()
}

fn gs(prog: &str) -> String {
    let out = std::process::Command::new("gs")
        .args([
            "-q",
            "-dNOSAFER",
            "-dNODISPLAY",
            "-dBATCH",
            "-dNOPAUSE",
            "-c",
            prog,
        ])
        .stdin(std::process::Stdio::null())
        .output_deadline()
        .expect("run gs");
    assert!(out.status.success(), "gs rejected {prog}");
    String::from_utf8_lossy(&out.stdout).into_owned()
}

fn check(cases: &[(String, &str)]) {
    let have_gs = common::gs_available();
    for (prog, want) in cases {
        assert_eq!(pscat(prog), *want, "pscat: {prog}");
        if have_gs {
            assert_eq!(gs(prog), *want, "gs: {prog}");
        }
    }
}

fn ps_path(p: &Path) -> String {
    let s = p.to_str().unwrap();
    assert!(!s.contains(['(', ')']), "{s}");
    format!("({})", s.replace('\\', "\\\\"))
}

/// `cvi`, `cvr` and `cvn` read the string, so gs refuses a `noaccess` one
/// (`invalidaccess`) before it looks at the text (`(ab) noaccess cvi` is not a
/// syntax error), and leaves it. Only the reference that was restricted is
/// refused.
#[test]
fn a_noaccess_string_is_refused_by_cvi_cvr_and_cvn() {
    let cases: &[(&str, &str)] = &[
        ("(7) noaccess cvi", "/invalidaccess\n1\nstringtype\n"),
        ("(7) noaccess cvr", "/invalidaccess\n1\nstringtype\n"),
        ("(7) noaccess cvn", "/invalidaccess\n1\nstringtype\n"),
        ("(7) noaccess cvx cvn", "/invalidaccess\n1\nstringtype\n"),
        ("(7) cvx noaccess cvi", "/invalidaccess\n1\nstringtype\n"),
        ("1 (7) noaccess cvi", "/invalidaccess\n2\n1\nstringtype\n"),
        (
            "2.5 (7) noaccess cvr",
            "/invalidaccess\n2\nrealtype\nstringtype\n",
        ),
        ("(ab) noaccess cvi", "/invalidaccess\n1\nstringtype\n"),
        ("(ab) noaccess cvr", "/invalidaccess\n1\nstringtype\n"),
        ("() noaccess cvn", "/invalidaccess\n1\nstringtype\n"),
        (
            "(7) noaccess cvi cvx exec",
            "/invalidaccess\n1\nstringtype\n",
        ),
        ("(7) readonly cvi", "7\n"),
        ("(7) readonly cvr", "7.0\n"),
        ("(7) readonly cvn", "/7\n"),
        ("(7) dup noaccess pop cvi", "7\n"),
        ("(7) dup noaccess pop cvr", "7.0\n"),
        ("(7) dup noaccess pop cvn", "/7\n"),
        ("(7) cvi", "7\n"),
        ("7 cvi", "7\n"),
    ];
    check(
        &cases
            .iter()
            .map(|(p, w)| (stopped(p), *w))
            .collect::<Vec<_>>(),
    );
}

/// A string takes the write half of access as an array does (#1189): `readonly`,
/// `executeonly` and `noaccess` make the reference unwritable, so `cvs` and
/// `cvrs` into it, `put`, `putinterval` and `copy` raise `invalidaccess`, `wcheck`
/// is false, and views made from it (`getinterval`, `search`, `anchorsearch`,
/// `token`) are unwritable too. The refusal comes before every other check of
/// the call, `rangecheck` and `typecheck` included, and the operands stay.
#[test]
fn readonly_and_noaccess_strings_cannot_be_written() {
    let cases: &[(&str, &str)] = &[
        (
            "12345 5 string readonly cvs",
            "/invalidaccess\n2\n12345\nstringtype\n",
        ),
        ("7 (xx) readonly cvs", "/invalidaccess\n2\n7\nstringtype\n"),
        (
            "7 (xx) executeonly cvs",
            "/invalidaccess\n2\n7\nstringtype\n",
        ),
        (
            "(a) (xx) readonly cvs",
            "/invalidaccess\n2\nstringtype\nstringtype\n",
        ),
        (
            "7 5 string noaccess cvs",
            "/invalidaccess\n2\n7\nstringtype\n",
        ),
        (
            "5 string readonly 7 exch cvs",
            "/invalidaccess\n2\n7\nstringtype\n",
        ),
        (
            "20 string (xx) readonly cvs",
            "/invalidaccess\n2\nstringtype\nstringtype\n",
        ),
        (
            "(abc) readonly 2 string cvs",
            "/rangecheck\n2\nstringtype\nstringtype\n",
        ),
        ("(ab) readonly 4 string cvs", "(ab)\n"),
        (
            "(abc) readonly dup cvs",
            "/invalidaccess\n2\nstringtype\nstringtype\n",
        ),
        ("7 (xx) dup readonly pop cvs", "(7)\n"),
        (
            "7 (xx) readonly cvlit cvs",
            "/invalidaccess\n2\n7\nstringtype\n",
        ),
        (
            "7 (xx) readonly cvx cvs",
            "/invalidaccess\n2\n7\nstringtype\n",
        ),
        (
            "255 16 5 string readonly cvrs",
            "/invalidaccess\n3\n255\n16\nstringtype\n",
        ),
        (
            "255 16 (xx) readonly cvrs",
            "/invalidaccess\n3\n255\n16\nstringtype\n",
        ),
        (
            "255 16 (xx) executeonly cvrs",
            "/invalidaccess\n3\n255\n16\nstringtype\n",
        ),
        (
            "255 40 (xx) readonly cvrs",
            "/rangecheck\n3\n255\n40\nstringtype\n",
        ),
        (
            "(a) 16 (xx) readonly cvrs",
            "/invalidaccess\n3\nstringtype\n16\nstringtype\n",
        ),
        (
            "255 16 (x) readonly cvrs",
            "/invalidaccess\n3\n255\n16\nstringtype\n",
        ),
        ("255 16 (xx) dup readonly pop cvrs", "(FF)\n"),
        (
            "255 10 (xx) readonly cvrs",
            "/invalidaccess\n3\n255\n10\nstringtype\n",
        ),
        (
            "(abc) readonly 0 65 put",
            "/invalidaccess\n3\nstringtype\n0\n65\n",
        ),
        (
            "(abc) readonly 5 65 put",
            "/invalidaccess\n3\nstringtype\n5\n65\n",
        ),
        (
            "(abc) readonly 0 300 put",
            "/invalidaccess\n3\nstringtype\n0\n300\n",
        ),
        (
            "(abc) readonly 0 (x) put",
            "/invalidaccess\n3\nstringtype\n0\nstringtype\n",
        ),
        (
            "(abc) readonly (a) 65 put",
            "/invalidaccess\n3\nstringtype\nstringtype\n65\n",
        ),
        (
            "(abc) noaccess 0 65 put",
            "/invalidaccess\n3\nstringtype\n0\n65\n",
        ),
        (
            "(abc) executeonly 0 65 put",
            "/invalidaccess\n3\nstringtype\n0\n65\n",
        ),
        ("(abc) dup readonly pop 0 66 put", ""),
        (
            "(abc) dup readonly 0 1 getinterval 0 66 put",
            "/invalidaccess\n4\nstringtype\nstringtype\n0\n66\n",
        ),
        (
            "(abc) readonly 0 2 getinterval 0 90 put",
            "/invalidaccess\n3\nstringtype\n0\n90\n",
        ),
        (
            "(abc) 0 2 getinterval readonly 0 90 put",
            "/invalidaccess\n3\nstringtype\n0\n90\n",
        ),
        ("(abc) dup 0 1 getinterval readonly pop 0 66 put", ""),
        (
            "(abc) readonly 0 (x) putinterval",
            "/invalidaccess\n3\nstringtype\n0\nstringtype\n",
        ),
        (
            "(abc) readonly 4 (x) putinterval",
            "/invalidaccess\n3\nstringtype\n4\nstringtype\n",
        ),
        (
            "(abc) readonly -1 (x) putinterval",
            "/invalidaccess\n3\nstringtype\n-1\nstringtype\n",
        ),
        (
            "(abc) readonly 0 1 putinterval",
            "/invalidaccess\n3\nstringtype\n0\n1\n",
        ),
        (
            "(abc) readonly (x) (y) putinterval",
            "/invalidaccess\n3\nstringtype\nstringtype\nstringtype\n",
        ),
        (
            "(abc) noaccess 0 1 putinterval",
            "/invalidaccess\n3\nstringtype\n0\n1\n",
        ),
        (
            "(abc) readonly 0 (xxxxx) putinterval",
            "/invalidaccess\n3\nstringtype\n0\nstringtype\n",
        ),
        (
            "(abc) readonly 1 1 putinterval",
            "/invalidaccess\n3\nstringtype\n1\n1\n",
        ),
        (
            "(abc) noaccess 0 (x) putinterval",
            "/invalidaccess\n3\nstringtype\n0\nstringtype\n",
        ),
        (
            "(abc) 0 (x) noaccess putinterval",
            "/invalidaccess\n3\nstringtype\n0\nstringtype\n",
        ),
        ("(abc) 0 (x) readonly putinterval", ""),
        ("(abc) dup readonly pop 0 (x) putinterval", ""),
        ("1 (abc) readonly copy", "/typecheck\n2\n1\nstringtype\n"),
        (
            "[1] (abc) readonly copy",
            "/typecheck\n2\narraytype\nstringtype\n",
        ),
        ("1 (abc) noaccess copy", "/typecheck\n2\n1\nstringtype\n"),
        (
            "(a) (abc) readonly copy",
            "/invalidaccess\n2\nstringtype\nstringtype\n",
        ),
        (
            "(abc) (a) readonly copy",
            "/invalidaccess\n2\nstringtype\nstringtype\n",
        ),
        (
            "(abc) (xyz) readonly copy",
            "/invalidaccess\n2\nstringtype\nstringtype\n",
        ),
        ("(a) readonly (abc) copy", "(a)\n"),
        (
            "(a) readonly (abc) readonly copy",
            "/invalidaccess\n2\nstringtype\nstringtype\n",
        ),
        ("(abc) readonly 4 string copy", "(abc)\n"),
        (
            "(abc) 3 string readonly copy",
            "/invalidaccess\n2\nstringtype\nstringtype\n",
        ),
        (
            "(abcde) readonly 4 string copy",
            "/rangecheck\n2\nstringtype\nstringtype\n",
        ),
        (
            "(a) (abc) noaccess copy",
            "/invalidaccess\n2\nstringtype\nstringtype\n",
        ),
        ("(a) readonly wcheck", "false\n"),
        ("(a) readonly rcheck", "true\n"),
        ("(a) wcheck", "true\n"),
        ("(a) rcheck", "true\n"),
        ("(a) executeonly wcheck", "false\n"),
        ("(a) noaccess wcheck", "false\n"),
        ("(a) noaccess rcheck", "false\n"),
        ("(a) readonly cvx wcheck", "false\n"),
        ("(a) readonly cvlit wcheck", "false\n"),
        ("(a) dup readonly pop wcheck", "true\n"),
        ("(a) readonly dup cvx cvlit wcheck", "(a)\nfalse\n"),
        ("/k (a) readonly def k wcheck", "false\n"),
        ("(a) readonly 1 array astore 0 get wcheck", "false\n"),
        ("(a) readonly 1 array astore wcheck", "true\n"),
        ("(abc) readonly 0 2 getinterval wcheck", "false\n"),
        ("(abc) noaccess dup noaccess pop wcheck", "false\n"),
        ("(a) noaccess readonly", "/invalidaccess\n1\nstringtype\n"),
        ("(a) readonly noaccess pop 1", "1\n"),
        ("(a) readonly readonly", "(a)\n"),
        ("(a) readonly executeonly wcheck", "false\n"),
        ("(abc) readonly (b) search pop pop wcheck", "(c)\nfalse\n"),
        (
            "(abc) readonly (b) search pop exch pop wcheck",
            "(c)\nfalse\n",
        ),
        (
            "(abc) readonly (b) search pop 3 1 roll pop pop wcheck",
            "false\n",
        ),
        ("(abc) readonly (z) search pop wcheck", "false\n"),
        ("(abc) readonly (a) anchorsearch pop pop wcheck", "false\n"),
        ("(abc) readonly (z) anchorsearch pop wcheck", "false\n"),
        ("(abc) readonly token pop pop wcheck", "false\n"),
        ("(abc) readonly cvx token pop pop wcheck", "false\n"),
        ("(abc) (b) search pop pop wcheck", "(c)\ntrue\n"),
        ("(abc) (a) anchorsearch pop pop wcheck", "true\n"),
        ("(abc) token pop pop wcheck", "true\n"),
        (
            "[1 2] readonly 0 5 put",
            "/invalidaccess\n3\narraytype\n0\n5\n",
        ),
        (
            "[1 2] readonly 0 [9] putinterval",
            "/invalidaccess\n3\narraytype\n0\narraytype\n",
        ),
        ("[1 2] readonly wcheck", "false\n"),
        ("[1 2] wcheck", "true\n"),
        ("[1 2] readonly 0 1 getinterval wcheck", "false\n"),
        ("[1 2] noaccess wcheck", "false\n"),
        ("[1 2] rcheck", "true\n"),
    ];
    check(
        &cases
            .iter()
            .map(|(p, w)| (stopped(p), *w))
            .collect::<Vec<_>>(),
    );
}

/// `get` and `getinterval` read the string, so gs refuses a `noaccess` one
/// before it looks at the index or the length. `readonly` and arrays are read as
/// before.
#[test]
fn get_and_getinterval_refuse_a_noaccess_string() {
    let cases: &[(&str, &str)] = &[
        ("(abc) noaccess 0 get", "/invalidaccess\n2\nstringtype\n0\n"),
        ("(abc) noaccess 5 get", "/invalidaccess\n2\nstringtype\n5\n"),
        (
            "(abc) noaccess -1 get",
            "/invalidaccess\n2\nstringtype\n-1\n",
        ),
        (
            "(abc) noaccess (x) get",
            "/invalidaccess\n2\nstringtype\nstringtype\n",
        ),
        (
            "(abc) noaccess /n get",
            "/invalidaccess\n2\nstringtype\nnametype\n",
        ),
        (
            "(abc) noaccess 0 1 getinterval",
            "/invalidaccess\n3\nstringtype\n0\n1\n",
        ),
        (
            "(abc) noaccess 1 5 getinterval",
            "/invalidaccess\n3\nstringtype\n1\n5\n",
        ),
        (
            "(abc) noaccess -1 1 getinterval",
            "/invalidaccess\n3\nstringtype\n-1\n1\n",
        ),
        (
            "(abc) noaccess (x) 1 getinterval",
            "/invalidaccess\n3\nstringtype\nstringtype\n1\n",
        ),
        (
            "(abc) noaccess 1 (x) getinterval",
            "/invalidaccess\n3\nstringtype\n1\nstringtype\n",
        ),
        (
            "1 2 (abc) noaccess 0 get",
            "/invalidaccess\n4\n1\n2\nstringtype\n0\n",
        ),
        (
            "(abc) cvx noaccess 0 get",
            "/invalidaccess\n2\nstringtype\n0\n",
        ),
        ("(abc) dup noaccess pop 0 get", "97\n"),
        ("(abc) readonly 0 get", "97\n"),
        ("(abc) readonly 0 1 getinterval", "(a)\n"),
        ("(abc) readonly 5 get", "/rangecheck\n2\nstringtype\n5\n"),
        (
            "(abc) readonly -1 1 getinterval",
            "/rangecheck\n3\nstringtype\n-1\n1\n",
        ),
        ("(abc) 5 get", "/rangecheck\n2\nstringtype\n5\n"),
        (
            "(abc) 1 5 getinterval",
            "/rangecheck\n3\nstringtype\n1\n5\n",
        ),
        ("(abc) (x) get", "/typecheck\n2\nstringtype\nstringtype\n"),
        (
            "(abc) 1 (x) getinterval",
            "/typecheck\n3\nstringtype\n1\nstringtype\n",
        ),
        ("[1 2] readonly 0 get", "1\n"),
        (
            "(abc) noaccess 0 get 0 get",
            "/invalidaccess\n2\nstringtype\n0\n",
        ),
    ];
    check(
        &cases
            .iter()
            .map(|(p, w)| (stopped(p), *w))
            .collect::<Vec<_>>(),
    );
}

/// The order gs checks `cvs` and `cvrs` in: a short stack is `stackunderflow`
/// (`cvrs` needs two operands to look at its radix and a third for the number),
/// then the radix (a type, then 2 to 36), the buffer (a string, then writable),
/// and the number last: anything that is not a number is `rangecheck` there.
#[test]
fn cvs_and_cvrs_check_their_operands_in_gs_order() {
    let cases: &[(&str, &str)] = &[
        ("1 cvs", "/stackunderflow\n1\n1\n"),
        ("7 cvs", "/stackunderflow\n1\n7\n"),
        ("/n cvs", "/stackunderflow\n1\nnametype\n"),
        ("(a) cvs", "/stackunderflow\n1\nstringtype\n"),
        ("16 cvrs", "/stackunderflow\n1\n16\n"),
        ("255 cvrs", "/stackunderflow\n1\n255\n"),
        ("/n cvrs", "/stackunderflow\n1\nnametype\n"),
        ("(xx) cvrs", "/stackunderflow\n1\nstringtype\n"),
        ("cvs", "/stackunderflow\n0\n"),
        ("cvrs", "/stackunderflow\n0\n"),
        ("255 16 cvrs", "/rangecheck\n2\n255\n16\n"),
        ("255 255 cvrs", "/rangecheck\n2\n255\n255\n"),
        ("255 40 cvrs", "/rangecheck\n2\n255\n40\n"),
        ("255 /n cvrs", "/rangecheck\n2\n255\nnametype\n"),
        ("40 16 cvrs", "/rangecheck\n2\n40\n16\n"),
        ("255 40 1 cvrs", "/rangecheck\n3\n255\n40\n1\n"),
        ("255 40 /n cvrs", "/rangecheck\n3\n255\n40\nnametype\n"),
        ("255 1 1 cvrs", "/rangecheck\n3\n255\n1\n1\n"),
        ("255 0 1 cvrs", "/rangecheck\n3\n255\n0\n1\n"),
        ("255 37 (xx) cvrs", "/rangecheck\n3\n255\n37\nstringtype\n"),
        ("255 36 (xx) cvrs", "(73)\n"),
        ("255 2 (xx) cvrs", "/rangecheck\n3\n255\n2\nstringtype\n"),
        (
            "255 40 (xx) noaccess cvrs",
            "/rangecheck\n3\n255\n40\nstringtype\n",
        ),
        (
            "255 40 (xx) readonly cvrs",
            "/rangecheck\n3\n255\n40\nstringtype\n",
        ),
        ("(a) 40 1 cvrs", "/rangecheck\n3\nstringtype\n40\n1\n"),
        ("255 (a) 1 cvrs", "/typecheck\n3\n255\nstringtype\n1\n"),
        ("255 1.5 1 cvrs", "/typecheck\n3\n255\nrealtype\n1\n"),
        ("255 16 1 cvrs", "/typecheck\n3\n255\n16\n1\n"),
        ("255 16 /n cvrs", "/typecheck\n3\n255\n16\nnametype\n"),
        ("255 16 (x) cvrs", "/rangecheck\n3\n255\n16\nstringtype\n"),
        ("16 (xx) cvrs", "/stackunderflow\n2\n16\nstringtype\n"),
        (
            "16 (xx) noaccess cvrs",
            "/invalidaccess\n2\n16\nstringtype\n",
        ),
        (
            "16 (xx) readonly cvrs",
            "/invalidaccess\n2\n16\nstringtype\n",
        ),
        ("16 /n cvrs", "/typecheck\n2\n16\nnametype\n"),
        ("16 1 cvrs", "/typecheck\n2\n16\n1\n"),
        (
            "(a) 16 (xx) cvrs",
            "/rangecheck\n3\nstringtype\n16\nstringtype\n",
        ),
        (
            "/n 16 (xx) cvrs",
            "/rangecheck\n3\nnametype\n16\nstringtype\n",
        ),
        (
            "(a) 16 20 string cvrs",
            "/rangecheck\n3\nstringtype\n16\nstringtype\n",
        ),
        (
            "(7) 16 20 string cvrs",
            "/rangecheck\n3\nstringtype\n16\nstringtype\n",
        ),
        (
            "/n 16 20 string cvrs",
            "/rangecheck\n3\nnametype\n16\nstringtype\n",
        ),
        (
            "(a) 10 (xx) cvrs",
            "/rangecheck\n3\nstringtype\n10\nstringtype\n",
        ),
        (
            "(a) 10 20 string cvrs",
            "/rangecheck\n3\nstringtype\n10\nstringtype\n",
        ),
        (
            "/n 10 20 string cvrs",
            "/rangecheck\n3\nnametype\n10\nstringtype\n",
        ),
        (
            "(a) 16 (xx) noaccess cvrs",
            "/invalidaccess\n3\nstringtype\n16\nstringtype\n",
        ),
        ("255 16 (xx) cvrs", "(FF)\n"),
        ("255.5 16 (xx) cvrs", "(FF)\n"),
        ("255 10 (xxx) cvrs", "(255)\n"),
        ("255 10 (xx) cvrs", "/rangecheck\n3\n255\n10\nstringtype\n"),
        ("(a) 36 1 cvrs", "/typecheck\n3\nstringtype\n36\n1\n"),
        ("7 (xx) cvs", "(7)\n"),
        ("1 7 cvs", "/typecheck\n2\n1\n7\n"),
        ("7 /n cvs", "/typecheck\n2\n7\nnametype\n"),
        ("7 1 cvs", "/typecheck\n2\n7\n1\n"),
        (
            "(abcdef) 2 string cvs",
            "/rangecheck\n2\nstringtype\nstringtype\n",
        ),
        (
            "(abcdef) 2 string noaccess cvs",
            "/invalidaccess\n2\nstringtype\nstringtype\n",
        ),
        (
            "(abcdef) 2 string readonly cvs",
            "/invalidaccess\n2\nstringtype\nstringtype\n",
        ),
        ("/n 1 cvs", "/typecheck\n2\nnametype\n1\n"),
        ("7 (xx) cvs", "(7)\n"),
        ("1.5 (xx) cvs", "/rangecheck\n2\nrealtype\nstringtype\n"),
        ("-1 (xx) cvs", "(-1)\n"),
        ("true (xxxx) cvs", "(true)\n"),
        ("(a) (xx) cvs", "(a)\n"),
    ];
    check(
        &cases
            .iter()
            .map(|(p, w)| (stopped(p), *w))
            .collect::<Vec<_>>(),
    );
}

/// `readstring`, `readline` and `readhexstring` write into their string. A
/// short stack is `stackunderflow` first for `readline` and `readhexstring`
/// (the string and the file are both taken before the string is looked at),
/// but `invalidaccess` for `readstring`.
#[test]
fn a_readonly_or_noaccess_string_is_not_read_into() {
    let root = common::scratch_dir("string-access-file");
    let data = root.join("data.txt");
    std::fs::write(&data, "hello world\nline two\n").unwrap();
    let file = ps_path(&data);
    let cases: &[(&str, &str)] = &[
        (
            "(small) readonly readline",
            "/stackunderflow\n1\nstringtype\n",
        ),
        (
            "(small) readonly readhexstring",
            "/stackunderflow\n1\nstringtype\n",
        ),
        (
            "(small) noaccess readline",
            "/stackunderflow\n1\nstringtype\n",
        ),
        (
            "(small) noaccess readhexstring",
            "/stackunderflow\n1\nstringtype\n",
        ),
        (
            "(small) executeonly readline",
            "/stackunderflow\n1\nstringtype\n",
        ),
        (
            "(small) executeonly readhexstring",
            "/stackunderflow\n1\nstringtype\n",
        ),
        (
            "(small) readonly readstring",
            "/invalidaccess\n1\nstringtype\n",
        ),
        (
            "(small) noaccess readstring",
            "/invalidaccess\n1\nstringtype\n",
        ),
        ("5 readline", "/stackunderflow\n1\n5\n"),
        ("5 readhexstring", "/stackunderflow\n1\n5\n"),
        ("(small) readline", "/stackunderflow\n1\nstringtype\n"),
        ("(small) readhexstring", "/stackunderflow\n1\nstringtype\n"),
        (
            "1 5 string readonly readstring",
            "/invalidaccess\n2\n1\nstringtype\n",
        ),
        (
            "1 5 string noaccess readline",
            "/invalidaccess\n2\n1\nstringtype\n",
        ),
        (
            "(x) 5 string readonly readhexstring",
            "/invalidaccess\n2\nstringtype\nstringtype\n",
        ),
        (
            "FILE (r) file 5 string readonly readstring",
            "/invalidaccess\n2\nfiletype\nstringtype\n",
        ),
        (
            "FILE (r) file 5 string noaccess readstring",
            "/invalidaccess\n2\nfiletype\nstringtype\n",
        ),
        (
            "FILE (r) file 5 string readonly readline",
            "/invalidaccess\n2\nfiletype\nstringtype\n",
        ),
        (
            "FILE (r) file 5 string noaccess readline",
            "/invalidaccess\n2\nfiletype\nstringtype\n",
        ),
        (
            "FILE (r) file 5 string readonly readhexstring",
            "/invalidaccess\n2\nfiletype\nstringtype\n",
        ),
        (
            "FILE (r) file 5 string noaccess readhexstring",
            "/invalidaccess\n2\nfiletype\nstringtype\n",
        ),
        (
            "FILE (r) file 1 string readonly readstring",
            "/invalidaccess\n2\nfiletype\nstringtype\n",
        ),
        (
            "FILE (r) file 0 string readonly readstring",
            "/invalidaccess\n2\nfiletype\nstringtype\n",
        ),
        ("FILE (r) file readonly 5 string readstring pop pop", ""),
        ("FILE (r) file 5 string readstring", "(hello)\ntrue\n"),
        (
            "FILE (r) file 5 string dup readonly pop readstring",
            "(hello)\ntrue\n",
        ),
        (
            "FILE (r) file 5 string readline",
            "/rangecheck\n2\nfiletype\nstringtype\n",
        ),
        ("FILE (r) file 5 string readonly 0 get", "-file-\n0\n"),
        (
            "FILE (r) file 5 string readonly 1 index pop pop",
            "-file-\n",
        ),
        ("FILE (r) file 1 readstring", "/typecheck\n2\nfiletype\n1\n"),
        (
            "5 string readonly FILE (r) file exch readstring",
            "/invalidaccess\n2\nfiletype\nstringtype\n",
        ),
    ];
    check(
        &cases
            .iter()
            .map(|(p, w)| (stopped(&p.replace("FILE", &file)), *w))
            .collect::<Vec<_>>(),
    );
}

/// A `noaccess` file cannot be read or written either: `rcheck` and `wcheck` say
/// false.
#[test]
fn rcheck_and_wcheck_of_a_noaccess_file() {
    let root = common::scratch_dir("string-access-file");
    let data = root.join("data.txt");
    std::fs::write(&data, "hello world\nline two\n").unwrap();
    let file = ps_path(&data);
    let cases: &[(&str, &str)] = &[
        ("FILE (r) file noaccess rcheck", "false\n"),
        ("FILE (r) file noaccess wcheck", "false\n"),
        ("FILE (r) file rcheck", "true\n"),
        ("FILE (r) file readonly rcheck", "true\n"),
        ("FILE (r) file noaccess cvx rcheck", "false\n"),
    ];
    check(
        &cases
            .iter()
            .map(|(p, w)| (stopped(&p.replace("FILE", &file)), *w))
            .collect::<Vec<_>>(),
    );
}
