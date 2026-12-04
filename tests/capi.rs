//! The C ABI by handle (#1562), called through its `extern "C"` entry
//! points as a C host would, plus the check that `include/pscat.h` and the
//! exports agree. Only with `--features capi`; `scripts/capi_smoke.sh`
//! drives the same library from real C.
#![cfg(feature = "capi")]

use std::ffi::{CStr, CString, c_char};
use std::process::{Command, Stdio};
use std::ptr::{null, null_mut};

use pscat::capi::*;

mod common;
use common::CommandDeadline as _;

fn open(opts: Option<&PscatOptions>) -> *mut PscatInterp {
    let h = unsafe { pscat_open(opts.map_or(null(), |o| o as *const _)) };
    assert!(!h.is_null(), "open failed: {}", open_error());
    h
}

fn open_error() -> String {
    unsafe { CStr::from_ptr(pscat_open_error()) }
        .to_string_lossy()
        .into_owned()
}

fn options() -> PscatOptions {
    PscatOptions {
        width: 0,
        height: 0,
        scale: 0.0,
        max_steps: 0,
        timeout_ms: 0,
        flags: 0,
        read_roots: null(),
        read_root_count: 0,
        reserved: [0; 4],
    }
}

fn page(width: u32, height: u32) -> PscatOptions {
    PscatOptions {
        width,
        height,
        ..options()
    }
}

fn run(h: *mut PscatInterp, src: &str) -> i32 {
    unsafe { pscat_run(h, src.as_ptr().cast(), src.len()) }
}

fn call(h: *mut PscatInterp, name: &str) -> i32 {
    let name = CString::new(name).unwrap();
    unsafe { pscat_call(h, name.as_ptr()) }
}

fn define(h: *mut PscatInterp, name: &str, value: f64) -> i32 {
    let name = CString::new(name).unwrap();
    unsafe { pscat_define_number(h, name.as_ptr(), value) }
}

fn error_text(h: *mut PscatInterp) -> String {
    unsafe { CStr::from_ptr(pscat_error_text(h)) }
        .to_str()
        .unwrap()
        .to_string()
}

fn error(h: *mut PscatInterp) -> serde_json::Value {
    let raw = unsafe { CStr::from_ptr(pscat_error(h)) }.to_str().unwrap();
    assert!(!raw.is_empty(), "no error on the handle");
    serde_json::from_str(raw).unwrap()
}

fn no_error(h: *mut PscatInterp) {
    assert_eq!(unsafe { CStr::from_ptr(pscat_error(h)) }.to_bytes(), b"");
    assert_eq!(error_text(h), "");
}

fn pixels(h: *mut PscatInterp) -> Vec<u8> {
    let mut len = 0usize;
    let p = unsafe { pscat_pixels(h, &mut len) };
    assert!(!p.is_null());
    unsafe { std::slice::from_raw_parts(p, len) }.to_vec()
}

fn close(h: *mut PscatInterp) {
    assert_eq!(unsafe { pscat_close(h) }, PSCAT_OK);
}

/// A 40x20 bar whose length is `/value`; the setup paints nothing.
const BAR: &str = "%!PS-Adobe-3.0 EPSF-3.0
%%BoundingBox: 0 0 40 20
/value 0 def
/redraw { 0.2 0.5 0.8 setrgbcolor 0 0 value 40 mul 20 rectfill } def
";

/// A different program: a red disc of radius `/r`.
const DISC: &str = "/r 5 def
/redraw { 1 0 0 setrgbcolor 30 30 r 0 360 arc fill } def
";

#[test]
fn two_handles_run_different_programs_and_redraw_with_new_inputs() {
    let bar = open(Some(&page(40, 20)));
    let disc = open(Some(&page(60, 60)));
    assert_eq!(run(bar, BAR), PSCAT_OK);
    assert_eq!(run(disc, DISC), PSCAT_OK);
    no_error(bar);
    assert_eq!(unsafe { (pscat_width(bar), pscat_height(bar)) }, (40, 20));
    assert_eq!(unsafe { (pscat_width(disc), pscat_height(disc)) }, (60, 60));

    for value in [0.25, 0.7, 1.0] {
        assert_eq!(define(bar, "value", value), PSCAT_OK);
        assert_eq!(call(bar, "redraw"), PSCAT_OK);
        assert_eq!(define(disc, "r", value * 25.0), PSCAT_OK);
        assert_eq!(call(disc, "redraw"), PSCAT_OK);

        // The same program and inputs through the Rust API give the same bytes.
        let mut interp = pscat::Interp::with_page(40, 20).unwrap();
        interp.run_str(BAR).unwrap();
        let want = interp
            .redraw(&[("value", pscat::host::Value::Real(value))])
            .unwrap();
        assert_eq!(pixels(bar), want.premultiplied_rgba8(), "bar at {value}");

        let mut interp = pscat::Interp::with_page(60, 60).unwrap();
        interp.run_str(DISC).unwrap();
        let want = interp
            .redraw(&[("r", pscat::host::Value::Real(value * 25.0))])
            .unwrap();
        assert_eq!(pixels(disc), want.premultiplied_rgba8(), "disc at {value}");
    }
    close(bar);
    close(disc);
}

#[test]
fn the_pixels_match_the_pscat_command_for_the_same_input() {
    let dir = common::scratch_dir("capi");
    let file = dir.join("bar.ps");
    std::fs::write(&file, BAR).unwrap();
    let png = dir.join("bar.png");
    let out = Command::new(env!("CARGO_BIN_EXE_pscat"))
        .args(["--call", "redraw", "--define", "value=0.7", "--png"])
        .arg(&png)
        .arg(&file)
        .stdin(Stdio::null())
        .output_deadline()
        .expect("spawn pscat");
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let want = tiny_skia::Pixmap::load_png(&png).expect("a PNG");

    let h = open(Some(&page(40, 20)));
    assert_eq!(run(h, BAR), PSCAT_OK);
    assert_eq!(define(h, "value", 0.7), PSCAT_OK);
    assert_eq!(call(h, "redraw"), PSCAT_OK);
    assert_eq!((want.width(), want.height()), (40, 20));
    assert_eq!(pixels(h), want.data());
    // Straight RGBA by copy: the same bytes for this opaque page.
    let size = unsafe { pscat_copy_pixels(h, null_mut(), 0) };
    assert_eq!(size, 40 * 20 * 4);
    let mut buf = vec![0u8; size];
    assert_eq!(
        unsafe { pscat_copy_pixels(h, buf.as_mut_ptr(), size) },
        size
    );
    assert_eq!(buf, want.data());
    close(h);
}

#[test]
fn copy_pixels_is_straight_unless_asked_for_premultiplied() {
    // Blue at half coverage on a clear page: premultiplied (0, 0, 128, 128),
    // straight (0, 0, 255, 128).
    let program = "0 0 1 setrgbcolor 0.5 setalpha 0 0 2 2 rectfill";
    let mut copies = Vec::new();
    for flags in [PSCAT_TRANSPARENT, PSCAT_TRANSPARENT | PSCAT_PREMULTIPLIED] {
        let h = open(Some(&PscatOptions {
            flags,
            ..page(2, 2)
        }));
        assert_eq!(run(h, program), PSCAT_OK, "{}", error_text(h));
        let mut buf = [0u8; 16];
        assert_eq!(unsafe { pscat_copy_pixels(h, buf.as_mut_ptr(), 16) }, 16);
        // Too small a buffer is not written.
        let mut small = [7u8; 8];
        assert_eq!(unsafe { pscat_copy_pixels(h, small.as_mut_ptr(), 8) }, 16);
        assert_eq!(small, [7u8; 8]);
        // pscat_pixels is the premultiplied canvas whatever the flag.
        let live = pixels(h);
        copies.push((buf, live));
        close(h);
    }
    let (straight, live) = &copies[0];
    let (premultiplied, _) = &copies[1];
    assert_eq!(&premultiplied[..], &live[..]);
    let a = live[3];
    assert!(a > 0 && a < 255, "half coverage expected, alpha {a}");
    assert_eq!(&straight[..4], &[0, 0, 255, a]);
    assert_eq!(&premultiplied[..4], &[0, 0, a, a]);
}

#[test]
fn null_closed_and_foreign_pointers_are_refused_without_being_touched() {
    let mut not_a_handle = 0u64;
    let fake = (&mut not_a_handle as *mut u64).cast::<PscatInterp>();
    for h in [null_mut(), fake] {
        assert_eq!(run(h, "1"), PSCAT_BAD_HANDLE);
        assert_eq!(call(h, "redraw"), PSCAT_BAD_HANDLE);
        assert_eq!(define(h, "x", 1.0), PSCAT_BAD_HANDLE);
        assert_eq!(unsafe { pscat_init(h, null_mut()) }, PSCAT_BAD_HANDLE);
        assert_eq!(unsafe { pscat_poisoned(h) }, PSCAT_BAD_HANDLE);
        assert_eq!(unsafe { pscat_width(h) }, 0);
        let mut len = 99;
        assert!(unsafe { pscat_pixels(h, &mut len) }.is_null());
        assert_eq!(len, 0);
        assert_eq!(unsafe { pscat_copy_pixels(h, null_mut(), 0) }, 0);
        assert!(unsafe { pscat_error(h) }.is_null());
        assert!(unsafe { pscat_error_text(h) }.is_null());
        assert!(unsafe { pscat_output(h, &mut len) }.is_null());
    }
    assert_eq!(not_a_handle, 0);
    assert_eq!(unsafe { pscat_close(null_mut()) }, PSCAT_OK);
    assert_eq!(unsafe { pscat_close(fake) }, PSCAT_BAD_HANDLE);

    let h = open(None);
    close(h);
    assert_eq!(run(h, "1"), PSCAT_BAD_HANDLE);
    assert_eq!(unsafe { pscat_close(h) }, PSCAT_BAD_HANDLE);
}

#[test]
fn a_handle_refuses_calls_from_another_thread() {
    let h = open(None);
    assert_eq!(run(h, "/x 1 def"), PSCAT_OK);
    let addr = h as usize;
    let (status, close_status, width) = std::thread::spawn(move || {
        let h = addr as *mut PscatInterp;
        (run(h, "/x 2 def"), unsafe { pscat_close(h) }, unsafe {
            pscat_width(h)
        })
    })
    .join()
    .unwrap();
    assert_eq!(status, PSCAT_WRONG_THREAD);
    assert_eq!(close_status, PSCAT_WRONG_THREAD);
    assert_eq!(width, 0);
    // Still open, still its own: x was not redefined.
    assert_eq!(run(h, "x 1 ne { stop } if"), PSCAT_OK);
    close(h);
}

#[test]
fn a_refused_call_carries_no_details_of_an_earlier_run() {
    let h = open(None);
    assert_eq!(
        run(h, "/notproc 3 def\n/boom { 1 0 div } def\nboom"),
        PSCAT_ERROR
    );
    let err = error(h);
    assert_eq!(err["kind"], "undefinedresult");
    assert_eq!(err["command"], "div");
    assert!(error_text(h).starts_with("%%[ Error: undefinedresult; OffendingCommand: div"));

    assert_eq!(call(h, "nosuchproc"), PSCAT_ERROR);
    let err = error(h);
    assert_eq!(err["kind"], "undefined");
    assert_eq!(err["command"], "nosuchproc");
    assert_eq!(err["line"], serde_json::Value::Null);
    assert_eq!(err["backtrace"], serde_json::json!([]));
    assert_eq!(
        error_text(h),
        "%%[ Error: undefined; OffendingCommand: nosuchproc ]%%"
    );

    assert_eq!(call(h, "notproc"), PSCAT_ERROR);
    assert_eq!(error(h)["kind"], "typecheck");

    // A success clears the error.
    assert_eq!(run(h, "1 pop"), PSCAT_OK);
    no_error(h);
    close(h);
}

#[test]
fn bad_arguments_are_refused_and_change_nothing() {
    let h = open(None);
    assert_eq!(run(h, "/x 1 def"), PSCAT_OK);
    assert_eq!(unsafe { pscat_define_number(h, null(), 1.0) }, PSCAT_ERROR);
    assert_eq!(error(h)["kind"], "argument");
    let bad = [0xffu8, 0];
    assert_eq!(
        unsafe { pscat_define_number(h, bad.as_ptr().cast::<c_char>(), 1.0) },
        PSCAT_ERROR
    );
    assert_eq!(error(h)["message"], "name is not UTF-8");
    assert_eq!(define(h, "x", f64::NAN), PSCAT_ERROR);
    assert_eq!(define(h, "x", f64::INFINITY), PSCAT_ERROR);
    let name = CString::new("x").unwrap();
    let values = [1.0, f64::NAN];
    assert_eq!(
        unsafe { pscat_define_numbers(h, name.as_ptr(), values.as_ptr(), 2) },
        PSCAT_ERROR
    );
    assert_eq!(unsafe { pscat_run(h, null(), 3) }, PSCAT_ERROR);
    assert_eq!(unsafe { pscat_call(h, null()) }, PSCAT_ERROR);
    // Still 1: no refused call defined anything.
    assert_eq!(run(h, "x 1 ne { stop } if"), PSCAT_OK);
    // NULL with length 0 is an empty program.
    assert_eq!(unsafe { pscat_run(h, null(), 0) }, PSCAT_OK);
    close(h);
}

#[test]
fn every_define_reaches_the_program() {
    let h = open(None);
    let n = |s: &str| CString::new(s).unwrap();
    unsafe {
        assert_eq!(pscat_define_int(h, n("i").as_ptr(), -7), PSCAT_OK);
        assert_eq!(pscat_define_bool(h, n("b").as_ptr(), 2), PSCAT_OK);
        let s = b"a\0b";
        assert_eq!(
            pscat_define_string(h, n("s").as_ptr(), s.as_ptr().cast(), 3),
            PSCAT_OK
        );
        let v = [0.5, 2.0];
        assert_eq!(
            pscat_define_numbers(h, n("v").as_ptr(), v.as_ptr(), 2),
            PSCAT_OK
        );
        assert_eq!(
            pscat_define_numbers(h, n("e").as_ptr(), null(), 0),
            PSCAT_OK
        );
    }
    assert_eq!(define(h, "r", 1.5), PSCAT_OK);
    let check = "i type /integertype ne { stop } if  i -7 ne { stop } if
                 b true ne { stop } if
                 s length 3 ne { stop } if  s 1 get 0 ne { stop } if
                 v length 2 ne { stop } if  v 1 get 2 ne { stop } if
                 e length 0 ne { stop } if
                 r 1.5 ne { stop } if";
    assert_eq!(run(h, check), PSCAT_OK, "{}", error_text(h));
    close(h);
}

#[test]
fn init_runs_once_when_the_program_has_one() {
    let h = open(None);
    assert_eq!(run(h, "/init { /table [ 1 2 3 ] def } def"), PSCAT_OK);
    let mut ran = -1;
    assert_eq!(unsafe { pscat_init(h, &mut ran) }, PSCAT_OK);
    assert_eq!(ran, 1);
    assert_eq!(run(h, "table length 3 ne { stop } if"), PSCAT_OK);
    close(h);

    let h = open(None);
    let mut ran = -1;
    assert_eq!(unsafe { pscat_init(h, &mut ran) }, PSCAT_OK);
    assert_eq!(ran, 0);
    assert_eq!(run(h, "/init 5 def"), PSCAT_OK);
    assert_eq!(unsafe { pscat_init(h, &mut ran) }, PSCAT_ERROR);
    assert_eq!(error(h)["kind"], "typecheck");
    close(h);
}

#[test]
fn limits_stop_a_run_or_a_call_and_the_handle_goes_on() {
    let h = open(Some(&PscatOptions {
        max_steps: 10_000,
        ..options()
    }));
    assert_eq!(run(h, "{ } loop"), PSCAT_ERROR);
    let err = error(h);
    assert_eq!(err["kind"], "limitexceeded");
    assert_eq!(err["limit"], "steps");
    // Each call has the whole budget again.
    assert_eq!(run(h, "/redraw { { } loop } def"), PSCAT_OK);
    assert_eq!(call(h, "redraw"), PSCAT_ERROR);
    assert_eq!(error(h)["limit"], "steps");
    assert_eq!(run(h, "1 1 add pop"), PSCAT_OK);
    close(h);

    let h = open(Some(&PscatOptions {
        timeout_ms: 50,
        ..options()
    }));
    assert_eq!(run(h, "{ } loop"), PSCAT_ERROR);
    assert_eq!(error(h)["limit"], "time");
    assert_eq!(run(h, "1 1 add pop"), PSCAT_OK);
    close(h);
}

#[test]
fn a_step_limit_read_after_the_program_finished_says_it_completed() {
    // #1736: every object ran, and the count is over the cap.
    let h = open(Some(&PscatOptions {
        max_steps: 10,
        ..options()
    }));
    assert_eq!(run(h, "1 pop 1 pop 1 pop 1 pop 1 pop 1"), PSCAT_ERROR);
    let err = error(h);
    assert_eq!(err["limit"], "steps");
    assert_eq!(err["completed"], true);
    assert_eq!(run(h, "{ } loop"), PSCAT_ERROR);
    assert_eq!(error(h)["completed"], false);
    assert_eq!(run(h, "1 0 div"), PSCAT_ERROR);
    assert_eq!(error(h)["completed"], false);
    close(h);
}

#[test]
fn the_largest_limits_are_accepted_and_do_not_overflow() {
    let h = open(Some(&PscatOptions {
        max_steps: u64::MAX,
        timeout_ms: u64::MAX,
        ..options()
    }));
    assert_eq!(run(h, "1 pop (x) print"), PSCAT_OK, "{}", error_text(h));
    assert_eq!(run(h, "/redraw { 0 0 10 10 rectfill } def"), PSCAT_OK);
    assert_eq!(call(h, "redraw"), PSCAT_OK, "{}", error_text(h));
    close(h);
}

#[test]
fn reads_can_be_confined_and_bad_options_refuse_to_open() {
    let root = common::scratch_dir("capi-roots");
    std::fs::write(root.join("inside.ps"), "/inside true def").unwrap();
    let root_c = CString::new(root.to_str().unwrap()).unwrap();
    let root_list = [root_c.as_ptr()];
    let h = open(Some(&PscatOptions {
        flags: PSCAT_CONFINE_READS,
        read_roots: root_list.as_ptr(),
        read_root_count: 1,
        ..options()
    }));
    let this_file = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/capi.rs");
    let outside = format!("({}) (r) file", common::ps_path(&this_file));
    assert_eq!(run(h, &outside), PSCAT_ERROR);
    assert_eq!(error(h)["kind"], "invalidfileaccess");
    let inside = format!("({}) run inside", common::ps_path(&root.join("inside.ps")));
    assert_eq!(run(h, &inside), PSCAT_OK, "{}", error_text(h));
    // The embedded lib/ stays readable.
    assert_eq!(
        run(h, "(lib/functional.ps) run"),
        PSCAT_OK,
        "{}",
        error_text(h)
    );
    close(h);

    // No roots at all: nothing on disk, still the embedded lib/.
    let h = open(Some(&PscatOptions {
        flags: PSCAT_CONFINE_READS,
        ..options()
    }));
    assert_eq!(run(h, &outside), PSCAT_ERROR);
    assert_eq!(
        run(h, "(lib/functional.ps) run"),
        PSCAT_OK,
        "{}",
        error_text(h)
    );
    close(h);

    let missing = CString::new("/no/such/directory/for/pscat").unwrap();
    let roots = [missing.as_ptr()];
    let refused = [
        PscatOptions {
            flags: PSCAT_CONFINE_READS,
            read_roots: roots.as_ptr(),
            read_root_count: 1,
            ..options()
        },
        PscatOptions {
            read_roots: roots.as_ptr(),
            read_root_count: 1,
            ..options()
        },
        PscatOptions {
            flags: 64,
            ..options()
        },
        PscatOptions {
            reserved: [0, 1, 0, 0],
            ..options()
        },
        page(40, 0),
        PscatOptions {
            scale: -1.0,
            ..options()
        },
        PscatOptions {
            scale: f64::NAN,
            ..options()
        },
        page(9000, 10),
    ];
    for opts in &refused {
        let h = unsafe { pscat_open(opts) };
        assert!(h.is_null(), "{opts:?} opened");
        assert!(open_error().starts_with("options: "), "{}", open_error());
    }
    // A good open clears the reason.
    let h = open(None);
    assert_eq!(open_error(), "");
    close(h);
}

#[test]
fn output_is_captured_per_call_when_asked() {
    let h = open(Some(&PscatOptions {
        flags: PSCAT_CAPTURE_OUTPUT,
        ..options()
    }));
    let read = |h| {
        let mut len = 0usize;
        let p = unsafe { pscat_output(h, &mut len) };
        assert!(!p.is_null());
        unsafe { std::slice::from_raw_parts(p, len) }.to_vec()
    };
    assert_eq!(run(h, "(hello) = 42 ="), PSCAT_OK);
    assert_eq!(read(h), b"hello\n42\n");
    assert_eq!(read(h), b"");
    assert_eq!(run(h, "(again) print"), PSCAT_OK);
    assert_eq!(read(h), b"again");
    close(h);
}

#[test]
fn shown_text_comes_back_as_json_per_call() {
    let h = open(Some(&page(200, 100)));
    let program = "/Helvetica findfont 20 scalefont setfont
                   /redraw { 10 40 moveto label show } def";
    assert_eq!(run(h, program), PSCAT_OK);
    let label = CString::new("label").unwrap();
    let read = |h| {
        let mut json: *const c_char = null();
        assert_eq!(unsafe { pscat_shown_text(h, &mut json) }, PSCAT_OK);
        let text = unsafe { CStr::from_ptr(json) }.to_str().unwrap();
        serde_json::from_str::<serde_json::Value>(text).unwrap()
    };
    // Off by default: nothing is recorded.
    let s = b"Hello";
    unsafe { pscat_define_string(h, label.as_ptr(), s.as_ptr().cast(), s.len()) };
    assert_eq!(call(h, "redraw"), PSCAT_OK);
    assert_eq!(read(h)["strings"], serde_json::json!([]));

    assert_eq!(unsafe { pscat_set_text_recording(h, 1) }, PSCAT_OK);
    assert_eq!(call(h, "redraw"), PSCAT_OK);
    let doc = read(h);
    assert_eq!(
        (doc["width"].as_u64(), doc["height"].as_u64()),
        (Some(200), Some(100))
    );
    let strings = doc["strings"].as_array().unwrap();
    assert_eq!(strings.len(), 1);
    assert_eq!(strings[0]["text"], "Hello");
    assert_eq!(strings[0]["font"], "Helvetica");
    // The shared builder (#1652): angle, ink and the pages beside the strings.
    assert_eq!(strings[0]["angle"], 0.0);
    assert_eq!(strings[0]["ink"].as_array().map(Vec::len), Some(4));
    assert_eq!(doc["pages"][0]["strings"], doc["strings"]);
    let b: Vec<f64> = strings[0]["box"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_f64().unwrap())
        .collect();
    // From x = 10, around the baseline 60 pixels down from the top.
    assert!(b[0] == 10.0 && b[1] < 60.0 && b[3] > 60.0, "{b:?}");

    // Each call is its own picture: a new label replaces the old one.
    let s = b"Bye \"now\"";
    unsafe { pscat_define_string(h, label.as_ptr(), s.as_ptr().cast(), s.len()) };
    assert_eq!(call(h, "redraw"), PSCAT_OK);
    let doc = read(h);
    assert_eq!(doc["strings"].as_array().unwrap().len(), 1);
    assert_eq!(doc["strings"][0]["text"], "Bye \"now\"");

    assert_eq!(unsafe { pscat_clear_shown_text(h) }, PSCAT_OK);
    assert_eq!(read(h)["strings"], serde_json::json!([]));
    assert_eq!(unsafe { pscat_shown_text(h, null_mut()) }, PSCAT_ERROR);
    assert_eq!(error(h)["kind"], "argument");
    assert_eq!(
        unsafe { pscat_shown_text(null_mut(), null_mut()) },
        PSCAT_BAD_HANDLE
    );
    close(h);
}

#[test]
fn the_version_is_the_crate_version() {
    let v = unsafe { CStr::from_ptr(pscat_version()) };
    assert_eq!(v.to_str().unwrap(), env!("CARGO_PKG_VERSION"));
}

/// Every function the header declares is exported, and every export is
/// declared, so the two cannot drift apart unnoticed.
#[test]
fn the_header_and_the_exports_name_the_same_functions() {
    let root = env!("CARGO_MANIFEST_DIR");
    let header = std::fs::read_to_string(format!("{root}/include/pscat.h")).unwrap();
    let source = std::fs::read_to_string(format!("{root}/src/capi.rs")).unwrap();
    let names = |text: &str, marker: &str| -> std::collections::BTreeSet<String> {
        text.lines()
            .filter_map(|line| {
                let at = line.find(marker)? + marker.len();
                let rest = &line[at..];
                let end = rest.find('(')?;
                let name = rest[..end].trim().trim_start_matches('*');
                name.starts_with("pscat_").then(|| name.to_string())
            })
            .collect()
    };
    // C declarations: `<type> *?pscat_name(`, on lines that are not
    // comments; the name is the last word before the `(`.
    let declared: std::collections::BTreeSet<String> = header
        .lines()
        .filter(|l| !l.trim_start().starts_with('*') && !l.trim_start().starts_with("/*"))
        .filter_map(|l| {
            let head = &l[..l.find('(')?];
            let mut words = head.split(|c: char| c.is_whitespace() || c == '*');
            let name = words.next_back()?;
            let has_type = words.any(|w| !w.is_empty());
            (has_type && name.starts_with("pscat_")).then(|| name.to_string())
        })
        .collect();
    let exported = names(&source, "extern \"C\" fn ");
    assert!(declared.len() >= 18, "{declared:?}");
    assert_eq!(declared, exported);
}
