//! No operator panics on extreme operands (#1524). Every operator in
//! `systemdict` (found at test time) runs on every tuple of zero to three
//! operands drawn from {0, -0.0, 1, -1, i32::MAX, i64::MAX, i64::MIN, 1e300,
//! -1e300, NaN, inf}, and on one or two operands mixing those with a string,
//! an array of extremes and a matrix of extremes; each tuple once with no
//! current path and once with an open path, so the path and painting
//! operators reach their arithmetic. Any outcome but a panic
//! passes: a PostScript error, a limit stop, a result. A panic in the
//! optimised `ci` build with debug assertions and overflow checks on is a
//! failure, unless `tests/data/operator_panic_gaps.txt` lists it as a known
//! gap; a listed gap that no longer panics fails too, so the list cannot rot.
//!
//! Each call runs under step, time and memory caps (the memory cap counts the
//! whole process, so a neighbouring shard can make it refuse a call: that is
//! a refusal, not a panic, and passes).

use pscat::object::Object;
use pscat::{Interp, Limits};
use std::collections::BTreeSet;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::time::Duration;

#[global_allocator]
static ALLOC: pscat::TrackingAllocator = pscat::TrackingAllocator;

const SHARDS: usize = 8;

/// The current path of the sweep's second pass.
const PATH: &str = "newpath 10 10 moveto 50 50 lineto 50 10 lineto";

/// Operators the sweep does not call: they end the run or read stdin, or
/// touch files.
const NOT_CALLED: &[&str] = &[
    "executive",
    "prompt",
    "file",
    "run",
    "deletefile",
    "renamefile",
    "filenameforall",
];

fn scalars() -> Vec<(String, Object)> {
    vec![
        ("0".into(), Object::int(0)),
        ("-0.0".into(), Object::real(-0.0)),
        ("1".into(), Object::int(1)),
        ("-1".into(), Object::int(-1)),
        ("i32::MAX".into(), Object::int(i64::from(i32::MAX))),
        ("i64::MAX".into(), Object::int(i64::MAX)),
        ("i64::MIN".into(), Object::int(i64::MIN)),
        ("1e300".into(), Object::real(1e300)),
        ("-1e300".into(), Object::real(-1e300)),
        ("NaN".into(), Object::real(f64::NAN)),
        ("inf".into(), Object::real(f64::INFINITY)),
    ]
}

fn composites() -> Vec<(String, Object)> {
    let reals = |v: &[f64]| Object::array(v.iter().map(|&r| Object::real(r)).collect());
    vec![
        ("(x)".into(), Object::string(b"x".to_vec())),
        (
            "[1e300 NaN -1 0]".into(),
            reals(&[1e300, f64::NAN, -1.0, 0.0]),
        ),
        (
            "[1e300 0 0 1e300 NaN inf]".into(),
            reals(&[1e300, 0.0, 0.0, 1e300, f64::NAN, f64::INFINITY]),
        ),
    ]
}

/// The operand tuples (bottom first).
fn tuples() -> Vec<Vec<(String, Object)>> {
    let s = scalars();
    let mut out: Vec<Vec<(String, Object)>> = vec![vec![]];
    for a in &s {
        out.push(vec![a.clone()]);
        for b in &s {
            out.push(vec![a.clone(), b.clone()]);
            for c in &s {
                out.push(vec![a.clone(), b.clone(), c.clone()]);
            }
        }
    }
    let mut all = s.clone();
    all.extend(composites());
    for c in composites() {
        out.push(vec![c.clone()]);
        for a in &all {
            out.push(vec![a.clone(), c.clone()]);
            out.push(vec![c.clone(), a.clone()]);
        }
    }
    out
}

fn operators() -> Vec<String> {
    let mut it = Interp::new();
    it.capture_stdout();
    it.run_str("systemdict { type /operatortype eq { =only (\\n) print } { pop } ifelse } forall")
        .expect("enumerate systemdict");
    let mut v: Vec<String> = String::from_utf8_lossy(it.captured_stdout())
        .lines()
        .map(str::to_string)
        .collect();
    v.sort();
    v.dedup();
    v
}

fn fresh() -> Interp {
    let mut it = Interp::with_page(64, 64).expect("page");
    it.capture_stdout();
    it.quiet_stderr();
    it.set_read_roots(&[] as &[&str]).expect("read roots");
    it
}

fn limit(it: &mut Interp) {
    it.set_limits(
        Limits::none()
            .with_max_steps(200_000)
            .with_max_time(Duration::from_secs(2))
            .with_max_memory(512 << 20),
    )
    .expect("the allocator is installed");
}

#[derive(Debug, Clone)]
struct Gap {
    kind: String,
    what: String,
    line: usize,
}

fn gaps() -> Vec<Gap> {
    let path = format!(
        "{}/tests/data/operator_panic_gaps.txt",
        env!("CARGO_MANIFEST_DIR")
    );
    let text = std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("read {path}: {e}"));
    let mut out = Vec::new();
    for (n, line) in text.lines().enumerate() {
        if line.starts_with('#') || line.trim().is_empty() {
            continue;
        }
        let cols: Vec<&str> = line.split('\t').collect();
        assert!(
            cols.len() == 4 && matches!(cols[0], "call" | "program") && !cols[3].trim().is_empty(),
            "operator_panic_gaps.txt:{}: `call|program <TAB> what <TAB> issue <TAB> note`: {line:?}",
            n + 1
        );
        out.push(Gap {
            kind: cols[0].to_string(),
            what: cols[1].to_string(),
            line: n + 1,
        });
    }
    out
}

/// Run `f` on `it`; true if it panicked (and `it` is then replaced).
fn panicked(it: &mut Interp, f: impl FnOnce(&mut Interp)) -> bool {
    let r = catch_unwind(AssertUnwindSafe(|| f(it)));
    // A panic inside a run comes back as `PsError::Panicked` and poisons
    // the interpreter (#1560); one outside a run still unwinds.
    if r.is_err() || it.poisoned().is_some() {
        *it = fresh();
        true
    } else {
        false
    }
}

fn run_shard(shard: usize) {
    let known: BTreeSet<String> = gaps()
        .into_iter()
        .filter(|g| g.kind == "call")
        .map(|g| g.what)
        .collect();
    let tuples = tuples();
    let mut found = BTreeSet::new();
    for (i, op) in operators().iter().enumerate() {
        if i % SHARDS != shard || NOT_CALLED.contains(&op.as_str()) {
            continue;
        }
        let mut it = fresh();
        // Each tuple twice: with no current path, and with an open
        // three-point one, so the path and painting operators get past
        // `nocurrentpoint` to their arithmetic.
        for (prefix, tag) in [("", ""), (PATH, "[path] ")] {
            for t in &tuples {
                let what = format!(
                    "{tag}{}",
                    t.iter()
                        .map(|(s, _)| s.as_str())
                        .chain([op.as_str()])
                        .collect::<Vec<_>>()
                        .join(" ")
                );
                let boom = panicked(&mut it, |it| {
                    it.clear_operands();
                    limit(it);
                    let _ = it.run_str(&format!(
                        "{{ countdictstack 3 le {{ exit }} if end }} loop initgraphics {prefix}"
                    ));
                    it.clear_operands();
                    for (_, o) in t {
                        it.push(o.clone());
                    }
                    let r = it.run_str(op);
                    if std::env::var_os("PSCAT_SWEEP_TRACE").is_some() {
                        eprintln!("{what}: {r:?}");
                    }
                });
                if boom {
                    found.insert(what);
                }
            }
        }
    }
    let new: Vec<&String> = found.iter().filter(|w| !known.contains(*w)).collect();
    // A known call in this shard that no longer panics: the row is stale.
    let ops: BTreeSet<String> = operators()
        .into_iter()
        .enumerate()
        .filter(|(i, _)| i % SHARDS == shard)
        .map(|(_, o)| o)
        .collect();
    let stale: Vec<&String> = known
        .iter()
        .filter(|w| w.rsplit(' ').next().is_some_and(|op| ops.contains(op)) && !found.contains(*w))
        .collect();
    assert!(
        new.is_empty() && stale.is_empty(),
        "operators panicked on these calls (fix them, or list them in tests/data/operator_panic_gaps.txt):\n  {}\n\
         listed panics that no longer happen (remove their rows):\n  {}",
        new.iter()
            .map(|s| s.as_str())
            .collect::<Vec<_>>()
            .join("\n  "),
        stale
            .iter()
            .map(|s| s.as_str())
            .collect::<Vec<_>>()
            .join("\n  ")
    );
}

macro_rules! shards {
    ($($name:ident = $n:expr),*) => {
        $(#[test] fn $name() { run_shard($n); })*
    };
}
shards!(
    shard_0 = 0,
    shard_1 = 1,
    shard_2 = 2,
    shard_3 = 3,
    shard_4 = 4,
    shard_5 = 5,
    shard_6 = 6,
    shard_7 = 7
);

/// Whole programs known to panic: each must still panic, or its row goes.
#[test]
fn known_panic_programs_still_panic() {
    for g in gaps().into_iter().filter(|g| g.kind == "program") {
        let mut it = fresh();
        let boom = panicked(&mut it, |it| {
            limit(it);
            let _ = it.run_str(&g.what);
        });
        assert!(
            boom,
            "operator_panic_gaps.txt:{}: `{}` no longer panics: remove the row",
            g.line, g.what
        );
    }
}

/// The program that was the one known panic (#1522, a 1e10-wide stroke) and
/// its relatives run under the sweep's limits without one: a regression test
/// that does not depend on a row in the list of known gaps.
#[test]
fn the_old_known_panic_programs_do_not_panic() {
    for src in [
        "1e10 setlinewidth 10 10 moveto 50 50 lineto 50 10 lineto stroke",
        "1e10 setlinewidth 10 10 moveto 50 50 lineto 50 10 lineto strokepath fill",
        "-1e10 -1e10 2e10 2e10 rectclip 0 0 64 64 rectfill",
        "20 setlinewidth 0 0 moveto 1e10 1e10 lineto stroke",
    ] {
        let mut it = fresh();
        let boom = panicked(&mut it, |it| {
            limit(it);
            let _ = it.run_str(src);
        });
        assert!(!boom, "{src} panicked");
    }
}
