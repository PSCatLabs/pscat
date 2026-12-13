//! examples/oop_psanim/ (#1811): two sketches on lib/oop.ps that run as a film
//! strip on pscat and as a stateful clip in psanim. CI has no psanim, so these
//! checks cover the pscat side and the claims the design note
//! (docs/design/news-on-pscat.md) makes about the sketches: objects keep their
//! state from tick to tick, a run is repeatable, a pointer event goes to the
//! top canvas under the point and honours the canvas's shape, and an event
//! with no place goes to the canvases that want its name.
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
        &format!("{event} /post desk send /tick desk send {{ note }} desk send ="),
    )
}

#[test]
fn the_script_plays_out_as_written() {
    let mut it = loaded("DeskFrameAt", "desk.ps", 720, 450);
    let mut heard = Vec::new();
    for tick in 1..=150 {
        let note = say(&mut it, "DeskTick { note } desk send =");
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
            (46, "the gauge took /Build 72%"),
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
