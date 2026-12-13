//! examples/oop_frame_widgets.ps (#1785): a picture frame made of widget
//! classes that repaint from a data dictionary. The checks here are about the
//! three things the showcase claims: two data dictionaries give two pages from
//! the same code; the polish notes of the first sketch stay fixed (the degree
//! sign is the font's own, the house roof sits on the wall, the agenda card is
//! filled when little of the day is left); and the widgets answer from data a
//! test writes, which no file of the example holds.
use pscat::Interp;

const W: usize = 1280;
const H: usize = 800;

/// The widget classes and the frame, loaded without a page.
fn loaded() -> Interp {
    let mut it = Interp::with_page(W as u32, H as u32).expect("test page");
    it.capture_stdout();
    it.run_str("/OopFrameLoadOnly true def (examples/oop_frame_widgets.ps) run")
        .unwrap_or_else(|e| panic!("example: {}", it.error_report(&e)));
    assert_eq!(it.dict_stack_len(), 3, "a dictionary was left open");
    assert!(it.operand_stack().is_empty(), "operands were left behind");
    it.run_str(
        "/morning (examples/oop_frame_data/morning.ps) run def
         /evening (examples/oop_frame_data/evening.ps) run def",
    )
    .unwrap_or_else(|e| panic!("data: {}", it.error_report(&e)));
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
    let text = String::from_utf8_lossy(&it.captured_stdout()[before..]).to_string();
    text.trim_end().to_string()
}

fn lines(text: String) -> Vec<String> {
    text.lines().map(str::to_string).collect()
}

/// Refresh the frame with `feed` (a name defined in the interpreter) and paint it.
fn paint(it: &mut Interp, feed: &str) -> Vec<u8> {
    say(
        it,
        &format!("1 setgray 0 0 {W} {H} rectfill {feed} /refresh frame send /paint frame send"),
    );
    it.gfx().pixmap.data().to_vec()
}

#[test]
fn two_data_dictionaries_give_two_pages_from_the_same_code() {
    let mut it = loaded();
    let morning = paint(&mut it, "morning");
    let evening = paint(&mut it, "evening");
    assert_ne!(morning, evening);
    // The data picks the theme: the sun is up at 08:20 and down at 19:45.
    for (feed, dark) in [("morning", "false"), ("evening", "true")] {
        say(&mut it, &format!("{feed} /refresh frame send"));
        assert_eq!(
            say(&mut it, "{ theme } frame send /dark? exch send ="),
            dark,
            "{feed}"
        );
    }
    // The classes hold nothing of the first day: painting the morning again,
    // after the evening, gives the first page pixel for pixel.
    assert_eq!(paint(&mut it, "morning"), morning);
    // A page is a screen, not a blank one: it carries text, which is dark on
    // the day theme and light on the night theme.
    let marks = |page: &[u8], dark: bool| {
        page.chunks(4)
            .filter(|p| {
                let sum = p[0] as u32 + p[1] as u32 + p[2] as u32;
                if dark { sum > 600 } else { sum < 200 }
            })
            .count()
    };
    assert!(marks(&morning, false) > 4000, "morning has no text");
    assert!(marks(&evening, true) > 4000, "evening has no text");
}

#[test]
fn a_dictionary_the_test_writes_repaints_with_no_new_code() {
    let mut it = loaded();
    let morning = paint(&mut it, "morning");
    let evening = paint(&mut it, "evening");
    // Noon, partly cloudy, nothing on the agenda today, one thing tomorrow.
    say(
        &mut it,
        "/noon morning dup length dict copy def
         noon /hour 13 put noon /minute 5 put noon /sky /partly put
         noon /summary (Sun and cloud) put noon /agenda [ ] put
         noon /tomorrow [ [9 0 (Haircut) (Quay Street)] ] put
         noon /status [ [(Lights) (None on) /ok] ] put",
    );
    let page = paint(&mut it, "noon");
    assert_ne!(page, morning);
    assert_ne!(page, evening);
    assert_eq!(
        say(&mut it, "{ theme } frame send /dark? exch send ="),
        "false"
    );
    say(&mut it, "/agenda frame /parts get 3 get def");
    assert_eq!(
        lines(say(&mut it, "/summary agenda send { = } forall")),
        [
            "Later today",
            "Nothing more today.",
            "Tomorrow",
            "09:00 Haircut"
        ]
        .map(str::to_string)
    );
    // Short or odd data does not stop the page: two outlook entries and a sky
    // the example has no icon for.
    say(
        &mut it,
        "/odd noon dup length dict copy def odd /sky /fog put
         odd /outlook [ [14 12 /clear] [15 11 /mist] ] put",
    );
    assert_ne!(paint(&mut it, "odd"), page);
}

#[test]
fn the_agenda_keeps_what_is_ahead_and_fills_the_card() {
    let mut it = loaded();
    // A card of 480 points less the heading leaves 404 for rows.
    let rows = |it: &mut Interp, feed: &str| {
        say(
            it,
            &format!("{feed} /refresh agenda send /summary agenda send {{ = }} forall"),
        )
    };
    say(&mut it, "/agenda frame /parts get 3 get def");
    assert_eq!(
        lines(rows(&mut it, "morning")),
        [
            "Later today",
            "09:00 Stand-up",
            "12:30 Lunch with Mina",
            "15:00 Dentist",
            "18:00 Pick up the cake",
            "20:30 Film night"
        ]
        .map(str::to_string)
    );
    // In the evening only 20:30 is left: tomorrow fills the card.
    assert_eq!(
        lines(rows(&mut it, "evening")),
        [
            "Later today",
            "20:30 Film night",
            "Tomorrow",
            "08:15 School run",
            "10:00 Print proofs",
            "13:00 Dog groomer",
            "15:30 Choir"
        ]
        .map(str::to_string)
    );
    let used: f64 = say(&mut it, "/usedheight agenda send =").parse().unwrap();
    assert!(
        (0.9 * 404.0..=404.0).contains(&used),
        "the evening card is {used} of 404 points full"
    );
    // After the last item: a note, then tomorrow.
    say(
        &mut it,
        "/late evening dup length dict copy def late /hour 22 put late /minute 30 put",
    );
    assert_eq!(
        lines(rows(&mut it, "late"))[..3],
        ["Later today", "Nothing more today.", "Tomorrow"].map(str::to_string)
    );
    // More today than fits: the rows stop with a count of what was left out.
    say(
        &mut it,
        "/busy morning dup length dict copy def
         busy /agenda [ 0 1 8 { pop [ 9 0 (Meeting) () ] } for ] put
         busy /hour 8 put",
    );
    let busy = lines(rows(&mut it, "busy"));
    assert_eq!(busy.last().unwrap(), "4 more today", "{busy:?}");
    assert!(busy.len() <= 8, "{busy:?}");
    let used: f64 = say(&mut it, "/usedheight agenda send =").parse().unwrap();
    assert!(used <= 404.0, "{used}");
}

#[test]
fn the_degree_sign_is_the_fonts_own() {
    let mut it = loaded();
    // /degs appends the Latin-1 degree byte, which the re-encoded font draws
    // as a degree glyph; the first sketch drew a letter "o" instead.
    assert_eq!(say(&mut it, "11 degs length ="), "3");
    assert_eq!(say(&mut it, "11 degs 2 get ="), "176");
    say(&mut it, "/weather frame /parts get 1 get def");
    for feed in ["morning", "evening"] {
        say(&mut it, &format!("{feed} /refresh weather send"));
        let last = say(&mut it, "/tempstring weather send dup length 1 sub get =");
        assert_eq!(last, "176", "{feed}");
    }
    // The glyph exists in the encoded font and is not blank.
    assert_eq!(
        say(
            &mut it,
            "/FrameSans findfont 20 scalefont setfont (\\260) stringwidth pop 0 gt ="
        ),
        "true"
    );
    assert_eq!(
        say(&mut it, "/FrameSans findfont /Encoding get 176 get ="),
        "degree"
    );
}

/// Paint a house of `size` points at (300, 100) on a white page; return it.
fn house(it: &mut Interp, class: &str, size: u32) -> Vec<u8> {
    say(
        it,
        &format!(
            "1 setgray 0 0 {W} {H} rectfill
             gsave 300 100 translate << /sz {size} /theme dayTheme >> /new {class} send
               /draw exch send grestore"
        ),
    );
    it.gfx().pixmap.data().to_vec()
}

/// Is every pixel of the column `x`, from page y `y0` to `y1`, marked (not white)?
fn solid_column(page: &[u8], x: usize, y0: usize, y1: usize) -> Option<usize> {
    (y0..=y1).find(|&y| {
        let row = H - 1 - y;
        let p = &page[(row * W + x) * 4..(row * W + x) * 4 + 4];
        p[0] > 250 && p[1] > 250 && p[2] > 250
    })
}

#[test]
fn the_roof_sits_on_the_wall() {
    let mut it = loaded();
    assert_eq!(
        say(
            &mut it,
            "<< /theme dayTheme >> /new House send dup /roofBase exch send = /wallTop exch send ="
        ),
        "0.34\n0.34"
    );
    // At 0.2 of the house's width from the centre the column is wall up to
    // 0.34 and roof above it: no blank pixel from the ground to the roof's edge
    // at that column (0.49 of the size).
    let size = 200;
    let page = house(&mut it, "House", size);
    let x = 300 + (0.2 * size as f64) as usize;
    let top = 100 + (0.47 * size as f64) as usize;
    assert_eq!(solid_column(&page, x, 102, top), None, "a gap in the house");
    // The negative control: a roof drawn 0.06 above the wall leaves a gap the
    // check can see, so the check above is not vacuous.
    say(
        &mut it,
        "/FloatingHouse House << >> classbegin /roofBase { 0.40 } def classend def",
    );
    let page = house(&mut it, "FloatingHouse", size);
    assert!(
        solid_column(&page, x, 102, top).is_some(),
        "the control shows no gap"
    );
}

#[test]
fn a_new_sky_is_a_new_subclass() {
    // Icons are classes: a sky the example does not know is one subclass and
    // an entry in the kinds table, and Weather is not edited.
    let mut it = loaded();
    say(
        &mut it,
        "/Snow Icon << >> classbegin
           /draw { gsave sz dup scale cloudy 0.8 setgray 0 -0.25 0.04 0 360 arc fill grestore } def
         classend def
         /weather frame /parts get 1 get def
         /flurry morning dup length dict copy def flurry /sky /snow put
         { kinds /snow Snow put } weather send",
    );
    let page = paint(&mut it, "flurry");
    assert_ne!(page, paint(&mut it, "morning"));
}

#[test]
fn the_example_runs_to_showpage_cleanly() {
    let mut it = Interp::with_page(W as u32, H as u32).expect("test page");
    it.capture_stdout();
    it.run_str("(examples/oop_frame_widgets.ps) run")
        .unwrap_or_else(|e| panic!("example: {}", it.error_report(&e)));
    assert_eq!(it.gfx().pages().len(), 2, "one page for each data file");
    assert_eq!(it.dict_stack_len(), 3);
    assert!(it.operand_stack().is_empty());
    assert!(
        it.captured_stdout().is_empty(),
        "the example printed something"
    );
}
