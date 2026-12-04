//! LanguageLevel 3 feature coverage (#1280), the half of "is this a Level 3 interpreter?" that
//! `tests/plrm_operators.rs` cannot see. That test checks the PLRM's operator names; a Level 3
//! interpreter must also run the Level 3 filters, colour space families, image dictionary forms and
//! resource categories of PLRM Appendix A.1, and none of those is a `systemdict` name.
//!
//! `tests/data/level3_features.txt` has one row per feature: a PostScript probe, whether it must
//! run (`present`) or must still stop with a named error (`missing` with its issue, `omitted` with a
//! reason). A feature that starts working fails the test until its row moves to `present`, so the
//! table cannot rot. `languagelevel` may report 3 only when no `missing` row is left.

use pscat::{Interp, Limits};
use std::collections::BTreeSet;

#[derive(Debug, Clone, Copy, PartialEq)]
enum Status {
    Present,
    Missing,
    Omitted,
}

#[derive(Debug)]
struct Row {
    status: Status,
    feature: String,
    issue: String,
    error: String,
    probe: String,
}

fn data() -> String {
    let path = format!(
        "{}/tests/data/level3_features.txt",
        env!("CARGO_MANIFEST_DIR")
    );
    std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("read {path}: {e}"))
}

fn rows() -> Vec<Row> {
    let mut out = Vec::new();
    let mut seen = BTreeSet::new();
    for line in data().lines() {
        if line.starts_with('#') || line.trim().is_empty() {
            continue;
        }
        let cols: Vec<&str> = line.split('\t').collect();
        assert!(
            cols.len() == 6,
            "level3_features.txt row needs 6 tab-separated columns: {line:?}"
        );
        let status = match cols[0] {
            "present" => Status::Present,
            "missing" => Status::Missing,
            "omitted" => Status::Omitted,
            other => panic!("{}: unknown status {other:?}", cols[1]),
        };
        let (feature, issue, error, probe) = (cols[1], cols[2], cols[3], cols[4]);
        assert!(
            seen.insert(feature.to_string()),
            "{feature} is listed twice"
        );
        assert!(!probe.trim().is_empty(), "{feature}: a row needs a probe");
        assert!(
            !cols[5].is_empty() || status == Status::Present,
            "{feature}: a gap needs a note"
        );
        match status {
            Status::Present => assert!(
                issue == "-" && error == "-",
                "{feature}: a present row has `-` for issue and error"
            ),
            Status::Missing => {
                let numbered = issue
                    .strip_prefix('#')
                    .is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()));
                assert!(
                    numbered || issue == "untracked",
                    "{feature}: the issue column is `#N` or `untracked`, got {issue:?}"
                );
                assert!(error != "-" && error != "ok", "{feature}: name the error");
            }
            Status::Omitted => {
                assert_eq!(issue, "-", "{feature}: an omission has no issue");
                assert!(error != "-" && error != "ok", "{feature}: name the error");
            }
        }
        out.push(Row {
            status,
            feature: feature.to_string(),
            issue: issue.to_string(),
            error: error.to_string(),
            probe: probe.to_string(),
        });
    }
    out
}

/// The error name a probe stops with, or `ok`.
fn run_probe(probe: &str) -> String {
    if let Some(name) = probe.strip_prefix("rust:") {
        return rust_probe(name);
    }
    let mut it = Interp::with_page(100, 100).expect("test page");
    // A probe that loops (a filter reading a source that never ends) must stop, not hang the suite.
    it.set_limits(Limits::none().with_max_steps(5_000_000))
        .expect("limits");
    let src = format!(
        "{{ {probe} }} stopped {{ $error /errorname get 40 string cvs }} {{ (ok) }} ifelse"
    );
    match it.run_str(&src) {
        Ok(()) => {
            let top = it.pop().expect("a result string").repr();
            top.trim_matches(|c| c == '(' || c == ')').to_string()
        }
        Err(e) => format!("{e:?}"),
    }
}

/// `ImageType 4` with `/MaskColor`: the key pixel must be left unpainted. Gs paints the left
/// pixel mid-grey and leaves the right one on the black backdrop; pscat accepts the dictionary
/// and paints both (#765). "ok" when masked, "unmasked" while the key is ignored.
fn rust_probe(name: &str) -> String {
    assert_eq!(name, "imagetype4_maskcolor", "unknown rust probe {name}");
    let mut it = Interp::with_page(100, 100).expect("test page");
    it.run_str(
        "0 setgray 0 0 100 100 rectfill 10 10 translate 80 80 scale
         << /ImageType 4 /Width 2 /Height 1 /BitsPerComponent 8 /ImageMatrix [2 0 0 1 0 0]
            /Decode [0 1] /DataSource <80ff> /ColorSpace /DeviceGray /MaskColor [255] >> image",
    )
    .expect("the dictionary is accepted");
    // Pixmap rows run top-down; the image spans x 10..90 and y 10..90 of a 100 pt page.
    let at = |x: u32| {
        let p = it.gfx().pixmap.pixel(x, 50).expect("pixel in bounds");
        (p.red(), p.green(), p.blue())
    };
    assert_eq!(at(30), (128, 128, 128), "the unkeyed pixel is painted");
    if at(70) == (0, 0, 0) {
        "ok"
    } else {
        "unmasked"
    }
    .to_string()
}

fn language_level() -> i64 {
    let mut it = Interp::with_page(10, 10).expect("test page");
    it.run_str("systemdict /languagelevel get").expect("level");
    it.pop().expect("level").repr().parse().expect("integer")
}

#[test]
fn level3_features_match_the_table() {
    let rows = rows();
    let mut report = String::new();
    for row in &rows {
        let got = run_probe(&row.probe);
        match row.status {
            Status::Present if got != "ok" => report.push_str(&format!(
                "  ! {}: the probe stops with {got}; it is listed `present` (fix it, or the regression)\n",
                row.feature
            )),
            Status::Missing | Status::Omitted if got == "ok" => report.push_str(&format!(
                "  - {}: the probe now runs; change its row in tests/data/level3_features.txt to `present`\n",
                row.feature
            )),
            Status::Missing | Status::Omitted if got != row.error => report.push_str(&format!(
                "  ~ {}: the probe stops with {got}, the table says {}; update the row (or the probe is wrong)\n",
                row.feature, row.error
            )),
            _ => {}
        }
    }
    let missing = rows.iter().filter(|r| r.status == Status::Missing).count();
    assert!(
        report.is_empty(),
        "tests/data/level3_features.txt and the interpreter disagree ({} rows, {missing} missing):\n{report}",
        rows.len()
    );
}

/// `languagelevel` 3 is a promise that every Level 3 feature runs. It waits on the `missing` rows
/// (the `omitted` ones are decided omissions, as in `tests/plrm_operators.rs`). One direction only:
/// closing the last gap does not force the flip into the same change, which is a release-note
/// decision (`notes/1280-level3-coverage.md`).
#[test]
fn languagelevel_3_waits_for_the_missing_rows() {
    let level = language_level();
    let missing: Vec<String> = rows()
        .iter()
        .filter(|r| r.status == Status::Missing)
        .map(|r| format!("{} ({})", r.feature, r.issue))
        .collect();
    assert!(
        level < 3 || missing.is_empty(),
        "languagelevel is {level} but these Level 3 features are still missing: {missing:?}"
    );
}

#[test]
fn the_check_can_say_not_ok() {
    // Control: a probe that stops must report its error, or the test above could pass on a
    // harness that always answers "ok".
    assert_eq!(run_probe("/no_such_name_1280 load"), "undefined");
    assert_eq!(run_probe("1 2 add pop"), "ok");
    assert_eq!(run_probe("1 0 div pop"), "undefinedresult");
}
