//! Virtual files (#1407): `Interp::add_virtual_file` serves named sources to
//! `run`, `(name) (r) file`, `readreals` and `status` from memory. Each test
//! uses only the supported surface, as an embedding application would.

use std::cell::Cell;
use std::rc::Rc;

use pscat::host::{MAX_VIRTUAL_FILE_BYTES, MAX_VIRTUAL_FILES, MAX_VIRTUAL_NAME_BYTES};
use pscat::{Interp, Limits, PsError};

mod common;

/// The top string operand, as text.
fn text(it: &mut Interp) -> String {
    String::from_utf8(it.pop_string().expect("a string")).expect("utf-8")
}

/// A path as a PostScript string literal.
fn lit(p: &std::path::Path) -> String {
    format!("({})", common::ps_path(p))
}

fn interp() -> Interp {
    Interp::with_page(20, 20).expect("valid page size")
}

#[test]
fn run_loads_a_virtual_file_with_no_disk() {
    let mut it = interp();
    it.add_virtual_file("components/foo.ps", b"/foo { 7 } def")
        .unwrap();
    it.run_str("(components/foo.ps) run foo").unwrap();
    assert_eq!(it.pop_int().unwrap(), 7);
    // A second program runs it again; the file is not consumed.
    it.run_str("(components/foo.ps) run foo 1 add").unwrap();
    assert_eq!(it.pop_int().unwrap(), 8);
}

#[test]
fn file_reads_the_bytes_and_status_sees_the_file() {
    let mut it = interp();
    it.add_virtual_file("data/blob.bin", vec![1u8, 2, 3, 4, 5])
        .unwrap();
    it.run_str("(data/blob.bin) (r) file 3 string readstring")
        .unwrap();
    assert!(it.pop_bool().unwrap());
    assert_eq!(it.pop_string().unwrap(), [1, 2, 3]);
    it.run_str("(data/blob.bin) status").unwrap();
    assert!(it.pop_bool().unwrap());
    assert_eq!(it.pop_int().unwrap(), 0); // created
    assert_eq!(it.pop_int().unwrap(), 0); // referenced
    assert_eq!(it.pop_int().unwrap(), 5); // bytes
    assert_eq!(it.pop_int().unwrap(), 1); // pages (512-byte blocks)
    it.run_str("(data/nothing.bin) status").unwrap();
    assert!(!it.pop_bool().unwrap());
}

#[test]
fn readreals_reads_a_virtual_file() {
    let mut it = interp();
    let bytes: Vec<u8> = [1.5f32, 2.5].iter().flat_map(|v| v.to_le_bytes()).collect();
    it.add_virtual_file("data/reals.bin", bytes).unwrap();
    it.run_str("(data/reals.bin) /all /f32 readreals").unwrap();
    let values = it.pop_numbers().unwrap();
    assert_eq!(values.len(), 2);
    assert!(values.iter().all(|v| *v == 1.5 || *v == 2.5), "{values:?}");
}

#[test]
fn a_leading_dot_slash_is_the_same_name_and_registering_again_replaces() {
    let mut it = interp();
    it.add_virtual_file("./a.ps", b"1").unwrap();
    it.run_str("(a.ps) run").unwrap();
    assert_eq!(it.pop_int().unwrap(), 1);
    it.add_virtual_file("a.ps", b"2").unwrap();
    it.run_str("(./a.ps) run").unwrap();
    assert_eq!(it.pop_int().unwrap(), 2);
}

#[test]
fn a_removed_file_is_gone_and_an_unregistered_name_is_undefinedfilename() {
    let mut it = interp();
    it.add_virtual_file("gone.ps", b"1").unwrap();
    assert!(it.remove_virtual_file("./gone.ps"));
    assert!(!it.remove_virtual_file("gone.ps"));
    assert_eq!(it.run_str("(gone.ps) run"), Err(PsError::UndefinedFilename));
    assert_eq!(
        it.run_str("(nothing/here.ps) (r) file"),
        Err(PsError::UndefinedFilename)
    );
}

#[test]
fn a_virtual_name_shadows_disk_and_the_embedded_lib_and_others_fall_through() {
    let dir = common::scratch_dir("virtual-shadow");
    std::fs::write(dir.join("on_disk.ps"), "(disk)").unwrap();
    let on_disk = lit(&dir.join("on_disk.ps"));
    let mut it = interp();

    // Unregistered: the disk file, then the embedded lib, as before.
    it.run_str(&format!("{on_disk} run")).unwrap();
    assert_eq!(text(&mut it), "disk");
    it.run_str("(lib/functional.ps) run").unwrap();

    // Registered under the same names: the host's bytes win.
    // Registered under the spelling the program uses (`/` separators).
    it.add_virtual_file(&common::ps_path(&dir.join("on_disk.ps")), b"(memory)")
        .unwrap();
    it.add_virtual_file("lib/functional.ps", b"/replaced true def")
        .unwrap();
    it.run_str(&format!("{on_disk} run")).unwrap();
    assert_eq!(text(&mut it), "memory");
    it.run_str("/replaced where { pop (no) } { (yes) } ifelse")
        .unwrap();
    assert_eq!(text(&mut it), "yes");
    it.run_str("(lib/functional.ps) run replaced").unwrap();
    assert!(it.pop_bool().unwrap());

    // Take them away and the originals are back.
    assert!(it.remove_virtual_file("lib/functional.ps"));
    it.run_str("(lib/functional.ps) run").unwrap();
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn read_roots_do_not_gate_a_virtual_file_but_still_gate_everything_else() {
    let dir = common::scratch_dir("virtual-roots");
    let root = dir.join("root");
    std::fs::create_dir_all(&root).unwrap();
    std::fs::write(dir.join("outside.ps"), "1").unwrap();
    let outside = dir.join("outside.ps");
    let mut it = interp();
    it.set_read_roots(&[&root]).unwrap();
    it.add_virtual_file("components/foo.ps", b"42").unwrap();
    let known = dir.join("known.ps");
    it.add_virtual_file(&common::ps_path(&known), b"43")
        .unwrap();

    it.run_str("(components/foo.ps) run").unwrap();
    assert_eq!(it.pop_int().unwrap(), 42);
    it.run_str(&format!("{} run", lit(&known))).unwrap();
    assert_eq!(it.pop_int().unwrap(), 43);

    // Names nobody registered keep the read-root rules.
    let src = format!("{} run", lit(&outside));
    assert_eq!(it.run_str(&src), Err(PsError::InvalidFileAccess));
    let other = format!("{} run", lit(&dir.join("other.ps")));
    assert_eq!(it.run_str(&other), Err(PsError::InvalidFileAccess));
    assert_eq!(
        it.run_str("(components/../x.ps) run"),
        Err(PsError::InvalidFileAccess)
    );
    assert_eq!(
        it.run_str("(components/missing.ps) run"),
        Err(PsError::UndefinedFilename)
    );
    // `status` never says what exists outside the roots.
    let src = format!("{} status", lit(&outside));
    it.run_str(&src).unwrap();
    assert!(!it.pop_bool().unwrap());
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn a_write_to_a_virtual_name_still_goes_to_the_write_policy() {
    let mut it = interp();
    it.add_virtual_file("out.txt", b"x").unwrap();
    assert_eq!(
        it.run_str("(out.txt) (w) file"),
        Err(PsError::InvalidFileAccess)
    );
    // The file it names is untouched.
    it.run_str("(out.txt) (r) file read").unwrap();
    assert!(it.pop_bool().unwrap());
    assert_eq!(it.pop_int().unwrap(), i64::from(b'x'));
}

#[test]
fn bad_names_and_oversize_files_are_refused_and_change_nothing() {
    let mut it = interp();
    assert_eq!(it.add_virtual_file("", b"x"), Err(PsError::Rangecheck));
    assert_eq!(it.add_virtual_file("a\0b", b"x"), Err(PsError::Rangecheck));
    assert_eq!(
        it.add_virtual_file("%stdout", b"x"),
        Err(PsError::InvalidFileAccess)
    );
    assert_eq!(
        it.add_virtual_file("../x.ps", b"x"),
        Err(PsError::InvalidFileAccess)
    );
    assert_eq!(
        it.add_virtual_file("a/../b.ps", b"x"),
        Err(PsError::InvalidFileAccess)
    );

    it.add_virtual_file("ok.ps", b"1").unwrap();
    let too_big = vec![b' '; MAX_VIRTUAL_FILE_BYTES + 1];
    assert_eq!(
        it.add_virtual_file("ok.ps", too_big),
        Err(PsError::Limitcheck)
    );
    // The earlier registration is still there, and the largest file fits.
    it.run_str("(ok.ps) run").unwrap();
    assert_eq!(it.pop_int().unwrap(), 1);
    it.add_virtual_file("max.ps", vec![b' '; MAX_VIRTUAL_FILE_BYTES])
        .unwrap();
}

#[test]
fn the_number_of_files_is_bounded() {
    let mut it = interp();
    for i in 0..MAX_VIRTUAL_FILES {
        it.add_virtual_file(&format!("f/{i}.ps"), b"").unwrap();
    }
    assert_eq!(
        it.add_virtual_file("one/more.ps", b""),
        Err(PsError::Limitcheck)
    );
    // Replacing a registered name is not a new file.
    it.add_virtual_file("f/0.ps", b"1").unwrap();
    assert!(it.remove_virtual_file("f/1.ps"));
    it.add_virtual_file("one/more.ps", b"2").unwrap();
}

#[test]
fn a_host_operator_can_register_a_file_for_the_program_that_called_it() {
    let mut it = interp();
    it.register_operator("provide", |i| {
        i.add_virtual_file("made/later.ps", b"/later 99 def")
    })
    .unwrap();
    it.run_str("provide (made/later.ps) run later").unwrap();
    assert_eq!(it.pop_int().unwrap(), 99);
}

// ---- source positions (#1405) ----

#[test]
fn an_error_in_a_virtual_file_names_it_in_the_report_and_the_frames() {
    let mut it = interp();
    it.add_virtual_file(
        "components/foo.ps",
        b"/fine { 1 } def\n/boom {\n  1 0 div\n} def\n",
    )
    .unwrap();
    it.run_str("(components/foo.ps) run").unwrap();
    let err = it.run_str("boom").unwrap_err();
    let details = it.error_details(&err);
    assert_eq!(details.name, "undefinedresult");
    let frame = &details.backtrace[0];
    assert_eq!(frame.procedure.as_deref(), Some("boom"));
    assert_eq!(frame.file.as_deref(), Some("components/foo.ps"));
    assert_eq!(frame.line, Some(3));

    // An error at the file's own top level names it as the error's file.
    it.add_virtual_file("components/bad.ps", b"1\n2 0 idiv\n")
        .unwrap();
    let err = it.run_str("(components/bad.ps) run").unwrap_err();
    let details = it.error_details(&err);
    assert_eq!(details.file.as_deref(), Some("components/bad.ps"));
    assert_eq!(details.line, Some(2));
    assert!(it.error_report(&err).contains("components/bad.ps"));
}

#[test]
fn currentfilename_inside_a_virtual_file_is_its_name() {
    let mut it = interp();
    it.add_virtual_file("components/who.ps", b"currentfilename")
        .unwrap();
    it.run_str("(components/who.ps) run").unwrap();
    assert_eq!(text(&mut it), "components/who.ps");
}

// ---- limits ----

fn big_file(kib: usize) -> Vec<u8> {
    // A comment line repeated: a valid program that costs `kib` KiB to read.
    let mut v = Vec::with_capacity(kib * 1024);
    while v.len() < kib * 1024 {
        v.extend_from_slice(b"% padding padding padding padding padding padding padding\n");
    }
    v.truncate(kib * 1024);
    v
}

#[test]
fn serving_a_file_is_charged_against_the_step_limit() {
    let mut it = interp();
    it.add_virtual_file("big.ps", big_file(3000)).unwrap();
    it.set_limits(Limits::none().with_max_steps(1_000)).unwrap();
    assert_eq!(it.run_str("(big.ps) run"), Err(PsError::StepsExceeded));
    // A file that costs less than the cap loads.
    it.add_virtual_file("small.ps", big_file(10)).unwrap();
    it.run_str("(small.ps) run 1 pop").unwrap();
    // A program that loads it in a loop meets the cap.
    assert_eq!(
        it.run_str("100000 { (small.ps) run } repeat"),
        Err(PsError::StepsExceeded)
    );
}

#[test]
fn no_limits_means_no_charge() {
    let mut it = interp();
    it.add_virtual_file("big.ps", big_file(3000)).unwrap();
    it.run_str("1 20 { (big.ps) run } repeat").unwrap();
}

// ---- groups ----

#[test]
fn a_virtual_file_paints_into_an_open_group_like_any_program() {
    let canvas_corner = Rc::new(Cell::new([0u8; 4]));
    let mut it = interp();
    let seen = canvas_corner.clone();
    it.register_operator("peek", move |i| {
        seen.set(i.canvas_premultiplied_rgba8()[..4].try_into().unwrap());
        Ok(())
    })
    .unwrap();
    it.add_virtual_file("mark.ps", b"0 0 1 setrgbcolor 0 0 20 20 rectfill")
        .unwrap();
    it.run_str("<< >> begingroup (mark.ps) run peek endgroup")
        .unwrap();
    // The host saw the page below the layer while the group was open ...
    assert_eq!(canvas_corner.get(), [255, 255, 255, 255]);
    // ... and the group composited the file's marks at `endgroup`.
    assert_eq!(&it.canvas_premultiplied_rgba8()[..4], &[0, 0, 255, 255]);
}

// ---- Codex round 1: what registration costs and keeps ----

#[test]
fn a_name_over_the_limit_is_refused_so_names_cannot_hold_memory() {
    let mut it = interp();
    let long = "n".repeat(MAX_VIRTUAL_NAME_BYTES + 1);
    assert_eq!(it.add_virtual_file(&long, b""), Err(PsError::Limitcheck));
    // The longest name is kept and read back.
    let longest = "n".repeat(MAX_VIRTUAL_NAME_BYTES);
    it.add_virtual_file(&longest, b"7").unwrap();
    it.run_str(&format!("({longest}) run")).unwrap();
    assert_eq!(it.pop_int().unwrap(), 7);
}

#[test]
fn a_buffers_reserved_capacity_counts_against_the_bounds() {
    let mut it = interp();
    // Nothing in it, but it keeps more than a file may be.
    let hoard: Vec<u8> = Vec::with_capacity(MAX_VIRTUAL_FILE_BYTES + 1);
    assert_eq!(
        it.add_virtual_file("hoard", hoard),
        Err(PsError::Limitcheck)
    );
    // Eight empty buffers that each reserve 60 MiB fill the store (untouched
    // pages: no memory is used here); the ninth does not fit.
    for i in 0..8 {
        it.add_virtual_file(&format!("r{i}"), Vec::<u8>::with_capacity(60 << 20))
            .unwrap();
    }
    assert_eq!(
        it.add_virtual_file("r8", Vec::<u8>::with_capacity(60 << 20)),
        Err(PsError::Limitcheck)
    );
    // Replacing one with a tight buffer frees its reservation.
    it.add_virtual_file("r0", b"1").unwrap();
    it.add_virtual_file("r8", Vec::<u8>::with_capacity(60 << 20))
        .unwrap();
}

#[test]
fn a_borrowed_buffer_registered_by_a_host_operator_is_charged_as_host_work() {
    let blob = std::rc::Rc::new(vec![b' '; 1 << 20]);
    let mut it = interp();
    let b = blob.clone();
    it.register_operator("provide", move |i| i.add_virtual_file("blob.ps", &b[..]))
        .unwrap();
    it.set_limits(Limits::none().with_max_steps(5_000)).unwrap();
    // A MiB is about 1025 steps a call: a loop of them meets the cap.
    assert_eq!(
        it.run_str("100 { provide } repeat"),
        Err(PsError::StepsExceeded)
    );
    // A single registration is affordable.
    it.run_str("provide").unwrap();
}

// ---- checked beyond the review: nesting and unwinding ----

#[test]
fn a_virtual_file_that_runs_another_names_both_and_a_stopped_error_unwinds_cleanly() {
    let mut it = interp();
    it.add_virtual_file("components/outer.ps", b"(components/inner.ps) run\n")
        .unwrap();
    it.add_virtual_file("components/inner.ps", b"1\n1 0 idiv\n")
        .unwrap();
    let err = it.run_str("(components/outer.ps) run").unwrap_err();
    let report = it.error_report(&err);
    assert!(report.contains("components/inner.ps"), "{report}");
    assert!(report.contains("components/outer.ps"), "{report}");
    // Caught by `stopped`, the program goes on and a later run is whole.
    it.run_str("{ (components/inner.ps) run } stopped").unwrap();
    assert!(it.pop_bool().unwrap());
    it.add_virtual_file("ok.ps", b"42").unwrap();
    it.clear_operands();
    it.run_str("(ok.ps) run").unwrap();
    assert_eq!(it.pop_int().unwrap(), 42);
}

// ---- filenameforall lists virtual files (#1407) ----

/// What `template filenameforall` yields, in order, as the program sees it.
fn listed(it: &mut Interp, template: &str) -> Vec<String> {
    it.run_str(&format!(
        "[ ({template}) {{ dup length string copy }} 4200 string filenameforall ]"
    ))
    .unwrap();
    match it.pop_value().unwrap() {
        pscat::host::Value::Array(items) => items
            .into_iter()
            .map(|v| match v {
                pscat::host::Value::String(s) => String::from_utf8(s).unwrap(),
                other => panic!("unexpected {other:?}"),
            })
            .collect(),
        other => panic!("unexpected {other:?}"),
    }
}

#[test]
fn filenameforall_lists_virtual_files_in_a_directory() {
    let mut it = interp();
    for name in [
        "components/b.ps",
        "components/a.ps",
        "components/a.txt",
        "top.ps",
    ] {
        it.add_virtual_file(name, b"1").unwrap();
    }
    it.add_virtual_file("components/deeper/x.ps", b"1").unwrap();
    assert_eq!(
        listed(&mut it, "components/*.ps"),
        ["components/a.ps", "components/b.ps"]
    );
    assert_eq!(listed(&mut it, "components/a.???"), ["components/a.txt"]);
    // A leading `./` is ignored as it is in `run`; the name comes back as
    // the template wrote it, so it opens the same file.
    assert_eq!(listed(&mut it, "./components/b*"), ["./components/b.ps"]);
    it.run_str("(./components/b.ps) (r) file closefile")
        .unwrap();
    // A wildcard in the directory part, and a deeper directory, list nothing.
    assert!(listed(&mut it, "comp*/a.ps").is_empty());
    assert!(listed(&mut it, "components/deeper").is_empty());
    assert_eq!(
        listed(&mut it, "components/deeper/*"),
        ["components/deeper/x.ps"]
    );
    // The top directory is the relative names with no slash.
    assert!(listed(&mut it, "top.ps").contains(&"top.ps".to_string()));
    // Every name listed opens.
    for name in listed(&mut it, "components/*") {
        it.run_str(&format!("({name}) (r) file closefile")).unwrap();
    }
    // A removed file is no longer listed.
    assert!(it.remove_virtual_file("components/a.ps"));
    assert_eq!(listed(&mut it, "components/*.ps"), ["components/b.ps"]);
}

#[test]
fn a_virtual_file_that_shadows_a_disk_or_embedded_name_is_listed_once() {
    let mut it = interp();
    let before = listed(&mut it, "lib/artkit.ps");
    assert_eq!(before, ["lib/artkit.ps"]);
    it.add_virtual_file("lib/artkit.ps", b"% mine").unwrap();
    it.add_virtual_file("lib/zzz-host.ps", b"% mine").unwrap();
    assert_eq!(listed(&mut it, "lib/artkit.ps"), ["lib/artkit.ps"]);
    let all = listed(&mut it, "lib/*.ps");
    assert_eq!(all.iter().filter(|n| *n == "lib/artkit.ps").count(), 1);
    assert!(all.contains(&"lib/zzz-host.ps".to_string()));
    let mut sorted = all.clone();
    sorted.sort();
    assert_eq!(all, sorted);
}

#[test]
fn virtual_names_are_listed_under_read_roots_even_outside_them() {
    let dir = common::scratch_dir("virtual-listing-roots");
    let root = dir.join("root");
    std::fs::create_dir_all(&root).unwrap();
    std::fs::write(dir.join("outside.ps"), "1").unwrap();
    let mut it = interp();
    it.set_read_roots(&[&root]).unwrap();
    // A relative name, and an absolute one in a directory that is not under
    // the roots: both are readable, so both are listed.
    it.add_virtual_file("components/foo.ps", b"1").unwrap();
    let abs = format!("{}/virtual.ps", common::ps_path(&dir));
    it.add_virtual_file(&abs, b"2").unwrap();
    assert_eq!(listed(&mut it, "components/*"), ["components/foo.ps"]);
    let template = format!("{}/*", common::ps_path(&dir));
    // The disk file outside the roots stays unlisted.
    assert_eq!(listed(&mut it, &template), std::slice::from_ref(&abs));
    for name in [abs.as_str(), "components/foo.ps"] {
        it.run_str(&format!("({name}) (r) file closefile")).unwrap();
    }
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn listing_virtual_files_is_charged_to_the_step_cap() {
    let mut it = interp();
    for i in 0..400 {
        it.add_virtual_file(&format!("many/f{i}.ps"), b"1").unwrap();
    }
    it.set_limits(Limits::none().with_max_steps(100_000))
        .unwrap();
    // A template that matches none of them: the program's own steps are few,
    // so what is counted is the listing, a step an entry looked at.
    it.run_str("(many/*.zzz) { pop } 40 string filenameforall")
        .unwrap();
    assert!(it.steps_used() >= 400, "steps {}", it.steps_used());
    it.run_str("0 (many/*) { pop 1 add } 40 string filenameforall")
        .unwrap();
    assert_eq!(it.pop_int().unwrap(), 400);
    // A loop of listings meets the cap rather than running on.
    assert_eq!(
        it.run_str("1000000 { (many/*) { pop } 40 string filenameforall } repeat"),
        Err(PsError::StepsExceeded)
    );
    // Even a template that matches nothing scans the store, and pays for it:
    // the same loop on an interpreter with no virtual files is cheaper.
    let none = |it: &mut Interp| {
        it.set_limits(Limits::none().with_max_steps(1_000_000))
            .unwrap();
        it.run_str("100 { (none/*) { pop } 40 string filenameforall } repeat")
            .unwrap();
        it.steps_used()
    };
    let with = none(&mut it);
    let without = none(&mut interp());
    assert!(with >= without + 100, "{with} vs {without}");
}

#[test]
fn a_long_match_against_a_long_virtual_name_polls_inside_the_match() {
    let mut it = interp();
    // A name near the length bound against `*aaa...ab` backtracks for about
    // eight million comparisons before it fails; the match polls every
    // million, a step each. A template of the same length that fails at once
    // is the baseline for what the listing itself costs.
    let long = "a".repeat(4000);
    for i in 0..16 {
        it.add_virtual_file(&format!("{long}{i}"), b"1").unwrap();
    }
    let list = |template: String| format!("({template}) {{ pop }} 4200 string filenameforall");
    let cheap = list(format!("*{}b", "c".repeat(2000)));
    let heavy = list(format!("*{}b", "a".repeat(2000)));
    it.set_limits(Limits::none().with_max_steps(1_000_000))
        .unwrap();
    it.run_str(&cheap).unwrap();
    let base = it.steps_used();
    it.run_str(&heavy).unwrap();
    let heavy_cost = it.steps_used();
    assert!(heavy_cost >= base + 50, "cheap {base}, heavy {heavy_cost}");
    // A cap below the heavy cost stops it inside the match.
    it.set_limits(Limits::none().with_max_steps(base + 30))
        .unwrap();
    assert_eq!(it.run_str(&heavy), Err(PsError::StepsExceeded));
}
