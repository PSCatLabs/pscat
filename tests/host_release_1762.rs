//! The host releases a save level without restoring it, and the journal makes
//! no copy of a container made after the innermost save (#1762, for
//! psanim#358).
//!
//! What a release means is pinned by comparison: after `host_release(&s)`
//! the interpreter is as it would be had `s` never been taken. gs has no
//! operator for it (10.07.1 has no `.forgetsave`), so the gs pins below run
//! the program without the save and pscat must match that output with the
//! save taken and released. The randomized test checks the same claim over
//! many programs, against a run that never takes the released saves, and
//! checks every restore against the state recorded when its save was taken.

mod common;

use common::CommandDeadline as _;
use pscat::host::Value;
use pscat::{Interp, PsError};

fn interp() -> Interp {
    let mut it = Interp::with_page(50, 50).expect("page");
    it.capture_stdout();
    it
}

fn run(it: &mut Interp, src: &str) {
    it.run_str(src)
        .unwrap_or_else(|e| panic!("pscat: {src}: {}", it.error_report(&e)));
}

fn take_stdout(it: &mut Interp) -> String {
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
        .output_deadline()
        .expect("run gs");
    assert!(out.status.success(), "gs rejected {prog}");
    String::from_utf8_lossy(&out.stdout).into_owned()
}

/// Run `before`, take a host save, run `after`: the save is released between
/// `after` and `rest`. Returns what the program printed.
fn released_between(before: &str, after: &str, rest: &str) -> String {
    let mut it = interp();
    run(&mut it, before);
    let s = it.host_save().unwrap();
    run(&mut it, after);
    it.host_release(&s).unwrap();
    run(&mut it, rest);
    take_stdout(&mut it)
}

// --- pinned against gs -------------------------------------------------------

/// The graphics boundary of a released save goes with it: `grestore` and
/// `grestoreall` stop at the save below, as in gs without the save. gs with
/// the save kept prints `3.0` twice (the save's own state); without it, `1.0`.
#[test]
fn grestore_passes_a_released_saves_boundary_as_gs_does_without_it() {
    let before = "save pop 2 setlinewidth gsave 3 setlinewidth";
    let after = "4 setlinewidth gsave 5 setlinewidth";
    let rest = "grestore grestore grestore currentlinewidth = grestoreall currentlinewidth =";
    let want = "1.0\n1.0\n";
    assert_eq!(released_between(before, after, rest), want);
    // The same program with the save kept stops at its boundary.
    let mut it = interp();
    run(&mut it, &format!("{before} save pop {after} {rest}"));
    assert_eq!(take_stdout(&mut it), "3.0\n3.0\n");
    if common::gs_available() {
        assert_eq!(gs(&format!("{before} {after} {rest}")), want);
        assert_eq!(
            gs(&format!("{before} save pop {after} {rest}")),
            "3.0\n3.0\n"
        );
    }
}

/// Changes made under a released save are kept, and the save below still
/// rolls all of them back, as gs does with no save in between.
#[test]
fn the_save_below_rolls_back_what_the_released_level_changed() {
    let before = "/a [1 2 3] def /d 3 dict def /s0 save def a 0 10 put d /k 1 put";
    let after = "a 1 20 put d /k 2 put d /j 3 put /n 5 def";
    let rest = "a == d /k get = d /j known = n = s0 restore a == d /k known = userdict /n known =";
    let want = "[10 20 3]\n2\ntrue\n5\n[1 2 3]\nfalse\nfalse\n";
    assert_eq!(released_between(before, after, rest), want);
    if common::gs_available() {
        assert_eq!(gs(&format!("{before} {after} {rest}")), want);
    }
}

/// A container made after the save is not copied, and in global VM it is not
/// rolled back: gs prints `[99 2 3]`, pscat printed `[1 2 3]` before #1762.
#[test]
fn a_global_array_made_after_the_save_keeps_its_change() {
    let prog = "true setglobal save globaldict /g [1 2 3] put g 0 99 put restore g ==";
    let mut it = interp();
    run(&mut it, prog);
    assert_eq!(take_stdout(&mut it), "[99 2 3]\n");
    if common::gs_available() {
        assert_eq!(gs(prog), "[99 2 3]\n");
    }
}

/// The interpreter's own tables made after a save (a resource category's
/// instance table, made on first use) are still rolled back: they outlive
/// the save, unlike a container the program made.
#[test]
fn a_resource_defined_after_the_save_is_gone_after_the_restore() {
    let prog = "save /Foo 5 dict /Generic defineresource pop \
                /Foo /Generic resourcestatus = pop pop restore \
                /Foo /Generic resourcestatus =";
    let mut it = interp();
    run(&mut it, prog);
    assert_eq!(take_stdout(&mut it), "true\nfalse\n");
    if common::gs_available() {
        assert_eq!(gs(prog), "true\nfalse\n");
    }
}

/// A container that existed when the innermost save was taken is copied even
/// if it was made after an outer one: `b` is made under `s0` and changed
/// under `s1`, and restoring `s1` brings it back.
#[test]
fn a_container_made_between_two_saves_rolls_back_to_the_inner_one() {
    let prog = "/a [1 2 3] def /s0 save def /b [4 5 6] def /s1 save def \
                b 0 9 put a 0 8 put s1 restore b == a == s0 restore userdict /b known = a ==";
    let want = "[4 5 6]\n[1 2 3]\nfalse\n[1 2 3]\n";
    let mut it = interp();
    run(&mut it, prog);
    assert_eq!(take_stdout(&mut it), want);
    if common::gs_available() {
        assert_eq!(gs(prog), want);
    }
}

// --- the host API ------------------------------------------------------------

#[test]
fn a_released_save_is_spent() {
    let mut it = interp();
    let s0 = it.host_save().unwrap();
    let s1 = it.host_save().unwrap();
    it.host_release(&s1).unwrap();
    assert_eq!(it.host_release(&s1), Err(PsError::InvalidRestore));
    assert_eq!(it.host_restore(&s1), Err(PsError::InvalidRestore));
    // Still one level, and the other save still works.
    run(&mut it, "vmstatus pop pop");
    assert_eq!(it.pop_int().unwrap(), 1);
    it.host_restore(&s0).unwrap();
    // A save a restore discarded cannot be released either.
    let s2 = it.host_save().unwrap();
    let s3 = it.host_save().unwrap();
    it.host_restore(&s2).unwrap();
    assert_eq!(it.host_release(&s3), Err(PsError::InvalidRestore));
}

#[test]
fn a_refused_release_changes_nothing() {
    let mut it = interp();
    run(&mut it, "/n 1 def");
    let s = it.host_save().unwrap();
    run(&mut it, "/n 2 def");
    assert_eq!(it.host_release(&Value::Int(3)), Err(PsError::Typecheck));
    let other = Interp::new().host_save().unwrap();
    assert_eq!(it.host_release(&other), Err(PsError::InvalidAccess));
    run(&mut it, "vmstatus pop pop n");
    assert_eq!(it.pop_int().unwrap(), 2);
    assert_eq!(it.pop_int().unwrap(), 1);
    it.host_restore(&s).unwrap();
    run(&mut it, "n");
    assert_eq!(it.pop_int().unwrap(), 1);
}

/// A program's own save, popped by the host, can be released too; so can the
/// newest, the oldest and one in between, each leaving the others working.
#[test]
fn any_level_can_be_released() {
    let mut it = interp();
    run(&mut it, "/n 0 def /s0 save def /n 1 def save /n 2 def");
    let s1 = it.pop_value().unwrap();
    let s0 = it.lookup("s0").unwrap();
    let s2 = it.host_save().unwrap();
    run(&mut it, "/n 3 def");
    let s3 = it.host_save().unwrap();
    run(&mut it, "/n 4 def");
    // In between.
    it.host_release(&s1).unwrap();
    // The newest: its changes stay.
    it.host_release(&s3).unwrap();
    run(&mut it, "n vmstatus pop pop");
    assert_eq!(it.pop_int().unwrap(), 2);
    assert_eq!(it.pop_int().unwrap(), 4);
    it.host_restore(&s2).unwrap();
    run(&mut it, "n");
    assert_eq!(it.pop_int().unwrap(), 2);
    // The oldest, with nothing below it: nothing left to restore to.
    it.host_release(&s0).unwrap();
    run(&mut it, "n vmstatus pop pop");
    assert_eq!(it.pop_int().unwrap(), 0);
    assert_eq!(it.pop_int().unwrap(), 2);
}

/// The allocation mode a later restore leaves combines the modes of the saves
/// it discards; a released save is not one of them, as in gs without it.
#[test]
fn the_allocation_mode_after_a_restore_ignores_a_released_save() {
    // Without the middle save gs prints `true`; with it, `false`.
    let before = "true setglobal /s0 save def false setglobal";
    let after = "true setglobal";
    let rest = "s0 restore currentglobal =";
    assert_eq!(released_between(before, after, rest), "true\n");
    let mut it = interp();
    run(&mut it, &format!("{before} save pop {after} {rest}"));
    assert_eq!(take_stdout(&mut it), "false\n");
    if common::gs_available() {
        assert_eq!(gs(&format!("{before} {after} {rest}")), "true\n");
        assert_eq!(gs(&format!("{before} save pop {after} {rest}")), "false\n");
    }
}

// --- randomized: released = never taken ---------------------------------------

/// xorshift64*: a fixed generator, so a failing seed reproduces.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        self.0.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }
    fn below(&mut self, n: u64) -> u64 {
        self.next() % n
    }
}

const VARS: u64 = 5;

/// The state compared: each variable (an array's elements, a dict's two
/// keys, or the value) and the line width; with `levels`, the save level and
/// the allocation mode too. The check against the state at a save leaves
/// those out: a restore does not bring the mode back, and a save released
/// since has taken a level away.
fn dump(it: &mut Interp, levels: bool) -> String {
    let mut prog = String::from("[");
    for i in 0..VARS {
        prog.push_str(&format!(
            "/v{i} where {{ pop v{i} dup type /dicttype eq \
             {{ dup /k0 known {{ dup /k0 get }} {{ null }} ifelse \
             exch dup /k1 known {{ /k1 get }} {{ pop null }} ifelse 2 array astore }} if }} \
             {{ null }} ifelse "
        ));
    }
    prog.push_str("currentlinewidth");
    if levels {
        prog.push_str(" vmstatus pop pop currentglobal");
    }
    prog.push(']');
    run(it, &prog);
    it.pop().unwrap().repr()
}

/// One random PostScript step. `may_grestore`: a `grestore` would pop a level
/// in both runs (it is above every save boundary).
fn ps_step(rng: &mut Rng, may_grestore: bool) -> Option<String> {
    let i = rng.below(VARS);
    let j = rng.below(VARS);
    let r = rng.below(100);
    Some(match rng.below(12) {
        0 => format!("/v{i} [{r} {} {} {}] def", r + 1, r + 2, r + 3),
        1 | 2 => format!(
            "/v{i} where {{ pop v{i} type /arraytype eq {{ v{i} length 0 gt \
             {{ v{i} {} v{i} length mod {r} put }} if }} if }} if",
            rng.below(4)
        ),
        3 => format!("/v{j} where {{ pop /v{i} v{j} def }} if"),
        4 => format!(
            "/v{j} where {{ pop v{j} type /arraytype eq {{ v{j} length 3 ge \
             {{ /v{i} v{j} 1 2 getinterval def }} if }} if }} if"
        ),
        5 => format!("/v{i} 2 dict def"),
        6 | 7 => format!(
            "/v{i} where {{ pop v{i} type /dicttype eq {{ v{i} /k{} {r} put }} if }} if",
            rng.below(2)
        ),
        8 => format!("/v{i} {r} def"),
        9 => format!("currentdict /v{i} known {{ currentdict /v{i} undef }} if"),
        10 => format!("{} setlinewidth gsave", r + 1),
        _ if may_grestore => "grestore".into(),
        _ => format!("{} setglobal", rng.below(2) == 0),
    })
}

#[test]
fn a_released_save_leaves_the_state_of_a_run_that_never_took_it() {
    for seed in 1..=150u64 {
        let mut rng = Rng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1);
        // `a` takes every save, releasing some; `b` takes only the others.
        let mut a = interp();
        let mut b = interp();
        // The live saves, oldest first: (id, released later, a's, b's, the
        // state at the save, the gsave depth at the save).
        struct Live {
            doomed: bool,
            a: Value,
            b: Option<Value>,
            at: String,
            depth: usize,
        }
        let mut live: Vec<Live> = Vec::new();
        let mut depth = 0usize;
        let mut log = Vec::new();
        for _ in 0..80 {
            match rng.below(10) {
                0 | 1 => {
                    let doomed = rng.below(2) == 0;
                    let at = dump(&mut a, false);
                    let sa = a.host_save().unwrap();
                    let sb = (!doomed).then(|| b.host_save().unwrap());
                    log.push(format!("save doomed={doomed}"));
                    live.push(Live {
                        doomed,
                        a: sa,
                        b: sb,
                        at,
                        depth,
                    });
                }
                2 => {
                    let doomed: Vec<usize> = (0..live.len()).filter(|&k| live[k].doomed).collect();
                    if doomed.is_empty() {
                        continue;
                    }
                    let k = doomed[rng.below(doomed.len() as u64) as usize];
                    let gone = live.remove(k);
                    a.host_release(&gone.a).unwrap();
                    log.push(format!("release #{k}"));
                }
                3 => {
                    let kept: Vec<usize> = (0..live.len()).filter(|&k| !live[k].doomed).collect();
                    if kept.is_empty() {
                        continue;
                    }
                    let k = kept[rng.below(kept.len() as u64) as usize];
                    let target = live.drain(k..).next().unwrap();
                    a.host_restore(&target.a).unwrap();
                    b.host_restore(target.b.as_ref().unwrap()).unwrap();
                    depth = target.depth;
                    log.push(format!("restore #{k}"));
                    assert_eq!(
                        dump(&mut a, false),
                        target.at,
                        "seed {seed}: restore did not bring back the state at its save\n{}",
                        log.join("\n")
                    );
                }
                _ => {
                    // Only above every save boundary of `a`, so `grestore`
                    // does the same in both runs.
                    let floor = live.last().map_or(0, |l| l.depth);
                    let Some(step) = ps_step(&mut rng, depth > floor) else {
                        continue;
                    };
                    if step.ends_with("gsave") {
                        depth += 1;
                    } else if step == "grestore" {
                        depth -= 1;
                    }
                    run(&mut a, &step);
                    run(&mut b, &step);
                    log.push(step);
                }
            }
            // Before a doomed save is released the runs differ (`a` has
            // one more level); once none is live they must agree.
            if live.iter().all(|l| !l.doomed) {
                assert_eq!(
                    dump(&mut a, true),
                    dump(&mut b, true),
                    "seed {seed}: the runs differ\n{}",
                    log.join("\n")
                );
            }
        }
    }
}

// --- what the interpreter holds is still rolled back -------------------------

/// The interpreter's own lazily made dictionaries (built-in resource layers,
/// the default colour rendering dictionary) outlive every save, so a
/// program's change to one rolls back even when the first use came after the
/// save. gs makes them read-only (`invalidaccess` on the `put`); pscat models
/// no dictionary access, so it keeps them as it did before #1762.
#[test]
fn held_dictionaries_made_after_the_save_still_roll_back() {
    for prog in [
        "save currentcolorrendering /Fooq 1 put restore currentcolorrendering /Fooq known =",
        "save /CIDInit /ProcSet findresource /zzq 1 put restore \
         /CIDInit /ProcSet findresource /zzq known =",
        "save /Generic /Category findresource /zzq 1 put restore \
         /Generic /Category findresource /zzq known =",
        "save /Identity-H /CMap findresource /zzq 1 put restore \
         /Identity-H /CMap findresource /zzq known =",
    ] {
        let mut it = interp();
        run(&mut it, prog);
        assert_eq!(take_stdout(&mut it), "false\n", "{prog}");
    }
}

/// A dictionary made after the save and still on the dictionary stack after
/// the restore (gs: `invalidrestore`, pscat has no stack scan) keeps what was
/// defined in it.
#[test]
fn a_dictionary_made_after_the_save_keeps_its_entries_on_the_dict_stack() {
    let mut it = interp();
    run(&mut it, "save 3 dict begin /zq 7 def restore zq = end");
    assert_eq!(take_stdout(&mut it), "7\n");
}

// --- the journal copy is charged only when it is made -------------------------

/// Under a save, the first write to a container that existed at the save is
/// charged for the journal's copy and refused past the limit; one made after
/// the save is not copied, so not charged.
#[test]
fn only_a_container_older_than_the_save_is_charged_a_journal_copy() {
    use pscat::Limits;
    // (setup, write): a million-slot array, and a dict of 100 000 entries.
    let cases = [
        ("/A 1000000 array def", "A 0 [] putinterval"),
        (
            "/D 100000 dict def 0 1 99999 { D exch 0 put } for /S 1 dict def S /k 1 put",
            "S D copy pop",
        ),
    ];
    for (setup, write) in cases {
        for before_save in [true, false] {
            let mut it = interp();
            let prog = if before_save {
                format!("{setup} save pop")
            } else {
                format!("save pop {setup}")
            };
            run(&mut it, &prog);
            it.set_limits(Limits::none().with_max_steps(500)).unwrap();
            let got = it.run_str(write);
            if before_save {
                assert_eq!(got, Err(PsError::StepsExceeded), "{setup}: refused");
                assert!(it.steps_used() > 0, "{setup}: charged");
            } else {
                assert_eq!(got, Ok(()), "{setup}: no copy, no charge");
            }
        }
    }
}

/// `save` starts its level's `clipsave` stack empty; a released save gives
/// the entries back, as gs has them without the save (agent review of PR
/// #1838, P2). gs prints `[0.0 0.0 10.0 10.0]` for the program without it.
#[test]
fn a_release_gives_back_the_clipsave_entries_the_save_cleared() {
    let before = "newpath 0 0 10 10 rectclip clipsave initclip";
    let rest = "cliprestore clippath pathbbox 4 array astore ==";
    let want = "[0.0 0.0 10.0 10.0]\n";
    assert_eq!(released_between(before, "", rest), want);
    // With gsave levels made on top of the save's level before the release.
    let after = "gsave 2 setlinewidth gsave";
    let rest2 = format!("grestore grestore {rest}");
    assert_eq!(released_between(before, after, &rest2), want);
    if common::gs_available() {
        assert_eq!(gs(&format!("{before} {rest}")), want);
        assert_eq!(gs(&format!("{before} {after} {rest2}")), want);
    }
}

/// A catalog CIDFont joins the built-in layer the first time it is found;
/// made after the save, it is still rolled back like the layer. Needs a font
/// pack behind `CIDFallBack`: without one the lookup fails and the check
/// prints `false` too.
#[test]
fn a_catalog_cidfont_found_after_the_save_still_rolls_back() {
    let mut it = interp();
    run(
        &mut it,
        "save /CIDFallBack /CIDFont { findresource } stopped { pop pop } \
         { /zzq 1 put } ifelse restore \
         /CIDFallBack /CIDFont { findresource /zzq known } stopped { pop pop false } if =",
    );
    assert_eq!(take_stdout(&mut it), "false\n");
}

/// psanim's ring: the oldest save is released while a newer one taken at the
/// same gsave level stays live. Without the released save, the newer save's
/// own `save` would have cleared the older entries too, so they come back
/// only with its restore (agent review of PR #1838, round 2). gs, run
/// without the first save, prints the reference lines.
#[test]
fn a_released_saves_clipsave_entries_go_under_a_newer_save_at_its_level() {
    let p = "cliprestore clippath pathbbox 4 array astore ==";
    let mut it = Interp::with_page(50, 50).expect("page");
    it.capture_stdout();
    run(&mut it, "newpath 0 0 10 10 rectclip clipsave initclip");
    let a = it.host_save().unwrap();
    run(&mut it, "newpath 0 0 20 20 rectclip clipsave initclip");
    let b = it.host_save().unwrap();
    it.host_release(&a).unwrap();
    run(&mut it, p);
    it.host_restore(&b).unwrap();
    run(&mut it, &format!("{p} {p} {p}"));
    let want =
        "[0.0 0.0 50.0 50.0]\n[0.0 0.0 20.0 20.0]\n[0.0 0.0 10.0 10.0]\n[0.0 0.0 50.0 50.0]\n";
    assert_eq!(take_stdout(&mut it), want);
    if common::gs_available() {
        // gs's page here is 612 by 792.
        let prog = format!(
            "newpath 0 0 10 10 rectclip clipsave initclip \
             newpath 0 0 20 20 rectclip clipsave initclip \
             /s save def {p} s restore {p} {p} {p}"
        );
        assert_eq!(gs(&prog), want.replace("50.0 50.0", "612.0 792.0"));
    }
}
