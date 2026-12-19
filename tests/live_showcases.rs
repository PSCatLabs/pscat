//! The live-surface showcases (#1828): `examples/live_frame.ps`, the morning
//! frame, and `examples/live_film/film.ps`, the explainer film built on it,
//! on the departures board and on the radio. CI has no psanim, so these
//! checks run the pscat side, and they hold the films' words to what the
//! programs do: the picture never changes and the program keeps time, an
//! update is the text on screen and has the length the film says, the advice
//! changes with no update when the time comes, a tap opens the card, a
//! weather update leaves the clock's pixels alone, every caption stays up
//! long enough to read, and frames still match the ones psanim rendered.
use pscat::Interp;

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

fn number(it: &mut Interp, code: &str) -> f64 {
    say(it, code)
        .parse()
        .unwrap_or_else(|e| panic!("{code}: {e}"))
}

/// The film after `ticks` ticks of 1/30 s, painted: psanim's frame `ticks`.
fn film(ticks: u32, w: u32, h: u32, before: &str) -> Interp {
    let mut it = Interp::with_page(w, h).expect("test page");
    it.capture_stdout();
    say(
        &mut it,
        &format!("{before} /LmAt {ticks} def (examples/live_film/film.ps) run"),
    );
    it
}

/// The frame alone after `ticks` of its own ticks (1.375 seconds of the
/// morning to a tick: eleven minutes in sixteen seconds), painted.
fn frame(ticks: u32) -> Interp {
    let mut it = Interp::with_page(960, 600).expect("test page");
    it.capture_stdout();
    say(
        &mut it,
        &format!("/LfAt {ticks} def (examples/live_frame.ps) run"),
    );
    it
}

/// How many pixels of the 960 by 600 page differ inside the box (user space,
/// y up) and outside it.
fn differing(a: &[u8], b: &[u8], x0: usize, y0: usize, x1: usize, y1: usize) -> (usize, usize) {
    let (mut inside, mut outside) = (0, 0);
    for row in 0..600 {
        let y = 599 - row;
        for x in 0..960 {
            let p = (row * 960 + x) * 4;
            if a[p..p + 4] != b[p..p + 4] {
                if x >= x0 && x < x1 && y >= y0 && y < y1 {
                    inside += 1;
                } else {
                    outside += 1;
                }
            }
        }
    }
    (inside, outside)
}

const ADVICE: &str = "LfOne LfAdvise =";
const FILM_ADVICE: &str = "LmLive LfAdvise =";

#[test]
fn the_frame_runs_clean_and_a_run_is_repeatable() {
    let a = frame(150).gfx().pixmap.data().to_vec();
    assert_eq!(
        a,
        frame(150).gfx().pixmap.data(),
        "the same ticks gave different pixels"
    );
    assert_ne!(
        a,
        frame(151).gfx().pixmap.data(),
        "one more tick changed nothing"
    );
    // the four-panel strip paints too
    let mut it = Interp::with_page(1960, 1300).expect("test page");
    it.capture_stdout();
    say(&mut it, "/LfStrip true def (examples/live_frame.ps) run");
    let page = it.gfx().pixmap.data();
    let dark = (0..page.len() / 4).filter(|p| page[p * 4] < 128).count();
    assert!(dark > 500_000, "the strip is nearly empty ({dark})");
}

/// The frame works its advice out from the bus's time, the walk and its own
/// clock: "Leave now" comes with no update for it (the one update on the
/// way is the weather's).
#[test]
fn the_frame_counts_down_to_leaving_by_itself() {
    let mut it = frame(0);
    assert_eq!(say(&mut it, ADVICE), "Leave in 2 min");
    assert_eq!(say(&mut it, "LfOne /sky get ="), "Sun");
    let sent = say(&mut it, "LfMorning { 0 get = } forall");
    let first = sent.lines().next().expect("an update");
    assert_eq!(
        first, "07:41:00",
        "the first update of the recorded morning"
    );
    // 07:41:28, after the weather update and before the bus's
    say(&mut it, "64 { LfOne LfTick } repeat");
    assert_eq!(say(&mut it, ADVICE), "Leave in 1 min");
    assert_eq!(say(&mut it, "LfOne /sky get ="), "Rain");
    assert_eq!(number(&mut it, "LfOne /temp get ="), 11.0);
    // 07:42:12: the time to leave, 07:46 less the 4 minute walk, has come
    say(&mut it, "32 { LfOne LfTick } repeat");
    assert_eq!(say(&mut it, ADVICE), "Leave now");
    assert_eq!(say(&mut it, "LfOne /late get ="), "false");
}

/// A weather update changes the sky, the rain and the weather label. The
/// clock reads none of it and paints over the rain: with the frame's own
/// clock stopped, not one pixel of the dial changes.
#[test]
fn a_weather_update_leaves_the_clock_alone() {
    let mut it = Interp::with_page(960, 600).expect("test page");
    it.capture_stdout();
    say(
        &mut it,
        "/LiveEmbed true def (examples/live_frame.ps) run /Fr << /pace 0 >> LfBuild def \
         40 { Fr LfTick } repeat Fr LfPaint",
    );
    let before = it.gfx().pixmap.data().to_vec();
    say(
        &mut it,
        "<< /Name /Weather /Sky /Rain /Temp 11 >> /post Fr /Events get send \
         90 { Fr LfTick } repeat erasepage Fr LfPaint",
    );
    let after = it.gfx().pixmap.data().to_vec();
    assert_eq!(say(&mut it, "Fr /secs get ="), "27600", "the clock moved");
    // the dial is a disc of radius 74 at (846, 486); this box lies inside it
    let (dial, rest) = differing(&before, &after, 796, 436, 896, 536);
    assert_eq!(dial, 0, "the weather update changed the clock");
    assert!(
        rest > 100_000,
        "the weather update changed only {rest} pixels"
    );
}

#[test]
fn the_film_runs_clean_and_its_plan_covers_the_running_time() {
    let mut it = film(0, 1280, 720, "");
    let source = std::fs::read_to_string("examples/live_film/film.ps").expect("read");
    assert!(source.contains("/Duration 78 "), "/Duration is not 78");
    assert_eq!(
        number(&mut it, "LmDay dup length 1 sub get 0 get ="),
        2340.0
    );
    // the day is 07:40 at the start, back at 07:40 for the second telling, 07:50:10 at the end
    assert_eq!(number(&mut it, "0 LmDayAt ="), 0.0);
    assert_eq!(number(&mut it, "690 LmDayAt ="), 0.0);
    assert_eq!(number(&mut it, "2340 LmDayAt ="), 610.0);
}

/// The captions are the narration (the film has no sound), so each must stay
/// up long enough to read: three words a second, and a second to find it.
#[test]
fn every_caption_stays_long_enough_to_read() {
    let mut it = film(0, 1280, 720, "");
    let text = say(
        &mut it,
        "LmSaid { aload pop 3 1 roll exch 20 string cvs print ( ) print 20 string cvs print ( ) print = } forall",
    );
    let mut last_end = 0.0;
    let mut captions = 0;
    for line in text.lines() {
        let mut parts = line.splitn(3, ' ');
        let t0: f64 = parts.next().expect("t0").parse().expect("a number");
        let t1: f64 = parts.next().expect("t1").parse().expect("a number");
        let words = parts.next().expect("words").split_whitespace().count();
        let shown = (t1.min(2340.0) - t0) / 30.0;
        let needs = words as f64 / 3.0 + 1.0;
        assert!(
            shown >= needs,
            "the caption at tick {t0} ({words} words) is up for {shown} s, needs {needs}"
        );
        assert!(t0 >= last_end, "the caption at tick {t0} overlaps the last");
        last_end = t1;
        captions += 1;
    }
    assert_eq!(captions, 13);
}

/// What the film shows as "all the frame is sent" is the text it executes to
/// make the event, and the byte count beside it is that text's length.
#[test]
fn an_update_is_the_text_on_screen() {
    let mut it = film(0, 1280, 720, "");
    assert_eq!(
        say(&mut it, "LmWeatherLine ="),
        "<< /Name /Weather /Sky /Rain /Temp 11 >>"
    );
    assert_eq!(number(&mut it, "LmWeatherLine length ="), 40.0);
    assert_eq!(
        say(&mut it, "LmBusLine ="),
        "<< /Name /Bus /Line (7) /At (07:50) >>"
    );
    assert_eq!(number(&mut it, "LmBusLine length ="), 38.0);
    // nothing is sent but the two updates and two taps
    assert_eq!(
        say(
            &mut it,
            "LmSent { 0 get 8 string cvs print ( ) print } forall () ="
        ),
        "915 1290 1470 1473 2110 2113"
    );
}

#[test]
fn the_picture_stays_as_it_was_and_the_program_keeps_up() {
    // tick 914: 07:41:12 on the wall; no update has been sent yet
    let mut it = film(914, 1280, 720, "");
    assert_eq!(say(&mut it, FILM_ADVICE), "Leave in 1 min");
    assert_eq!(say(&mut it, "LmLive /sky get ="), "Sun");
    say(&mut it, "LmStep");
    assert_eq!(say(&mut it, "LmLive /sky get ="), "Rain");
    assert_eq!(number(&mut it, "LmLive /temp get ="), 11.0);
    // by tick 1250 the wall says 07:42:04: "Leave now", and nothing was sent for it
    say(&mut it, "335 { LmStep } repeat");
    assert_eq!(number(&mut it, "LmN ="), 1250.0);
    assert_eq!(say(&mut it, FILM_ADVICE), "Leave now");
    let wall = number(&mut it, "LmN LmDayAt 27600 add =");
    let own = number(&mut it, "LmLive /secs get =");
    assert!(
        (wall - own).abs() < 0.01,
        "the frame's clock ({own}) left the wall's ({wall})"
    );
    // the bus update moves the bus to 07:50, and the advice with it
    say(&mut it, "40 { LmStep } repeat");
    assert_eq!(number(&mut it, "LmLive /busat get ="), 28200.0);
    assert_eq!(say(&mut it, "LmLive /late get ="), "true");
    assert_eq!(say(&mut it, FILM_ADVICE), "Leave in 4 min");
    // the tap at tick 1470 opens the card
    let open = "{ open } LmLive /Parts get /advice get send =";
    say(&mut it, "179 { LmStep } repeat");
    assert_eq!(number(&mut it, open), 0.0);
    say(&mut it, "30 { LmStep } repeat");
    assert_eq!(number(&mut it, open), 1.0, "the tap did not open the card");
    // all that time the picture has not moved
    assert_eq!(say(&mut it, "LmPic /secs get ="), "27600");
    assert_eq!(say(&mut it, "LmPic /sky get ="), "Sun");
    assert_eq!(say(&mut it, "LmPic LfAdvise ="), "Leave in 2 min");
}

/// The board and the radio in the film are the showcases themselves, running:
/// the board starts at the film's time, and the film sets its row and notice
/// for bus 7 from the same line of text the frame was sent.
#[test]
fn the_board_in_the_film_is_the_board_running() {
    let mut it = film(1661, 1280, 720, "");
    assert_eq!(
        say(&mut it, "/words /prop TbNotice send ="),
        "Signal fault at Quay Road, about 5 minutes late"
    );
    say(&mut it, "LmStep");
    assert_eq!(
        say(&mut it, "/words /prop TbNotice send ="),
        "Held at Lime Street, about 4 minutes late"
    );
    assert_eq!(number(&mut it, "TbStart ="), 27728.0);
    // the radio is not ticked before its shot, and is once it starts
    let radio = |ticks: u32| {
        let mut it = film(ticks, 1280, 720, "");
        say(&mut it, "erasepage RdPaint");
        it.gfx().pixmap.data().to_vec()
    };
    let before = radio(1700);
    assert!(before == radio(1770), "the radio moved before its shot");
    assert!(before != radio(1860), "the radio did not run in its shot");
}

#[test]
fn a_film_frame_is_repeatable() {
    let at = |ticks: u32| {
        film(ticks, 640, 360, "0.5 0.5 scale")
            .gfx()
            .pixmap
            .data()
            .to_vec()
    };
    let a = at(1000);
    assert_eq!(a, at(1000), "the same ticks gave different pixels");
    assert_ne!(a, at(1001), "one more tick changed nothing");
}

/// Frames psanim rendered (`psanim frame --read-root . --scale 0.5 --frame K`,
/// psanim 0.2.0 on pscat 0.8.0), against the same tick on this pscat. The
/// test allows a little, as tests/oop_psanim.rs does and for its reasons: a
/// later change to anti-aliasing here must not fail it, while a shot that
/// moved or lost its type must. Every frame is taken while something moves,
/// and the frame one tick later must fail the same bound: that is what shows
/// tick k is psanim's frame k.
#[test]
fn frames_match_the_ones_psanim_rendered() {
    for ticks in [300, 1000, 1480, 1670] {
        let path = format!("tests/data/live_film/film_{ticks}.png");
        let want = tiny_skia::Pixmap::load_png(&path).unwrap_or_else(|e| panic!("{path}: {e}"));
        let want = want.data();
        let pixels = want.len() / 4;
        let far = |ticks: u32| {
            let it = film(ticks, 640, 360, "0.5 0.5 scale");
            let got = it.gfx().pixmap.data();
            assert_eq!(got.len(), want.len(), "{path}: size");
            (0..pixels)
                .filter(|p| (0..4).any(|c| got[p * 4 + c].abs_diff(want[p * 4 + c]) > 24))
                .count()
        };
        let same = far(ticks);
        assert!(
            same * 10_000 <= pixels,
            "{path}: {same} of {pixels} pixels differ from psanim's frame by more than 24 levels"
        );
        let late = far(ticks + 1);
        assert!(
            late * 10_000 > pixels,
            "{path}: one tick later differs in only {late} pixels, so this frame cannot tell ticks apart"
        );
    }
}

/// A showcase loaded by a host leaves its own page and its own film out, and
/// no line of the film or the frame starts by defining a word psanim owns.
#[test]
fn a_showcase_loaded_by_a_host_draws_nothing_and_takes_no_psanim_word() {
    for file in [
        "live_frame.ps",
        "timeline_board.ps",
        "events_radio.ps",
        "canvas_frame.ps",
    ] {
        let mut it = Interp::with_page(64, 64).expect("test page");
        it.capture_stdout();
        let blank = it.gfx().pixmap.data().to_vec();
        say(
            &mut it,
            &format!("/LiveEmbed true def (examples/{file}) run"),
        );
        assert_eq!(it.gfx().pixmap.data(), &blank[..], "{file} drew as a guest");
    }
    let words: Vec<&str> = include_str!("data/psanim_words.txt")
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
        .collect();
    assert!(words.len() > 20, "the word list is short");
    for file in ["examples/live_film/film.ps", "examples/live_frame.ps"] {
        let source = std::fs::read_to_string(file).expect("read");
        for line in source.lines() {
            // a definition at the left margin: `/name ...`
            let Some(rest) = line.strip_prefix('/') else {
                continue;
            };
            let name = rest.split_whitespace().next().unwrap_or("");
            if ["step", "scene", "animation"].contains(&name) {
                continue; // what psanim asks a stateful movie to define, and the test for psanim
            }
            assert!(
                !words.contains(&name),
                "{file} defines /{name}, a word psanim owns"
            );
        }
    }
}

/// The page's three diagrams are drawn from a running frame: each runs clean
/// and fills its page.
#[test]
fn the_three_diagrams_draw() {
    for which in ["tree", "events", "tick"] {
        let mut it = Interp::with_page(960, 560).expect("test page");
        it.capture_stdout();
        say(
            &mut it,
            &format!("/LdWhich /{which} def (examples/live_diagrams.ps) run"),
        );
        let page = it.gfx().pixmap.data();
        let inked = (0..page.len() / 4).filter(|p| page[p * 4] < 200).count();
        assert!(inked > 60_000, "{which}: only {inked} pixels drawn");
    }
}

/// Updates the recorded morning does not send: new degrees under the same
/// sky reach the label, a bus update can name another line and is late only
/// when its time is later, and dawn has no jump at six.
#[test]
fn the_frame_takes_updates_its_own_morning_does_not_send() {
    let mut it = Interp::with_page(960, 600).expect("test page");
    it.capture_stdout();
    say(
        &mut it,
        "/LiveEmbed true def (examples/live_frame.ps) run /Fr << >> LfBuild def \
         5 { Fr LfTick } repeat",
    );
    let label = "{ deg } Fr /Parts get /weather get send =";
    assert_eq!(number(&mut it, label), 14.0);
    say(
        &mut it,
        "<< /Name /Weather /Temp 3 >> /post Fr /Events get send 30 { Fr LfTick } repeat",
    );
    assert_eq!(
        number(&mut it, label),
        3.0,
        "the label kept the old degrees"
    );
    say(
        &mut it,
        "<< /Name /Bus /Line (9) /At (07:46) >> /post Fr /Events get send 2 { Fr LfTick } repeat",
    );
    assert_eq!(say(&mut it, "Fr /line get ="), "9");
    assert_eq!(
        say(&mut it, "Fr /late get ="),
        "false",
        "the same time is not late"
    );
    say(
        &mut it,
        "<< /Name /Bus /At (07:50) >> /post Fr /Events get send 2 { Fr LfTick } repeat",
    );
    assert_eq!(say(&mut it, "Fr /late get ="), "true");
    let jump = number(&mut it, "5.999 LfDarkAt 6 LfDarkAt sub abs =");
    assert!(jump < 0.01, "the light jumps by {jump} at six");
    assert_eq!(number(&mut it, "7.6 LfDarkAt ="), 0.0);
}
