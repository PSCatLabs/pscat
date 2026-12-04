//! Paint recording (#1738): `Interp::begin_paint_recording`,
//! `end_paint_recording` and `replay_paint`. A replay under the clip in
//! force must give exactly the pixels of running the recorded procedure
//! again under that clip, and a recording that cannot promise that must be
//! refused.
//!
//! Every pixel test draws the same frames on two interpreters: one records
//! the procedure on the first frame and replays it on the later ones, the
//! other runs the procedure every time. The canvases are compared byte for
//! byte after every frame. The canvas is never cleared between frames, as in
//! psanim's persistent films, so a replay that rounded one level differently
//! would also change what every later frame blends with. The clips are
//! anti-aliased where it matters (a fractional rect, circles, a stroked
//! path). Why the order of the procedure's clips is kept is shown in
//! `src/gfx/paint_record.rs`'s unit tests.

mod common;

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use pscat::host::{PaintRecordError, PaintRecording};
use pscat::{Interp, Limits, PsError};

fn run(i: &mut Interp, src: &str) {
    if let Err(e) = i.run_str(src) {
        panic!("{src}: {e}");
    }
}

fn interp(w: u32, h: u32, setup: &str) -> Interp {
    let mut i = Interp::with_page(w, h).expect("valid page size");
    run(&mut i, setup);
    i
}

/// Record `proc_` under `record_clip` on one interpreter and run it on the
/// other, then for each clip in `replay_clips` replay it on the first and run
/// it again on the second, comparing the canvases after every frame.
/// Returns the recording.
fn compare(
    (w, h): (u32, u32),
    setup: &str,
    proc_: &str,
    record_clip: &str,
    replay_clips: &[&str],
) -> PaintRecording {
    let mut rec_i = interp(w, h, setup);
    let mut run_i = interp(w, h, setup);
    run(&mut rec_i, &format!("gsave {record_clip} newpath"));
    rec_i.begin_paint_recording().expect("begin");
    run(&mut rec_i, proc_);
    let rec = rec_i.end_paint_recording().expect("a recordable procedure");
    run(&mut rec_i, "grestore");
    run(
        &mut run_i,
        &format!("gsave {record_clip} newpath {proc_} grestore"),
    );
    assert!(
        rec_i.canvas_premultiplied_rgba8() == run_i.canvas_premultiplied_rgba8(),
        "recording changed the frame it recorded"
    );
    for (k, clip) in replay_clips.iter().enumerate() {
        run(&mut rec_i, &format!("gsave {clip} newpath"));
        rec_i.replay_paint(&rec).expect("replay");
        run(&mut rec_i, "grestore");
        run(
            &mut run_i,
            &format!("gsave {clip} newpath {proc_} grestore"),
        );
        let (a, b) = (
            rec_i.canvas_premultiplied_rgba8(),
            run_i.canvas_premultiplied_rgba8(),
        );
        let diff = a.iter().zip(b).filter(|(x, y)| x != y).count();
        assert_eq!(diff, 0, "frame {k} (clip `{clip}`): {diff} bytes differ");
    }
    rec
}

const CHALK_SETUP: &str = "(lib/artkit.ps) run (lib/paintkit.ps) run (lib/drykit.ps) run \
    (lib/handscript.ps) run (lib/strokeglyphs.ps) run (lib/drychalk.ps) run \
    0 0 360 240 << /Surface /greenboard >> dcboard /white dcchalkcolor";
const CHALK_STROKE: &str = "newpath 60 80 moveto 110 190 210 30 300 150 curveto \
    << /Width 2.6 /Hand 0.6 /Seed 7 >> dcchalk";

/// Unclipped, then narrower: psanim's slice reveals (whole-pixel and
/// fractional rects), a circle and a stroked-path reveal (anti-aliased).
const REVEALS: &[&str] = &[
    "",
    "150 0 60 240 rectclip",
    "150.3 0 60.45 240 rectclip",
    "180 120 70 0 360 arc clip",
    "60 80 moveto 110 190 210 30 300 150 curveto \
     currentlinewidth 9 setlinewidth strokepath clip setlinewidth",
];

#[test]
fn a_chalk_stroke_replays_as_it_runs_under_the_same_and_narrower_clips() {
    let rec = compare((360, 240), CHALK_SETUP, CHALK_STROKE, "", REVEALS);
    // dkcatch's clips and the chalk's fills: a real catch, not a no-op.
    assert!(rec.mark_count() >= 10, "{rec:?}");
}

#[test]
fn a_chalk_stroke_recorded_under_a_reveal_clip_replays_under_others() {
    compare(
        (360, 240),
        CHALK_SETUP,
        CHALK_STROKE,
        "100 0 80.5 240 rectclip",
        &[
            "100 0 80.5 240 rectclip",
            "120.5 0 40 240 rectclip",
            "150 120 40 0 360 arc clip",
            "",
        ],
    );
}

const WASH_SETUP: &str = "(lib/artkit.ps) run (lib/paintkit.ps) run \
    0.97 0.95 0.9 setrgbcolor clippath fill 0.25 0.4 0.7 setrgbcolor";
const WASH: &str = "gsave newpath 40 40 moveto 320 50 lineto 300 200 lineto \
    50 190 lineto closepath << /Seed 3 >> pkwash grestore";

#[test]
fn a_paintkit_wash_replays_as_it_runs() {
    // pkwash paints translucent and multiplied layers: the 16-bit shadow
    // carries them from frame to frame.
    compare(
        (360, 240),
        WASH_SETUP,
        WASH,
        "",
        &[
            "",
            "0 0 180.5 240 rectclip",
            "180 120 90 0 360 arc clip",
            "",
        ],
    );
}

/// A procedure that reveals through clips of its own: nested, even-odd, a
/// `clipsave`/`cliprestore` pair, a gstate taken and put back inside it,
/// translucent and multiplied marks, a dashed stroke and a `rectstroke`.
const REVEAL_PROC: &str = "gsave \
    newpath 180 120 95 0 360 arc 180 120 40 0 360 arc eoclip \
    clipsave newpath 60 30 240 180 rectclip \
    0.8 0.2 0.1 setrgbcolor 0.6 setalpha 0 0 360 240 rectfill \
    cliprestore /inner gstate def \
    newpath 70 30 moveto 300 210 lineto 0.1 0.1 0.9 setrgbcolor 1 setalpha \
    7 setlinewidth [12 5] 3 setdash stroke \
    gsave 120 60 100 100 rectclip /Multiply setblendmode 0.9 0.8 0.2 setrgbcolor \
    newpath 170 110 60 0 360 arc fill grestore \
    inner setgstate [] 0 setdash 0 0.5 0 setrgbcolor 2 setlinewidth \
    100 80 160 80 rectstroke \
    grestore";

#[test]
fn a_procedure_with_its_own_clips_replays_as_it_runs() {
    let setup = "0.9 0.92 0.95 setrgbcolor clippath fill";
    compare((360, 240), setup, REVEAL_PROC, "", REVEALS);
    compare(
        (360, 240),
        setup,
        REVEAL_PROC,
        "180 120 100 0 360 arc clip",
        &["180 120 100 0 360 arc clip", "100.5 0 90.25 240 rectclip"],
    );
}

/// What `end_paint_recording` says after `proc_` ran with the recording
/// open (`before` runs first, outside it). A refused procedure must still
/// have painted exactly what it paints with no recording.
fn refusal(before: &str, proc_: &str) -> Result<PaintRecording, PaintRecordError> {
    let setup = "/Helvetica 12 selectfont 0.9 setgray clippath fill 0 setgray";
    let mut i = interp(120, 80, setup);
    let mut plain = interp(120, 80, setup);
    run(&mut i, before);
    run(&mut plain, before);
    let _ = plain.run_str(proc_);
    i.begin_paint_recording().expect("begin");
    let _ = i.run_str(proc_);
    let result = i.end_paint_recording();
    if result.is_err() {
        assert!(
            i.canvas_premultiplied_rgba8() == plain.canvas_premultiplied_rgba8(),
            "a refused recording painted differently: {proc_}"
        );
    }
    result
}

#[test]
fn what_a_replay_cannot_reproduce_is_refused_with_a_reason() {
    let cases: &[(&str, &str, &str)] = &[
        (
            "",
            "gsave 10 10 moveto (Hi) show grestore",
            "other than a fill",
        ),
        (
            "",
            "gsave 20 20 scale 2 2 8 [2 0 0 2 0 0] <00ff80c0> image grestore",
            "other than a fill",
        ),
        (
            "",
            "gsave << /ShadingType 2 /ColorSpace /DeviceRGB /Coords [0 0 100 0] \
             /Function << /FunctionType 2 /Domain [0 1] /C0 [1 0 0] /C1 [0 0 1] /N 1 >> >> \
             shfill grestore",
            "other than a fill",
        ),
        ("", "gsave initclip 0 0 10 10 rectfill grestore", "initclip"),
        (
            "",
            "gsave clippath pathbbox pop pop pop pop grestore",
            "clippath",
        ),
        (
            "/g gstate def",
            "gsave g setgstate 0 0 10 10 rectfill grestore",
            "from before the recording",
        ),
        (
            "gsave",
            "grestore 0 0 10 10 rectfill gsave",
            "from before the recording",
        ),
        (
            "clipsave 0 0 50 50 rectclip",
            "cliprestore 0 0 10 10 rectfill",
            "restored a clip saved before",
        ),
        ("/g gstate def", "g .sameclip pop", "compared the clip"),
        ("", "showpage", "showpage"),
        ("", "erasepage", "erasepage"),
        (
            "",
            "<< >> begingroup 0 0 10 10 rectfill endgroup",
            "transparency group",
        ),
        (
            "",
            "gsave << /PatternType 1 /PaintType 1 /TilingType 1 /BBox [0 0 4 4] \
             /XStep 4 /YStep 4 /PaintProc { pop 0 0 2 2 rectfill } >> matrix makepattern \
             setpattern 0 0 40 40 rectfill grestore",
            "PaintProc",
        ),
        (
            "",
            "gsave newpath 0 0 10 10 rectclip newpath 0 0 5 5 rectfill \
             0 0 moveto 9 0 lineto 9 9 lineto closepath /a hitregion grestore",
            "hit region",
        ),
        ("", "<< /PageSize [100 100] >> setpagedevice", "page device"),
        (
            "",
            "1 0 0 setrgbcolor 0 0 10 10 rectfill",
            "left the graphics state",
        ),
        ("", "gsave", "left the graphics state"),
        // A state from before the recording, put back with nothing painted.
        ("gsave", "grestore gsave", "from before the recording"),
        ("", "0 0 5 5 rectclip", "left the graphics state"),
        ("", "/Times-Roman 9 selectfont", "left the graphics state"),
        // A clipsave entry left behind: a later cliprestore would differ.
        (
            "",
            "clipsave gsave 0 0 10 10 rectfill grestore",
            "left the graphics state",
        ),
        // A Type 3 glyph paints with fills of its own: still text.
        (
            "",
            "gsave 8 dict begin /FontType 3 def /FontMatrix [0.01 0 0 0.01 0 0] def \
             /FontBBox [0 0 100 100] def /Encoding 256 array def \
             0 1 255 { Encoding exch /.notdef put } for Encoding 65 /box put \
             /BuildChar { pop 100 0 0 0 100 100 setcachedevice 0 0 100 100 rectfill } def \
             currentdict end /Boxy exch definefont 20 scalefont setfont \
             10 10 moveto (A) show grestore",
            "other than a fill",
        ),
        // A clip saved before the recording, brought back by a cliprestore
        // one level down (through a gstate the recording made): not one of
        // the procedure's own clips, though no clip was in force at begin.
        (
            "0 0 50 50 rectclip clipsave initclip",
            "/h gstate def gsave h setgstate cliprestore 0 0 99 99 rectfill grestore",
            "not the recording's clip",
        ),
    ];
    for (before, proc_, why) in cases {
        match refusal(before, proc_) {
            Err(PaintRecordError::Unrecordable(reason)) => {
                assert!(reason.contains(why), "{proc_}: {reason:?}, wanted {why:?}")
            }
            other => panic!("{proc_}: {other:?}, wanted a refusal ({why})"),
        }
    }
}

#[test]
fn what_stays_inside_the_recording_is_accepted() {
    let cases: &[(&str, usize)] = &[
        // A gstate made inside the recording, compared with and put back.
        (
            "gsave /h gstate def 0 0 50 50 rectclip h .sameclip pop h setgstate \
             0 0 20 20 rectfill grestore",
            1,
        ),
        // clipsave and cliprestore of its own clips.
        (
            "gsave clipsave 0 0 50 50 rectclip 0 0 90 90 rectfill cliprestore \
             0 0 9 9 rectfill grestore",
            2,
        ),
        // Marks under the null device paint nothing and are not kept.
        ("gsave nulldevice 0 0 10 10 rectfill grestore", 0),
        // A save and restore of its own.
        ("save gsave 0 0 10 10 rectfill grestore restore", 1),
        // The null pattern marks nothing.
        (
            "gsave /Pattern setcolorspace 0 0 10 10 rectfill grestore",
            0,
        ),
    ];
    for (proc_, marks) in cases {
        match refusal("", proc_) {
            Ok(rec) => assert_eq!(rec.mark_count(), *marks, "{proc_}"),
            Err(e) => panic!("{proc_}: {e}"),
        }
    }
}

/// Record a fill, run `change`, then replay it.
fn replay_after(change: &str) -> Result<(), PaintRecordError> {
    let mut i = interp(120, 80, "");
    i.begin_paint_recording().expect("begin");
    run(&mut i, "gsave 0 0 50 50 rectfill grestore");
    let rec = i.end_paint_recording().expect("recordable");
    run(&mut i, change);
    let before = i.canvas_premultiplied_rgba8().to_vec();
    let result = i.replay_paint(&rec);
    if result.is_err() {
        assert!(
            before == i.canvas_premultiplied_rgba8(),
            "a refused replay painted"
        );
    }
    result
}

#[test]
fn a_replay_needs_the_state_it_was_recorded_under_except_the_clip() {
    let cases: &[(&str, &str)] = &[
        ("10 0 translate", "the CTM"),
        ("1 0 0 setrgbcolor", "the colour"),
        ("0.5 setalpha", "the alpha"),
        ("/Multiply setblendmode", "the blend mode"),
        ("3 setlinewidth", "the line width"),
        ("[2 2] 0 setdash", "the dash"),
        ("{ 1 exch sub } settransfer", "the transfer function"),
        ("newpath 5 5 moveto", "the current path"),
        // The CMYK model (#1717): an embedded page's size is the host's.
        ("<< /UseFastColor false >> setpagedevice", "the page device"),
        ("/DeviceRGB setcolorspace", "the colour space"),
    ];
    for (change, what) in cases {
        match replay_after(change) {
            Err(PaintRecordError::Mismatch(m)) => assert_eq!(m, *what, "{change}"),
            other => panic!("{change}: {other:?}, wanted a mismatch in {what}"),
        }
    }
    // The clip may differ, and state a fill does not paint with may too.
    for change in [
        "0 0 20 20 rectclip",
        "{ pop 0 } setblackgeneration",
        "60 45 { pop } setscreen",
    ] {
        assert_eq!(replay_after(change), Ok(()), "{change}");
    }
    // Under the null device nothing is painted, as the procedure would paint
    // nothing: not an error.
    assert_eq!(replay_after("nulldevice"), Ok(()));
}

#[test]
fn begin_and_end_must_pair() {
    let mut i = interp(40, 40, "");
    assert_eq!(
        i.end_paint_recording().unwrap_err(),
        PaintRecordError::NotRecording
    );
    i.begin_paint_recording().expect("begin");
    assert_eq!(
        i.begin_paint_recording(),
        Err(PaintRecordError::AlreadyRecording)
    );
    i.end_paint_recording().expect("an empty recording");
    // Ended, whatever the result: a refused one closes too.
    i.begin_paint_recording().expect("begin");
    run(&mut i, "showpage");
    assert!(i.end_paint_recording().is_err());
    assert_eq!(
        i.end_paint_recording().unwrap_err(),
        PaintRecordError::NotRecording
    );
    // Raster only.
    let mut svg = interp(40, 40, "");
    svg.enable_svg();
    assert!(matches!(
        svg.begin_paint_recording(),
        Err(PaintRecordError::Unrecordable(_))
    ));
    // A host operator's error is rangecheck, a limit is itself.
    assert_eq!(
        PsError::from(PaintRecordError::NotRecording),
        PsError::Rangecheck
    );
    assert_eq!(
        PsError::from(PaintRecordError::Limit(PsError::Interrupted)),
        PsError::Interrupted
    );
}

#[test]
fn a_replay_inside_a_recording_refuses_the_recording() {
    let mut i = interp(40, 40, "");
    i.begin_paint_recording().expect("begin");
    run(&mut i, "gsave 0 0 9 9 rectfill grestore");
    let rec = i.end_paint_recording().expect("recordable");
    i.begin_paint_recording().expect("begin");
    i.replay_paint(&rec).expect("the replay still paints");
    assert!(matches!(
        i.end_paint_recording(),
        Err(PaintRecordError::Unrecordable(r)) if r.contains("replayed inside")
    ));
}

/// An interpreter with `beginrec`, `endrec` and `replayrec` operators over
/// one kept recording, as a host wires them.
fn with_operators(w: u32, h: u32) -> Interp {
    let mut i = Interp::with_page(w, h).expect("valid page size");
    let kept: Rc<RefCell<Option<PaintRecording>>> = Rc::default();
    i.register_operator("beginrec", |i| Ok(i.begin_paint_recording()?))
        .expect("register");
    let k = kept.clone();
    i.register_operator("endrec", move |i| {
        *k.borrow_mut() = Some(i.end_paint_recording()?);
        Ok(())
    })
    .expect("register");
    i.register_operator("replayrec", move |i| {
        let rec = kept.borrow().clone().ok_or(PsError::Rangecheck)?;
        Ok(i.replay_paint(&rec)?)
    })
    .expect("register");
    i
}

#[test]
fn a_replay_is_charged_a_step_a_mark_and_its_rasterising_work() {
    let marks = "beginrec gsave 0 1 199 { 3 mul 0 2 2 rectfill } for grestore endrec";
    let mut few = with_operators(1200, 1200);
    run(&mut few, marks);
    few.set_limits(Limits::none().with_max_steps(1 << 40))
        .expect("limits");
    // Each run counts its own steps.
    run(&mut few, "replayrec");
    let per_mark = few.steps_used();
    // 200 marks, a step each (and the operator's own step).
    assert!(per_mark >= 200, "charged {per_mark} steps");
    // A large fill's rasteriser work is charged on top, as `fill` charges
    // it: a step per 1024 units.
    let mut big = with_operators(1200, 1200);
    run(
        &mut big,
        // 3000 slivers the page's height: millions of units of edge work.
        "beginrec gsave newpath 0 1 2999 { 0.4 mul 0 moveto 0 1200 rlineto 0.2 0 rlineto \
         0 -1200 rlineto closepath } for fill grestore endrec",
    );
    big.set_limits(Limits::none().with_max_steps(1 << 40))
        .expect("limits");
    run(&mut big, "replayrec");
    let charged = big.steps_used();
    assert!(charged > 20, "charged {charged} steps for one large fill");
    // A step limit stops a replay part-way, like the program it replaces.
    let mut capped = with_operators(1200, 1200);
    run(&mut capped, marks);
    capped
        .set_limits(Limits::none().with_max_steps(150))
        .expect("limits");
    assert_eq!(capped.run_str("replayrec"), Err(PsError::StepsExceeded));
    assert!(capped.steps_used() > 0);
}

#[test]
fn an_interrupt_stops_a_replay() {
    let mut i = with_operators(60, 60);
    run(&mut i, "beginrec gsave 0 0 9 9 rectfill grestore endrec");
    let before = i.canvas_premultiplied_rgba8().to_vec();
    i.set_interrupt(Some(Arc::new(AtomicBool::new(true))));
    assert_eq!(i.run_str("replayrec"), Err(PsError::Interrupted));
    assert!(before == i.canvas_premultiplied_rgba8());
}

#[test]
fn a_recording_outlives_restore_and_pages() {
    let mut i = with_operators(60, 60);
    run(
        &mut i,
        "/s save def beginrec gsave 0.2 setgray 5 5 20 20 rectfill grestore endrec s restore",
    );
    run(&mut i, "showpage replayrec");
    let plain = interp(
        60,
        60,
        "gsave 0.2 setgray 5 5 20 20 rectfill grestore showpage \
         gsave 0.2 setgray 5 5 20 20 rectfill grestore",
    );
    assert!(i.canvas_premultiplied_rgba8() == plain.canvas_premultiplied_rgba8());
    assert_eq!(i.page_count(), plain.page_count());
}

/// The speed-up the feature is for: replaying a chalk stroke against drawing
/// it again under the same reveal clip. Both sides are timed in this run
/// (CPU time, best of 5); notes/1738 has the figures, and the bound is 5x so
/// a loaded machine cannot fail it. `PSCAT_TEST_BUDGET_SCALE=0.001` scales
/// the bound and must make it fail.
#[test]
fn replaying_a_chalk_stroke_is_much_cheaper_than_drawing_it() {
    let setup = "(lib/artkit.ps) run (lib/paintkit.ps) run (lib/drykit.ps) run \
        (lib/handscript.ps) run (lib/strokeglyphs.ps) run (lib/drychalk.ps) run \
        0 0 720 480 << /Surface /greenboard >> dcboard /white dcchalkcolor";
    let stroke = "newpath 120 160 moveto 220 380 420 60 600 300 curveto \
        << /Width 2.6 /Hand 0.6 /Seed 7 >> dcchalk";
    let reveal = "300 0 120.5 480 rectclip newpath";
    let mut i = interp(720, 480, setup);
    run(&mut i, &format!("gsave {reveal}"));
    i.begin_paint_recording().expect("begin");
    run(&mut i, stroke);
    let rec = i.end_paint_recording().expect("recordable");
    run(&mut i, "grestore");
    let mut drawn = std::time::Duration::MAX;
    let mut replayed = std::time::Duration::MAX;
    for _ in 0..5 {
        let (_, t) =
            common::cpu_time_of(|| run(&mut i, &format!("gsave {reveal} {stroke} grestore")));
        drawn = drawn.min(t);
        run(&mut i, &format!("gsave {reveal}"));
        let (r, t) = common::cpu_time_of(|| i.replay_paint(&rec));
        r.expect("replay");
        run(&mut i, "grestore");
        replayed = replayed.min(t);
    }
    eprintln!(
        "chalk stroke: drawn {drawn:?}, replayed {replayed:?} ({:.0}x), {} marks, {} bytes",
        drawn.as_secs_f64() / replayed.as_secs_f64().max(1e-9),
        rec.mark_count(),
        rec.bytes()
    );
    assert!(
        replayed <= common::scale_budget(drawn / 5),
        "replay {replayed:?} is not 5x cheaper than drawing {drawn:?}"
    );
}

#[test]
fn the_font_must_match_only_if_the_procedure_read_it() {
    // Without reading the font, any font will do: a frame that selects one
    // (a new font dictionary every time) still replays.
    assert_eq!(replay_after("/Helvetica 10 selectfont"), Ok(()));
    // A procedure that draws a glyph outline reads it.
    let mut i = interp(120, 80, "/Helvetica 30 selectfont");
    i.begin_paint_recording().expect("begin");
    run(
        &mut i,
        "gsave newpath 10 10 moveto (A) true charpath fill grestore",
    );
    let rec = i.end_paint_recording().expect("recordable");
    assert_eq!(i.replay_paint(&rec), Ok(()));
    run(&mut i, "/Helvetica 30 selectfont");
    assert_eq!(
        i.replay_paint(&rec),
        Err(PaintRecordError::Mismatch("the current font"))
    );
}

#[test]
fn a_recorded_mark_is_charged_a_step_for_each_clip_link_it_walks() {
    // 300 nested clips, then 20 fills under all of them.
    let proc_ = "gsave 0 1 299 { pop 0 0 100 100 rectclip } for \
                 20 { 0 0 9 9 rectfill } repeat grestore";
    let steps = |record: bool| {
        let mut i = Interp::with_page(120, 120).expect("page");
        i.set_limits(Limits::none().with_max_steps(1 << 40))
            .expect("limits");
        if record {
            i.begin_paint_recording().expect("begin");
        }
        run(&mut i, proc_);
        if record {
            assert_eq!(
                i.end_paint_recording().expect("recordable").mark_count(),
                20
            );
        }
        i.steps_used()
    };
    let (plain, recorded) = (steps(false), steps(true));
    assert!(
        recorded >= plain + 20 * 300,
        "recorded {recorded} steps, plain {plain}"
    );
}

#[test]
fn a_replay_needs_the_same_colour_space_only_if_the_procedure_read_it() {
    let red = "[/Indexed /DeviceRGB 1 <000000ff0000>] setcolorspace";
    let green = "[/Indexed /DeviceRGB 1 <00000000ff00>] setcolorspace";
    // `setcolor` takes its index in the inherited palette.
    let mut i = interp(60, 60, red);
    i.begin_paint_recording().expect("begin");
    run(&mut i, "gsave 1 setcolor 0 0 30 30 rectfill grestore");
    let rec = i.end_paint_recording().expect("recordable");
    run(&mut i, green);
    assert_eq!(
        i.replay_paint(&rec),
        Err(PaintRecordError::Mismatch("the colour space"))
    );
    // A procedure that sets its own colour does not care which palette is in
    // force, only that the inherited colour is the same.
    let mut j = interp(60, 60, red);
    j.begin_paint_recording().expect("begin");
    run(
        &mut j,
        "gsave 1 0 0 setrgbcolor 0 0 30 30 rectfill grestore",
    );
    let rec = j.end_paint_recording().expect("recordable");
    run(&mut j, green);
    assert_eq!(j.replay_paint(&rec), Ok(()));
}

#[test]
fn a_replay_needs_the_same_inks_as_the_procedure_saw() {
    // A space over a Separation /None marks nothing, whatever its colour.
    let mut i = interp(60, 60, "[/Indexed /DeviceRGB 0 <000000>] setcolorspace");
    i.begin_paint_recording().expect("begin");
    run(&mut i, "gsave 0 0 30 30 rectfill grestore");
    let rec = i.end_paint_recording().expect("recordable");
    run(
        &mut i,
        "[/Indexed [/Separation /None /DeviceRGB { pop 0 0 0 }] 0 <ff>] setcolorspace",
    );
    assert_eq!(
        i.replay_paint(&rec),
        Err(PaintRecordError::Mismatch("the colour space"))
    );
    // currentcmykcolor goes through black generation.
    let mut j = interp(60, 60, "0.5 0.5 0.5 setrgbcolor");
    j.begin_paint_recording().expect("begin");
    run(
        &mut j,
        "gsave currentcmykcolor setcmykcolor 0 0 30 30 rectfill grestore",
    );
    let rec = j.end_paint_recording().expect("recordable");
    assert_eq!(j.replay_paint(&rec), Ok(()));
    run(&mut j, "{} setblackgeneration");
    assert_eq!(
        j.replay_paint(&rec),
        Err(PaintRecordError::Mismatch(
            "the black generation or undercolor removal"
        ))
    );
}
