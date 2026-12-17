//! lib/canvas.ps (#1825): nested canvases on lib/oop.ps. The check corpus in
//! tests/data/canvas_checks.ps covers the tree, the conversions, pick under
//! transforms and clips, error cleanup, the Surface's ordered tick and the
//! seam for #1826 (desk.ps's event delivery rebuilt on the public API);
//! Ghostscript must print the same lines. The tests here add what needs
//! pixels or the engine's own counters: that what is painted is what is
//! hit, fading as one group, a failed paint leaving no group or gsave open,
//! a second load changing nothing, psanim's words, and step ceilings.
//! The library's guard errors are in its %%SelfTest blocks.
mod common;

use common::CommandDeadline as _;
use pscat::Interp;
use std::process::Command;

const OOP: &str = include_str!("../lib/oop.ps");
const CANVAS: &str = include_str!("../lib/canvas.ps");
const CHECKS: &str = include_str!("data/canvas_checks.ps");
const PSANIM_WORDS: &str = include_str!("data/psanim_words.txt");
const ALL_PASSED: &str = "127 of 127 checks passed\n";

/// The whole program as one file, as Ghostscript gets it. The library is
/// there twice: the second load must change nothing.
fn program(prefix: &str) -> String {
    format!("{prefix}\n{OOP}\n{CANVAS}\n{CANVAS}\n{CHECKS}")
}

fn run_checks(prefix: &str) -> Vec<u8> {
    let mut it = Interp::with_page(400, 300).expect("test page");
    it.capture_stdout();
    let src = program(prefix);
    it.run_str(&src)
        .unwrap_or_else(|e| panic!("checks: {}", it.error_report(&e)));
    assert_eq!(it.dict_stack_len(), 3, "a dictionary was left open");
    assert!(it.operand_stack().is_empty(), "operands were left behind");
    assert_eq!(it.gsave_depth(), 0, "a gsave was left open");
    assert_eq!(it.open_group_count(), 0, "a group was left open");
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
    let file = scratch.join("canvas_checks.ps");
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
        String::from_utf8_lossy(&gs_output("", "canvas-gs")),
        String::from_utf8_lossy(&native)
    );
    assert_eq!(
        String::from_utf8_lossy(&gs_output("true setpacking", "canvas-gs-packed")),
        String::from_utf8_lossy(&native)
    );
}

fn loaded(w: u32, h: u32) -> Interp {
    let mut it = Interp::with_page(w, h).expect("test page");
    it.capture_stdout();
    it.run_str(OOP).expect("oop library");
    it.run_str(CANVAS).expect("canvas library");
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

/// The 8-bit colour of the pixel whose centre is the point (x+0.5, y+0.5).
fn pixel(it: &Interp, x: u32, y: u32) -> [u8; 3] {
    let pm = &it.gfx().pixmap;
    let row = pm.height() - 1 - y;
    let i = ((row * pm.width() + x) * 4) as usize;
    let d = pm.data();
    [d[i], d[i + 1], d[i + 2]]
}

const SCENE_W: u32 = 360;
const SCENE_H: u32 = 240;

/// A tree in which every canvas fills its shape with a flat colour of its
/// own (canvas number n is `n 37 mul 200 mod 30 add`, and so on, out of 255):
/// a rotated card with a round, clipping kid that holds a scaled, rotated
/// kid; a skewed canvas (xform); overlapping siblings; a hidden canvas; a kid
/// that sticks out of an unclipped parent; and an unpickable canvas with a
/// pickable kid. `tagof` is the number of the canvas a point hits, 0 for none.
const SCENE: &str = "
/ink { tag dup 37 mul 200 mod 30 add 255 div exch dup 91 mul 200 mod 30 add 255 div exch
       53 mul 200 mod 30 add 255 div setrgbcolor } def
/fill-shape { ink newpath /outline self send fill } def
/disc { w 2 div h 2 div w 2 div 0 360 arc closepath } def
/mk { dup /draw //fill-shape put /new Canvas send } def
/root  << /w 360 /h 240 /tag 1 >> mk def
/card  << /x 70 /y 40 /w 150 /h 110 /angle 20 /tag 2 >> mk def
/face  << /x 30 /y 15 /w 90 /h 90 /shape //disc /tag 3 >> mk def
/hand  << /x 45 /y 45 /w 60 /h 12 /angle 40 /sx 1.5 /sy 2 /tag 4 >> mk def
/skew  << /x 220 /y 30 /w 60 /h 50 /xform [ 1 0 0.6 1 0 0 ] /tag 5 >> mk def
/under << /x 200 /y 120 /w 90 /h 70 /tag 6 >> mk def
/over  << /x 240 /y 150 /w 90 /h 70 /angle -15 /tag 7 >> mk def
/ghost << /x 20 /y 170 /w 60 /h 60 /visible false /tag 8 >> mk def
/loose << /x 20 /y 20 /w 40 /h 40 /clips false /tag 9 >> mk def
/tail  << /x 30 /y -15 /w 30 /h 30 /angle 30 /tag 10 >> mk def
/pane  << /x 100 /y 190 /w 120 /h 40 /pickable false /draw null /tag 11 >> /new Canvas send def
/chip  << /x 10 /y 10 /w 40 /h 20 /tag 12 >> mk def
hand /adopt face send  face /adopt card send  tail /adopt loose send  chip /adopt pane send
[ card skew under over ghost loose pane ] { /adopt root send } forall
/tagof { /pick root send dup null eq { pop 0 } { /canvas get { tag } exch send } ifelse } def
% ( y -- ) print the tag hit at each sampled pixel centre of one row
/probe-row { /py exch def 1 3 358 { 0.5 add py 0.5 add tagof = } for } def
";

fn ink(n: u32) -> [u8; 3] {
    let ch = |k: u32| (f64::from(n * k % 200 + 30) / 255.0 * 255.0).round() as u8;
    [ch(37), ch(91), ch(53)]
}

/// Samples whose pixel and its eight neighbours are exactly one canvas's ink
/// (so not on an edge) and where the canvas hit is another one, with the count of samples compared
/// and the set of tags seen.
fn disagreements(it: &mut Interp) -> (Vec<String>, usize, std::collections::BTreeSet<u32>) {
    let mut bad = Vec::new();
    let mut compared = 0;
    let mut seen = std::collections::BTreeSet::new();
    for y in (1..SCENE_H - 1).step_by(3) {
        let out = say(it, &format!("{y} probe-row"));
        let hits: Vec<u32> = out.lines().map(|l| l.parse().expect("a tag")).collect();
        for (k, x) in (1..SCENE_W - 1).step_by(3).enumerate() {
            let px = pixel(it, x, y);
            let Some(painted) = (1..=12).find(|&n| ink(n) == px) else {
                continue;
            };
            // Off an edge: the eight pixels around it are the same ink.
            let flat = (x - 1..=x + 1).all(|nx| (y - 1..=y + 1).all(|ny| pixel(it, nx, ny) == px));
            if !flat {
                continue;
            }
            compared += 1;
            seen.insert(painted);
            if hits[k] != painted {
                bad.push(format!("({x} {y}): painted {painted}, hit {}", hits[k]));
            }
        }
    }
    (bad, compared, seen)
}

#[test]
fn what_is_painted_at_a_point_is_what_is_hit_there() {
    let mut it = loaded(SCENE_W, SCENE_H);
    say(&mut it, SCENE);
    say(&mut it, "/paint root send");
    let (bad, compared, seen) = disagreements(&mut it);
    assert!(bad.is_empty(), "{} of {compared}: {bad:?}", bad.len());
    assert!(compared > 6000, "only {compared} samples were off an edge");
    // every canvas that paints shows somewhere: 8 is hidden, 11 draws nothing
    let expected: std::collections::BTreeSet<u32> =
        [1, 2, 3, 4, 5, 6, 7, 9, 10, 12].into_iter().collect();
    assert_eq!(seen, expected);
    assert_eq!(it.gsave_depth(), 0);

    // Negative control: move canvases after the page is painted and the two
    // must disagree, so the check measures the transforms, the clip and the
    // order, not only the inks.
    for change in [
        "{ /angle 60 def } hand send",
        "{ /xform null def } skew send",
        "/tofront under send",
        "{ /clips false def } face send",
        "{ /visible true def } ghost send",
    ] {
        let mut it = loaded(SCENE_W, SCENE_H);
        say(&mut it, SCENE);
        say(&mut it, "/paint root send");
        say(&mut it, change);
        let (bad, _, _) = disagreements(&mut it);
        assert!(bad.len() > 20, "{change}: only {} disagree", bad.len());
    }
}

#[test]
fn a_faded_canvas_fades_as_one_picture() {
    // Two kids of one colour overlap inside a half-faded canvas. As a group
    // the overlap is no darker than the rest; marks faded one by one would
    // make it darker. Black at alpha 0.5 over white is mid grey.
    let mut it = loaded(120, 80);
    say(
        &mut it,
        "1 setgray 0 0 120 80 rectfill
         /black { 0 setgray 0 0 w h rectfill } def
         /g << /x 10 /y 10 /w 100 /h 60 /alpha 0.5 >> /new Canvas send def
         << /x 0 /y 0 /w 60 /h 60 /draw //black >> /new Canvas send /adopt g send
         << /x 40 /y 0 /w 60 /h 60 /draw //black >> /new Canvas send /adopt g send
         /paint g send",
    );
    let (single, overlap, outside) = (pixel(&it, 25, 40), pixel(&it, 60, 40), pixel(&it, 5, 5));
    assert_eq!(single, overlap, "the overlap is darker than one kid");
    assert!(
        (120..=135).contains(&single[0]),
        "{single:?} is not mid grey"
    );
    assert_eq!(outside, [255, 255, 255]);
    assert_eq!(it.open_group_count(), 0);
    assert_eq!(it.gsave_depth(), 0);
    // Groups nest: a faded canvas inside a faded canvas is a quarter black.
    let mut it = loaded(120, 80);
    say(
        &mut it,
        "1 setgray 0 0 120 80 rectfill
         /g << /w 120 /h 80 /alpha 0.5 >> /new Canvas send def
         << /w 120 /h 80 /alpha 0.5 /draw { 0 setgray 0 0 w h rectfill } >> /new Canvas send /adopt g send
         /paint g send",
    );
    let p = pixel(&it, 60, 40);
    assert!((186..=196).contains(&p[0]), "{p:?} is not a quarter black");
}

#[test]
fn a_failed_paint_leaves_no_group_and_no_gsave_open() {
    // The drawing that fails sits two faded canvases deep and has gsaves of
    // its own open. Afterwards the engine's own counters are where they
    // were, and a mark painted next lands on the page, not in a group.
    let mut it = loaded(100, 60);
    say(
        &mut it,
        "1 setgray 0 0 100 60 rectfill
         /root << /w 100 /h 60 >> /new Canvas send def
         /mid << /w 100 /h 60 /alpha 0.5 /tag (mid) >> /new Canvas send def
         /bad << /w 50 /h 60 /alpha 0.5 /tag (bad)
                 /draw { gsave 3 3 scale gsave nosuchthing } >> /new Canvas send def
         bad /adopt mid send  mid /adopt root send
         gsave",
    );
    let (depth, groups) = (it.gsave_depth(), it.open_group_count());
    let caught = say(
        &mut it,
        "{ /paint root send } stopped = $error /errorname get = cv-failed { tag } exch send =",
    );
    assert_eq!(caught, "true\nundefined\nbad");
    assert_eq!(it.gsave_depth(), depth, "gsave levels were left behind");
    assert_eq!(it.open_group_count(), groups, "a group was left open");
    say(&mut it, "grestore 1 0 0 setrgbcolor 60 10 30 30 rectfill");
    assert_eq!(pixel(&it, 75, 25), [255, 0, 0]);
    assert_eq!(it.gsave_depth(), 0);
}

#[test]
fn an_uncaught_error_in_a_drawing_is_reported_as_itself() {
    // The library catches the error to clean up and passes it on with
    // `stop`; the command line must still report the original error.
    let src = "(lib/oop.ps) run (lib/canvas.ps) run
        /c << /draw { 1 0 div } >> /new Canvas send def
        << /w 10 /h 10 >> /new Canvas send dup c exch /adopt exch send /paint exch send\n";
    let out = Command::new(env!("CARGO_BIN_EXE_pscat"))
        .current_dir(env!("CARGO_MANIFEST_DIR"))
        .args(["--headless", "-"])
        .output_with_input(src.as_bytes())
        .expect("pscat");
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(!out.status.success(), "{text}");
    assert!(text.contains("undefinedresult"), "{text}");
    assert!(text.contains("div"), "{text}");
}

#[test]
fn a_second_load_keeps_the_classes_and_the_canvases_made_before_it() {
    let mut it = loaded(100, 100);
    say(
        &mut it,
        "/old << /w 50 /h 50 /tag (old) >> /new Canvas send def /C0 Canvas def /S0 Surface def",
    );
    it.run_str(CANVAS).expect("second load");
    assert_eq!(it.dict_stack_len(), 3);
    assert!(it.operand_stack().is_empty());
    assert_eq!(
        say(
            &mut it,
            "Canvas C0 eq = Surface S0 eq =
             /new << /w 80 /h 80 >> /new Surface send def
             old /adopt new send /paint new send
             10 10 /pick new send /canvas get old eq =
             Canvas /instanceof? old send ="
        ),
        "true\ntrue\ntrue\ntrue"
    );
    // A program's own /Canvas (desk.ps has one) is put back by a load too.
    assert_eq!(
        say(&mut it, "/Canvas 5 def (lib/canvas.ps) run Canvas C0 eq ="),
        "true"
    );
}

#[test]
fn loading_the_library_defines_only_its_own_names() {
    let mut it = Interp::new();
    it.run_str(OOP).expect("oop library");
    it.run_str("/before [ userdict { pop } forall ] def")
        .expect("names before");
    it.run_str(CANVAS).expect("canvas library");
    it.capture_stdout();
    it.run_str(
        "userdict { pop dup /before eq { pop } {
           false before { 2 index eq or } forall { pop } { = } ifelse } ifelse } forall",
    )
    .expect("scan userdict");
    let text = String::from_utf8_lossy(it.captured_stdout()).to_string();
    let mut extra: Vec<&str> = text.lines().filter(|n| !n.starts_with("cv--")).collect();
    extra.sort_unstable();
    assert_eq!(extra, ["Canvas", "Surface", "cv-failed"]);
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
    assert!(words.len() > 400 && words.contains(&"now") && words.contains(&"overlay"));
    // The classes close with every word reserved, and the corpus runs.
    let mut it = Interp::with_page(400, 300).expect("test page");
    it.capture_stdout();
    it.run_str(OOP).expect("oop library");
    it.run_str(&reserve_psanim_words()).expect("reserve");
    it.run_str(CANVAS)
        .unwrap_or_else(|e| panic!("canvas: {}", it.error_report(&e)));
    it.run_str(CHECKS)
        .unwrap_or_else(|e| panic!("checks: {}", it.error_report(&e)));
    assert_all_pass(it.captured_stdout());
    // Negative control: a canvas class that takes a psanim word is refused.
    let err = it
        .run_str("/Bad Canvas << /overlay 1 >> classbegin classend def")
        .expect_err("a psanim word was accepted");
    assert!(
        it.error_report(&err).contains("is reserved by the host"),
        "{}",
        it.error_report(&err)
    );
    // The library's own top-level names are none of them either.
    for name in ["Canvas", "Surface", "cv-failed"] {
        assert!(!words.contains(&name), "{name} is a psanim word");
    }
}

// --- The desk again. examples/canvas_desk.ps is examples/oop_psanim/desk.ps
// rebuilt on the library: its Canvas class, its delivery down the tree and
// its tick are gone from the program. It must paint what desk.ps paints.

fn desk_frame(file: &str, ticks: u32) -> Vec<u8> {
    let mut it = Interp::with_page(720, 450).expect("test page");
    it.run_str(&format!("/DeskFrameAt {ticks} def ({file}) run"))
        .unwrap_or_else(|e| panic!("{file}: {}", it.error_report(&e)));
    assert_eq!(it.dict_stack_len(), 3, "{file}: a dictionary was left open");
    assert!(
        it.operand_stack().is_empty(),
        "{file}: operands left behind"
    );
    assert_eq!(it.gsave_depth(), 0, "{file}: a gsave was left open");
    it.gfx().pixmap.data().to_vec()
}

#[test]
fn the_desk_on_the_library_paints_what_desk_ps_paints() {
    // The moments of desk.ps's film strip: before anything, after the Pause
    // press, the Build event, the lift, the dial press, and at the end.
    let mut frames = Vec::new();
    for ticks in [0, 30, 70, 84, 97, 140] {
        let new = desk_frame("examples/canvas_desk.ps", ticks);
        let old = desk_frame("examples/oop_psanim/desk.ps", ticks);
        assert!(new == old, "the frame after {ticks} ticks differs");
        frames.push(new);
    }
    // Negative control: the moments are different pictures, so the
    // comparison is not of six copies of one frame.
    for pair in frames.windows(2) {
        assert!(pair[0] != pair[1], "two moments are the same picture");
    }
}

#[test]
fn the_canvas_examples_take_none_of_psanims_words() {
    for (file, w, h) in [
        ("examples/canvas_desk.ps", 1110, 1074),
        ("examples/canvas_frame.ps", 960, 600),
    ] {
        let src = std::fs::read_to_string(file).unwrap_or_else(|e| panic!("{file}: {e}"));
        assert!(src.contains("(lib/oop.ps) run"), "{file}: loads lib/oop.ps");
        let src = src.replacen(
            "(lib/oop.ps) run",
            &format!("(lib/oop.ps) run {}", reserve_psanim_words()),
            1,
        );
        let mut it = Interp::with_page(w, h).expect("test page");
        it.run_str(&src)
            .unwrap_or_else(|e| panic!("{file}: {}", it.error_report(&e)));
        assert_eq!(it.dict_stack_len(), 3, "{file}: a dictionary was left open");
        assert!(
            it.operand_stack().is_empty(),
            "{file}: operands left behind"
        );
        assert_eq!(it.gsave_depth(), 0, "{file}: a gsave was left open");
        assert_eq!(it.open_group_count(), 0, "{file}: a group was left open");
        // Nor does the program itself define one of them: its own name for
        // a psanim word would hide the word from the rest of the movie.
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
}

// A canvas whose drawing paints a second tree (a mirror, a thumbnail) and
// picks in it. The caller's miter limit is what every drawing sees, the
// failed canvas is the innermost one being painted, and once the inner paint
// has returned that is the mirror again.
#[test]
fn a_drawing_may_paint_and_pick_another_tree() {
    let mut it = loaded(200, 200);
    let out = say(
        &mut it,
        "/inner << /w 50 /h 50 /tag (inner) >> /new Canvas send def
         /ikid << /w 20 /h 20 /tag (ikid) /draw { currentmiterlimit = } >> /new Canvas send def
         ikid /adopt inner send
         /outer << /w 200 /h 200 /tag (outer) >> /new Canvas send def
         /mirror << /w 100 /h 100 /tag (mirror) /alpha 0.5
            /draw { currentmiterlimit = /paint //inner send currentmiterlimit =
                    10 10 /pick //inner send /canvas get { tag } exch send = } >> /new Canvas send def
         /after << /x 100 /w 50 /h 50 /tag (after) /draw { currentmiterlimit = } >> /new Canvas send def
         mirror /adopt outer send after /adopt outer send
         3 setmiterlimit
         /paint outer send currentmiterlimit = cv-failed ==
         { /draw { gsave gsave 1 0 div } def } ikid send
         { /paint outer send } stopped = pop pop cv-failed { tag } exch send = currentmiterlimit =
         { /draw null def } ikid send
         { /draw { /paint //inner send gsave 1 0 div } def } mirror send
         { /paint outer send } stopped = pop pop cv-failed { tag } exch send = currentmiterlimit =
         { /draw null def } mirror send /paint outer send cv-failed ==",
    );
    assert_eq!(
        out,
        "3.0\n3.0\n3.0\nikid\n3.0\n3.0\nnull\n3.0\ntrue\nikid\n3.0\ntrue\nmirror\n3.0\n3.0\nnull"
    );
    assert_eq!(it.gsave_depth(), 0, "a gsave was left open");
    assert_eq!(it.open_group_count(), 0, "a group was left open");
}

// A drawing or a shape that leaves gsaves open does not fail, so nothing is
// unwound by an error: each canvas closes its own level instead, and the
// sibling painted or tested next starts from its parent's space, not from
// whatever the one before left. A drawing that catches a failure in a tree
// it paints leaves no level open either, and no failure on record.
#[test]
fn a_drawing_that_forgets_its_grestore_does_not_move_its_siblings() {
    let mut it = loaded(200, 100);
    let out = say(
        &mut it,
        "/root << /w 200 /h 100 >> /new Canvas send def
         /a << /x 50 /w 20 /h 20 /draw { gsave gsave 3 3 scale } >> /new Canvas send def
         /b << /x 10 /w 20 /h 20
               /draw { 0 0 transform pop round cvi = currentmiterlimit = } >> /new Canvas send def
         a /adopt root send b /adopt root send
         7 setmiterlimit /paint root send currentmiterlimit =
         /c << /x 100 /w 20 /h 20
               /shape { gsave 5 5 translate 0 0 moveto 20 0 lineto 20 20 lineto 0 20 lineto closepath }
            >> /new Canvas send def
         c /adopt root send /tofront b send
         15 5 /pick root send /canvas get b eq =
         105 5 /pick root send /canvas get c eq =
         /inner << /w 10 /h 10 /alpha 0.5 >> /new Canvas send def
         << /w 5 /h 5 /draw { gsave 1 0 div } >> /new Canvas send /adopt inner send
         { /draw { { /paint //inner send } stopped { pop pop } if } def } a send
         /paint root send cv-failed == currentmiterlimit =",
    );
    assert_eq!(out, "10\n7.0\n7.0\ntrue\ntrue\n10\n7.0\nnull\n7.0");
    assert_eq!(it.gsave_depth(), 0, "a gsave was left open");
    assert_eq!(it.open_group_count(), 0, "a group was left open");
}

// What a drawing does to the matrix, the clip and the colour ends with the
// drawing: the kids are placed by the canvas's own fields, which is what
// /pick, /toroot and /rootmatrix go by. A shape that moves the matrix while
// it builds its path does not move the drawing, the kids or the hit test.
#[test]
fn a_drawing_does_not_move_or_clip_the_kids_painted_after_it() {
    let mut it = loaded(200, 100);
    let out = say(
        &mut it,
        "/root << /w 200 /h 100
            /shape { 3 0 translate 0 0 moveto 150 0 lineto 150 100 lineto 0 100 lineto closepath }
            /draw { 40 0 translate 2 2 scale gsave 0 0 5 5 rectclip 1 0 0 setrgbcolor 4 setmiterlimit }
          >> /new Canvas send def
         /k << /x 10 /w 20 /h 20 /tag (k)
               /draw { 0 0 transform pop round cvi = 1 0 transform pop round cvi =
                       currentrgbcolor pop pop = currentmiterlimit =
                       clippath pathbbox pop exch pop exch pop round cvi = } >> /new Canvas send def
         k /adopt root send
         /paint root send 0 0 /toroot k send pop =
         12 5 /pick root send /canvas get k eq =
         1 5 /pick root send null eq =
         151 5 /pick root send /canvas get root eq =
         154 5 /pick root send null eq =",
    );
    // The kid's origin is at 10 and its unit is 1, its colour and miter limit
    // are the caller's, and it is clipped by its own box (20 wide), inside the
    // parent's shape, which starts at 3: a point at 1 misses it, 151 hits.
    assert_eq!(out, "10\n11\n0.0\n10.0\n20\n10.0\ntrue\ntrue\ntrue\ntrue");
    assert_eq!(it.gsave_depth(), 0, "a gsave was left open");
}

// --- The specimen, examples/canvas_frame.ps: a picture frame whose script of
// three presses and a doorbell plays through the surface's tick.

fn frame_at(ticks: u32) -> Interp {
    let mut it = Interp::with_page(960, 600).expect("test page");
    it.capture_stdout();
    it.run_str(&format!(
        "/FrameAt {ticks} def (examples/canvas_frame.ps) run"
    ))
    .unwrap_or_else(|e| panic!("canvas_frame.ps: {}", it.error_report(&e)));
    assert_eq!(it.gsave_depth(), 0, "a gsave was left open");
    assert_eq!(it.open_group_count(), 0, "a group was left open");
    it
}

#[test]
fn the_specimen_plays_its_script_the_same_way_every_time() {
    const TOP: &str = "{ kids } FrDeck send dup length 1 sub get { tag } exch send =";
    const SHOWN: &str = "[ FrGlow FrNotice FrPointer ] { { visible } exch send = } forall";
    // At the start: music is the top card, the lamp is off, and the glow,
    // the notice and the pointer are in the tree but hidden.
    let mut it = frame_at(0);
    assert_eq!(say(&mut it, TOP), "music");
    assert_eq!(say(&mut it, SHOWN), "false\nfalse\nfalse");
    assert_eq!(say(&mut it, "/canvases FrRoot send length ="), "21");
    // The clock is a disc: the corner of its box is the frame, its middle the
    // cap, a point of the wheel's window the wheel (a turned canvas, clipped
    // by a half disc, inside the disc).
    assert_eq!(
        say(
            &mut it,
            "[ 66 102 250 286 250 360 250 440 ] 0 2 6 { 2 copy get 3 1 roll 1 add 1 index exch get
               3 -1 roll exch /pick FrRoot send /canvas get { tag } exch send = } for pop"
        ),
        "frame\ncap\nwheel\nclock"
    );
    let start = it.gfx().pixmap.data().to_vec();
    // After the first press (tick 36) the weather card is on top.
    let mut it = frame_at(40);
    assert_eq!(say(&mut it, TOP), "weather");
    // After the second (tick 84) the lamp is lit and its glow is shown.
    let mut it = frame_at(90);
    assert_eq!(say(&mut it, "{ lit } FrLamp send ="), "true");
    assert_eq!(say(&mut it, SHOWN), "true\nfalse\ntrue");
    // The doorbell (tick 112) is an event with no place: the notice takes it.
    let mut it = frame_at(128);
    assert_eq!(say(&mut it, SHOWN), "true\ntrue\ntrue");
    let later = it.gfx().pixmap.data().to_vec();
    assert!(later != start, "128 ticks changed nothing");
    // After the third press (tick 150) the agenda is on top, and the notice
    // has gone again.
    let mut it = frame_at(178);
    assert_eq!(say(&mut it, TOP), "agenda");
    assert_eq!(say(&mut it, SHOWN), "true\nfalse\ntrue");
    // The same ticks give the same pixels, and ticking on from a painted
    // frame gives what a fresh run to that tick gives.
    assert!(frame_at(128).gfx().pixmap.data() == &later[..]);
    let mut it = frame_at(100);
    say(&mut it, "28 { FrTick } repeat FrPaint");
    assert!(it.gfx().pixmap.data() == &later[..]);
}

// --- Cost. Steps are counted through the command line's step limit, as
// tests/oop.rs counts a send: the fewest steps that let the program finish.

const COST_TREE: &str = "(lib/oop.ps) run (lib/canvas.ps) run
/root << /w 700 /h 420 >> /new Surface send def
0 1 6 { /i exch def
  /panel << /x i 100 mul /y 10 /w 90 /h 400 >> /new Canvas send def
  panel /adopt root send
  0 1 5 { /j exch def
    << /x 5 /y j 65 mul 5 add /w 80 /h 60 /angle 3 >> /new Canvas send /adopt panel send
  } for
} for
/canvases root send length 50 ne { nosuchcount } if
";

/// Whether the 50-canvas tree and `times` runs of `body` finish within `budget` steps.
fn finishes(body: &str, times: u64, budget: u64) -> bool {
    let src = format!("{COST_TREE}{times} {{ {body} }} repeat\n(DONE) =\n");
    let out = Command::new(env!("CARGO_BIN_EXE_pscat"))
        .current_dir(env!("CARGO_MANIFEST_DIR"))
        .args(["--headless", "--max-steps", &budget.to_string(), "-"])
        .output_with_input(src.as_bytes())
        .expect("pscat");
    out.status.success() && out.stdout.ends_with(b"DONE\n")
}

fn fewest_steps(body: &str, times: u64) -> u64 {
    let mut hi = 1 << 16;
    while !finishes(body, times, hi) {
        hi *= 2;
        assert!(hi < 1 << 34, "{body} never finishes");
    }
    let mut lo = hi / 2;
    while lo + 1 < hi {
        let mid = (lo + hi) / 2;
        if finishes(body, times, mid) {
            hi = mid;
        } else {
            lo = mid;
        }
    }
    hi
}

#[test]
fn painting_and_picking_fifty_canvases_stay_within_their_recorded_bounds() {
    // Measured for #1825 (notes/1825-live-canvas.md) on a surface with 7
    // panels of 6 slightly turned kids, 50 canvases, none drawing anything:
    // a paint 34,800 steps (about 700 a canvas); a pick of the kid found
    // last 9,950; a pick that misses every kid 5,770; pickall at a kid
    // 10,160; one tick's /advance with nothing registered 320. The ceilings
    // leave about a quarter of room.
    const TIMES: u64 = 10;
    let base = fewest_steps("", 0);
    for (body, ceiling) in [
        ("/paint root send", 42_000),
        ("45 40 /pick root send pop", 12_500),
        ("690 415 /pick root send pop", 7_200),
        ("645 380 /pickall root send pop", 12_700),
        ("/advance root send", 450),
    ] {
        assert!(
            finishes(body, TIMES, base + TIMES * ceiling),
            "{body} costs more than {ceiling} steps"
        );
    }
    // Negative control: the budget of a pick does not cover a paint.
    assert!(
        !finishes("/paint root send", TIMES, base + TIMES * 12_500),
        "the budget does not tell a paint from a pick"
    );
}
