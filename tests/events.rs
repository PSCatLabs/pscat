//! lib/events.ps (#1826): events, interests and delivery for lib/canvas.ps.
//! The check corpus in tests/data/events_checks.ps covers templates, the two
//! passes of a pointer event under nested transforms, overlap, hidden and
//! unpickable canvases, broadcasts, the focus, the grab, the queue and the
//! tick, tree changes during a delivery, handlers that fail, and the log,
//! scripted input and exact replay; Ghostscript must print the same lines.
//! The tests here add what needs the engine's own counters or pixels: that a
//! failed handler leaves nothing open, a second load changing nothing, the
//! names a load adds, the seam (no private canvas name), psanim's words, the
//! radio specimen and its replay, and step ceilings. The library's guard
//! errors are in its %%SelfTest blocks.
mod common;

use common::CommandDeadline as _;
use pscat::Interp;
use std::process::Command;

const OOP: &str = include_str!("../lib/oop.ps");
const CANVAS: &str = include_str!("../lib/canvas.ps");
const EVENTS: &str = include_str!("../lib/events.ps");
const CHECKS: &str = include_str!("data/events_checks.ps");
const PSANIM_WORDS: &str = include_str!("data/psanim_words.txt");
const ALL_PASSED: &str = "135 of 135 checks passed";
/// The one line the corpus prints that is not a check: an Events that is
/// not quiet says what went wrong in a handler.
const SAID: &str = "events: tick 1, /Down, interest /oops on Canvas lc: undefined in nosuchname";

/// The whole program as one file, as Ghostscript gets it. The library is
/// there twice: the second load must change nothing.
fn program(prefix: &str) -> String {
    format!("{prefix}\n{OOP}\n{CANVAS}\n{EVENTS}\n{EVENTS}\n{CHECKS}")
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
    let other: Vec<&str> = text.lines().filter(|l| !l.starts_with("ok")).collect();
    assert_eq!(other, [SAID, ALL_PASSED], "{text}");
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
    let file = scratch.join("events_checks.ps");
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
        String::from_utf8_lossy(&gs_output("", "events-gs")),
        String::from_utf8_lossy(&native)
    );
    assert_eq!(
        String::from_utf8_lossy(&gs_output("true setpacking", "events-gs-packed")),
        String::from_utf8_lossy(&native)
    );
}

fn loaded(w: u32, h: u32) -> Interp {
    let mut it = Interp::with_page(w, h).expect("test page");
    it.capture_stdout();
    it.run_str(OOP).expect("oop library");
    it.run_str(CANVAS).expect("canvas library");
    it.run_str(EVENTS).expect("events library");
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

/// A surface with one canvas on it, and its Events, quiet.
const ONE: &str = "
/s << /w 100 /h 60 /tag (s) >> /new Surface send def
/c << /x 10 /y 10 /w 50 /h 40 /tag (c) >> /new Canvas send def
c /adopt s send
/ev << /surface s /quiet true >> /new Events send def
/press { << /Name /Down /X 20 /Y 20 >> /deliver ev send } def
";

#[test]
fn a_failed_handler_leaves_no_gsave_and_no_dictionary_open() {
    // The handler opens dictionaries and graphics-state levels, changes the
    // matrix, leaves operands and then fails. The engine's own counters are
    // where they were, and a mark painted next lands where the caller's
    // matrix puts it.
    let mut it = loaded(100, 60);
    say(&mut it, ONE);
    say(
        &mut it,
        "1 setgray 0 0 100 60 rectfill
         c /p << /Name /Down >>
           { pop 1 2 3 4 dict begin 4 dict begin gsave 3 3 scale gsave 40 40 translate nosuchname } ev-on
         gsave 10 0 translate",
    );
    let (depth, dicts) = (it.gsave_depth(), it.dict_stack_len());
    assert_eq!(say(&mut it, "press ="), "false");
    assert_eq!(it.gsave_depth(), depth, "gsave levels were left behind");
    assert_eq!(it.dict_stack_len(), dicts, "a dictionary was left open");
    assert_eq!(
        say(
            &mut it,
            "/errors ev send 0 get dup /Error get = /Command get ="
        ),
        "undefined\nnosuchname"
    );
    say(&mut it, "1 0 0 setrgbcolor 0 0 20 20 rectfill grestore");
    let pm = &it.gfx().pixmap;
    let at = |x: u32, y: u32| {
        let i = (((pm.height() - 1 - y) * pm.width() + x) * 4) as usize;
        [pm.data()[i], pm.data()[i + 1], pm.data()[i + 2]]
    };
    assert_eq!(at(20, 10), [255, 0, 0], "the caller's matrix was lost");
    assert_eq!(at(5, 10), [255, 255, 255]);
    assert_eq!(it.gsave_depth(), 0);

    // A handler that fails inside a paint it started: lib/canvas.ps unwinds
    // its own levels and groups, the Events its own.
    let mut it = loaded(100, 60);
    say(&mut it, ONE);
    say(
        &mut it,
        "/inner << /w 20 /h 20 /alpha 0.5 /draw { gsave 1 0 div } >> /new Canvas send def
         c /p << /Name /Down >> { pop gsave /paint //inner send true } ev-on",
    );
    assert_eq!(say(&mut it, "press ="), "false");
    assert_eq!(it.gsave_depth(), 0, "a gsave was left open");
    assert_eq!(it.open_group_count(), 0, "a group was left open");
    assert_eq!(
        say(&mut it, "/errors ev send 0 get /Error get ="),
        "undefinedresult"
    );
    // And one that fails while the surface is being painted (a drawing may
    // deliver): the paint goes on, and ends with nothing open.
    say(
        &mut it,
        "c /p << /Name /Down >> { pop gsave gsave nosuchname } ev-on
         { /draw { press pop 0 setgray 0 0 w h rectfill } def } s send
         /paint s send",
    );
    assert_eq!(it.gsave_depth(), 0, "a gsave was left open");
    assert_eq!(
        say(&mut it, "/tally ev send /Errors get = cv-failed =="),
        "2\nnull"
    );
}

#[test]
fn an_uncaught_error_from_a_strict_events_is_reported_as_itself() {
    // A strict Events cleans up and passes the handler's error on with
    // `stop`; the command line must still report the original error.
    let src = "(lib/oop.ps) run (lib/canvas.ps) run (lib/events.ps) run
        /s << /w 10 /h 10 >> /new Surface send def
        /ev << /surface s /strict true /quiet true >> /new Events send def
        s /p << /Name /Down >> { pop 1 0 div } ev-on
        << /Name /Down /X 5 /Y 5 >> /post ev send /tick s send\n";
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
    // Without /strict the same program finishes, and says so on its output.
    let out = Command::new(env!("CARGO_BIN_EXE_pscat"))
        .current_dir(env!("CARGO_MANIFEST_DIR"))
        .args(["--headless", "-"])
        .output_with_input(src.replace("/strict true /quiet true", "").as_bytes())
        .expect("pscat");
    assert!(out.status.success());
    assert_eq!(
        String::from_utf8_lossy(&out.stdout),
        "events: tick 1, /Down, interest /p on Surface: undefinedresult in div\n"
    );
}

#[test]
fn a_second_load_keeps_the_class_and_the_events_made_before_it() {
    let mut it = loaded(100, 60);
    say(&mut it, ONE);
    say(
        &mut it,
        "/E0 Events def c /p << /Name /Down >> { pop true } ev-on",
    );
    it.run_str(EVENTS).expect("second load");
    assert_eq!(it.dict_stack_len(), 3);
    assert!(it.operand_stack().is_empty());
    assert_eq!(
        say(
            &mut it,
            "Events E0 eq = press = Events /instanceof? ev send = c ev-wants length ="
        ),
        "true\ntrue\ntrue\n1"
    );
    // A program's own /Events is put back by a load too, and so is the
    // class of canvas the library goes by when the program has its own.
    assert_eq!(
        say(
            &mut it,
            "/Events 5 def /Canvas 6 def (lib/events.ps) run Events E0 eq = (lib/canvas.ps) run press ="
        ),
        "true\ntrue"
    );
}

#[test]
fn loading_the_library_defines_only_its_own_names() {
    let mut it = Interp::new();
    it.run_str(OOP).expect("oop library");
    it.run_str(CANVAS).expect("canvas library");
    it.run_str("/before [ userdict { pop } forall ] def")
        .expect("names before");
    it.run_str(EVENTS).expect("events library");
    it.capture_stdout();
    it.run_str(
        "userdict { pop dup /before eq { pop } {
           false before { 2 index eq or } forall { pop } { = } ifelse } ifelse } forall",
    )
    .expect("scan userdict");
    let text = String::from_utf8_lossy(it.captured_stdout()).to_string();
    let mut extra: Vec<&str> = text.lines().filter(|n| !n.starts_with("ev--")).collect();
    extra.sort_unstable();
    assert_eq!(
        extra,
        [
            "Events", "ev-first", "ev-off", "ev-on", "ev-want", "ev-wants"
        ]
    );
}

#[test]
fn the_library_is_built_on_the_canvas_librarys_public_messages_only() {
    // The seam of docs/design/live-canvas.md, section 6: nothing here reaches
    // into lib/canvas.ps's private half or its record, and the class Canvas
    // is not reopened (it cannot be: a class is closed at classend).
    for private in ["cv--", "cv.", "oop--"] {
        let uses: Vec<&str> = EVENTS
            .lines()
            .filter(|l| !l.trim_start().starts_with('%') && l.contains(private))
            .collect();
        assert!(uses.is_empty(), "lib/events.ps uses {private}: {uses:?}");
    }
    // What it does use of the canvas library, so that a change there is seen
    // here: these messages and the two fields a block reads.
    for public in [
        "/pick",
        "/lineage",
        "/canvases",
        "/root",
        "/toparent",
        "/fromroot",
        "/prop",
        "/setprop",
        "/handle",
        "/on",
        "/off",
        "/ticks",
        "cv-failed",
    ] {
        assert!(
            EVENTS.contains(public),
            "lib/events.ps no longer uses {public}"
        );
    }
}

#[test]
fn an_events_describes_itself() {
    let mut it = loaded(100, 60);
    say(&mut it, ONE);
    let text = say(&mut it, "/describe ev send");
    assert!(text.starts_with("Events < Object"), "{text}");
    for message in [
        "/post  (event --)",
        "/deliver  (event -- taken?)",
        "/drain  (-- n)",
        "/play  (script --)",
        "/replay  (entries --)",
        "/delivered  (-- entries)",
        "/errors  (-- records)",
        "/tally  (-- counts)",
        "/focus  (canvas|null --)",
        "/grab  (canvas --)",
        "/release  (--)",
        "/close  (--)",
    ] {
        assert!(text.contains(message), "no {message} in:\n{text}");
    }
    // The declared stack effects hold: with every send checked against its
    // message's effect, a round of the messages raises nothing.
    say(
        &mut it,
        "true oop-checked
         c /p << /Name /Down >> { pop true } ev-on
         << /Name /Down /X 20 /Y 20 >> /post ev send /pending ev send pop /drain ev send pop
         press pop c /focus ev send /focused ev send pop c /grab ev send /grabbed ev send pop /release ev send
         [ [ 1 << /Name /Down /X 20 /Y 20 >> ] ] /play ev send /tick s send
         /delivered ev send pop /errors ev send pop /tally ev send pop
         /close ev send
         false oop-checked",
    );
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
    assert!(words.len() > 400 && words.contains(&"now") && words.contains(&"script"));
    // The class closes with every word reserved, and the corpus runs.
    let mut it = Interp::with_page(400, 300).expect("test page");
    it.capture_stdout();
    it.run_str(OOP).expect("oop library");
    it.run_str(&reserve_psanim_words()).expect("reserve");
    it.run_str(CANVAS).expect("canvas library");
    it.run_str(EVENTS)
        .unwrap_or_else(|e| panic!("events: {}", it.error_report(&e)));
    it.run_str(CHECKS)
        .unwrap_or_else(|e| panic!("checks: {}", it.error_report(&e)));
    assert_all_pass(it.captured_stdout());
    // The library's own top-level names are none of them either, nor the
    // keys it puts in an event or reads from one (literal names, but a
    // program that spells one as a word should not meet psanim's).
    for name in [
        "Events", "ev-want", "ev-on", "ev-off", "ev-first", "ev-wants",
    ] {
        assert!(!words.contains(&name), "{name} is a psanim word");
    }
}

#[test]
fn the_radio_takes_none_of_psanims_words() {
    let file = "examples/events_radio.ps";
    let src = std::fs::read_to_string(file).unwrap_or_else(|e| panic!("{file}: {e}"));
    assert!(src.contains("(lib/oop.ps) run"), "{file}: loads lib/oop.ps");
    let src = src.replacen(
        "(lib/oop.ps) run",
        &format!("(lib/oop.ps) run {}", reserve_psanim_words()),
        1,
    );
    let mut it = Interp::with_page(1180, 1226).expect("test page");
    it.run_str(&src)
        .unwrap_or_else(|e| panic!("{file}: {}", it.error_report(&e)));
    assert_eq!(it.dict_stack_len(), 3, "{file}: a dictionary was left open");
    assert!(
        it.operand_stack().is_empty(),
        "{file}: operands left behind"
    );
    assert_eq!(it.gsave_depth(), 0, "{file}: a gsave was left open");
    assert_eq!(it.open_group_count(), 0, "{file}: a group was left open");
    // Nor does the program itself define one of them: its own name for a
    // psanim word would hide the word from the rest of the movie.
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

// --- The specimen, examples/events_radio.ps: a radio faceplate worked by a
// script of events.

fn radio_at(ticks: u32, prefix: &str) -> Interp {
    let mut it = Interp::with_page(960, 600).expect("test page");
    it.capture_stdout();
    it.run_str(&format!(
        "{prefix} /RadioAt {ticks} def (examples/events_radio.ps) run"
    ))
    .unwrap_or_else(|e| panic!("events_radio.ps: {}", it.error_report(&e)));
    assert_eq!(it.dict_stack_len(), 3, "a dictionary was left open");
    assert!(it.operand_stack().is_empty(), "operands left behind");
    assert_eq!(it.gsave_depth(), 0, "a gsave was left open");
    assert_eq!(it.open_group_count(), 0, "a group was left open");
    it
}

/// The set's state as text: on, the frequency asked for, the volume, the
/// title, who has the focus and the grab, and how many events and errors.
const STATE: &str =
    "RdSet /on get = RdSet /goal get 10 mul round cvi = RdSet /vol get 100 mul round cvi =
  RdSet /title get = /focused RdEv send dup null eq { pop (-) } { { tag } exch send } ifelse =
  /grabbed RdEv send dup null eq { pop (-) } { { tag } exch send } ifelse =
  /tally RdEv send dup /Delivered get = /Errors get =";

#[test]
fn the_radio_plays_its_script_the_same_way_every_time() {
    // Off: the press on a key at tick 4 got no further than the faceplate.
    let mut it = radio_at(10, "");
    assert_eq!(say(&mut it, STATE), "false\n941\n30\n\n-\n-\n2\n0");
    assert_eq!(
        say(
            &mut it,
            "/delivered RdEv send 0 get 2 get { tag } exch send ="
        ),
        "face"
    );
    let off = it.gfx().pixmap.data().to_vec();
    // The power button (tick 18), found by its round shape.
    let mut it = radio_at(34, "");
    assert_eq!(say(&mut it, STATE), "true\n941\n30\n\n-\n-\n4\n0");
    // A key (ticks 40 and 45) posted /Tune, and the scale took it a tick later.
    let mut it = radio_at(58, "");
    assert_eq!(say(&mut it, STATE), "true\n987\n30\n\n-\n-\n7\n0");
    assert_eq!(
        say(
            &mut it,
            "/delivered RdEv send 6 get dup 0 get = dup 1 get /Name get = 2 get { tag } exch send ="
        ),
        "46\nTune\nscale"
    );
    // The knob has the grab in the middle of its drag, and the pointer is
    // off its disc: the moves still reach it.
    let mut it = radio_at(96, "");
    assert_eq!(say(&mut it, STATE), "true\n1011\n30\n\n-\nknob\n12\n0");
    assert_eq!(
        say(
            &mut it,
            "794 206 /pick RdRoot send /canvas get { tag } exch send ="
        ),
        "face"
    );
    // The line at the foot says so: the last move, for the knob.
    assert_eq!(
        say(&mut it, "RdSet /saidat get = RdSet /said get ="),
        "94\n/Move at 800, 206: for the knob, which has the grab"
    );
    // The slider took the focus with its press, and three keys came to it.
    let mut it = radio_at(152, "");
    assert_eq!(say(&mut it, STATE), "true\n1035\n100\n\nvolume\n-\n21\n0");
    let loud = it.gfx().pixmap.data().to_vec();
    assert!(loud != off, "152 ticks changed nothing");
    // /RdClean leaves out the line at the foot and nothing else: the two
    // pictures differ, and only in the band of the page the line is in
    // (rows 540 to 580 of 600, from the top).
    let clean = radio_at(152, "/RdClean true def");
    let clean = clean.gfx().pixmap.data();
    let row = |data: &[u8], y: usize| data[y * 960 * 4..(y + 1) * 960 * 4].to_vec();
    let differing: Vec<usize> = (0..600)
        .filter(|&y| row(clean, y) != row(&loud, y))
        .collect();
    assert!(!differing.is_empty(), "/RdClean changed nothing");
    assert!(
        differing.iter().all(|y| (540..580).contains(y)),
        "/RdClean changed rows {differing:?}"
    );
    // The first key, and the title that came with no point.
    let mut it = radio_at(176, "");
    assert_eq!(
        say(&mut it, STATE),
        "true\n903\n100\nSea Fog, side two\nvolume\n-\n25\n0"
    );
    // The psanim clip is seven seconds, so that its last frame (tick 209) is
    // at rest: the needle eases toward the key's 90.3 after the script's
    // last event, and is still a tenth of a megahertz short at tick 178.
    const SHORT: &str = "RdSet /goal get RdSet /mhz get sub abs 0.001 lt =";
    assert_eq!(say(&mut radio_at(178, ""), SHORT), "false");
    assert_eq!(say(&mut radio_at(209, ""), SHORT), "true");
    // The same ticks give the same pixels, and ticking on from a painted
    // frame gives what a fresh run to that tick gives.
    assert!(radio_at(152, "").gfx().pixmap.data() == &loud[..]);
    let mut it = radio_at(100, "");
    say(&mut it, "52 { RdTick } repeat RdPaint");
    assert!(it.gfx().pixmap.data() == &loud[..]);
}

#[test]
fn the_radio_replayed_from_its_log_is_the_same_radio() {
    // /RdReplay: the run is made once for its log, the radio is built again
    // and given the log in place of the script. Same state, same log, same
    // pixels, at a moment in the middle and at the end.
    for ticks in [96, 152, 180] {
        let mut live = radio_at(ticks, "");
        let mut again = radio_at(ticks, "/RdReplay true def");
        assert_eq!(
            say(&mut again, STATE),
            say(&mut live, STATE),
            "tick {ticks}"
        );
        const LOG: &str =
            "/delivered RdEv send { aload pop dup null eq { pop (-) } { { tag } exch send } ifelse
            exch dup /Name get exch dup /X known { /X get round cvi } { pop (.) } ifelse
            4 -1 roll = 3 -1 roll = = = } forall";
        assert_eq!(say(&mut again, LOG), say(&mut live, LOG), "tick {ticks}");
        assert!(
            again.gfx().pixmap.data() == live.gfx().pixmap.data(),
            "the replay paints another picture at tick {ticks}"
        );
    }
    // The replay really is the log's doing: the key's own /Tune posts were
    // dropped, because the log supplies them.
    let mut again = radio_at(180, "/RdReplay true def");
    assert_eq!(say(&mut again, "/tally RdEv send /Dropped get ="), "2");
    // Negative control: a replay of the first half of the log is another radio.
    let mut cut = radio_at(0, "");
    say(
        &mut cut,
        "180 { RdTick } repeat /delivered RdEv send dup length 2 idiv 0 exch getinterval
         RdBuild /replay RdEv send 180 { RdTick } repeat",
    );
    let mut live = radio_at(180, "");
    assert_ne!(say(&mut cut, STATE), say(&mut live, STATE));
}

// --- Cost. Steps are counted through the command line's step limit, as
// tests/canvas.rs counts a paint: the fewest steps that let the program finish.

const COST_TREE: &str = "(lib/oop.ps) run (lib/canvas.ps) run (lib/events.ps) run
/root << /w 700 /h 420 >> /new Surface send def
/ev << /surface root /quiet true >> /new Events send def
0 1 6 { /i exch def
  /panel << /x i 100 mul /y 10 /w 90 /h 400 >> /new Canvas send def
  panel /adopt root send
  panel /p << /Name /Down >> { pop false } ev-on
  panel /b << /Name /Bell >> { pop false } ev-on
  0 1 5 { /j exch def
    /kid << /x 5 /y j 65 mul 5 add /w 80 /h 60 /angle 3 >> /new Canvas send def
    kid /adopt panel send
    kid /p << /Name /Down >> { pop true } ev-on
    kid /q << /Name /Soft >> { pop false } ev-on
    kid /b << /Name /Bell >> { pop false } ev-on
  } for
} for
root /p << /Name [ /Down /Soft ] >> { pop false } ev-on
root /b << /Name /Bell >> { pop false } ev-on
/canvases root send length 50 ne { nosuchcount } if
<< /Name /Bell >> /deliver ev send pop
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
fn delivering_to_fifty_canvases_stays_within_its_recorded_bounds() {
    // Measured for #1826 (notes/1826-live-events.md) on tests/canvas.rs's
    // tree, a surface with 7 panels of 6 slightly turned kids, every canvas
    // with interests (118 in all): a press the kid found last takes 13,600
    // steps, of which the pick is 10,000; one declined by the kid, its panel
    // and the surface 15,600; one nobody wants 13,450; a broadcast offered
    // to all 50 canvases 41,300 (about 600 an offer); one nobody wants
    // 12,000 (118 templates read); a tick with nothing waiting 1,230. The
    // ceilings leave about a quarter of room.
    const TIMES: u64 = 10;
    let base = fewest_steps("", 0);
    for (body, ceiling) in [
        ("<< /Name /Down /X 45 /Y 40 >> /deliver ev send pop", 17_000),
        ("<< /Name /Soft /X 45 /Y 40 >> /deliver ev send pop", 19_500),
        ("<< /Name /Up /X 45 /Y 40 >> /deliver ev send pop", 16_800),
        ("<< /Name /Bell >> /deliver ev send pop", 51_500),
        ("<< /Name /None >> /deliver ev send pop", 15_000),
        (
            "<< /Name /Down /X 45 /Y 40 >> /post ev send /advance root send",
            18_000,
        ),
        ("/advance root send", 1_550),
    ] {
        assert!(
            finishes(body, TIMES, base + TIMES * ceiling),
            "{body} costs more than {ceiling} steps"
        );
    }
    // Negative control: the budget of a press does not cover a broadcast to
    // every canvas.
    assert!(
        !finishes(
            "<< /Name /Bell >> /deliver ev send pop",
            TIMES,
            base + TIMES * 17_000
        ),
        "the budget does not tell a broadcast from a press"
    );
    // Loading the library after lib/oop.ps and lib/canvas.ps: 104,300 steps.
    // (It was 1.66 million while the methods held `//` references to the
    // private procedures: lib/oop.ps copies a method's body, and those were
    // copied whole into each.)
    let pre = "(lib/oop.ps) run (lib/canvas.ps) run\n";
    let load = |src: &str, budget: u64| {
        let out = Command::new(env!("CARGO_BIN_EXE_pscat"))
            .current_dir(env!("CARGO_MANIFEST_DIR"))
            .args(["--headless", "--max-steps", &budget.to_string(), "-"])
            .output_with_input(format!("{src}(DONE) =\n").as_bytes())
            .expect("pscat");
        out.status.success() && out.stdout.ends_with(b"DONE\n")
    };
    let mut before = 1 << 16;
    while !load(pre, before) {
        before *= 2;
    }
    let mut low = before / 2;
    while low + 1 < before {
        let mid = (low + before) / 2;
        if load(pre, mid) {
            before = mid;
        } else {
            low = mid;
        }
    }
    assert!(
        load(&format!("{pre}(lib/events.ps) run\n"), before + 135_000),
        "loading lib/events.ps costs more than 135,000 steps"
    );
    assert!(
        !load(&format!("{pre}(lib/events.ps) run\n"), before + 50_000),
        "the load budget is not measuring the load"
    );
}
