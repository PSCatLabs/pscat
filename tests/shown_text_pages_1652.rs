//! Shown text, the follow-ups of #1563 (#1652): the clip, an angle, an exact
//! ink box, the text of each page and the JSON the CLI, the C interface and
//! the wasm module share.

mod common;

use pscat::Interp;
use pscat::host::ShownText;

fn recording(w: u32, h: u32) -> Interp {
    let mut it = Interp::with_page(w, h).expect("valid page size");
    it.set_text_recording(true);
    it
}

fn texts(list: &[ShownText]) -> Vec<&str> {
    list.iter().map(|t| t.text.as_str()).collect()
}

fn live(it: &Interp) -> Vec<ShownText> {
    it.shown_text().expect("read")
}

/// The bounds of the pixels that are not white, `[x0, y0, x1, y1)`.
fn inked_bounds(it: &Interp, width: u32, height: u32) -> Option<[u32; 4]> {
    let px = it.canvas_premultiplied_rgba8();
    let mut b: Option<[u32; 4]> = None;
    for y in 0..height {
        for x in 0..width {
            let i = ((y * width + x) * 4) as usize;
            if px[i] < 250 || px[i + 1] < 250 || px[i + 2] < 250 {
                b = Some(match b {
                    None => [x, y, x + 1, y + 1],
                    Some(b) => [b[0].min(x), b[1].min(y), b[2].max(x + 1), b[3].max(y + 1)],
                });
            }
        }
    }
    b
}

// --- angle ---------------------------------------------------------------

#[test]
fn the_angle_is_the_direction_the_text_runs_counterclockwise() {
    let mut it = recording(200, 200);
    it.run_str(
        "/Helvetica 14 selectfont
         gsave 20 100 translate 0 0 moveto (flat) show grestore
         gsave 100 20 translate 90 rotate 0 0 moveto (up) show grestore
         gsave 100 100 translate 30 rotate 0 0 moveto (tilt) show grestore
         gsave 180 100 translate -90 rotate 0 0 moveto (down) show grestore
         gsave 190 190 translate 180 rotate 0 0 moveto (flip) show grestore
         gsave 20 180 translate -1 1 scale 0 0 moveto (mirror) show grestore
         gsave 20 150 translate 1 -1 scale 0 0 moveto (ymirror) show grestore",
    )
    .expect("draw");
    let shown = live(&it);
    let angles: Vec<(&str, f64)> = shown.iter().map(|t| (t.text.as_str(), t.angle)).collect();
    assert_eq!(
        angles,
        [
            ("flat", 0.0),
            ("up", 90.0),
            ("tilt", 30.0),
            ("down", -90.0),
            ("flip", 180.0),
            ("mirror", 180.0),
            // A mirror in y alone does not turn the baseline.
            ("ymirror", 0.0),
        ]
    );
    // No negative zero reaches a host.
    assert!(shown[0].angle.is_sign_positive());
}

#[test]
fn a_nonuniform_scale_gives_the_angle_of_the_baseline() {
    let mut it = recording(200, 200);
    it.run_str(
        "/Helvetica 20 selectfont 100 100 translate 45 rotate 2 1 scale 0 0 moveto (x) show",
    )
    .expect("draw");
    let t = &live(&it)[0];
    assert!((t.angle - 45.0).abs() < 1e-3, "{}", t.angle);
}

// --- ink box -------------------------------------------------------------

/// Every inked pixel lies in the ink box (to a pixel), and the box is no
/// larger than the ink by more than the antialiasing's pixel: tight both ways.
fn ink_is_tight(program: &str, w: u32, h: u32) -> ShownText {
    let mut it = recording(w, h);
    it.run_str(program).expect("draw");
    let shown = live(&it);
    assert_eq!(shown.len(), 1, "{shown:?}");
    let ink = shown[0].ink.expect("an ink box");
    let px = inked_bounds(&it, w, h).expect("ink");
    let (px0, py0, px1, py1) = (
        f64::from(px[0]),
        f64::from(px[1]),
        f64::from(px[2]),
        f64::from(px[3]),
    );
    // Antialiasing can mark the pixel an outline only grazes.
    assert!(
        ink[0] >= px0 - 1.0 && ink[0] <= px0 + 1.5,
        "{ink:?} vs {px:?}"
    );
    assert!(
        ink[1] >= py0 - 1.0 && ink[1] <= py0 + 1.5,
        "{ink:?} vs {px:?}"
    );
    assert!(
        ink[2] <= px1 + 1.0 && ink[2] >= px1 - 1.5,
        "{ink:?} vs {px:?}"
    );
    assert!(
        ink[3] <= py1 + 1.0 && ink[3] >= py1 - 1.5,
        "{ink:?} vs {px:?}"
    );
    shown.into_iter().next().expect("one")
}

#[test]
fn the_ink_box_is_the_ink_not_the_line_box() {
    let t = ink_is_tight("/Helvetica 40 selectfont 10 60 moveto (Hxz) show", 160, 120);
    let ink = t.ink.expect("ink");
    // Inside the line box vertically (it spans ascent to descent) and much
    // shorter than it: no descender in these letters.
    assert!(
        ink[1] > t.bbox[1] + 1.0 && ink[3] < t.bbox[3] - 1.0,
        "{ink:?} {:?}",
        t.bbox
    );
}

#[test]
fn an_italic_overhang_is_in_the_ink_box_and_may_leave_the_line_box() {
    // A slanted f reaches past its advance on the right and a j under the baseline.
    let t = ink_is_tight(
        "/Times-Italic 60 selectfont 10 60 moveto (f) show",
        120,
        140,
    );
    let ink = t.ink.expect("ink");
    assert!(
        ink[2] > t.bbox[2],
        "overhang {ink:?} past advance {:?}",
        t.bbox
    );
}

#[test]
fn a_rotated_string_has_an_ink_box_on_its_rotated_ink() {
    ink_is_tight(
        "/Helvetica 30 selectfont 60 20 translate 40 rotate 0 0 moveto (Rot) show",
        160,
        160,
    );
}

#[test]
fn a_curve_is_measured_by_its_extremes_not_its_control_points() {
    // An "O" has control points outside its outline.
    let t = ink_is_tight("/Helvetica 80 selectfont 10 20 moveto (O) show", 100, 140);
    assert!(t.ink.is_some());
}

#[test]
fn text_with_no_outline_has_no_ink_box() {
    let mut it = recording(120, 40);
    it.run_str("/Helvetica 12 selectfont 5 20 moveto (   ) show")
        .expect("draw");
    let shown = live(&it);
    assert_eq!(texts(&shown), ["   "]);
    assert_eq!(shown[0].ink, None);
    // A Type 3 glyph paints with any operator: no ink box is claimed for it.
    it.run_str(
        "/B 8 dict def B begin
           /FontName /B def /FontType 3 def /FontMatrix [0.001 0 0 0.001 0 0] def
           /FontBBox [0 -100 1000 900] def /Encoding 256 array def
           0 1 255 { Encoding exch /.notdef put } for Encoding 65 /A put
           /BuildGlyph { pop pop 1000 0 0 -100 1000 900 setcachedevice
                         0 0 800 800 rectfill } def
         end /B B definefont pop
         /B 16 selectfont 5 35 moveto (AA) show",
    )
    .expect("draw");
    let shown = live(&it);
    assert_eq!(shown[1].text, "AA");
    assert_eq!(shown[1].ink, None);
}

#[test]
fn colour_emoji_and_cid_text_have_ink_and_unicode_faces_too() {
    let mut it = recording(300, 120);
    it.run_str(
        "/Helvetica findfont dup length dict copy dup /PSCatUnicode true put
         /Helvetica-U exch definefont 40 scalefont setfont 10 80 moveto (\\360\\237\\230\\200) show
         /NotoSansKR-Regular findfont 30 scalefont setfont 90 80 moveto (\\355\\225\\234) show
         /K /Identity-H [/NotoSansKR-Regular /CIDFont findresource] composefont
         30 scalefont setfont 160 80 moveto <09E7 0A47> show",
    )
    .expect("draw");
    let shown = live(&it);
    assert_eq!(shown.len(), 3, "{shown:?}");
    let px = it.canvas_premultiplied_rgba8();
    for t in &shown {
        let ink = t.ink.unwrap_or_else(|| panic!("no ink for {:?}", t.text));
        assert!(ink[2] > ink[0] && ink[3] > ink[1], "{ink:?}");
        // The ink is where the pixels are.
        let mut n = 0;
        for y in ink[1].floor().max(0.0) as u32..ink[3].ceil() as u32 {
            for x in ink[0].floor().max(0.0) as u32..ink[2].ceil() as u32 {
                let i = ((y * 300 + x) * 4) as usize;
                if px[i] < 250 || px[i + 1] < 250 || px[i + 2] < 250 {
                    n += 1;
                }
            }
        }
        assert!(n > 20, "{:?}: {n} inked pixels in {ink:?}", t.text);
    }
}

#[test]
fn a_circular_clip_is_judged_by_its_bounding_box() {
    // The text sits in the corner of the circle's box, outside the circle:
    // it is listed (a deliberate approximation, documented).
    let mut it = recording(100, 100);
    it.run_str(
        "/Helvetica 8 selectfont gsave newpath 50 50 40 0 360 arc clip
         12 12 moveto (corner) show grestore",
    )
    .expect("draw");
    assert_eq!(texts(&live(&it)), ["corner"]);
}

#[test]
fn a_page_emitted_and_the_page_erased_inside_a_kshow_does_not_join_the_owned_string() {
    let mut it = recording(100, 60);
    // After the first glyph a copypage emits a page; after the second an
    // erasepage clears the page in progress. The third glyph must not join
    // the string the emitted page owns.
    it.run_str(
        "/Helvetica 12 selectfont 5 30 moveto
         /n 0 def
         { pop pop n 0 eq { copypage } if n 1 eq { erasepage } if /n n 1 add def }
         (abc) kshow",
    )
    .expect("draw");
    let pages = page_texts(&it);
    assert_eq!(pages[0], ["a"], "{pages:?}");
    let last = pages.last().unwrap();
    assert!(!last.iter().any(|t| t.contains('a')), "{pages:?}");
}

/// The clip scan is charged as work, once per clip (#1652): a show under each
/// of 40 fresh clips pays 40 scans, 40 shows under one clip pay one.
#[test]
fn the_clip_scan_is_charged_once_per_clip() {
    let (w, h, n) = (300u32, 400u32, 40u64);
    let scan = u64::from(w) * u64::from(h) / 1024;
    let steps = |program: &str, on: bool| {
        let mut it = Interp::with_page(w, h).expect("valid page size");
        it.set_text_recording(on);
        it.set_limits(pscat::Limits::none().with_max_steps(100_000_000))
            .expect("limits");
        it.run_str(program).expect("draw");
        assert!(it.steps_used() > 0);
        it.steps_used()
    };
    let fresh = "/Helvetica 8 selectfont
        0 1 39 { pop gsave 0 0 10 10 rectclip 5 20 moveto (x) show grestore } for";
    let shared = "/Helvetica 8 selectfont gsave 0 0 10 10 rectclip
        0 1 39 { pop 5 20 moveto (x) show } for grestore";
    let extra_fresh = steps(fresh, true) - steps(fresh, false);
    let extra_shared = steps(shared, true) - steps(shared, false);
    assert!(extra_fresh >= n * scan, "{extra_fresh} < {}", n * scan);
    assert!(
        extra_shared <= 2 * scan + 60,
        "{extra_shared} vs one scan {scan}"
    );
    assert!(extra_shared >= scan, "{extra_shared} < one scan {scan}");
}

// --- clip ----------------------------------------------------------------

#[test]
fn a_string_clipped_away_is_not_shown() {
    let mut it = recording(200, 100);
    it.run_str(
        "/Helvetica 20 selectfont
         gsave 0 0 100 100 rectclip 120 50 moveto (hidden) show grestore
         gsave 0 0 100 100 rectclip 10 50 moveto (seen) show grestore
         gsave newpath 150 50 20 0 360 arc clip 10 20 moveto (gone) show grestore",
    )
    .expect("draw");
    assert_eq!(texts(&live(&it)), ["seen"]);
    assert_eq!(it.shown_text_count(), 1);
}

#[test]
fn a_string_partly_clipped_keeps_all_its_text_and_its_box() {
    let mut it = recording(200, 100);
    it.run_str("/Helvetica 20 selectfont 0 0 45 100 rectclip 10 50 moveto (Hello world) show")
        .expect("draw");
    let shown = live(&it);
    assert_eq!(texts(&shown), ["Hello world"]);
    // The box is the string's, not cut to the clip.
    assert!(shown[0].bbox[2] > 100.0, "{:?}", shown[0].bbox);
}

#[test]
fn text_off_the_page_is_not_shown_and_a_space_on_it_is() {
    let mut it = recording(100, 60);
    it.run_str(
        "/Helvetica 12 selectfont 150 30 moveto (right) show
         10 -40 moveto (below) show
         10 30 moveto (   ) show
         10 20 moveto (on) show",
    )
    .expect("draw");
    assert_eq!(texts(&live(&it)), ["   ", "on"]);
}

#[test]
fn an_empty_clip_shows_nothing_and_a_clip_that_is_restored_shows_again() {
    let mut it = recording(100, 60);
    it.run_str(
        "/Helvetica 12 selectfont
         gsave newpath 0 0 moveto clip 10 30 moveto (none) show grestore
         10 30 moveto (some) show",
    )
    .expect("draw");
    assert_eq!(texts(&live(&it)), ["some"]);
}

#[test]
fn a_scrolled_list_off_the_page_holds_no_more_than_the_visible_part() {
    let mut it = recording(100, 100);
    it.run_str(
        "/Helvetica 10 selectfont
         0 1 999 { 20 mul 500 exch sub 10 exch moveto (row) show } for",
    )
    .expect("draw");
    let n = it.shown_text_count();
    // About five rows are on the page.
    assert!((5..=6).contains(&n), "{n}");
}

#[test]
fn a_clipped_glyph_in_a_kshow_does_not_change_what_is_shown() {
    let mut it = recording(100, 60);
    it.run_str(
        "/Helvetica 12 selectfont 0 0 30 60 rectclip 10 30 moveto
         { pop pop } (abcdef) kshow",
    )
    .expect("draw");
    assert_eq!(texts(&live(&it)), ["abcdef"]);
}

// --- pages ---------------------------------------------------------------

fn page_texts(it: &Interp) -> Vec<Vec<String>> {
    it.shown_text_pages()
        .expect("read")
        .iter()
        .map(|p| p.iter().map(|t| t.text.clone()).collect())
        .collect()
}

fn strs(v: &[&[&str]]) -> Vec<Vec<String>> {
    v.iter()
        .map(|p| p.iter().map(|s| (*s).to_string()).collect())
        .collect()
}

#[test]
fn the_text_of_each_page_runs_parallel_to_the_pages() {
    let mut it = recording(100, 60);
    it.run_str(
        "/Helvetica 12 selectfont 5 30 moveto (one) show showpage
         5 30 moveto (two) show showpage
         5 30 moveto (three) show",
    )
    .expect("draw");
    assert_eq!(page_texts(&it), strs(&[&["one"], &["two"], &["three"]]));
    assert_eq!(it.shown_text_pages().unwrap().len(), it.pages().len());
    // The live view is the page in progress.
    assert_eq!(texts(&live(&it)), ["three"]);
}

#[test]
fn a_program_that_ends_with_showpage_has_no_extra_page() {
    let mut it = recording(100, 60);
    it.run_str("/Helvetica 12 selectfont 5 30 moveto (one) show showpage")
        .expect("draw");
    assert_eq!(page_texts(&it), strs(&[&["one"]]));
    assert_eq!(it.pages().len(), 1);
    assert_eq!(texts(&live(&it)), ["one"]);
}

#[test]
fn no_showpage_is_one_page() {
    let mut it = recording(100, 60);
    it.run_str("/Helvetica 12 selectfont 5 30 moveto (only) show")
        .expect("draw");
    assert_eq!(page_texts(&it), strs(&[&["only"]]));
    let mut empty = recording(100, 60);
    empty.run_str("1 pop").expect("run");
    assert_eq!(page_texts(&empty), strs(&[&[]]));
    assert_eq!(empty.pages().len(), 1);
}

#[test]
fn two_showpages_with_nothing_between_are_two_pages_with_the_same_text() {
    let mut it = recording(100, 60);
    it.run_str("/Helvetica 12 selectfont 5 30 moveto (a) show showpage showpage")
        .expect("draw");
    // The second page is the first one again (the erase is lazy), picture
    // and text.
    assert_eq!(page_texts(&it), strs(&[&["a"], &["a"]]));
    assert_eq!(it.shown_text_pages().unwrap().len(), it.pages().len());
}

#[test]
fn copypage_keeps_what_it_showed_and_the_page_goes_on() {
    let mut it = recording(100, 60);
    it.run_str(
        "/Helvetica 12 selectfont 5 40 moveto (one) show copypage
         5 20 moveto (two) show showpage",
    )
    .expect("draw");
    assert_eq!(page_texts(&it), strs(&[&["one"], &["one", "two"]]));
    assert_eq!(it.shown_text_pages().unwrap().len(), it.pages().len());
}

#[test]
fn a_copypage_trailing_page_has_the_text_of_the_canvas() {
    let mut it = recording(100, 60);
    it.run_str("/Helvetica 12 selectfont 5 40 moveto (one) show copypage 5 20 moveto (two) show")
        .expect("draw");
    assert_eq!(page_texts(&it), strs(&[&["one"], &["one", "two"]]));
    assert_eq!(it.pages().len(), 2);
}

#[test]
fn a_page_emitted_inside_a_kshow_does_not_take_the_strings_after_it() {
    let mut it = recording(100, 60);
    it.run_str(
        "/Helvetica 12 selectfont 5 30 moveto
         { pop pop copypage } (abc) kshow",
    )
    .expect("draw");
    let pages = page_texts(&it);
    // The first copypage ran after `a`: it owns "a" only; the string
    // goes on as a string of its own.
    assert_eq!(pages[0], ["a"]);
    assert_eq!(it.shown_text_pages().unwrap().len(), it.pages().len());
    let last = pages.last().unwrap().join("");
    assert!(last.starts_with('a') && last.contains('c'), "{pages:?}");
}

#[test]
fn nulldevice_showpage_emits_no_page_and_no_entry() {
    let mut it = recording(100, 60);
    it.run_str(
        "/Helvetica 12 selectfont 5 30 moveto (one) show
         gsave nulldevice showpage grestore",
    )
    .expect("draw");
    assert_eq!(page_texts(&it), strs(&[&["one"]]));
    assert_eq!(it.shown_text_pages().unwrap().len(), it.pages().len());
}

#[test]
fn erase_and_clear_take_the_page_in_progress_not_a_finished_page() {
    let mut it = recording(100, 60);
    it.run_str(
        "/Helvetica 12 selectfont 5 30 moveto (old) show showpage
         5 30 moveto (new) show erasepage 5 30 moveto (newer) show",
    )
    .expect("draw");
    assert_eq!(page_texts(&it), strs(&[&["old"], &["newer"]]));
    it.clear_shown_text();
    // The canvas still holds art, so it is still a trailing page, now with no text.
    assert_eq!(page_texts(&it), strs(&[&["old"], &[]]));
    assert_eq!(it.shown_text_count(), 0);
    it.run_str("5 30 moveto (again) show").expect("draw");
    assert_eq!(page_texts(&it), strs(&[&["old"], &["again"]]));
}

#[test]
fn a_redraw_loop_that_never_emits_a_page_does_not_accumulate() {
    let mut it = recording(100, 60);
    it.run_str("/redraw { /Helvetica 12 selectfont 5 30 moveto (frame) show } def")
        .expect("setup");
    for _ in 0..50 {
        it.redraw(&[]).expect("call");
    }
    assert_eq!(it.shown_text_count(), 1);
    assert_eq!(page_texts(&it), strs(&[&["frame"]]));
}

#[test]
fn recording_turned_on_part_way_keeps_the_pages_in_step() {
    let mut it = Interp::with_page(100, 60).expect("valid page size");
    it.run_str("/Helvetica 12 selectfont 5 30 moveto (before) show showpage")
        .expect("draw");
    it.set_text_recording(true);
    it.run_str("5 30 moveto (after) show showpage 5 30 moveto (last) show")
        .expect("draw");
    assert_eq!(page_texts(&it), strs(&[&[], &["after"], &["last"]]));
    assert_eq!(it.shown_text_pages().unwrap().len(), it.pages().len());
    // Off: a list per page, all empty.
    it.set_text_recording(false);
    assert_eq!(page_texts(&it), strs(&[&[], &[], &[]]));
}

#[test]
fn pages_of_different_sizes_say_their_own_size_in_json() {
    let mut it = Interp::with_page(100, 60).expect("valid page size");
    it.set_text_recording(true);
    it.run_str("/Helvetica 12 selectfont 5 30 moveto (one) show showpage 5 30 moveto (two) show")
        .expect("draw");
    let doc: serde_json::Value =
        serde_json::from_str(&it.shown_text_json().expect("json")).expect("valid");
    assert_eq!(
        (doc["width"].as_u64(), doc["height"].as_u64()),
        (Some(100), Some(60))
    );
    let pages = doc["pages"].as_array().expect("pages");
    assert_eq!(pages.len(), 2);
    assert_eq!(pages[0]["strings"][0]["text"], "one");
    assert_eq!(pages[1]["strings"][0]["text"], "two");
    assert_eq!(
        (pages[1]["width"].as_u64(), pages[1]["height"].as_u64()),
        (Some(100), Some(60))
    );
    // The page in progress is also the top-level `strings`.
    assert_eq!(doc["strings"], pages[1]["strings"]);
}

#[test]
fn json_has_angle_and_ink_and_escapes_text() {
    let mut it = recording(120, 80);
    it.run_str("/Helvetica 12 selectfont 10 40 moveto (a \"q\" \\\\ b) show 10 20 moveto ( ) show")
        .expect("draw");
    let doc: serde_json::Value =
        serde_json::from_str(&it.shown_text_json().expect("json")).expect("valid");
    let s = &doc["strings"];
    assert_eq!(s[0]["text"], "a \"q\" \\ b");
    assert_eq!(s[0]["angle"], 0.0);
    assert_eq!(s[0]["ink"].as_array().map(Vec::len), Some(4));
    assert_eq!(s[0]["box"].as_array().map(Vec::len), Some(4));
    assert!(s[1]["ink"].is_null());
    // Recording off: empty lists, one page.
    let mut off = Interp::with_page(50, 50).expect("valid page size");
    off.run_str("0 0 10 10 rectfill").expect("draw");
    let doc: serde_json::Value =
        serde_json::from_str(&off.shown_text_json().expect("json")).expect("valid");
    assert_eq!(doc["strings"], serde_json::json!([]));
    assert_eq!(doc["pages"].as_array().map(Vec::len), Some(1));
}

/// A Type 3 glyph that paints and then calls `copypage` is on the page it
/// emitted, as well as on the page that goes on; one that calls `copypage`
/// first is only on the page that goes on. The page's text is what its pixels
/// show, with a cache device or without.
#[test]
fn a_type_3_glyph_that_paints_then_emits_a_page_is_on_that_page() {
    let inked = |it: &Interp, page: usize| {
        it.pages()[page]
            .rgba8()
            .chunks(4)
            .any(|p| p[0] < 250 || p[1] < 250 || p[2] < 250)
    };
    for device in [
        "1000 0 setcharwidth",
        "1000 0 0 -100 1000 900 setcachedevice",
    ] {
        let mut it = recording(60, 40);
        it.run_str(&format!(
            "/B 8 dict def B begin
               /FontName /B def /FontType 3 def /FontMatrix [0.001 0 0 0.001 0 0] def
               /FontBBox [0 -100 1000 900] def /Encoding 256 array def
               0 1 255 {{ Encoding exch /.notdef put }} for
               Encoding 65 /A put Encoding 66 /B put
               /BuildGlyph {{ /g exch def pop {device}
                             g /A eq {{ 0 0 800 800 rectfill copypage }}
                                     {{ copypage 0 0 800 800 rectfill }} ifelse }} def
             end /B B definefont pop /B 10 selectfont 5 20 moveto (A) show"
        ))
        .expect("draw");
        let pages = it.shown_text_pages().expect("pages");
        assert_eq!(
            pages.len(),
            2,
            "{device}: the copypage page and the one going on"
        );
        assert!(
            inked(&it, 0),
            "{device}: the emitted page has the glyph's ink"
        );
        assert_eq!(texts(&pages[0]), ["A"], "{device}");
        assert_eq!(texts(&pages[1]), ["A"], "{device}");
        assert_eq!(texts(&live(&it)), ["A"], "{device}");
        // `B` copies the page before it paints: the page it emitted has
        // none of its ink and none of its text, and the page after has both.
        it.run_str("20 20 moveto (B) show").expect("draw");
        let pages = it.shown_text_pages().expect("pages");
        assert_eq!(pages.len(), 3, "{device}");
        assert_eq!(texts(&pages[0]), ["A"], "{device}");
        assert_eq!(texts(&pages[1]), ["A"], "{device}");
        assert_eq!(texts(&pages[2]), ["A", "B"], "{device}");
        assert_eq!(texts(&live(&it)), ["A", "B"], "{device}");
    }
}

// --- the contract of #1563, kept ------------------------------------------

#[test]
fn recording_changes_no_output_byte_for_clipped_rotated_type_3_and_paged_text() {
    let program = "/Helvetica 18 selectfont
         gsave 0 0 90 100 rectclip 10 80 moveto (Clipped across the edge) show grestore
         gsave 100 20 translate 60 rotate 0 0 moveto (turned) show grestore
         /B 8 dict def B begin
           /FontName /B def /FontType 3 def /FontMatrix [0.001 0 0 0.001 0 0] def
           /FontBBox [0 -100 1000 900] def /Encoding 256 array def
           0 1 255 { Encoding exch /.notdef put } for Encoding 65 /A put
           /BuildGlyph { pop pop 1000 0 0 -100 1000 900 setcachedevice
                         0 0 800 800 rectfill } def
         end /B B definefont pop
         /B 14 selectfont 10 10 moveto (AA) show
         copypage
         /Times-Italic 20 selectfont 10 50 moveto (second) show showpage
         /Helvetica 10 selectfont 400 400 moveto (off) show
         10 30 moveto (third) show";
    let render = |on: bool| {
        let mut it = Interp::with_page(200, 100).expect("valid page size");
        it.set_text_recording(on);
        it.gfx_mut().enable_svg();
        it.gfx_mut().enable_pdf();
        it.run_str(program).expect("draw");
        let pages: Vec<Vec<u8>> = it.pages().iter().map(|p| p.rgba8().to_vec()).collect();
        (
            pages,
            it.canvas_premultiplied_rgba8().to_vec(),
            it.gfx().svg_pages().expect("svg on").concat(),
            it.gfx().pdf_document().expect("pdf on"),
            it.shown_text_count(),
        )
    };
    let (off, on) = (render(false), render(true));
    assert_eq!(off.4, 0);
    assert!(on.4 >= 1);
    assert_eq!(
        (&off.0, &off.1, &off.2, &off.3),
        (&on.0, &on.1, &on.2, &on.3)
    );
}

/// The scan of a clip is held against the step limit before it is made
/// (Codex, round 1): a glyph whose scan passes the cap is refused with the
/// page as it was, where the same show with recording off passes the cap.
#[test]
fn a_clip_scan_that_passes_the_step_cap_is_refused_before_the_glyph_paints() {
    let mut it = recording(2000, 2000);
    it.run_str("/Helvetica 20 selectfont 0 0 100 100 rectclip")
        .expect("clip");
    let before = it.canvas_premultiplied_rgba8().to_vec();
    it.set_limits(pscat::Limits::none().with_max_steps(500))
        .expect("limits");
    assert_eq!(
        it.run_str("5 20 moveto (x) show").unwrap_err(),
        pscat::PsError::StepsExceeded
    );
    assert_eq!(
        it.canvas_premultiplied_rgba8(),
        &before[..],
        "nothing painted"
    );
    assert_eq!(it.shown_text_count(), 0);
    // The control: without recording the cap is no obstacle.
    let mut off = Interp::with_page(2000, 2000).expect("valid page size");
    off.run_str("/Helvetica 20 selectfont 0 0 100 100 rectclip")
        .expect("clip");
    off.set_limits(pscat::Limits::none().with_max_steps(500))
        .expect("limits");
    off.run_str("5 20 moveto (x) show").expect("passes the cap");
}
