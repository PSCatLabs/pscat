//! A host-supplied clock for `realtime` and `usertime` (#1566): the library
//! setting (`Interp::set_clock_source`) and `pscat --clock`.

use std::cell::Cell;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::rc::Rc;

use pscat::Interp;
use pscat::host::{ClockKind, ClockSource};

mod common;
use common::CommandDeadline as _;

const BIN: &str = env!("CARGO_BIN_EXE_pscat");

/// Run pscat with `args`: (success, stdout, stderr).
fn pscat(args: &[&str]) -> (bool, String, String) {
    let out = Command::new(BIN)
        .args(args)
        .current_dir(env!("CARGO_MANIFEST_DIR"))
        .stdin(Stdio::null())
        .output_deadline()
        .expect("spawn pscat");
    (
        out.status.success(),
        String::from_utf8_lossy(&out.stdout).into_owned(),
        String::from_utf8_lossy(&out.stderr).into_owned(),
    )
}

/// Both clocks as `(realtime, usertime)`, from a run with `extra` flags.
fn clocks(extra: &[&str]) -> (i64, i64) {
    let mut args = vec!["--headless"];
    args.extend_from_slice(extra);
    args.extend(["-e", "realtime = usertime ="]);
    let (ok, stdout, stderr) = pscat(&args);
    assert!(ok, "{extra:?}: {stderr}");
    let mut lines = stdout
        .lines()
        .map(|l| l.trim().parse::<i64>().expect("a number"));
    (
        lines.next().expect("realtime"),
        lines.next().expect("usertime"),
    )
}

#[test]
fn the_wall_clock_is_the_default_and_wall_names_it() {
    for extra in [&[][..], &["--clock", "wall"]] {
        let (real, user) = clocks(extra);
        // Milliseconds since 1970 (after 2020), and since this run began.
        assert!(real > 1_577_836_800_000, "{extra:?}: realtime {real}");
        assert!((0..60_000).contains(&user), "{extra:?}: usertime {user}");
    }
}

#[test]
fn a_fixed_clock_returns_the_same_value_on_every_read() {
    assert_eq!(clocks(&["--clock", "fixed:42"]), (42, 42));
    assert_eq!(clocks(&["--clock", "fixed:0"]), (0, 0));
    assert_eq!(clocks(&["--clock", "fixed:-7"]), (-7, -7));
    // The last --clock wins, so `wall` undoes an earlier fixed one.
    let (real, _) = clocks(&["--clock", "fixed:5", "--clock", "wall"]);
    assert!(real > 1_577_836_800_000, "realtime {real}");
    // Reads inside one run agree even after work between them.
    let (ok, stdout, stderr) = pscat(&[
        "--headless",
        "--clock",
        "fixed:9",
        "-e",
        "realtime 1 1 200000 { pop } for realtime sub = usertime usertime sub =",
    ]);
    assert!(ok, "{stderr}");
    assert_eq!(stdout.trim(), "0\n0");
}

#[test]
fn a_bad_clock_value_is_refused() {
    for bad in ["fixed", "fixed:", "fixed:1.5", "later", "wall:0"] {
        let (ok, _, stderr) = pscat(&["--headless", "--clock", bad, "-e", "1 pop"]);
        assert!(!ok, "{bad}");
        assert!(stderr.contains("invalid --clock value"), "{bad}: {stderr}");
    }
    let (ok, _, stderr) = pscat(&["--headless", "--clock"]);
    assert!(!ok);
    assert!(stderr.contains("missing value after --clock"), "{stderr}");
}

#[test]
fn a_fixed_clock_does_not_combine_with_spool() {
    let dir = common::scratch_dir("clock-spool");
    let (ok, _, stderr) = pscat(&[
        "--clock",
        "fixed:0",
        "--spool",
        dir.to_str().expect("utf-8"),
    ]);
    assert!(!ok);
    assert!(
        stderr.contains("--clock doesn't combine with --spool"),
        "{stderr}"
    );
}

/// Each `--sweep-seed` frame builds its own interpreter, and each gets the
/// fixed clock.
#[test]
fn every_sweep_frame_gets_the_fixed_clock() {
    let dir = common::scratch_dir("clock-sweep");
    let file = dir.join("clock.ps");
    std::fs::write(&file, "%!PS\nrealtime = usertime =\n").expect("write source");
    let png = dir.join("frame.png");
    let (ok, stdout, stderr) = pscat(&[
        "--clock",
        "fixed:7",
        "--sweep-seed",
        "1,2,3",
        "--png",
        png.to_str().expect("utf-8"),
        file.to_str().expect("utf-8"),
    ]);
    assert!(ok, "{stderr}");
    // Stdout also carries the sweep's progress lines; the clock reads are
    // the bare numbers.
    let reads: Vec<&str> = stdout
        .lines()
        .filter(|l| !l.starts_with("pscat:"))
        .collect();
    assert_eq!(reads, ["7"; 6], "{stdout}");
}

/// The time limit counts real time: a frozen clock cannot hold a program
/// that waits on it past `--max-time`.
#[test]
fn the_time_limit_still_fires_under_a_frozen_clock() {
    let (ok, _, stderr) = pscat(&[
        "--headless",
        "--clock",
        "fixed:0",
        "--max-time",
        "1",
        "-e",
        "{ usertime 5 gt { exit } if } loop",
    ]);
    assert!(!ok);
    assert!(stderr.contains("limitexceeded (time)"), "{stderr}");
}

/// A piece seeded from `realtime` tears at the band seams with the wall
/// clock (each band reads its own); with a fixed one every band agrees and
/// the banded render is the plain one.
#[test]
fn a_fixed_clock_makes_a_banded_render_match_the_plain_one() {
    let dir = common::scratch_dir("clock-bands");
    let file: PathBuf = dir.join("seeded.ps");
    std::fs::write(
        &file,
        "%!PS\nrealtime srand\n\
         1 1 60 { pop rand 300 mod rand 220 mod moveto rand 300 mod rand 220 mod lineto\n\
         rand 100 mod 100 div rand 100 mod 100 div rand 100 mod 100 div setrgbcolor\n\
         3 setlinewidth stroke } for\n",
    )
    .expect("write source");
    let file = file.to_str().expect("utf-8 path");
    let plain = dir.join("plain.png");
    let banded = dir.join("banded.png");
    let (plain_s, banded_s) = (
        plain.to_str().expect("utf-8"),
        banded.to_str().expect("utf-8"),
    );
    let flags = ["--clock", "fixed:1234", "--page", "300x220"];
    let mut args = flags.to_vec();
    args.extend(["--png", plain_s, file]);
    let (ok, _, stderr) = pscat(&args);
    assert!(ok, "plain: {stderr}");
    let mut args = flags.to_vec();
    args.extend(["--bands", "4", "--png", banded_s, file]);
    let (ok, _, stderr) = pscat(&args);
    assert!(ok, "banded: {stderr}");
    assert!(
        std::fs::read(&plain).expect("plain") == std::fs::read(&banded).expect("banded"),
        "a banded render under a fixed clock differs from the plain one"
    );
}

// The library setting.

fn two(interp: &mut Interp) -> (i64, i64) {
    interp.run_str("realtime usertime").expect("run");
    let user = interp.pop_int().expect("usertime");
    (interp.pop_int().expect("realtime"), user)
}

#[test]
fn an_interpreter_reads_the_wall_clock_until_told_otherwise() {
    let mut interp = Interp::new();
    let (real, user) = two(&mut interp);
    assert!(real > 1_577_836_800_000, "realtime {real}");
    assert!((0..60_000).contains(&user), "usertime {user}");
}

#[test]
fn a_host_closure_supplies_both_clocks_and_can_tell_them_apart() {
    let t = Rc::new(Cell::new(0_i64));
    let c = t.clone();
    let mut interp = Interp::new();
    interp.set_clock_source(ClockSource::host(move |kind| match kind {
        ClockKind::Real => 1_000_000 + c.get(),
        _ => c.get(),
    }));
    assert_eq!(two(&mut interp), (1_000_000, 0));
    t.set(1500);
    assert_eq!(two(&mut interp), (1_001_500, 1500));
    // A procedure that read the clock earlier sees the new value on its
    // next call: nothing is cached.
    interp
        .run_str("/age { usertime } bind def")
        .expect("define");
    t.set(2500);
    interp.run_str("age").expect("run");
    assert_eq!(interp.pop_int().expect("age"), 2500);
}

#[test]
fn the_source_holds_across_runs_and_can_be_set_back() {
    let mut interp = Interp::new();
    interp.set_clock_source(ClockSource::fixed(77));
    assert_eq!(two(&mut interp), (77, 77));
    assert_eq!(two(&mut interp), (77, 77));
    interp.set_clock_source(ClockSource::wall());
    assert!(two(&mut interp).0 > 1_577_836_800_000);
    // `Default` is the wall clock.
    interp.set_clock_source(ClockSource::default());
    assert!(two(&mut interp).0 > 1_577_836_800_000);
}

#[test]
fn a_source_is_per_interpreter_and_clones_share_a_closure() {
    let t = Rc::new(Cell::new(5_i64));
    let c = t.clone();
    let source = ClockSource::host(move |_| c.get());
    let (mut a, mut b) = (Interp::new(), Interp::new());
    a.set_clock_source(source.clone());
    b.set_clock_source(source);
    let mut plain = Interp::new();
    assert_eq!(two(&mut a), (5, 5));
    t.set(6);
    assert_eq!(two(&mut b), (6, 6));
    assert!(two(&mut plain).0 > 1_577_836_800_000);
}

/// A host operator named `realtime` still replaces the built-in, as it did
/// before the setting existed.
#[test]
fn a_registered_operator_still_wins() {
    let mut interp = Interp::new();
    interp.set_clock_source(ClockSource::fixed(1));
    interp
        .register_operator("realtime", |i| {
            i.push_int(99);
            Ok(())
        })
        .expect("register");
    assert_eq!(two(&mut interp), (99, 1));
}

#[test]
fn the_debug_form_names_the_source() {
    assert_eq!(format!("{:?}", ClockSource::wall()), "ClockSource::wall()");
    assert_eq!(
        format!("{:?}", ClockSource::fixed(3)),
        "ClockSource::fixed(3)"
    );
    assert_eq!(
        format!("{:?}", ClockSource::host(|_| 0)),
        "ClockSource::host(..)"
    );
}
