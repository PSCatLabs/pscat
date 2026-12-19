//! lib/timeline.ps (#1827): timers and tweens on a clock the host ticks. The
//! check corpus in tests/data/timeline_checks.ps covers tweens, timers, the
//! order of things due on one tick, sequences and groups, cancelling (from a
//! callback too), uneven steps, the bounded long step, callbacks that fail,
//! where a callback runs, /pose against /advance, and the easing curves at a
//! few points; Ghostscript must print the same lines. The tests here add
//! what needs the engine's own values or counters: every easing curve
//! against psanim's arithmetic, a second load, the names a load adds,
//! psanim's words, a surface's tick, the specimen's pixels, and step
//! ceilings. The library's refusals are in its %%SelfTest blocks.

// The easing reference below is psanim's arithmetic, which uses the
// platform libm; a reference value may (clippy.toml).
#![allow(clippy::disallowed_methods)]
mod common;

use common::CommandDeadline as _;
use pscat::Interp;
use std::f64::consts::PI;
use std::process::Command;

const OOP: &str = include_str!("../lib/oop.ps");
const CANVAS: &str = include_str!("../lib/canvas.ps");
const TIMELINE: &str = include_str!("../lib/timeline.ps");
const CHECKS: &str = include_str!("data/timeline_checks.ps");
const PSANIM_WORDS: &str = include_str!("data/psanim_words.txt");
const ALL_PASSED: &str = "136 of 136 checks passed\n";

/// The whole program as one file, as Ghostscript gets it. The library is
/// there twice: the second load must change nothing. lib/canvas.ps is not
/// loaded: a timeline needs only lib/oop.ps.
fn program(prefix: &str) -> String {
    format!("{prefix}\n{OOP}\n{TIMELINE}\n{TIMELINE}\n{CHECKS}")
}

fn run_checks(prefix: &str) -> Vec<u8> {
    let mut it = Interp::with_page(200, 200).expect("test page");
    it.capture_stdout();
    let src = program(prefix);
    it.run_str(&src)
        .unwrap_or_else(|e| panic!("checks: {}", it.error_report(&e)));
    assert_eq!(it.dict_stack_len(), 3, "a dictionary was left open");
    assert!(it.operand_stack().is_empty(), "operands were left behind");
    assert_eq!(it.gsave_depth(), 0, "a gsave was left open");
    it.captured_stdout().to_vec()
}

fn assert_all_pass(out: &[u8]) {
    let text = String::from_utf8_lossy(out);
    let failed: Vec<&str> = text.lines().filter(|l| !l.starts_with("ok")).collect();
    assert_eq!(failed, [ALL_PASSED.trim_end()], "{text}");
}

#[test]
fn every_check_passes_on_pscat() {
    assert_all_pass(&run_checks(""));
}

#[test]
fn every_check_passes_with_packed_procedures() {
    assert_eq!(run_checks("true setpacking"), run_checks(""));
}

fn gs_output(prefix: &str, tag: &str) -> Vec<u8> {
    let scratch = common::scratch_dir(tag);
    let file = scratch.join("timeline_checks.ps");
    std::fs::write(&file, program(prefix)).expect("write gs program");
    let out = Command::new("gs")
        .args(["-q", "-dNODISPLAY", "-dBATCH", "-dNOPAUSE"])
        .arg(&file)
        .output_deadline()
        .expect("gs");
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stdout)
    );
    out.stdout
}

#[test]
fn ghostscript_prints_the_same_checks() {
    if !common::gs_available() {
        return;
    }
    let native = run_checks("");
    assert_all_pass(&native);
    assert_eq!(
        String::from_utf8_lossy(&gs_output("", "timeline-gs")),
        String::from_utf8_lossy(&native)
    );
    assert_eq!(
        String::from_utf8_lossy(&gs_output("true setpacking", "timeline-gs-packed")),
        String::from_utf8_lossy(&native)
    );
}

fn loaded() -> Interp {
    let mut it = Interp::with_page(200, 200).expect("test page");
    it.capture_stdout();
    it.run_str(OOP).expect("oop library");
    it.run_str(TIMELINE).expect("timeline library");
    it
}

/// Run `code`, which prints with `=`, and return what it printed.
fn say(it: &mut Interp, code: &str) -> String {
    let before = it.captured_stdout().len();
    it.run_str(code)
        .unwrap_or_else(|e| panic!("{code}: {}", it.error_report(&e)));
    assert_eq!(it.dict_stack_len(), 3, "{code}: a dictionary was left open");
    assert!(
        it.operand_stack().is_empty(),
        "{code}: operands left behind"
    );
    String::from_utf8_lossy(&it.captured_stdout()[before..])
        .trim_end()
        .to_string()
}

// --- Easing. The curves below are psanim's, copied from
// crates/psanim/src/ease.rs at a9e8c746 (`by_name`), arithmetic and all, so
// that this test holds the PostScript in lib/timeline.ps to the formulas a
// psanim `tween` uses. Refresh the copy when psanim's pin moves.

fn pow_in(x: f64, p: i32) -> f64 {
    x.powi(p)
}
fn pow_out(x: f64, p: i32) -> f64 {
    1.0 - (1.0 - x).powi(p)
}
fn pow_inout(x: f64, p: i32) -> f64 {
    if x < 0.5 {
        (2.0 * x).powi(p) / 2.0
    } else {
        1.0 - (2.0 * (1.0 - x)).powi(p) / 2.0
    }
}
fn bounce_out(x: f64) -> f64 {
    const N: f64 = 7.5625;
    const D: f64 = 2.75;
    if x < 1.0 / D {
        N * x * x
    } else if x < 2.0 / D {
        let x = x - 1.5 / D;
        N * x * x + 0.75
    } else if x < 2.5 / D {
        let x = x - 2.25 / D;
        N * x * x + 0.9375
    } else {
        let x = x - 2.625 / D;
        N * x * x + 0.984375
    }
}

fn psanim_ease(name: &str, x: f64) -> f64 {
    const C1: f64 = 1.70158;
    const C2: f64 = C1 * 1.525;
    const C3: f64 = C1 + 1.0;
    const C5: f64 = 2.0 * PI / 4.5;
    let x = x.clamp(0.0, 1.0);
    match name {
        "linear" => x,
        "smooth" => x * x * (3.0 - 2.0 * x),
        "smoother" => x * x * x * (x * (x * 6.0 - 15.0) + 10.0),
        "quad-in" => pow_in(x, 2),
        "quad-out" => pow_out(x, 2),
        "quad-inout" => pow_inout(x, 2),
        "cubic-in" => pow_in(x, 3),
        "cubic-out" => pow_out(x, 3),
        "cubic-inout" => pow_inout(x, 3),
        "quart-in" => pow_in(x, 4),
        "quart-out" => pow_out(x, 4),
        "quart-inout" => pow_inout(x, 4),
        "quint-in" => pow_in(x, 5),
        "quint-out" => pow_out(x, 5),
        "quint-inout" => pow_inout(x, 5),
        "sine-in" => 1.0 - (x * PI / 2.0).cos(),
        "sine-out" => (x * PI / 2.0).sin(),
        "sine-inout" => -((PI * x).cos() - 1.0) / 2.0,
        "expo-in" if x <= 0.0 => 0.0,
        "expo-in" => (2.0f64).powf(10.0 * x - 10.0),
        "expo-out" if x >= 1.0 => 1.0,
        "expo-out" => 1.0 - (2.0f64).powf(-10.0 * x),
        "expo-inout" | "elastic-in" | "elastic-out" | "elastic-inout" if x <= 0.0 => 0.0,
        "expo-inout" | "elastic-in" | "elastic-out" | "elastic-inout" if x >= 1.0 => 1.0,
        "expo-inout" if x < 0.5 => (2.0f64).powf(20.0 * x - 10.0) / 2.0,
        "expo-inout" => (2.0 - (2.0f64).powf(-20.0 * x + 10.0)) / 2.0,
        "circ-in" => 1.0 - (1.0 - x * x).max(0.0).sqrt(),
        "circ-out" => (1.0 - (x - 1.0) * (x - 1.0)).max(0.0).sqrt(),
        "circ-inout" if x < 0.5 => (1.0 - (1.0 - 4.0 * x * x).max(0.0).sqrt()) / 2.0,
        "circ-inout" => ((1.0 - (-2.0 * x + 2.0).powi(2)).max(0.0).sqrt() + 1.0) / 2.0,
        "back-in" => C3 * x * x * x - C1 * x * x,
        "back-out" => 1.0 + C3 * (x - 1.0).powi(3) + C1 * (x - 1.0).powi(2),
        "back-inout" if x < 0.5 => ((2.0 * x).powi(2) * ((C2 + 1.0) * 2.0 * x - C2)) / 2.0,
        "back-inout" => ((2.0 * x - 2.0).powi(2) * ((C2 + 1.0) * (x * 2.0 - 2.0) + C2) + 2.0) / 2.0,
        "elastic-in" => {
            -(2.0f64).powf(10.0 * x - 10.0) * ((x * 10.0 - 10.75) * (2.0 * PI / 3.0)).sin()
        }
        "elastic-out" => {
            (2.0f64).powf(-10.0 * x) * ((x * 10.0 - 0.75) * (2.0 * PI / 3.0)).sin() + 1.0
        }
        "elastic-inout" if x < 0.5 => {
            -((2.0f64).powf(20.0 * x - 10.0) * ((20.0 * x - 11.125) * C5).sin()) / 2.0
        }
        "elastic-inout" => {
            ((2.0f64).powf(-20.0 * x + 10.0) * ((20.0 * x - 11.125) * C5).sin()) / 2.0 + 1.0
        }
        "bounce-out" => bounce_out(x),
        "bounce-in" => 1.0 - bounce_out(1.0 - x),
        "bounce-inout" if x < 0.5 => (1.0 - bounce_out(1.0 - 2.0 * x)) / 2.0,
        "bounce-inout" => (1.0 + bounce_out(2.0 * x - 1.0)) / 2.0,
        "spring" if x >= 1.0 => 1.0,
        "spring" => 1.0 - (-6.5 * x).exp() * (11.0 * x).cos() * (1.0 - x),
        "hold" if x >= 1.0 => 1.0,
        "hold" => 0.0,
        other => panic!("{other} is not one of psanim's curves"),
    }
}

/// psanim's `NAMES`, in its order.
const EASINGS: [&str; 35] = [
    "linear",
    "smooth",
    "smoother",
    "quad-in",
    "quad-out",
    "quad-inout",
    "cubic-in",
    "cubic-out",
    "cubic-inout",
    "quart-in",
    "quart-out",
    "quart-inout",
    "quint-in",
    "quint-out",
    "quint-inout",
    "sine-in",
    "sine-out",
    "sine-inout",
    "expo-in",
    "expo-out",
    "expo-inout",
    "circ-in",
    "circ-out",
    "circ-inout",
    "back-in",
    "back-out",
    "back-inout",
    "elastic-in",
    "elastic-out",
    "elastic-inout",
    "bounce-in",
    "bounce-out",
    "bounce-inout",
    "spring",
    "hold",
];

#[test]
fn every_easing_curve_matches_psanims_arithmetic() {
    let mut it = loaded();
    // The names, and their order, are psanim's.
    assert_eq!(
        say(&mut it, "tl-easings { = } forall"),
        EASINGS.join("\n"),
        "tl-easings is not psanim's list"
    );
    let mut worst = (0.0f64, String::new());
    for name in EASINGS {
        // -0.25 to 1.25 in steps of 1/160: inside the range, both ends, and
        // outside it, where the input is held. A new interpreter for each
        // curve: captured output is capped at 64 KB.
        let mut it = loaded();
        let out = say(
            &mut it,
            &format!("-40 1 200 {{ 160 div /{name} tl-ease = }} for"),
        );
        let got: Vec<f64> = out
            .lines()
            .map(|l| {
                l.parse()
                    .unwrap_or_else(|_| panic!("{name}: {l:?} is not a number"))
            })
            .collect();
        assert_eq!(got.len(), 241, "{name}");
        for (k, y) in got.iter().enumerate() {
            let x = (k as f64 - 40.0) / 160.0;
            let want = psanim_ease(name, x);
            let off = (y - want).abs();
            assert!(off < 1e-9, "{name} at {x}: {y}, psanim gives {want}");
            if off > worst.0 {
                worst = (off, format!("{name} at {x}"));
            }
        }
    }
    // Negative control: the comparison tells two curves apart.
    let out = say(&mut it, "0.3 /cubic-out tl-ease =");
    let y: f64 = out.parse().expect("a number");
    assert!((y - psanim_ease("cubic-in", 0.3)).abs() > 0.1);
    assert!(worst.0 < 1e-9, "worst: {} at {}", worst.0, worst.1);
}

#[test]
fn a_second_load_keeps_the_class_and_the_timelines_made_before_it() {
    let mut it = loaded();
    say(
        &mut it,
        "/old << >> /new Timeline send def /T0 Timeline def /d << /x 0 >> def
         << /of d /field /x /to 8 /ticks 4 >> /play old send pop /advance old send",
    );
    it.run_str(TIMELINE).expect("second load");
    assert_eq!(it.dict_stack_len(), 3);
    assert!(it.operand_stack().is_empty());
    assert_eq!(
        say(
            &mut it,
            "Timeline T0 eq = Timeline /instanceof? old send =
             3 /advanceby old send d /x get = /pending old send ="
        ),
        "true\ntrue\n8\n0"
    );
    // A program's own /Timeline is put back by a load too.
    assert_eq!(
        say(
            &mut it,
            "/Timeline 5 def (lib/timeline.ps) run Timeline T0 eq ="
        ),
        "true"
    );
}

#[test]
fn loading_the_library_defines_only_its_own_names() {
    let mut it = Interp::new();
    it.run_str(OOP).expect("oop library");
    it.run_str("/before [ userdict { pop } forall ] def")
        .expect("names before");
    it.run_str(TIMELINE).expect("timeline library");
    it.capture_stdout();
    it.run_str(
        "userdict { pop dup /before eq { pop } {
           false before { 2 index eq or } forall { pop } { = } ifelse } ifelse } forall",
    )
    .expect("scan userdict");
    let text = String::from_utf8_lossy(it.captured_stdout()).to_string();
    let mut extra: Vec<&str> = text.lines().filter(|n| !n.starts_with("tl--")).collect();
    extra.sort_unstable();
    assert_eq!(extra, ["Timeline", "tl-ease", "tl-easings"]);
}

fn psanim_words() -> Vec<&'static str> {
    PSANIM_WORDS
        .lines()
        .filter(|l| !l.starts_with('#') && !l.trim().is_empty())
        .collect()
}

/// `oop-reserve` with every psanim word, as psanim's prelude is meant to
/// call it (#1815): a class that takes one is then refused at `classend`.
fn reserve_psanim_words() -> String {
    let names: Vec<String> = psanim_words().iter().map(|w| format!("/{w}")).collect();
    format!("[ {} ] oop-reserve\n", names.join(" "))
}

#[test]
fn the_library_takes_none_of_psanims_words() {
    let words = psanim_words();
    assert!(words.len() > 400 && words.contains(&"now") && words.contains(&"tween"));
    // The class closes with every word reserved, and the corpus runs.
    let mut it = Interp::with_page(200, 200).expect("test page");
    it.capture_stdout();
    it.run_str(OOP).expect("oop library");
    it.run_str(&reserve_psanim_words()).expect("reserve");
    it.run_str(TIMELINE)
        .unwrap_or_else(|e| panic!("timeline: {}", it.error_report(&e)));
    it.run_str(CHECKS)
        .unwrap_or_else(|e| panic!("checks: {}", it.error_report(&e)));
    assert_all_pass(it.captured_stdout());
    // Negative control: a timeline class that takes a psanim word is refused.
    let err = it
        .run_str("/Bad Timeline << /tween 1 >> classbegin classend def")
        .expect_err("a psanim word was accepted");
    assert!(
        it.error_report(&err).contains("is reserved by the host"),
        "{}",
        it.error_report(&err)
    );
    // The library's own top-level names are none of them either, nor are
    // the keys of its working dictionaries, which a callback never sees.
    for name in ["Timeline", "tl-ease", "tl-easings"] {
        assert!(!words.contains(&name), "{name} is a psanim word");
    }
}

/// A callback with no owner runs with none of the timeline's dictionaries in
/// its way, so a host's word that happens to be the name of a field or a
/// message of Timeline is still the host's word there. psanim's words stand
/// in as globals, each defined to its own name.
#[test]
fn a_callback_sees_the_hosts_words_and_not_the_timelines() {
    let mut it = loaded();
    let words = psanim_words();
    let defs: String = words.iter().map(|w| format!("/{w} ({w}) def\n")).collect();
    say(&mut it, &defs);
    say(
        &mut it,
        "/T << >> /new Timeline send def /seen 0 def /d << /x 0 >> def
         1 { /seen [ now dt frame tween ease after wait then sequence cascade step group clock duration ] def } /later T send pop
         << /of d /field /x /to 1 /ticks 1 /ease /linear /group /g /done { /seen2 [ now ease group ] def } >> /play T send pop
         /advance T send",
    );
    assert_eq!(
        say(&mut it, "seen { = } forall seen2 { = } forall"),
        "now\ndt\nframe\ntween\nease\nafter\nwait\nthen\nsequence\ncascade\nstep\ngroup\nclock\nduration\nnow\nease\ngroup"
    );
    assert_eq!(say(&mut it, "/failures T send ="), "0");
}

// --- A surface's tick. lib/canvas.ps is needed only here: /attach registers
// under the surface's /time phase through its /on, and nothing else.

#[test]
fn a_surface_ticks_the_timelines_attached_to_it() {
    let mut it = loaded();
    it.run_str(CANVAS).expect("canvas library");
    say(
        &mut it,
        "/S << /w 100 /h 100 >> /new Surface send def
         /A << >> /new Timeline send def /B << >> /new Timeline send def
         /order () def
         /input /first { pop /order (i) store } /on S send
         1 { /order order (a) 2 copy length exch length add string dup 0 4 index putinterval
             dup 3 index length 3 index putinterval 3 1 roll pop pop def } /every A send pop
         S /attach A send S /attach A send S /attach B send
         3 { /advance S send } repeat",
    );
    // Attached twice is attached once; both timelines keep the surface's count.
    assert_eq!(
        say(
            &mut it,
            "/ticks S send = /ticks A send = /ticks B send = order ="
        ),
        "3\n3\n3\nia"
    );
    say(&mut it, "S /release A send 2 { /tick S send } repeat");
    assert_eq!(
        say(&mut it, "/ticks S send = /ticks A send = /ticks B send ="),
        "5\n3\n5"
    );
    assert_eq!(it.gsave_depth(), 0);
}

// --- The specimen, examples/timeline_board.ps: a departures board whose
// script of two departures, a delay and a minute going by is all timers and
// tweens on one timeline, ticked by the board's surface.

fn board_at(ticks: u32) -> Interp {
    let mut it = Interp::with_page(960, 600).expect("test page");
    it.capture_stdout();
    it.run_str(&format!(
        "/BoardAt {ticks} def (examples/timeline_board.ps) run"
    ))
    .unwrap_or_else(|e| panic!("timeline_board.ps: {}", it.error_report(&e)));
    assert_eq!(it.gsave_depth(), 0, "a gsave was left open");
    assert_eq!(it.open_group_count(), 0, "a group was left open");
    it
}

#[test]
fn the_specimen_plays_its_script_the_same_way_every_time() {
    const ROWS: &str = "TbShown { { dest } exch send = } forall";
    const DUE: &str = "TbShown { { due } exch send { label } exch send = } forall";
    const TOP: &str = "{ mode } TbShown 0 get send = { lift } TbShown 0 get send =";
    let mut it = board_at(0);
    assert_eq!(
        say(&mut it, ROWS),
        "Harbour Loop\nNorthgate\nAirport Express\nOld Mill\nHarbour Loop"
    );
    assert_eq!(say(&mut it, DUE), "Now\n3\n6\n9\n12");
    assert_eq!(say(&mut it, TOP), "boarding\n1");
    assert_eq!(say(&mut it, "/canvases TbBoard send length ="), "13");
    let start = it.gfx().pixmap.data().to_vec();
    // The first departure is at tick 70. Fourteen ticks on the row is out of
    // the tree, the one waiting is in, and the others are on their way up.
    let mut it = board_at(84);
    assert_eq!(
        say(&mut it, ROWS),
        "Northgate\nAirport Express\nOld Mill\nHarbour Loop\nUniversity"
    );
    assert_eq!(say(&mut it, "{ kids length } TbList send ="), "5");
    assert_eq!(
        say(
            &mut it,
            "{ y } TbShown 0 get send 1 TbSlot gt = { y } TbShown 3 get send 4 TbSlot eq ="
        ),
        "true\ntrue"
    );
    // By tick 110 every row is in its place, the new top row is boarding and
    // its light's blink is its own again.
    let mut it = board_at(110);
    assert_eq!(
        say(
            &mut it,
            "0 1 4 { dup TbShown exch get { y } exch send exch TbSlot eq = } for"
        ),
        "true\ntrue\ntrue\ntrue\ntrue"
    );
    assert_eq!(say(&mut it, TOP), "boarding\n1");
    assert_eq!(say(&mut it, DUE), "Now\n6\n9\n12\n15");
    assert_eq!(say(&mut it, "TbShown 0 get /busy? TbTime send ="), "true");
    // The delay (tick 112) and the minute (tick 148).
    let mut it = board_at(140);
    assert_eq!(say(&mut it, DUE), "Now\n11\n9\n12\n15");
    assert_eq!(
        say(
            &mut it,
            "{ mode } TbShown 1 get send = { x } TbNotice send = { alpha } TbNotice send ="
        ),
        "late\n60\n1"
    );
    let later = it.gfx().pixmap.data().to_vec();
    assert!(later != start, "140 ticks changed nothing");
    let mut it = board_at(176);
    assert_eq!(say(&mut it, DUE), "Now\n10\n8\n11\n14");
    // The end: two rows have gone, nothing failed, and the surface and the
    // timeline have counted the same ticks.
    let mut it = board_at(240);
    assert_eq!(
        say(&mut it, ROWS),
        "Airport Express\nOld Mill\nHarbour Loop\nUniversity\nNorthgate"
    );
    assert_eq!(
        say(
            &mut it,
            "/failures TbTime send = /ticks TbTime send = /ticks TbBoard send = /skipped TbTime send ="
        ),
        "0\n240\n240\n0"
    );
    assert_eq!(
        say(&mut it, "TbStart { secs } TbBoard send add TbClockText ="),
        "08:41:18"
    );
    // The same ticks give the same pixels, and ticking on from a painted
    // frame gives what a fresh run to that tick gives.
    assert!(board_at(140).gfx().pixmap.data() == &later[..]);
    let mut it = board_at(100);
    say(&mut it, "40 { TbTick } repeat TbPaint");
    assert!(it.gfx().pixmap.data() == &later[..]);
}

#[test]
fn the_specimen_never_says_now_beside_another_status() {
    // A number and what the row says of itself change in one call of the
    // flip. Before, the number went to "Now" 14 ticks ahead of "Boarding",
    // and a film of the board showed "On time" and "Now" side by side. Every
    // tick of the clip is looked at, and the rests the header names (the
    // ticks of the strip and the clip's last frame) are checked to be rests:
    // every number open, every row in its slot and opaque, the light full.
    let mut it = board_at(0);
    const ODD: &str = "TbShown {
        dup { due } exch send { label } exch send (Now) eq exch { mode } exch send /boarding eq ne
        { /ticks TbTime send = } if } forall";
    const MOVING: &str = "0 0 1 4 { dup TbShown exch get dup { y } exch send 3 -1 roll TbSlot ne
        1 index { alpha } exch send 1 ne or exch { due } exch send { sy } exch send 1 ne or { 1 add } if } for
        { blink } TbShown 0 get send 1 ne { 1 add } if
        { x } TbNotice send dup -600 ne exch 60 ne and { 1 add } if
        { kids length } TbList send 5 ne { 1 add } if =";
    let rests = [0, 108, 132, 176, 239];
    let mut seen_moving = false;
    for tick in 0..=240 {
        if tick > 0 {
            say(&mut it, "TbTick");
        }
        assert_eq!(say(&mut it, ODD), "", "a row is odd at tick {tick}");
        let moving = say(&mut it, MOVING) != "0";
        seen_moving |= moving;
        if rests.contains(&tick) {
            assert!(!moving, "tick {tick} is not a rest");
        }
    }
    assert!(seen_moving, "the check for a rest sees nothing move");
    // Negative control for the first check: a row made to say "Now" by hand
    // is reported.
    say(
        &mut it,
        "(Now) () { TbSetLabel } { due } TbShown 2 get send send",
    );
    assert_eq!(say(&mut it, ODD), "240");
}

#[test]
fn the_specimen_takes_none_of_psanims_words() {
    let file = "examples/timeline_board.ps";
    let src = std::fs::read_to_string(file).unwrap_or_else(|e| panic!("{file}: {e}"));
    assert!(src.contains("(lib/oop.ps) run"), "{file}: loads lib/oop.ps");
    let src = src.replacen(
        "(lib/oop.ps) run",
        &format!("(lib/oop.ps) run {}", reserve_psanim_words()),
        1,
    );
    let mut it = Interp::with_page(1000, 480).expect("test page");
    // The strip: six moments on one page, the last one past both departures.
    it.run_str(&format!(
        "/BoardStrip [ 0 76 84 108 132 176 239 ] def {src}"
    ))
    .unwrap_or_else(|e| panic!("{file}: {}", it.error_report(&e)));
    assert_eq!(it.dict_stack_len(), 3, "{file}: a dictionary was left open");
    assert!(
        it.operand_stack().is_empty(),
        "{file}: operands left behind"
    );
    assert_eq!(it.gsave_depth(), 0, "{file}: a gsave was left open");
    assert_eq!(it.open_group_count(), 0, "{file}: a group was left open");
    it.capture_stdout();
    let listed: Vec<String> = psanim_words().iter().map(|w| format!("/{w}")).collect();
    it.run_str(&format!(
        "[ {} ] {{ dup userdict exch known {{ = }} {{ pop }} ifelse }} forall",
        listed.join(" ")
    ))
    .expect("scan userdict");
    assert_eq!(
        String::from_utf8_lossy(it.captured_stdout()),
        "",
        "{file} defines a psanim word"
    );
}

// --- Cost. Steps are counted through the command line's step limit, as
// tests/canvas.rs counts a paint: the fewest steps that let the program finish.

const COST_PRE: &str = "(lib/oop.ps) run (lib/timeline.ps) run\n";

/// Whether `setup` and `times` runs of `body` finish within `budget` steps.
fn finishes(setup: &str, body: &str, times: u64, budget: u64) -> bool {
    let src = format!("{COST_PRE}{setup}\n{times} {{ {body} }} repeat\n(DONE) =\n");
    let out = Command::new(env!("CARGO_BIN_EXE_pscat"))
        .current_dir(env!("CARGO_MANIFEST_DIR"))
        .args(["--headless", "--max-steps", &budget.to_string(), "-"])
        .output_with_input(src.as_bytes())
        .expect("pscat");
    out.status.success() && out.stdout.ends_with(b"DONE\n")
}

fn fewest_steps(setup: &str, body: &str, times: u64) -> u64 {
    let mut hi = 1 << 16;
    while !finishes(setup, body, times, hi) {
        hi *= 2;
        assert!(hi < 1 << 36, "{body} never finishes");
    }
    let mut lo = hi / 2;
    while lo + 1 < hi {
        let mid = (lo + hi) / 2;
        if finishes(setup, body, times, mid) {
            hi = mid;
        } else {
            lo = mid;
        }
    }
    hi
}

/// A timeline T with `n` tweens in flight for the whole test.
fn tweens(n: u32) -> String {
    format!(
        "/T << >> /new Timeline send def
         {n} {{ << /of << /x 0 >> /field /x /to 100 /ticks 1000000 /ease /cubic-out >> /play T send pop }} repeat"
    )
}

#[test]
fn a_tick_stays_within_its_recorded_bounds() {
    // Measured for #1827 (notes/1827-timeline.md): a tick with nothing
    // waiting 350 steps (the send); with 200 number tweens in flight 31,240
    // (about 155 a tween); with 200 timers that all repeat every tick
    // 123,300 (about 615 a callback, a send to run it and a place in the
    // list); a pose of 200 tweens 49,340. The ceilings leave about a quarter
    // of room.
    const TIMES: u64 = 10;
    let timers = "/T << >> /new Timeline send def 200 { 1 { } /every T send pop } repeat";
    let posed = "/T << >> /new Timeline send def
        200 { << /of << /x 0 >> /field /x /to 100 /ticks 100 /ease /cubic-out >> /play T send pop } repeat";
    for (setup, body, ceiling) in [
        ("/T << >> /new Timeline send def", "/advance T send", 450),
        (tweens(200).as_str(), "/advance T send", 40_000),
        (timers, "/advance T send", 155_000),
        (posed, "37 /pose T send", 62_000),
    ] {
        let base = fewest_steps(setup, "", 0);
        assert!(
            finishes(setup, body, TIMES, base + TIMES * ceiling),
            "{body} costs more than {ceiling} steps"
        );
    }
    // Negative control: the budget of an idle tick does not cover 200 tweens.
    let setup = tweens(200);
    let base = fewest_steps(&setup, "", 0);
    assert!(
        !finishes(&setup, "/advance T send", TIMES, base + TIMES * 450),
        "the budget does not tell a busy tick from an idle one"
    );
}

#[test]
fn a_long_step_costs_no_more_than_catchup_ticks() {
    // A host that hands over a million ticks at once (a laptop that slept)
    // pays for /catchup of them, 240, and the clock still ends where the
    // host is. 50 tweens in flight: 240 ticks of about 8,100 steps.
    let setup = tweens(50);
    let base = fewest_steps(&setup, "", 0);
    let one_tick = 8_100;
    let body = "1000000 /advanceby T send /ticks T send 1000000 ne { nosuchclock } if
                /skipped T send 999760 ne { nosuchcount } if";
    assert!(
        finishes(&setup, body, 1, base + 240 * one_tick * 5 / 4),
        "a long step costs more than /catchup ticks"
    );
    // Negative control: with /catchup out of the way the same step does not
    // fit in ten times that budget.
    let unbounded = setup.replace(
        "<< >> /new Timeline",
        "<< /catchup 1000000 >> /new Timeline",
    );
    assert!(
        !finishes(
            &unbounded,
            "1000000 /advanceby T send",
            1,
            base + 2400 * one_tick
        ),
        "the step was bounded without /catchup"
    );
}
