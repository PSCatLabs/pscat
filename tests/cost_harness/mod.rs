//! Operator cost conformance (#1524): the work an operator does on a large
//! operand is charged against `--max-steps`, whether the call succeeds or
//! fails, and a call a limit stops leaves its operands.
//!
//! Every operator in `systemdict` is found at test time, not from a hand
//! list. For each one the harness discovers which small operands it takes
//! (a tuple of up to six values from a small alphabet, grown from the top of
//! the stack down: `stackunderflow` asks for one more operand, `typecheck`
//! prunes the tuple, anything else accepts it). Each accepted tuple yields
//! probes: one operand at a time swapped for a large one (`S@1` is a 16 MiB
//! string one below the top), all the composite operands at once (`S1+S0`),
//! and a 100000-deep operand stack under the operands (`K`, `Km` with a mark
//! at its bottom, `K#` with every integer operand 99999). The program text of
//! a probe's small and large runs is the same apart from the fixture it
//! names, so the difference in `steps_used` is the operator's own charge.
//!
//! - **Steps** are the primary signal, exact and deterministic: a probe whose
//!   large run costs `LINEAR_MIN` steps more than its small run is `linear`.
//! - **CPU time** is a second signal, only for probes that are not linear: a
//!   large run that takes `GAP_CPU` more thread CPU than its small run (best
//!   of three, a 100-call loop when one call is quick) is real work that is
//!   not charged, a gap. It never fails a row on its own unless the gap is new
//!   and wide; a pinned gap that measures quick on another machine passes.
//! - For each linear probe, a hundred caught calls run into a small step cap
//!   (the charge survives `stopped`), and a call stopped by the cap halfway
//!   leaves the operand stack as it was.
//!
//! `tests/data/operator_cost_classes.txt` pins the result; how to read and
//! extend it is in `docs/dev/OPERATOR_COSTS.md`. `PSCAT_COST_CLASSIFY=1`
//! prints the measured rows instead of checking them.

#![allow(dead_code)]

use pscat::object::{Dict, Object, Value};
use pscat::{Interp, Limits, PsError};
use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;
use std::time::Duration;

/// The shards the operators are dealt into (by sorted index), one test each,
/// so libtest runs them on parallel threads.
pub(crate) const SHARDS: usize = 8;

/// The depth of the deep-stack probes.
const DEPTH: usize = 100_000;
/// The large count an integer operand is swapped for.
const BIG_COUNT: &str = "10000000";
/// A probe whose large run costs this many more steps than its small run is
/// charged for its operand's size. The fixtures are sized so that a charge
/// of a step per KiB or per thousand items is far above it (16384 for the
/// string, about 1000 for the array and the dictionary, about 100 for the
/// deep stack), and an O(1) operator's difference is 0.
const LINEAR_MIN: u64 = 16;
/// Uncharged CPU time that makes a probe a gap: the large run's best of three
/// against the small run's.
const GAP_CPU: Duration = Duration::from_millis(50);
/// The uncharged CPU time that fails a probe nobody has classified: ten
/// times `GAP_CPU`, so a probe near the line on one machine does not fail on
/// another. Between the two, the classify run proposes a gap row.
const GAP_FAIL_CPU: Duration = Duration::from_millis(500);
/// The most calls in a timing loop.
const LOOP_CALLS: usize = 100;

/// The small operand values tuples are made of. The composite ones and the
/// two small integers are "sizeable": a probe swaps them for a large one.
const ALPHABET: &[&str] = &[
    "0",
    "1",
    "1.5",
    "true",
    "(x)",
    "[1 1 10 10]",
    "{1 pop}",
    "/x",
    "<<0 0>>",
];

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Kind {
    /// 16 MiB string.
    S,
    /// 1M-element array of numbers (`1 1 10 10` repeated: real rectangles).
    A,
    /// 1M-object procedure (`1 pop` repeated).
    P,
    /// 1M-entry dictionary.
    D,
    /// A name of 16 MiB.
    N,
    /// A count of 10^7.
    I,
}

impl Kind {
    fn of(lit: &str) -> Option<Kind> {
        Some(match lit {
            "(x)" => Kind::S,
            "[1 1 10 10]" => Kind::A,
            "{1 pop}" => Kind::P,
            "<<0 0>>" => Kind::D,
            "/x" => Kind::N,
            "0" | "1" => Kind::I,
            _ => return None,
        })
    }

    fn letter(self) -> char {
        match self {
            Kind::S => 'S',
            Kind::A => 'A',
            Kind::P => 'P',
            Kind::D => 'D',
            Kind::N => 'N',
            Kind::I => 'I',
        }
    }

    /// The program text naming the small and the large fixture. `//` puts
    /// the object itself in the program, so a procedure is pushed, not run.
    fn text(self, lit: &str, big: bool) -> String {
        match (self, big) {
            (Kind::I, false) => lit.to_string(),
            (Kind::I, true) => BIG_COUNT.to_string(),
            (k, false) => format!("//$small{}", k.letter()),
            (k, true) => format!("//$big{}", k.letter()),
        }
    }
}

/// Operators that are not probed at all: what they do is not a function of
/// an operand's size, or running them with arbitrary operands would leave
/// the harness (end the run, read stdin, touch files, replace the page
/// device, unwind VM). Their rows in the data file say `exempt` with `*`.
const NOT_PROBED: &[&str] = &[
    "quit",
    "executive",
    "prompt",
    "file",
    "run",
    "deletefile",
    "renamefile",
    "filenameforall",
    "setpagedevice",
    "save",
    "restore",
    "loop",
    "startjob",
];

/// What a probe puts on the stack, and how.
#[derive(Clone, Debug)]
struct Probe {
    key: String,
    /// Operand text (bottom first) of the small and the large run.
    small: String,
    large: String,
    /// The fixtures the large run names.
    kinds: BTreeSet<Kind>,
    /// What goes under the operands in the large run only.
    deep: Deep,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Deep {
    None,
    Ints,
    MarkInts,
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

/// A fresh interpreter for one operator: a tiny page, no file reads but the
/// embedded library, output captured.
fn fresh() -> Interp {
    let mut it = Interp::with_page(64, 64).expect("page");
    it.capture_stdout();
    it.quiet_stderr();
    it.set_read_roots(&[] as &[&str]).expect("read roots");
    it
}

/// The limits every measured run has: loose enough never to stop a probe
/// (one that meets them is reported as too slow), tight enough that a hang
/// cannot stall the suite.
fn loose(it: &mut Interp) {
    it.set_limits(
        Limits::none()
            .with_max_steps(2_000_000_000)
            .with_max_time(Duration::from_secs(20)),
    )
    .expect("limits");
}

/// Leave the interpreter as a probe found it: no operands, the permanent
/// dictionaries only, local VM.
fn tidy(it: &mut Interp) {
    it.clear_operands();
    let _ = it.run_str("{ countdictstack 3 le { exit } if end } stopped pop false setglobal clear");
    it.clear_operands();
}

fn outcome(it: &mut Interp, tuple: &[&str], op: &str) -> String {
    tidy(it);
    let prog = format!(
        "{{ {} {op} }} stopped {{ $error /errorname get }} {{ /--ok-- }} ifelse",
        tuple.join(" ")
    );
    match it.run_str(&prog) {
        Err(e) => format!("uncaught {e}"),
        Ok(()) => it
            .operand_stack()
            .last()
            .map(|o| o.repr())
            .unwrap_or_default(),
    }
}

/// Every tuple (bottom first) the operator takes without a `typecheck` or a
/// `stackunderflow`, smallest first.
fn discover(it: &mut Interp, op: &str) -> Vec<Vec<&'static str>> {
    it.set_limits(
        Limits::none()
            .with_max_steps(1_000_000)
            .with_max_time(Duration::from_secs(60)),
    )
    .expect("limits");
    let mut accepted = Vec::new();
    let mut frontier: Vec<Vec<&'static str>> = vec![vec![]];
    for _arity in 0..=6 {
        let mut next = Vec::new();
        for t in &frontier {
            match outcome(it, t, op).as_str() {
                "/stackunderflow" => {
                    for a in ALPHABET {
                        let mut longer = vec![*a];
                        longer.extend(t.iter().copied());
                        next.push(longer);
                    }
                }
                // A tuple that runs into the step cap is an unbounded loop
                // (`0 0 1 {} for`), not a signature. Only the step cap
                // decides it, so a slow runner discovers the same tuples;
                // the time cap is a hang guard.
                "/typecheck" | "uncaught limitexceeded: steps" => {}
                "uncaught limitexceeded: time" => panic!(
                    "{op}: discovering its operands with {t:?} ran a minute under a \
                     million-step cap: a hang"
                ),
                _ => accepted.push(t.clone()),
            }
        }
        // A tuple tree this wide is all numbers (`curveto`): its numbers
        // are not sizeable, so the deeper tuples add no probes.
        if next.len() > 6000 {
            break;
        }
        frontier = next;
    }
    accepted
}

fn probes_of(accepted: &[Vec<&'static str>]) -> Vec<Probe> {
    let mut seen = BTreeSet::new();
    let mut out = Vec::new();
    let mut add = |p: Probe, out: &mut Vec<Probe>| {
        if seen.insert(p.key.clone()) {
            out.push(p);
        }
    };
    for t in accepted {
        let n = t.len();
        let kinds: Vec<Option<Kind>> = t.iter().map(|l| Kind::of(l)).collect();
        // One operand at a time.
        for (i, k) in kinds.iter().enumerate() {
            let Some(k) = *k else { continue };
            let text = |big: bool| {
                t.iter()
                    .enumerate()
                    .map(|(j, l)| match Kind::of(l) {
                        Some(kj) if j == i => kj.text(l, big),
                        Some(kj) => kj.text(l, false),
                        None => l.to_string(),
                    })
                    .collect::<Vec<_>>()
                    .join(" ")
            };
            add(
                Probe {
                    key: format!("{}@{}", k.letter(), n - 1 - i),
                    small: text(false),
                    large: text(true),
                    kinds: [k].into(),
                    deep: Deep::None,
                },
                &mut out,
            );
        }
        // Every composite operand at once (one storage for `s s copy`), the
        // integers left small so an index stays in range.
        let composite: Vec<usize> = (0..n)
            .filter(|&i| matches!(kinds[i], Some(k) if k != Kind::I))
            .collect();
        if composite.len() >= 2 {
            let key = composite
                .iter()
                .map(|&i| format!("{}{}", kinds[i].map_or('?', Kind::letter), n - 1 - i))
                .collect::<Vec<_>>()
                .join("+");
            let text = |big: bool| {
                t.iter()
                    .map(|l| match Kind::of(l) {
                        Some(Kind::I) => l.to_string(),
                        Some(k) => k.text(l, big),
                        None => l.to_string(),
                    })
                    .collect::<Vec<_>>()
                    .join(" ")
            };
            add(
                Probe {
                    key,
                    small: text(false),
                    large: text(true),
                    kinds: composite.iter().filter_map(|&i| kinds[i]).collect(),
                    deep: Deep::None,
                },
                &mut out,
            );
        }
    }
    // The deep stack, under the first tuple the operator took (none: under
    // no operands, so the operator takes its operands from the deep stack).
    let first: Vec<&str> = accepted.first().cloned().unwrap_or_default();
    let plain = |l: &&str| match Kind::of(l) {
        Some(Kind::I) | None => l.to_string(),
        Some(k) => k.text(l, false),
    };
    let base: Vec<String> = first.iter().map(plain).collect();
    let kinds: BTreeSet<Kind> = first
        .iter()
        .filter_map(|l| Kind::of(l))
        .filter(|&k| k != Kind::I)
        .collect();
    for (key, deep) in [("K", Deep::Ints), ("Km", Deep::MarkInts)] {
        out.push(Probe {
            key: key.to_string(),
            small: base.join(" "),
            large: base.join(" "),
            kinds: kinds.clone(),
            deep,
        });
    }
    if first.iter().any(|l| Kind::of(l) == Some(Kind::I)) {
        let counted: Vec<String> = first
            .iter()
            .map(|l| match Kind::of(l) {
                Some(Kind::I) => (DEPTH - 1).to_string(),
                _ => plain(l),
            })
            .collect();
        out.push(Probe {
            key: "K#".to_string(),
            small: counted.join(" "),
            large: counted.join(" "),
            kinds,
            deep: Deep::Ints,
        });
    }
    out
}

/// Define the fixtures a probe names, once per interpreter.
fn ensure_fixtures(it: &mut Interp, made: &mut BTreeSet<Kind>, kinds: &BTreeSet<Kind>) {
    if made.is_empty() {
        it.set_limits(Limits::none()).expect("limits");
        it.run_str(
            "/$smallS (x) def /$smallA [1 1 10 10] def /$smallP {1 pop} def \
             /$smallD <<0 0>> def /$smallN /x def",
        )
        .expect("small fixtures");
        made.insert(Kind::I);
    }
    for &k in kinds {
        if !made.insert(k) {
            continue;
        }
        let obj = match k {
            Kind::I => continue,
            Kind::S => Object::string(vec![0; 16 << 20]),
            Kind::A => Object::array(
                (0..1_000_000)
                    .map(|i| Object::real([1.0, 1.0, 10.0, 10.0][i % 4]))
                    .collect(),
            ),
            Kind::P => {
                // An executable name, not the operator: `bind` has work to
                // do on it, and a half-bound procedure shows (Codex round 1).
                let mut pop = Object::name("pop");
                pop.executable = true;
                Object::procedure(
                    (0..1_000_000)
                        .map(|i| {
                            if i % 2 == 0 {
                                Object::int(1)
                            } else {
                                pop.clone()
                            }
                        })
                        .collect(),
                )
            }
            Kind::D => {
                let mut d = Dict::new();
                for i in 0..1_000_000 {
                    d.put_obj(&Object::int(i), Object::int(i)).expect("int key");
                }
                Object::lit(Value::Dict(Rc::new(RefCell::new(d))))
            }
            Kind::N => {
                ensure_fixtures(it, made, &[Kind::S].into());
                it.set_limits(Limits::none()).expect("limits");
                it.run_str("/$bigN $bigS cvn def").expect("the large name");
                continue;
            }
        };
        it.push(obj);
        it.set_limits(Limits::none()).expect("limits");
        it.run_str(&format!("/$big{} exch def", k.letter()))
            .expect("define a fixture");
    }
}

/// Set up what goes under the operands.
fn lay(it: &mut Interp, deep: Deep) {
    if deep == Deep::MarkInts {
        it.push(Object::lit(Value::Mark));
    }
    if deep != Deep::None {
        for _ in 0..DEPTH {
            it.push_int(0);
        }
    }
}

fn below(deep: Deep) -> usize {
    match deep {
        Deep::None => 0,
        Deep::Ints => DEPTH,
        Deep::MarkInts => DEPTH + 1,
    }
}

struct Run {
    steps: u64,
    cpu: Duration,
    result: Result<(), PsError>,
}

/// One timed run of `calls` caught calls of `op` on `operands`.
fn run_calls(it: &mut Interp, op: &str, operands: &str, deep: Deep, calls: usize) -> Run {
    tidy(it);
    lay(it, deep);
    let reset = if deep == Deep::None {
        "clear".to_string()
    } else {
        let keep = below(deep);
        format!("count {keep} gt {{ count {keep} sub {{ pop }} repeat }} if")
    };
    let prog = if calls == 1 {
        format!("{{ {operands} {op} }} stopped pop")
    } else {
        format!("{calls} {{ {{ {operands} {op} }} stopped pop {reset} }} repeat")
    };
    loose(it);
    let (result, cpu) = crate::common::cpu_time_of(|| it.run_str(&prog));
    let steps = it.steps_used();
    if std::env::var("PSCAT_COST_TRACE").is_ok_and(|t| t == op) {
        eprintln!(
            "  run {calls}x [{operands}] deep={deep:?}: {result:?} {steps} steps {cpu:?} stack={}",
            it.operand_stack().len()
        );
    }
    tidy(it);
    Run { steps, cpu, result }
}

#[derive(Debug, Clone, PartialEq)]
enum Class {
    O1,
    Linear,
    Gap(String),
    TooSlow(String),
}

struct Verdict {
    key: String,
    class: Class,
    note: String,
    /// A linear probe whose time stop found its result published.
    late: Option<String>,
}

fn too_slow(r: &Result<(), PsError>) -> bool {
    matches!(r, Err(PsError::TimeExceeded) | Err(PsError::StepsExceeded))
}

/// Measure one probe.
/// `cpu_gap` is the uncharged CPU time that makes the probe a gap; `None`
/// measures steps only.
fn measure(it: &mut Interp, op: &str, p: &Probe, cpu_gap: Option<Duration>) -> Verdict {
    let small = run_calls(it, op, &p.small, Deep::None, 1);
    let large = run_calls(it, op, &p.large, p.deep, 1);
    let verdict = |class, note: String| Verdict {
        key: p.key.clone(),
        class,
        note,
        late: None,
    };
    if too_slow(&small.result) || too_slow(&large.result) {
        return verdict(
            Class::TooSlow(format!("{:?} / {:?}", small.result, large.result)),
            String::new(),
        );
    }
    let diff = large.steps.saturating_sub(small.steps);
    // Every verdict carries both counts, so a failure on CI reads from its log.
    let steps_note = format!("{} -> {} steps", small.steps, large.steps);
    if diff >= LINEAR_MIN {
        return verdict(Class::Linear, steps_note);
    }
    let Some(threshold) = cpu_gap else {
        return verdict(Class::O1, steps_note);
    };
    // Not charged: does it work? Enough calls that the uncharged work of a
    // gap at the threshold would take twice the threshold.
    // The step runs above warmed it (a name interned, a cache filled): time
    // one call again, so both modes and every run order see the same state.
    let warm = run_calls(it, op, &p.large, p.deep, 1).cpu;
    let calls = (threshold.as_nanos() * 2 / warm.as_nanos().max(10_000))
        .clamp(1, LOOP_CALLS as u128) as usize;
    let time = |it: &mut Interp, text: &str, deep: Deep| {
        let r = run_calls(it, op, text, deep, calls);
        (r.cpu, r.result)
    };
    let (mut big_cpu, r) = time(it, &p.large, p.deep);
    if too_slow(&r) {
        return verdict(
            Class::TooSlow(format!("{r:?} in {calls} calls")),
            String::new(),
        );
    }
    let (mut small_cpu, _) = time(it, &p.small, Deep::None);
    let wide =
        |big: Duration, small: Duration| big.saturating_sub(small) >= threshold && big >= small * 3;
    if wide(big_cpu, small_cpu) {
        // Best of three before it counts.
        for _ in 0..2 {
            big_cpu = big_cpu.min(time(it, &p.large, p.deep).0);
            small_cpu = small_cpu.min(time(it, &p.small, Deep::None).0);
        }
    }
    if wide(big_cpu, small_cpu) {
        return verdict(
            Class::Gap(format!(
                "{calls} calls: {small_cpu:.1?} -> {big_cpu:.1?} CPU, {} -> {} steps a call",
                small.steps, large.steps
            )),
            String::new(),
        );
    }
    verdict(Class::O1, steps_note)
}

/// The operand stack, in a form that says whether a refused call changed it:
/// its depth, then for each slot above `from` its type, attributes and a
/// digest of its contents (a string's bytes, an array's elements with theirs,
/// a dictionary's entries), and which slots share storage.
fn stack_shape(it: &Interp, from: usize) -> Vec<String> {
    let st = it.operand_stack();
    let top = &st[from.min(st.len())..];
    let mut out = vec![format!("depth {}", st.len())];
    // A call that published a million results differs anyway: its first
    // slots show it, and the pairwise storage check stays small.
    let top = &top[..top.len().min(64)];
    out.extend(top.iter().map(describe));
    for i in 0..top.len() {
        for j in i + 1..top.len() {
            if same_storage(&top[i], &top[j]) {
                out.push(format!("slots {i} and {j} share storage"));
            }
        }
    }
    out
}

fn digest<T: std::hash::Hash + ?Sized>(t: &T) -> u64 {
    use std::hash::Hasher;
    let mut h = std::collections::hash_map::DefaultHasher::new();
    t.hash(&mut h);
    h.finish()
}

/// One element of an array or dictionary: type, attributes and value
/// (a composite by its length and storage, not recursively).
fn element(o: &Object) -> String {
    let what = match &o.value {
        Value::String(s) => format!("{}@{:x}", s.len(), digest(&*s.borrow_bytes())),
        Value::Array(a) => format!("{}", a.len()),
        Value::Dict(d) => format!("{}", d.borrow().len()),
        Value::Name(_) => format!("{:x}", digest(&o.text())),
        _ => o.repr(),
    };
    format!(
        "{} x{} r{} {what}",
        o.type_name(),
        o.executable as u8,
        o.is_readonly() as u8
    )
}

fn describe(o: &Object) -> String {
    let attrs = format!("x{} r{}", o.executable as u8, o.is_readonly() as u8);
    match &o.value {
        Value::String(s) => format!(
            "string/{} {attrs} #{:x}",
            s.len(),
            digest(&*s.borrow_bytes())
        ),
        Value::Array(a) => format!(
            "array/{} {attrs} #{:x}",
            a.len(),
            digest(&a.snapshot().iter().map(element).collect::<Vec<_>>())
        ),
        Value::Dict(d) => {
            let mut entries: Vec<String> = d
                .borrow()
                .pairs()
                .iter()
                .map(|(k, v)| format!("{} {}", element(k), element(v)))
                .collect();
            entries.sort();
            format!("dict/{} #{:x}", entries.len(), digest(&entries))
        }
        Value::Name(_) => format!("name {attrs} #{:x}", digest(&o.text())),
        _ => format!("{} {attrs}", o.repr()),
    }
}

fn same_storage(a: &Object, b: &Object) -> bool {
    match (&a.value, &b.value) {
        (Value::String(x), Value::String(y)) => x.same_object(y),
        (Value::Array(x), Value::Array(y)) => x.same_object(y),
        (Value::Dict(x), Value::Dict(y)) => Rc::ptr_eq(x, y),
        _ => false,
    }
}

/// How a linear probe's limit checks went.
pub(crate) enum Checked {
    Ok,
    /// The time stop found the result already published: the operator made
    /// it after its last look at the clock.
    Late(String),
}

/// For a linear probe: a hundred caught calls meet a step cap a few calls
/// deep (the charge survives `stopped`); a call stopped by the cap halfway
/// through its charge leaves the operand stack exactly as it was (contents,
/// attributes and shared storage, not only lengths); and for a probe
/// charged a thousand steps or more, a call stopped by the clock a twentieth
/// of the way in leaves it too (a look at the limits before the result is published). `Err` says
/// what went wrong.
///
/// The loop is skipped for a deep-stack probe (the first call may consume the
/// deep stack, so later calls are cheap by right). The operand checks are
/// skipped for a `runs` probe: its operator has taken its operands and is
/// running the procedure when the cap stops it, as PostScript defines.
fn check_linear(it: &mut Interp, op: &str, p: &Probe, runs: bool) -> Result<Checked, String> {
    let small = run_calls(it, op, &p.small, Deep::None, 1).steps;
    let one = run_calls(it, op, &p.large, p.deep, 1);
    let large = one.steps;
    if p.deep == Deep::None {
        tidy(it);
        it.set_limits(
            Limits::none()
                .with_max_steps(large.saturating_mul(4))
                .with_max_time(Duration::from_secs(60)),
        )
        .expect("limits");
        let r = it.run_str(&format!(
            "{LOOP_CALLS} {{ {{ {} {op} }} stopped pop clear }} repeat",
            p.large
        ));
        tidy(it);
        if r == Err(PsError::TimeExceeded) && crate::common::unoptimised_build() {
            return Ok(Checked::Ok);
        }
        if r != Err(PsError::StepsExceeded) {
            return Err(format!(
                "{LOOP_CALLS} caught calls ran under {} steps (one call costs {large}): \
                 a failed call's charge was lost: {r:?}",
                large * 4
            ));
        }
    }
    if runs {
        return Ok(Checked::Ok);
    }
    let keep = below(p.deep);
    let stopped = |it: &mut Interp, limits: Limits| {
        tidy(it);
        lay(it, p.deep);
        loose(it);
        it.run_str(&p.large).expect("push the operands");
        let before = stack_shape(it, keep);
        it.set_limits(limits).expect("limits");
        let r = it.run_str(op);
        let after = stack_shape(it, keep);
        tidy(it);
        (r, before, after)
    };
    let (r, before, after) = stopped(
        it,
        Limits::none()
            .with_max_steps(small + (large - small) / 2)
            .with_max_time(Duration::from_secs(60)),
    );
    if r == Err(PsError::TimeExceeded) && crate::common::unoptimised_build() {
        return Ok(Checked::Ok);
    }
    if r != Err(PsError::StepsExceeded) {
        return Err(format!(
            "a step cap halfway through the charge did not stop the call: {r:?}"
        ));
    }
    if before != after {
        return Err(format!(
            "a call stopped by the step cap changed the operand stack: {before:?} -> {after:?} \
             (results on the stack: the charge came after the work, with no look before it \
             finished; a changed operand: the operator changed it before its charge; if the \
             operator runs a procedure, list the probe `runs`)"
        ));
    }
    // The clock, for every probe charged a thousand steps or more (decided
    // by steps, so every machine checks the same probes), with a cap a
    // twentieth of what one call takes here. A stop before the operator starts leaves
    // the stack as it was, so a slow machine only makes this less
    // sensitive; what fails it is a result published after the clock.
    if large.saturating_sub(small) >= 1000 && !crate::common::unoptimised_build() {
        // A twentieth: an operator that looks after its main work and then
        // publishes with a short tail (a memcpy into the destination) passes
        // however the machine splits the time, as long as the main work
        // takes more than the cap.
        let cap = (one.cpu / 20).max(Duration::from_micros(200));
        let (r, before, after) = stopped(
            it,
            Limits::none()
                .with_max_steps(2_000_000_000)
                .with_max_time(cap),
        );
        if r == Err(PsError::TimeExceeded) && before != after {
            return Ok(Checked::Late(format!(
                "a call stopped by a {cap:.1?} clock ({:.1?} a call) changed the operand stack: \
                 {before:?} -> {after:?}",
                one.cpu
            )));
        }
    }
    Ok(Checked::Ok)
}

// ---------------------------------------------------------------------------
// The data file.

#[derive(Debug, Clone)]
struct Row {
    op: String,
    class: String,
    probes: Vec<String>,
    note: String,
    line: usize,
}

fn rows() -> Vec<Row> {
    let path = format!(
        "{}/tests/data/operator_cost_classes.txt",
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
            cols.len() == 4,
            "operator_cost_classes.txt:{}: 4 tab-separated columns (op, class, probes, note): {line:?}",
            n + 1
        );
        let class = cols[1].to_string();
        let known = class == "O1"
            || class == "linear"
            || class == "runs"
            || class.starts_with("late (known gap")
            || class.starts_with("memory (known gap")
            || class == "exempt"
            || class.starts_with("exempt (known gap");
        assert!(
            known,
            "operator_cost_classes.txt:{}: class is O1, linear, exempt or `exempt (known gap)`: {line:?}",
            n + 1
        );
        let note = cols[3].trim().to_string();
        if class.starts_with("exempt") {
            assert!(
                !note.is_empty() && note != "-",
                "operator_cost_classes.txt:{}: an exempt row needs a reason: {line:?}",
                n + 1
            );
        }
        let probes = match cols[2] {
            "-" => Vec::new(),
            p => p.split(',').map(str::to_string).collect(),
        };
        out.push(Row {
            op: cols[0].to_string(),
            class,
            probes,
            note,
            line: n + 1,
        });
    }
    out
}

fn classify_mode() -> bool {
    std::env::var_os("PSCAT_COST_CLASSIFY").is_some()
}

/// The rows the measurement would write for `op`.
fn measured_rows(op: &str, verdicts: &[Verdict]) -> Vec<String> {
    let linear: Vec<&str> = verdicts
        .iter()
        .filter(|v| v.class == Class::Linear && v.late.is_none())
        .map(|v| v.key.as_str())
        .collect();
    let mut out = Vec::new();
    if !linear.is_empty() {
        out.push(format!("{op}\tlinear\t{}\t-", linear.join(",")));
    }
    for v in verdicts {
        if let Some(why) = &v.late {
            out.push(format!("{op}\tlate (known gap)\t{}\t{why}", v.key));
        }
    }
    for v in verdicts {
        match &v.class {
            Class::Gap(why) => out.push(format!("{op}\texempt (known gap)\t{}\t{why}", v.key)),
            Class::TooSlow(why) => out.push(format!("{op}\texempt\t{}\ttoo slow: {why}", v.key)),
            _ => {}
        }
    }
    if out.is_empty() {
        out.push(format!("{op}\tO1\t-\t-"));
    }
    out
}

/// The shards that may run at once: each holds up to a few hundred MiB of
/// fixtures and copies of them, so eight at once on a small runner could run
/// it out of memory. `PSCAT_COST_JOBS` overrides it.
fn jobs() -> usize {
    std::env::var("PSCAT_COST_JOBS")
        .ok()
        .and_then(|j| j.parse().ok())
        .filter(|&j| j > 0)
        .unwrap_or(3)
}

static RUNNING: std::sync::Mutex<usize> = std::sync::Mutex::new(0);
static FREED: std::sync::Condvar = std::sync::Condvar::new();

/// A place among the `jobs()` shards running; given back when dropped, a
/// panicking shard's too.
struct Slot;

impl Slot {
    fn take() -> Slot {
        let mut n = RUNNING.lock().unwrap_or_else(|e| e.into_inner());
        while *n >= jobs() {
            n = FREED.wait(n).unwrap_or_else(|e| e.into_inner());
        }
        *n += 1;
        Slot
    }
}

impl Drop for Slot {
    fn drop(&mut self) {
        *RUNNING.lock().unwrap_or_else(|e| e.into_inner()) -= 1;
        FREED.notify_all();
    }
}

pub(crate) fn run_shard(shard: usize) {
    let _slot = Slot::take();
    let ops = operators();
    let rows = rows();
    let by_op: BTreeMap<&str, Vec<&Row>> = rows.iter().fold(BTreeMap::new(), |mut m, r| {
        m.entry(r.op.as_str()).or_insert_with(Vec::new).push(r);
        m
    });
    let classify = classify_mode();
    // `PSCAT_COST_ONLY=<op>` measures that operator alone, printing each
    // probe: for working on one operator.
    let only = std::env::var("PSCAT_COST_ONLY").ok();
    // Only where the thread CPU clock exists (elsewhere `thread_cpu_time` is
    // wall time, which a busy runner inflates), and only optimised.
    let cpu_signal = cfg!(unix) && !crate::common::unoptimised_build();
    let mut failures = Vec::new();
    let mut printed = Vec::new();
    for (i, op) in ops.iter().enumerate() {
        if i % SHARDS != shard {
            continue;
        }
        if only
            .as_ref()
            .is_some_and(|o| !o.split(',').any(|x| x == op))
        {
            continue;
        }
        let op_rows = by_op.get(op.as_str()).cloned().unwrap_or_default();
        if NOT_PROBED.contains(&op.as_str()) {
            if classify {
                printed.push(format!("{op}\texempt\t*\tnot probed: <reason>"));
            } else if !op_rows
                .iter()
                .any(|r| r.class == "exempt" && r.probes == ["*"])
            {
                failures.push(format!(
                    "{op}: not probed (NOT_PROBED), so its row is `{op}\\texempt\\t*\\t<reason>`"
                ));
            }
            continue;
        }
        let mut it = fresh();
        let accepted = discover(&mut it, op);
        let probes = probes_of(&accepted);
        let skip: BTreeSet<&str> = op_rows
            .iter()
            .filter(|r| r.class == "exempt")
            .flat_map(|r| r.probes.iter().map(String::as_str))
            .collect();
        // A pinned gap is checked on steps only (it must not turn linear
        // unnoticed); its CPU time is what pinned it, not something to retest.
        let pinned: BTreeSet<&str> = op_rows
            .iter()
            .filter(|r| r.class.starts_with("exempt (known gap"))
            .flat_map(|r| r.probes.iter().map(String::as_str))
            .collect();
        let mut made = BTreeSet::new();
        let mut verdicts = Vec::new();
        let (_, spent) = crate::common::cpu_time_of(|| {
            for p in &probes {
                if skip.contains(p.key.as_str()) || skip.contains("*") {
                    continue;
                }
                ensure_fixtures(&mut it, &mut made, &p.kinds);
                let cpu_gap = match (cpu_signal, classify, pinned.contains(p.key.as_str())) {
                    (false, _, _) | (true, false, true) => None,
                    (true, true, _) => Some(crate::common::scale_budget(GAP_CPU)),
                    (true, false, false) => Some(crate::common::scale_budget(GAP_FAIL_CPU)),
                };
                let v = measure(&mut it, op, p, cpu_gap);
                if only.is_some() || std::env::var("PSCAT_COST_TRACE").is_ok_and(|t| t == *op) {
                    eprintln!(
                        "{op} {}: {:?} {} [{} | {}]",
                        p.key, v.class, v.note, p.small, p.large
                    );
                }
                let mut v = v;
                if v.class == Class::Linear {
                    let row_class = |c: &str| {
                        op_rows
                            .iter()
                            .any(|r| r.class.starts_with(c) && r.probes.contains(&p.key))
                    };
                    match check_linear(&mut it, op, p, row_class("runs")) {
                        Err(e) => failures.push(format!("{op} {}: {e}", p.key)),
                        Ok(Checked::Late(why)) if !row_class("late") => {
                            v.late = Some(why.clone());
                            failures.push(format!(
                                "{op} {}: {why}: the result was published after the clock \
                                 passed; look at the limits before publishing \
                                 (`Interp::look_before_publish`), or list it `late (known gap)`",
                                p.key
                            ));
                        }
                        Ok(Checked::Late(why)) => v.late = Some(why),
                        Ok(Checked::Ok) => {}
                    }
                }
                verdicts.push(v);
            }
        });
        if classify && spent > Duration::from_secs(1) {
            eprintln!("slow: {op} took {spent:.1?} of CPU");
        }
        if classify {
            printed.extend(measured_rows(op, &verdicts));
            continue;
        }
        failures.extend(compare(op, &op_rows, &probes, &verdicts));
    }
    if classify {
        eprintln!(
            "--- measured rows, shard {shard} ---\n{}",
            printed.join("\n")
        );
        return;
    }
    assert!(
        failures.is_empty(),
        "operator cost conformance, shard {shard} (docs/dev/OPERATOR_COSTS.md says how to classify):\n{}",
        failures.join("\n")
    );
}

/// Check one operator's measurement against its rows.
fn compare(op: &str, rows: &[&Row], probes: &[Probe], verdicts: &[Verdict]) -> Vec<String> {
    let mut fail = Vec::new();
    if rows.is_empty() {
        let measured = measured_rows(op, verdicts);
        fail.push(format!(
            "{op}: not in tests/data/operator_cost_classes.txt. Measured:\n    {}",
            measured.join("\n    ")
        ));
        return fail;
    }
    let keys: BTreeSet<&str> = probes.iter().map(|p| p.key.as_str()).collect();
    let mut listed: BTreeMap<&str, &Row> = BTreeMap::new();
    for r in rows {
        for p in &r.probes {
            if p != "*" && !keys.contains(p.as_str()) {
                fail.push(format!(
                    "{op}: row at line {} names probe {p}, which the operator no longer has (its probes: {})",
                    r.line,
                    keys.iter().copied().collect::<Vec<_>>().join(",")
                ));
            }
            // A memory row is checked by `operator_cost_memory.rs`; the same
            // probe's cost class is in another row.
            if !r.class.starts_with("memory") {
                listed.insert(p.as_str(), r);
            }
        }
    }
    for v in verdicts {
        let row = listed.get(v.key.as_str()).copied();
        match (&v.class, row.map(|r| r.class.as_str())) {
            // An unoptimised build runs 10-20x slower: a probe that meets the
            // harness's time cap there is checked by the `ci` profile only.
            (Class::TooSlow(_), _) if crate::common::unoptimised_build() => {}
            (Class::Linear, Some(c)) if c == "linear" || c == "runs" || c.starts_with("late") => {}
            (Class::Linear, Some(c)) if c.starts_with("exempt (known gap") => fail.push(format!(
                "{op} {}: listed as a known gap ({}) but now charged for its operand's size ({}): \
                 make it `linear`",
                v.key,
                row.map_or("", |r| r.note.as_str()),
                v.note
            )),
            (Class::Linear, _) => fail.push(format!(
                "{op} {}: charged for its operand's size ({}) but not listed `linear`",
                v.key, v.note
            )),
            (_, Some(c)) if c == "linear" || c == "runs" || c.starts_with("late") => fail.push(format!(
                "{op} {}: listed `{c}`, but the large operand costs no more steps than the small one \
                 (measured {:?}, {}): its charge was lost",
                v.key, v.class, v.note
            )),
            (Class::Gap(why), None | Some("O1")) => fail.push(format!(
                "{op} {}: real work not charged ({why}); charge it, or list it `exempt (known gap)` with a note",
                v.key
            )),
            (Class::TooSlow(why), _) => fail.push(format!(
                "{op} {}: the probe met the harness's own limits ({why}): list it `exempt` with a reason",
                v.key
            )),
            _ => {}
        }
    }
    fail
}

pub(crate) fn every_operator_is_classified() {
    let ops: BTreeSet<String> = operators().into_iter().collect();
    let mut fail = Vec::new();
    for r in rows() {
        if !ops.contains(&r.op) {
            fail.push(format!(
                "line {}: {} is not an operator in systemdict any more: remove its row",
                r.line, r.op
            ));
        }
    }
    let listed: BTreeSet<String> = rows().into_iter().map(|r| r.op).collect();
    for op in &ops {
        if !listed.contains(op) {
            fail.push(format!(
                "{op}: new operator with no row in tests/data/operator_cost_classes.txt; \
                 run `PSCAT_COST_CLASSIFY=1 cargo test --profile ci --test operator_cost_conformance -- --nocapture` \
                 and classify it (docs/dev/OPERATOR_COSTS.md)"
            ));
        }
    }
    assert!(fail.is_empty(), "{}", fail.join("\n"));
}

// ---------------------------------------------------------------------------
// The memory cap (`tests/operator_cost_memory.rs`, one test in its own binary:
// the cap counts the whole process's heap).

/// Run `f` while another thread watches the heap: the most it grew past
/// where it started.
fn peak_growth<R>(f: impl FnOnce() -> R) -> (usize, R) {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    let base = pscat::memtrack::live_bytes();
    let (stop, peak) = (
        Arc::new(AtomicBool::new(false)),
        Arc::new(AtomicUsize::new(0)),
    );
    let watcher = {
        let (stop, peak) = (stop.clone(), peak.clone());
        std::thread::spawn(move || {
            while !stop.load(Ordering::Relaxed) {
                let grown = pscat::memtrack::live_bytes().saturating_sub(base);
                peak.fetch_max(grown, Ordering::Relaxed);
                std::thread::sleep(Duration::from_micros(100));
            }
        })
    };
    let r = f();
    peak.fetch_max(
        pscat::memtrack::live_bytes().saturating_sub(base),
        Ordering::Relaxed,
    );
    stop.store(true, Ordering::Relaxed);
    watcher.join().expect("watcher");
    (peak.load(Ordering::Relaxed), r)
}

/// For every probe listed `linear` or `late` whose call grows the heap by
/// 8 MiB or more: under a memory cap of half that growth, the call is
/// refused, before it has taken much more than the cap, with the operand
/// stack as it was. A probe in a `memory (known gap)` row is skipped.
pub(crate) fn run_memory_checks() {
    assert!(pscat::memtrack::installed(), "the tracking allocator");
    const MIB: usize = 1 << 20;
    let rows = rows();
    let mut failures = Vec::new();
    let mut by_op: BTreeMap<&str, (BTreeSet<&str>, BTreeSet<&str>)> = BTreeMap::new();
    for r in &rows {
        let entry = by_op.entry(r.op.as_str()).or_default();
        for p in &r.probes {
            if r.class == "linear" || r.class.starts_with("late") {
                entry.0.insert(p.as_str());
            } else if r.class.starts_with("memory") {
                entry.1.insert(p.as_str());
            }
        }
    }
    let only = std::env::var("PSCAT_COST_ONLY").ok();
    for (op, (checked, known)) in by_op {
        if checked.is_empty()
            || only
                .as_ref()
                .is_some_and(|o| !o.split(',').any(|x| x == op))
        {
            continue;
        }
        let mut it = fresh();
        let probes = probes_of(&discover(&mut it, op));
        let mut made = BTreeSet::new();
        for p in probes.iter().filter(|p| checked.contains(p.key.as_str())) {
            ensure_fixtures(&mut it, &mut made, &p.kinds);
            let keep = below(p.deep);
            let call = |it: &mut Interp, limits: Limits| {
                tidy(it);
                lay(it, p.deep);
                loose(it);
                it.run_str(&p.large).expect("push the operands");
                let before = stack_shape(it, keep);
                it.set_limits(limits).expect("the allocator is installed");
                let (peak, r) = peak_growth(|| it.run_str(op));
                let after = stack_shape(it, keep);
                tidy(it);
                (peak, r, before, after)
            };
            let (grown, ..) = call(
                &mut it,
                Limits::none().with_max_time(Duration::from_secs(60)),
            );
            if grown < 8 * MIB {
                continue;
            }
            let cap = grown / 2;
            let (peak, r, before, after) = call(
                &mut it,
                Limits::none()
                    .with_max_memory(cap)
                    .with_max_time(Duration::from_secs(60)),
            );
            let problem = if r != Err(PsError::MemoryExceeded) {
                Some(format!(
                    "ran under a cap of half its growth ({} MiB): {r:?}",
                    cap / MIB
                ))
            } else if before != after {
                Some(format!(
                    "a call the memory cap stopped changed the operand stack: {before:?} -> {after:?}"
                ))
            } else if peak > 2 * cap {
                Some(format!(
                    "refused only after it took {} MiB, past a cap of {} MiB",
                    peak / MIB,
                    cap / MIB
                ))
            } else {
                None
            };
            if let Some(why) = problem {
                if !known.contains(p.key.as_str()) {
                    failures.push(format!(
                        "{op} {} (grows the heap {} MiB): {why}; ask the memory cap first \
                         (`check_alloc`), or list it `memory (known gap)`",
                        p.key,
                        grown / MIB
                    ));
                }
            } else if known.contains(p.key.as_str()) {
                failures.push(format!(
                    "{op} {}: listed `memory (known gap)`, but now refused in time: remove it from the row",
                    p.key
                ));
            }
        }
    }
    assert!(
        failures.is_empty(),
        "operator memory conformance (docs/dev/OPERATOR_COSTS.md):\n{}",
        failures.join("\n")
    );
}
