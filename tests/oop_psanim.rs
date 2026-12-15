//! examples/oop_psanim/ (#1811): two sketches on lib/oop.ps that run as a film
//! strip on pscat and as a stateful clip in psanim. CI has no psanim, so these
//! checks cover the pscat side and the claims the design note
//! (docs/design/news-on-pscat.md) makes about the sketches: objects keep their
//! state from tick to tick, a run is repeatable, a pointer event goes to the
//! top canvas under the point and honours the canvas's shape, and an event
//! with no place goes to the canvases that want its name.
//!
//! The two explainer films (#1817: `news_explainer.ps`, `news_product.ps`, on
//! the shared `news_scenes.ps`) are checked the same way, plus what a film
//! must get right: the scenes cover the running time, every caption stays up
//! long enough to read, the objects in it are live, and a few frames still
//! match the ones psanim rendered.
use pscat::Interp;

/// Load a sketch through its one-frame switch (`/<Name>FrameAt 0`), which
/// builds the objects and paints them before any tick.
fn loaded(switch: &str, file: &str, w: u32, h: u32) -> Interp {
    let mut it = Interp::with_page(w, h).expect("test page");
    it.capture_stdout();
    it.run_str(&format!("/{switch} 0 def (examples/oop_psanim/{file}) run"))
        .unwrap_or_else(|e| panic!("{file}: {}", it.error_report(&e)));
    assert_eq!(it.dict_stack_len(), 3, "{file}: a dictionary was left open");
    assert!(
        it.operand_stack().is_empty(),
        "{file}: operands left behind"
    );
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

fn pixels(it: &mut Interp, code: &str) -> Vec<u8> {
    say(it, code);
    it.gfx().pixmap.data().to_vec()
}

fn number(it: &mut Interp, code: &str) -> f64 {
    say(it, code)
        .parse()
        .unwrap_or_else(|e| panic!("{code}: {e}"))
}

#[test]
fn both_film_strips_run_clean() {
    for (file, w, h) in [("cast.ps", 1000, 452), ("desk.ps", 1110, 1074)] {
        let mut it = Interp::with_page(w, h).expect("test page");
        it.run_str(&format!("(examples/oop_psanim/{file}) run"))
            .unwrap_or_else(|e| panic!("{file}: {}", it.error_report(&e)));
        assert_eq!(it.dict_stack_len(), 3, "{file}: a dictionary was left open");
        assert!(
            it.operand_stack().is_empty(),
            "{file}: operands left behind"
        );
    }
}

/// psanim's words the sketches once reused (#1815): with them reserved,
/// as psanim's prelude will do, both sketches still load and run their
/// strip, and putting one of the old names back is refused at `classend`.
const HOST_WORDS: &str =
    "[ /now /dt /frame /width /height /span /backdrop /ground /note ] oop-reserve";

fn reserved_run(src: &str, w: u32, h: u32) -> Result<(), String> {
    let src = src.replacen(
        "(lib/oop.ps) run",
        &format!("(lib/oop.ps) run {HOST_WORDS}"),
        1,
    );
    let mut it = Interp::with_page(w, h).expect("test page");
    it.run_str(&src).map_err(|e| it.error_report(&e))?;
    assert_eq!(it.dict_stack_len(), 3, "a dictionary was left open");
    assert!(it.operand_stack().is_empty(), "operands left behind");
    Ok(())
}

#[test]
fn the_sketches_take_none_of_psanims_words() {
    for (file, w, h, old, new) in [
        ("cast.ps", 1000, 452, "/sparkGround 96", "/ground 96"),
        ("desk.ps", 1110, 1074, "/deskNote (", "/note ("),
    ] {
        let src = std::fs::read_to_string(format!("examples/oop_psanim/{file}"))
            .unwrap_or_else(|e| panic!("{file}: {e}"));
        assert!(src.contains("(lib/oop.ps) run"), "{file}: loads lib/oop.ps");
        reserved_run(&src, w, h).unwrap_or_else(|e| panic!("{file}: {e}"));
        assert!(src.contains(old), "{file}: no {old}");
        let err =
            reserved_run(&src.replacen(old, new, 1), w, h).expect_err("an old name was accepted");
        assert!(err.contains("is reserved by the host"), "{file}: {err}");
    }
}

#[test]
fn actors_keep_their_state_between_ticks() {
    let mut it = loaded("CastFrameAt", "cast.ps", 640, 360);
    // the cast is [ cloud cloud boat lamp spark ]
    assert_eq!(say(&mut it, "{ steps } cast 4 get send ="), "0");
    let x0 = number(&mut it, "{ x } cast 0 get send =");
    say(&mut it, "60 { tick } repeat");
    assert_eq!(say(&mut it, "{ steps } cast 4 get send ="), "60");
    // a cloud drifts at 12 points a second: 60 ticks of 1/30 s are 24 points
    let x1 = number(&mut it, "{ x } cast 0 get send =");
    assert!((x1 - x0 - 24.0).abs() < 0.01, "cloud moved {}", x1 - x0);
    // the lamp's countdown has run out twice in 2 s (period 0.8 s), so it is lit again
    assert_eq!(say(&mut it, "{ lit } cast 3 get send ="), "true");
    say(&mut it, "18 { tick } repeat");
    assert_eq!(say(&mut it, "{ lit } cast 3 get send ="), "false");
    // every actor answers the two messages and says so
    assert_eq!(
        say(
            &mut it,
            "cast { dup /step exch /understands? exch send exch /draw exch /understands? exch send and = } forall"
        ),
        "true\ntrue\ntrue\ntrue\ntrue"
    );
}

#[test]
fn a_run_is_repeatable_and_frames_differ() {
    let frame = |ticks: u32| {
        let mut it = loaded("CastFrameAt", "cast.ps", 640, 360);
        pixels(&mut it, &format!("{ticks} {{ tick }} repeat paint"))
    };
    let a = frame(50);
    assert_eq!(a, frame(50), "the same ticks gave different pixels");
    assert_ne!(a, frame(0), "50 ticks changed nothing");
}

/// What the desk's status line says after posting `event` and one turn.
fn after(it: &mut Interp, event: &str) -> String {
    say(
        it,
        &format!("{event} /post desk send /tick desk send {{ deskNote }} desk send ="),
    )
}

#[test]
fn the_script_plays_out_as_written() {
    let mut it = loaded("DeskFrameAt", "desk.ps", 720, 450);
    let mut heard = Vec::new();
    for tick in 1..=150 {
        let note = say(&mut it, "DeskTick { deskNote } desk send =");
        if heard.last().map(|(_, n)| n) != Some(&note) {
            heard.push((tick, note));
        }
    }
    let heard: Vec<(i32, &str)> = heard.iter().map(|(t, n)| (*t, n.as_str())).collect();
    assert_eq!(
        heard,
        [
            (1, "the classes are loaded; nothing has happened yet"),
            (21, "the button paused the ball"),
            (36, "the gauge took /Build 72%"),
            (71, "lifted the \"Build\" window"),
            (96, "the dial went back to twelve"),
            (119, "the button resumed the ball"),
            (136, "nothing wanted that press but the desk"),
        ]
    );
    // the gauge eased to what it was sent
    let shown = number(
        &mut it,
        "{ kids 0 get } { kids 2 get } desk send send { shown } exch send =",
    );
    assert!((shown - 0.72).abs() < 0.01, "gauge shows {shown}");
}

#[test]
fn a_press_goes_to_the_top_canvas_under_it() {
    let mut it = loaded("DeskFrameAt", "desk.ps", 720, 450);
    // (300, 185) is inside both windows; "Ball" starts on top
    let both = "<< /Name /Down /X 300 /Y 185 >>";
    assert_eq!(after(&mut it, both), "lifted the \"Ball\" window");
    // the Build window's title bar, where the Ball window does not cover it
    assert_eq!(
        after(&mut it, "<< /Name /Down /X 470 /Y 190 >>"),
        "lifted the \"Build\" window"
    );
    assert_eq!(after(&mut it, both), "lifted the \"Build\" window");
    // a kid is asked before its parent: the button takes the press, the window does not
    assert_eq!(
        after(&mut it, "<< /Name /Down /X 97 /Y 195 >>"),
        "the button paused the ball"
    );
}

#[test]
fn a_canvas_is_hit_by_its_shape_not_its_box() {
    let mut it = loaded("DeskFrameAt", "desk.ps", 720, 450);
    assert_eq!(
        after(&mut it, "<< /Name /Down /X 638 /Y 360 >>"),
        "the dial went back to twelve"
    );
    // inside the dial's box (596..680, 318..402), outside its circle
    assert_eq!(
        after(&mut it, "<< /Name /Down /X 676 /Y 322 >>"),
        "nothing wanted that press but the desk"
    );
}

#[test]
fn an_event_without_a_place_goes_by_name() {
    let mut it = loaded("DeskFrameAt", "desk.ps", 720, 450);
    assert_eq!(
        after(&mut it, "<< /Name /Build /Value 0.5 >>"),
        "the gauge took /Build 50%"
    );
    // nothing wants /Weather, so nothing changes and nothing fails
    assert_eq!(
        after(&mut it, "<< /Name /Weather /Value 3 >>"),
        "the gauge took /Build 50%"
    );
}

#[test]
fn a_paused_process_keeps_its_place() {
    let mut it = loaded("DeskFrameAt", "desk.ps", 720, 450);
    // the Ball window is the desk's second kid; its first kid is the bouncer
    let ball_x = "{ kids 1 get } desk send { kids 0 get } exch send { bx } exch send =";
    let x0 = number(&mut it, ball_x);
    say(&mut it, "10 { /tick desk send } repeat");
    let x1 = number(&mut it, ball_x);
    assert!(x1 > x0, "the ball did not move: {x0} to {x1}");
    after(&mut it, "<< /Name /Down /X 97 /Y 195 >>");
    let x2 = number(&mut it, ball_x);
    say(&mut it, "10 { /tick desk send } repeat");
    assert_eq!(number(&mut it, ball_x), x2, "a paused ball moved");
}

// --- the explainer films (#1817) ------------------------------------------------

/// The two cuts: file, seconds declared to psanim, scenes.
const CUTS: [(&str, u32, usize); 2] = [("news_explainer.ps", 115, 10), ("news_product.ps", 58, 5)];

/// A cut after `ticks` ticks of 1/30 s, painted: psanim's frame `ticks`.
fn film(file: &str, ticks: u32, w: u32, h: u32, before: &str) -> Interp {
    let mut it = Interp::with_page(w, h).expect("test page");
    it.capture_stdout();
    it.run_str(&format!(
        "{before} /NewsFrameAt {ticks} def (examples/oop_psanim/{file}) run"
    ))
    .unwrap_or_else(|e| panic!("{file} at {ticks}: {}", it.error_report(&e)));
    assert_eq!(it.dict_stack_len(), 3, "{file}: a dictionary was left open");
    assert!(
        it.operand_stack().is_empty(),
        "{file}: operands left behind"
    );
    it
}

#[test]
fn both_films_paint_their_strip_and_the_scenes_file_alone_draws_nothing() {
    for (file, _, _) in CUTS {
        let mut it = Interp::with_page(1330, 400).expect("test page");
        it.run_str(&format!("(examples/oop_psanim/{file}) run"))
            .unwrap_or_else(|e| panic!("{file}: {}", it.error_report(&e)));
        assert_eq!(it.dict_stack_len(), 3, "{file}: a dictionary was left open");
        assert!(
            it.operand_stack().is_empty(),
            "{file}: operands left behind"
        );
        let page = it.gfx().pixmap.data();
        let lit = (0..page.len() / 4).filter(|p| page[p * 4] < 128).count();
        assert!(
            lit > 100_000,
            "{file}: the strip is nearly empty ({lit} dark pixels)"
        );
    }
    let mut it = Interp::with_page(64, 64).expect("test page");
    let blank = it.gfx().pixmap.data().to_vec();
    it.run_str("(examples/oop_psanim/news_scenes.ps) run")
        .unwrap_or_else(|e| panic!("news_scenes.ps: {}", it.error_report(&e)));
    assert_eq!(it.dict_stack_len(), 3);
    assert!(it.operand_stack().is_empty());
    assert_eq!(it.gfx().pixmap.data(), &blank[..], "the scenes file drew");
}

/// One scene as the film holds it: when it starts, how long it runs, and
/// its captions as (seconds into the scene, words).
struct Scene {
    t0: f64,
    dur: f64,
    says: Vec<(f64, usize)>,
}

fn scenes(it: &mut Interp) -> Vec<Scene> {
    // one line for a scene (`scene t0 dur`), then one for each caption (`says start words...`)
    let text = say(
        it,
        "{ scenes } NewsCut send {
           { t0 dur says } exch send 3 1 roll
           (scene ) print exch 20 string cvs print ( ) print 20 string cvs =
           { aload pop exch (says ) print 20 string cvs print { ( ) print print } forall () = } forall
         } forall",
    );
    let mut out: Vec<Scene> = Vec::new();
    for line in text.lines() {
        let mut parts = line.split_whitespace();
        match parts.next() {
            Some("scene") => {
                let mut n = parts.map(|p| p.parse::<f64>().expect("a number"));
                out.push(Scene {
                    t0: n.next().expect("t0"),
                    dur: n.next().expect("dur"),
                    says: Vec::new(),
                });
            }
            Some("says") => {
                let start = parts.next().expect("start").parse().expect("a number");
                out.last_mut()
                    .expect("a scene first")
                    .says
                    .push((start, parts.count()));
            }
            other => panic!("unexpected line {other:?} in {text}"),
        }
    }
    out
}

#[test]
fn the_scenes_cover_the_running_time_with_no_gap() {
    for (file, seconds, count) in CUTS {
        let mut it = film(file, 0, 1280, 720, "");
        let list = scenes(&mut it);
        assert_eq!(list.len(), count, "{file}");
        let mut at = 0.0;
        for s in &list {
            assert_eq!(
                s.t0, at,
                "{file}: a scene does not start where the last ended"
            );
            at += s.dur;
        }
        assert_eq!(at, f64::from(seconds), "{file}: the scenes' total");
        // what the file tells psanim (/Duration) is what the film itself adds up to
        assert_eq!(
            number(&mut it, "{ total } NewsCut send ="),
            f64::from(seconds)
        );
        let source = std::fs::read_to_string(format!("examples/oop_psanim/{file}")).expect("read");
        assert!(
            source.contains(&format!("/Duration {seconds} ")),
            "{file}: /Duration is not {seconds}"
        );
    }
}

/// The captions are the narration (the films have no sound), so each must
/// stay up long enough to read: three words a second, and a second to find it.
#[test]
fn every_caption_stays_long_enough_to_read() {
    for (file, _, _) in CUTS {
        let mut it = film(file, 0, 1280, 720, "");
        let mut captions = 0;
        for s in scenes(&mut it) {
            for (i, (start, words)) in s.says.iter().enumerate() {
                let end = s.says.get(i + 1).map_or(s.dur, |next| next.0);
                let shown = end - start;
                let needs = *words as f64 / 3.0 + 1.0;
                assert!(
                    shown >= needs,
                    "{file}: a caption of {words} words at {} s is up for {shown} s, needs {needs}",
                    s.t0 + start
                );
                captions += 1;
            }
        }
        assert!(captions >= 5, "{file}: {captions} captions");
    }
}

#[test]
fn the_objects_in_the_film_are_live() {
    // In the 1986 scene (scenes 1, from 5 s) a press is posted at the scene's
    // tick 285 and again at 390. The surface's first kid is the Ball window,
    // whose first kid is the ball.
    let running = "{ scenes 1 get } NewsCut send { surface } exch send { kids 0 get } exch send \
                   { kids 0 get } exch send { running } exch send =";
    let taken = "{ scenes 1 get } NewsCut send { surface } exch send { taken } exch send =";
    let mut it = film("news_explainer.ps", 150 + 285, 1280, 720, "");
    assert_eq!(say(&mut it, running), "true");
    assert_eq!(say(&mut it, taken), "0");
    say(&mut it, "/tick NewsCut send");
    assert_eq!(say(&mut it, running), "false", "the press did not pause");
    assert_eq!(say(&mut it, taken), "1");
    say(&mut it, "105 { /tick NewsCut send } repeat");
    assert_eq!(
        say(&mut it, running),
        "true",
        "the second press did not resume"
    );

    // The spark (scene 5, from 54 s) is stepped only while its scene plays.
    let steps = "{ scenes 5 get } NewsCut send { spark } exch send { steps } exch send =";
    let mut it = film("news_explainer.ps", 54 * 30, 1280, 720, "");
    assert_eq!(say(&mut it, steps), "0");
    say(&mut it, "100 { /tick NewsCut send } repeat");
    assert_eq!(say(&mut it, steps), "100");
    say(&mut it, "400 { /tick NewsCut send } repeat");
    assert_eq!(
        say(&mut it, steps),
        "300",
        "the spark ran on after its scene"
    );

    // In the product cut two /Build messages reach the gauge: it ends near 72%.
    let mut it = film("news_product.ps", 31 * 30, 1280, 720, "");
    let shown = number(
        &mut it,
        "{ scenes 1 get } NewsCut send { surface } exch send { kids 1 get } exch send \
         { kids 0 get } exch send { shown } exch send =",
    );
    assert!((shown - 0.72).abs() < 0.01, "the gauge shows {shown}");
}

#[test]
fn a_film_frame_is_repeatable_and_frames_differ() {
    let frame = |ticks: u32| {
        film("news_explainer.ps", ticks, 1280, 720, "")
            .gfx()
            .pixmap
            .data()
            .to_vec()
    };
    let a = frame(400);
    assert_eq!(a, frame(400), "the same ticks gave different pixels");
    assert_ne!(a, frame(401), "one more tick changed nothing");
}

/// Frames psanim rendered (`psanim frame --read-root . --scale 0.5 --frame K`,
/// psanim 0.2.0 at 835c063 on pscat 0.8.0), against the same tick on this
/// pscat. When they were made the two were identical, pixel for pixel, at
/// this size and at 1280 by 720. The test allows a little: the references
/// come from an older rasteriser, and a later change to anti-aliasing here
/// must not fail it, while a scene that moved or lost its type must. Every
/// frame is taken while something moves, and the frame one tick later must
/// fail the same bound: that is what shows tick k is psanim's frame k.
#[test]
fn frames_match_the_ones_psanim_rendered() {
    for (file, ticks) in [
        ("news_explainer", 436),
        ("news_explainer", 1700),
        ("news_explainer", 3000),
        ("news_product", 500),
        ("news_product", 700),
    ] {
        let path = format!("tests/data/oop_psanim/{file}_{ticks}.png");
        let want = tiny_skia::Pixmap::load_png(&path).unwrap_or_else(|e| panic!("{path}: {e}"));
        let want = want.data();
        let pixels = want.len() / 4;
        let far = |ticks: u32| {
            let it = film(&format!("{file}.ps"), ticks, 640, 360, "0.5 0.5 scale");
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
