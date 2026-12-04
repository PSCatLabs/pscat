//! Issue #1727: in a `<< ... >>` literal a key that appears more than once
//! keeps its FIRST value. The PLRM's equivalent code for `>>` defines the
//! pairs from the top of the stack down, so the first pair is defined last
//! and wins; Ghostscript 10.07.1 agrees (every expected value below is from
//! a gs run, and `gs_agrees` runs the same program through a real `gs`).
//! `put` and `def` are untouched: they replace.

mod common;
use common::CommandDeadline as _;

use pscat::Interp;
use std::process::Command;

fn run(src: &str) -> String {
    let mut it = Interp::new();
    it.capture_stdout();
    it.run_str(src)
        .unwrap_or_else(|e| panic!("run failed: {}", it.error_report(&e)));
    String::from_utf8_lossy(it.captured_stdout()).into_owned()
}

/// Programs and their gs 10.07.1 output, line for line.
const CASES: &str = "\
<< /k 1 /k 2 >> /k get =\n\
<< /k 1 /k 2 /k 3 >> dup /k get = length =\n\
<< /a 1 /k 1 /b 2 /k 2 /c 3 /k 3 /d 4 /e 5 /f 6 /g 7 /h 8 /i 9 /j 10 /k 99 >> dup /k get = length =\n\
<< 1 /int 1.0 /real >> dup 1 get = dup 1.0 get = length =\n\
<< 1.0 /real 1 /int >> dup 1 get = length =\n\
<< /n /name (n) /str >> dup /n get = length =\n\
<< (n) /str /n /name >> dup /n get = length =\n\
<< /k << /a 1 /a 2 >> /k 5 >> /k get /a get =\n\
mark /k 1 /k 2 >> /k get =\n\
2 dict dup /k 1 put dup /k 2 put /k get =\n\
<< /k 1 /x 5 /k 2 >> dup /k 7 put /k get =\n\
<< 1 /int 1.0 /real >> {pop ==} forall\n\
<< 1.0 /real 1 /int >> {pop ==} forall\n";

const EXPECTED: &str =
    "1\n1\n1\n1\n11\nint\nint\n1\nreal\n1\nname\n1\nstr\n1\n1\n1\n2\n7\n1.0\n1\n";

/// 500 name pairs over 50 keys, then 30 integer pairs over 7 keys.
fn many_pairs() -> (String, &'static str) {
    let mut src = String::from("<< ");
    for i in 0..500 {
        src.push_str(&format!("/k{} {} ", i % 50, i));
    }
    src.push_str(">> dup /k0 get = dup /k49 get = length =\n<< ");
    for i in 0..30 {
        src.push_str(&format!("{} {} ", i % 7, i));
    }
    src.push_str(">> dup 0 get = dup 6 get = length =\n");
    (src, "0\n49\n50\n0\n6\n7\n")
}

#[test]
fn the_first_value_of_a_repeated_key_wins() {
    assert_eq!(run("<< /k 1 /k 2 >> /k get ="), "1\n");
    assert_eq!(run("<< /k 1 /k 2 /k 3 >> dup /k get = length ="), "1\n1\n");
}

#[test]
fn a_key_repeated_among_many_pairs_keeps_its_first_value() {
    let (src, want) = many_pairs();
    assert_eq!(run(&src), want);
}

#[test]
fn keys_that_compare_equal_count_as_repeats() {
    // 1 and 1.0 are the same key; so are the name /n and the string (n).
    assert_eq!(
        run("<< 1 /int 1.0 /real >> dup 1 get = dup 1.0 get = length ="),
        "int\nint\n1\n"
    );
    assert_eq!(
        run("<< 1.0 /real 1 /int >> dup 1 get = length ="),
        "real\n1\n"
    );
    assert_eq!(
        run("<< /n /name (n) /str >> dup /n get = length ="),
        "name\n1\n"
    );
    assert_eq!(
        run("<< (n) /str /n /name >> dup /n get = length ="),
        "str\n1\n"
    );
}

#[test]
fn the_nested_literal_and_the_mark_form_follow_the_same_rule() {
    assert_eq!(run("<< /k << /a 1 /a 2 >> /k 5 >> /k get /a get ="), "1\n");
    assert_eq!(run("mark /k 1 /k 2 >> /k get ="), "1\n");
}

#[test]
fn put_and_def_still_replace() {
    assert_eq!(run("2 dict dup /k 1 put dup /k 2 put /k get ="), "2\n");
    assert_eq!(run("<< /k 1 /x 5 >> dup /k 7 put /k get ="), "7\n");
    assert_eq!(run("/k 1 def /k 2 def k ="), "2\n");
}

#[test]
fn the_cases_print_what_gs_printed() {
    assert_eq!(run(CASES), EXPECTED);
    let (src, want) = many_pairs();
    assert_eq!(run(&src), want);
}

/// The same program through a real `gs`.
#[test]
fn gs_agrees() {
    if !common::gs_available() {
        return;
    }
    let dir = common::scratch_dir("dict_literal_duplicates");
    let ps = dir.join("cases.ps");
    let (many, many_want) = many_pairs();
    std::fs::write(&ps, format!("{CASES}{many}")).expect("write ps");
    let out = Command::new("gs")
        .args(["-q", "-dNOSAFER", "-dNODISPLAY", "-dBATCH"])
        .arg(&ps)
        .output_deadline()
        .expect("run gs");
    let _ = std::fs::remove_dir_all(&dir);
    assert!(out.status.success(), "gs failed");
    assert_eq!(
        String::from_utf8_lossy(&out.stdout),
        format!("{EXPECTED}{many_want}")
    );
}
