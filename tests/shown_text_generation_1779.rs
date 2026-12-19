//! The text record's generation counter (#1779): it changes whenever the
//! record is cleared, so a host that stored an index or a range into
//! `shown_text()` can tell a record that was cleared and regrown from the one
//! it indexed. `grestore` and `restore` that bring back another page device
//! clear it too, which no PostScript-level wrapper can see.

mod common;

use pscat::Interp;
use pscat::host::Value;

const FONT: &str = "/Helvetica 10 selectfont";

/// An interpreter whose program may choose the page size, so a new page
/// device is a new canvas.
fn recording() -> Interp {
    let mut it = Interp::new();
    it.set_text_recording(true);
    it.run_str(FONT).expect("font");
    it
}

/// One whose page the caller fixed: `setpagedevice` keeps the size (and says
/// so) but still installs a device.
fn recording_fixed() -> Interp {
    let mut it = Interp::with_page(200, 100).expect("valid page size");
    it.set_text_recording(true);
    it.run_str(FONT).expect("font");
    it
}

fn run(it: &mut Interp, src: &str) {
    it.run_str(src).expect(src);
}

fn texts(it: &Interp) -> Vec<String> {
    it.shown_text()
        .expect("read")
        .into_iter()
        .map(|t| t.text)
        .collect()
}

/// Run `src` and say whether it changed the generation.
fn bumps(it: &mut Interp, src: &str) -> bool {
    let before = it.shown_text_generation();
    run(it, src);
    it.shown_text_generation() != before
}

#[test]
fn drawing_text_does_not_change_the_generation() {
    let mut it = recording();
    let g = it.shown_text_generation();
    run(&mut it, "10 50 moveto (one) show 10 30 moveto (two) show");
    assert_eq!(texts(&it), ["one", "two"]);
    assert_eq!(it.shown_text_generation(), g);
}

#[test]
fn erasepage_changes_the_generation() {
    let mut it = recording();
    run(&mut it, "10 50 moveto (one) show");
    assert!(bumps(&mut it, "erasepage"));
    assert!(texts(&it).is_empty());
}

#[test]
fn setpagedevice_changes_the_generation() {
    let mut it = recording();
    run(&mut it, "10 50 moveto (one) show");
    assert!(bumps(&mut it, "<</PageSize [80 40]>> setpagedevice"));
    assert!(texts(&it).is_empty());
}

#[test]
fn the_host_clear_changes_the_generation() {
    let mut it = recording();
    run(&mut it, "10 50 moveto (one) show");
    let g = it.shown_text_generation();
    it.clear_shown_text();
    assert_ne!(it.shown_text_generation(), g);
    assert_eq!(it.shown_text_count(), 0);
}

#[test]
fn each_redraw_call_changes_the_generation() {
    let mut it = recording();
    run(
        &mut it,
        "/redraw { 10 50 moveto label show } def /label (a) def",
    );
    it.redraw(&[("label", Value::String("first".into()))])
        .expect("call");
    let g = it.shown_text_generation();
    it.redraw(&[("label", Value::String("second".into()))])
        .expect("call");
    assert_ne!(it.shown_text_generation(), g);
    assert_eq!(texts(&it), ["second"]);
}

/// The erase `showpage` arms runs when the next page starts, so the text of
/// the page a program ended with stays, and the generation with it.
#[test]
fn showpage_changes_it_when_the_next_page_starts() {
    let mut it = recording();
    run(&mut it, "10 50 moveto (old) show");
    assert!(!bumps(&mut it, "showpage"));
    assert_eq!(texts(&it), ["old"]);
    assert!(bumps(&mut it, "10 50 moveto (new) show"));
    assert_eq!(texts(&it), ["new"]);
}

/// The case the issue is about: a `grestore` that puts back another page
/// device clears the record, so the generation after it differs from the one
/// read after the text was drawn, even when the record has regrown.
#[test]
fn a_grestore_to_another_page_device_changes_the_generation() {
    let mut it = recording();
    run(
        &mut it,
        "gsave <</PageSize [80 40]>> setpagedevice 5 20 moveto (inner) show",
    );
    let stored = it.shown_text_generation();
    assert_eq!(texts(&it), ["inner"]);
    run(&mut it, "grestore");
    assert!(texts(&it).is_empty());
    assert_ne!(it.shown_text_generation(), stored);
    // The record regrows past what the host indexed: the generation still
    // says it is another record.
    run(
        &mut it,
        "10 90 moveto (a) show 10 70 moveto (b) show 10 50 moveto (c) show",
    );
    assert_eq!(texts(&it).len(), 3);
    assert_ne!(it.shown_text_generation(), stored);
}

#[test]
fn a_grestore_on_a_fixed_page_changes_the_generation() {
    let mut it = recording_fixed();
    run(
        &mut it,
        "gsave <</PageSize [80 40]>> setpagedevice 5 20 moveto (inner) show",
    );
    let stored = it.shown_text_generation();
    run(&mut it, "grestore");
    assert!(texts(&it).is_empty());
    assert_ne!(it.shown_text_generation(), stored);
}

#[test]
fn a_restore_to_another_page_device_changes_the_generation() {
    let mut it = recording();
    run(
        &mut it,
        "save <</PageSize [80 40]>> setpagedevice 5 20 moveto (inner) show",
    );
    let stored = it.shown_text_generation();
    run(&mut it, "restore");
    assert!(texts(&it).is_empty());
    assert_ne!(it.shown_text_generation(), stored);
}

#[test]
fn setgstate_to_another_page_device_changes_the_generation() {
    let mut it = recording();
    run(&mut it, "gstate currentgstate /old exch def");
    run(
        &mut it,
        "<</PageSize [80 40]>> setpagedevice 5 20 moveto (x) show",
    );
    let stored = it.shown_text_generation();
    run(&mut it, "/old load setgstate");
    assert_ne!(it.shown_text_generation(), stored);
}

#[test]
fn a_restore_that_keeps_the_page_device_leaves_the_generation() {
    let mut it = recording();
    run(&mut it, "10 50 moveto (one) show");
    assert!(!bumps(&mut it, "gsave 10 30 moveto (two) show grestore"));
    assert!(!bumps(&mut it, "save 10 10 moveto (three) show restore"));
    assert_eq!(texts(&it), ["one", "two", "three"]);
}

/// An `erasepage` that does not reach the page leaves its text, so it leaves
/// the generation.
#[test]
fn an_erasepage_under_nulldevice_leaves_the_generation() {
    let mut it = recording();
    run(&mut it, "10 50 moveto (one) show");
    assert!(!bumps(&mut it, "gsave nulldevice erasepage grestore"));
    assert_eq!(texts(&it), ["one"]);
}

#[test]
fn a_refused_page_device_leaves_the_generation() {
    let mut it = recording();
    run(&mut it, "10 50 moveto (one) show");
    let g = it.shown_text_generation();
    assert!(it.run_str("<</PageSize [0 0]>> setpagedevice").is_err());
    assert_eq!(it.shown_text_generation(), g);
    assert_eq!(texts(&it), ["one"]);
}

/// Turning recording off drops the record, and turning it on again starts a
/// new one: a generation read before must not come back for it.
#[test]
fn recording_off_and_on_never_repeats_a_generation() {
    let mut it = recording();
    run(&mut it, "10 50 moveto (one) show");
    let first = it.shown_text_generation();
    it.set_text_recording(false);
    it.set_text_recording(true);
    run(&mut it, "10 50 moveto (two) show");
    assert_eq!(texts(&it), ["two"]);
    let second = it.shown_text_generation();
    assert_ne!(second, first);
    run(&mut it, "erasepage");
    let third = it.shown_text_generation();
    assert!(third != first && third != second);
    // Off twice drops one record, not two.
    it.set_text_recording(false);
    let off = it.shown_text_generation();
    it.set_text_recording(false);
    assert_eq!(it.shown_text_generation(), off);
}

#[test]
fn turning_recording_on_when_it_is_on_leaves_the_generation() {
    let mut it = recording();
    run(&mut it, "10 50 moveto (one) show");
    let g = it.shown_text_generation();
    it.set_text_recording(true);
    assert_eq!(it.shown_text_generation(), g);
    assert_eq!(texts(&it), ["one"]);
}

#[test]
fn reading_it_changes_nothing() {
    let mut it = recording();
    run(&mut it, "10 50 moveto (one) show");
    let g = it.shown_text_generation();
    let _ = it.shown_text().expect("read");
    let _ = it.shown_text_pages().expect("read");
    let _ = it.shown_text_json().expect("read");
    assert_eq!(it.shown_text_generation(), g);
}
