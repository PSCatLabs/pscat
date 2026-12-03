//! The shared skip rules for Ghostscript (issue #985, `common::gs_decision`),
//! poppler (issue #1206, `common::poppler_decision`) and pipe capacity (issue
//! #1646, `common::pipe_decision`).

mod common;

#[test]
fn gs_present_runs_the_check_whether_or_not_it_is_required() {
    assert_eq!(common::gs_decision(true, false), Ok(true));
    assert_eq!(common::gs_decision(true, true), Ok(true));
}

#[test]
fn gs_missing_skips_when_not_required() {
    assert_eq!(common::gs_decision(false, false), Ok(false));
}

#[test]
fn gs_missing_is_an_error_when_required() {
    let why = common::gs_decision(false, true).expect_err("required gs must not skip");
    assert!(why.contains("PSCAT_REQUIRE_GS"), "{why}");
}

#[test]
fn log_keys_keep_same_named_tests_in_different_suites_apart() {
    use std::path::Path;
    let name = "ghostscript_prints_the_pinned_lines";
    let a = common::gs_log_key(Some(Path::new("/t/deps/clipsave-1a2b3c4d5e6f7a8b")), name);
    let b = common::gs_log_key(Some(Path::new("/t/deps/grestore_boundary-0f9e8d7c")), name);
    assert_eq!(a, "clipsave::ghostscript_prints_the_pinned_lines");
    assert_eq!(b, "grestore_boundary::ghostscript_prints_the_pinned_lines");
    assert_ne!(a, b);
    // Windows adds `.exe`; `file_stem` drops it before the hash.
    let w = common::gs_log_key(Some(Path::new("C:/t/deps/clipsave-1a2b3c.exe")), name);
    assert_eq!(w, "clipsave::ghostscript_prints_the_pinned_lines");
    // A name with a non-hash dash keeps it; no exe falls back clearly.
    assert_eq!(
        common::gs_log_key(Some(Path::new("/t/my-suite")), "t"),
        "my-suite::t"
    );
    assert_eq!(common::gs_log_key(None, "t"), "(unknown suite)::t");
}

#[test]
fn poppler_present_runs_the_check_whether_or_not_it_is_required() {
    assert_eq!(common::poppler_decision(true, false), Ok(true));
    assert_eq!(common::poppler_decision(true, true), Ok(true));
}

#[test]
fn poppler_missing_skips_when_not_required() {
    assert_eq!(common::poppler_decision(false, false), Ok(false));
}

#[test]
fn poppler_missing_is_an_error_when_required() {
    let why = common::poppler_decision(false, true).expect_err("required poppler must not skip");
    assert!(why.contains("PSCAT_REQUIRE_POPPLER"), "{why}");
}

#[test]
fn a_pipe_that_holds_enough_runs_the_test_whether_or_not_it_is_required() {
    for require in [false, true] {
        assert_eq!(common::pipe_decision(65536, 65536, require), Ok(true));
        assert_eq!(common::pipe_decision(1 << 20, 65536, require), Ok(true));
    }
}

#[test]
fn a_pipe_too_small_skips_when_not_required() {
    assert_eq!(common::pipe_decision(512, 65536, false), Ok(false));
}

#[test]
fn a_pipe_too_small_is_an_error_when_required() {
    let why = common::pipe_decision(512, 65536, true).expect_err("required pipes must not skip");
    assert!(why.contains("PSCAT_REQUIRE_PIPE_TESTS"), "{why}");
    assert!(why.contains("512") && why.contains("65536"), "{why}");
}
