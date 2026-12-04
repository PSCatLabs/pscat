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
//! would also change what the next frame blends with.

mod common;

use pscat::Interp;
use pscat::host::{PaintRecordError, PaintRecording};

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
        "recording changed the recorded frame"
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

#[test]
fn chalk_stroke_replays_byte_identically_under_narrower_clips() {
    let rec = compare(
        (360, 240),
        CHALK_SETUP,
        CHALK_STROKE,
        "",
        &[
            // The same clip (none), then psanim's slice reveals: whole-pixel
            // and fractional rects, a circle (anti-aliased edge) and a
            // stroked-path clip.
            "",
            "150 0 60 240 rectclip",
            "150.3 0 60.45 240 rectclip",
            "newpath 180 120 70 0 360 arc clip",
            "newpath 60 80 moveto 110 190 210 30 300 150 curveto \
             currentlinewidth 6 setlinewidth strokepath clip setlinewidth",
        ],
    );
    assert!(rec.mark_count() > 0);
}

#[test]
fn chalk_stroke_recorded_under_a_reveal_clip_replays_under_others() {
    compare(
        (360, 240),
        CHALK_SETUP,
        CHALK_STROKE,
        "100 0 80 240 rectclip",
        &[
            "100 0 80 240 rectclip",
            "120.5 0 40 240 rectclip",
            "newpath 150 120 40 0 360 arc clip",
        ],
    );
}

const WASH_SETUP: &str = "(lib/artkit.ps) run (lib/paintkit.ps) run \
    0.97 0.95 0.9 setrgbcolor clippath fill 0.25 0.4 0.7 setrgbcolor";
const WASH: &str = "gsave newpath 40 40 moveto 320 50 lineto 300 200 lineto 50 190 lineto closepath \
    << /Seed 3 >> pkwash grestore";

#[test]
fn paintkit_wash_replays_byte_identically() {
    compare(
        (360, 240),
        WASH_SETUP,
        WASH,
        "",
        &[
            "",
            "0 0 180.5 240 rectclip",
            "newpath 180 120 90 0 360 arc clip",
        ],
    );
}

#[test]
fn print_refusals() {
    // Experiment: which reason, if any.
    let mut i = interp(360, 240, CHALK_SETUP);
    i.begin_paint_recording().unwrap();
    run(&mut i, CHALK_STROKE);
    match i.end_paint_recording() {
        Ok(r) => eprintln!("chalk ok: {r:?}"),
        Err(e) => eprintln!("chalk: {e}"),
    }
    let _ = PaintRecordError::NotRecording;
}

#[test]
fn bench_print() {
    let setup = "(lib/artkit.ps) run (lib/paintkit.ps) run (lib/drykit.ps) run \
    (lib/handscript.ps) run (lib/strokeglyphs.ps) run (lib/drychalk.ps) run \
    0 0 720 480 << /Surface /greenboard >> dcboard /white dcchalkcolor";
    let stroke = "newpath 120 160 moveto 220 380 420 60 600 300 curveto << /Width 2.6 /Hand 0.6 /Seed 7 >> dcchalk";
    let mut i = interp(720, 480, setup);
    run(&mut i, "gsave 300 0 120 480 rectclip newpath");
    i.begin_paint_recording().unwrap();
    let (_, t_rec) = common::cpu_time_of(|| run(&mut i, stroke));
    let rec = i.end_paint_recording().unwrap();
    run(&mut i, "grestore");
    let mut best_run = std::time::Duration::MAX;
    let mut best_rep = std::time::Duration::MAX;
    for _ in 0..5 {
        let (_, t) = common::cpu_time_of(|| {
            run(
                &mut i,
                &format!("gsave 300 0 120 480 rectclip newpath {stroke} grestore"),
            )
        });
        best_run = best_run.min(t);
        run(&mut i, "gsave 300 0 120 480 rectclip newpath");
        let (_, t) = common::cpu_time_of(|| i.replay_paint(&rec).unwrap());
        run(&mut i, "grestore");
        best_rep = best_rep.min(t);
    }
    eprintln!(
        "record {t_rec:?} run {best_run:?} replay {best_rep:?} ratio {:.1} marks {} bytes {}",
        best_run.as_secs_f64() / best_rep.as_secs_f64(),
        rec.mark_count(),
        rec.bytes()
    );
}

#[test]
#[ignore]
fn loop_replay() {
    let setup = "(lib/artkit.ps) run (lib/paintkit.ps) run (lib/drykit.ps) run \
    (lib/handscript.ps) run (lib/strokeglyphs.ps) run (lib/drychalk.ps) run \
    0 0 720 480 << /Surface /greenboard >> dcboard /white dcchalkcolor";
    let stroke = "newpath 120 160 moveto 220 380 420 60 600 300 curveto << /Width 2.6 /Hand 0.6 /Seed 7 >> dcchalk";
    let mut i = interp(720, 480, setup);
    run(&mut i, "gsave 300 0 120 480 rectclip newpath");
    i.begin_paint_recording().unwrap();
    run(&mut i, stroke);
    let rec = i.end_paint_recording().unwrap();
    for _ in 0..600 {
        i.replay_paint(&rec).unwrap();
    }
    run(&mut i, "grestore");
}
