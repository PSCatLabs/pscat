//! A command-line argument that is not UTF-8 (#1597): a file name is bytes on
//! Unix, so one renders, and a flag value that has to be text is a usage error
//! (status 2), never a panic.

#![cfg(unix)]

use std::ffi::OsStr;
use std::os::unix::ffi::OsStrExt as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

mod common;
use common::CommandDeadline as _;

const BIN: &str = env!("CARGO_BIN_EXE_pscat");

fn bytes(b: &[u8]) -> &OsStr {
    OsStr::from_bytes(b)
}

fn pscat(args: &[&OsStr]) -> Output {
    Command::new(BIN)
        .args(args)
        .stdin(Stdio::null())
        .output_deadline()
        .expect("spawn pscat")
}

fn stderr(out: &Output) -> String {
    String::from_utf8_lossy(&out.stderr).into_owned()
}

/// Make `dir/name` with `contents`. `None` where the file system refuses a
/// name that is not UTF-8 (macOS's APFS does, with EILSEQ); on Linux that is a
/// failure, because the test would otherwise prove nothing there.
fn make_file(dir: &Path, name: &[u8], contents: &str) -> Option<PathBuf> {
    let path = dir.join(OsStr::from_bytes(name));
    match std::fs::write(&path, contents) {
        Ok(()) => Some(path),
        Err(e) if cfg!(target_os = "linux") => {
            panic!("a Linux file system takes any name but a slash and NUL: {e}")
        }
        Err(e) => {
            eprintln!("skipped: this file system refuses a non-UTF-8 file name: {e}");
            None
        }
    }
}

/// The run ended with the usage status, said why, and did not panic.
fn assert_usage_error(out: &Output, what: &str) {
    let err = stderr(out);
    assert_eq!(out.status.code(), Some(2), "{what}: {err}");
    assert!(err.contains("is not valid UTF-8"), "{what}: {err}");
    assert!(!err.contains("panicked"), "{what}: {err}");
}

#[test]
fn a_non_utf8_file_name_exists_and_renders() {
    let dir = common::scratch_dir("pscat-non-utf8");
    let Some(program) = make_file(
        &dir,
        b"prog-\xff\xfe.ps",
        "1 0 0 setrgbcolor 0 0 40 20 rectfill",
    ) else {
        return;
    };
    let png = dir.join(OsStr::from_bytes(b"out-\xff.png"));
    let out = pscat(&[
        OsStr::new("--page"),
        OsStr::new("40x20"),
        OsStr::new("--png"),
        png.as_os_str(),
        program.as_os_str(),
    ]);
    let err = stderr(&out);
    assert!(out.status.success(), "{err}");
    assert!(err.contains("pscat: wrote"), "{err}");
    assert!(!err.contains("panicked"), "{err}");
    let pixmap = tiny_skia::Pixmap::load_png(&png).expect("the PNG named by bytes");
    assert_eq!(&pixmap.data()[..4], &[255, 0, 0, 255]);

    // Several pages: every page is numbered from the same bytes.
    let two = make_file(
        &dir,
        b"two-\xff.ps",
        "0 0 10 10 rectfill showpage 0 0 10 10 rectfill showpage",
    )
    .unwrap();
    let pages = dir.join(OsStr::from_bytes(b"pg-\xff.png"));
    let out = pscat(&[
        OsStr::new("--page"),
        OsStr::new("10x10"),
        OsStr::new("--png"),
        pages.as_os_str(),
        two.as_os_str(),
    ]);
    assert!(out.status.success(), "{}", stderr(&out));
    for n in ["001", "002"] {
        let name = [&b"pg-\xff-"[..], n.as_bytes(), b".png"].concat();
        assert!(dir.join(OsStr::from_bytes(&name)).exists(), "page {n}");
    }

    // SVG and PDF, each its own file with its own first bytes.
    for (flag, name, magic) in [
        ("--svg", &b"doc-\xff.svg"[..], &b"<"[..]),
        ("--pdf", &b"doc-\xff.pdf"[..], &b"%PDF"[..]),
    ] {
        let target = dir.join(OsStr::from_bytes(name));
        let out = pscat(&[OsStr::new(flag), target.as_os_str(), program.as_os_str()]);
        assert!(out.status.success(), "{flag}: {}", stderr(&out));
        let written = std::fs::read(&target).unwrap_or_else(|e| panic!("{flag}: {e}"));
        assert!(
            written.starts_with(magic),
            "{flag}: {:?}",
            &written[..8.min(written.len())]
        );
    }
}

/// `--read-root`, `--allow-write` and `--bands` take a directory whose name is
/// not UTF-8 (they used to refuse one with "not a UTF-8 path" under `--bands`).
#[test]
fn a_non_utf8_directory_is_a_read_root_and_a_write_root_also_with_bands() {
    let dir = common::scratch_dir("pscat-non-utf8-root");
    let root = dir.join(OsStr::from_bytes(b"root-\xff"));
    if let Err(e) = std::fs::create_dir(&root) {
        if cfg!(target_os = "linux") {
            panic!("a Linux file system takes any name but a slash and NUL: {e}");
        }
        eprintln!("skipped: this file system refuses a non-UTF-8 name: {e}");
        return;
    }
    std::fs::write(root.join("data.txt"), "hello").unwrap();
    let program = dir.join("roots.ps");
    std::fs::write(
        &program,
        "(data.txt) (r) file 5 string readstring pop (hello) eq not { 1 0 div } if \
         (out.txt) (w) file dup (written) writestring closefile 0 0 20 20 rectfill",
    )
    .unwrap();
    for extra in [
        &[][..],
        &["--bands", "2", "--png", "o.png", "--page", "20x20"][..],
    ] {
        let _ = std::fs::remove_file(root.join("out.txt"));
        let out = Command::new(BIN)
            .current_dir(&root)
            .args(["--headless", "--read-root"])
            .arg(&root)
            .arg("--allow-write")
            .arg(&root)
            .args(extra)
            .arg(&program)
            .stdin(Stdio::null())
            .output_deadline()
            .expect("spawn pscat");
        assert!(out.status.success(), "{extra:?}: {}", stderr(&out));
        assert_eq!(
            std::fs::read(root.join("out.txt")).unwrap(),
            b"written",
            "{extra:?}"
        );
    }
}

#[test]
fn a_non_utf8_file_name_that_is_missing_is_an_error_not_a_panic() {
    let out = pscat(&[OsStr::new("--headless"), bytes(b"/no/such/\xff.ps")]);
    let err = stderr(&out);
    assert_eq!(out.status.code(), Some(1), "{err}");
    assert!(err.contains("cannot read"), "{err}");
    assert!(!err.contains("panicked"), "{err}");
    // As the issue wrote it.
    let out = pscat(&[bytes(b"\xff"), OsStr::new("--headless")]);
    assert!(!stderr(&out).contains("panicked"), "{}", stderr(&out));
    assert_eq!(out.status.code(), Some(1));
}

#[test]
fn a_non_utf8_flag_value_is_a_usage_error() {
    let cases: &[(&str, &[&[u8]])] = &[
        ("--dpi", &[b"--dpi", b"7\xff", b"-e", b"1"]),
        ("-e", &[b"-e", b"(\xff) ="]),
        ("--max-steps", &[b"--max-steps", b"\xff", b"-e", b"1"]),
        ("--page", &[b"--page", b"\xffx2", b"-e", b"1"]),
        ("--clock", &[b"--clock", b"fixed:\xff", b"-e", b"1"]),
        (
            "--sweep",
            &[b"--sweep", b"a=\xff", b"--png", b"o.png", b"-"],
        ),
        ("--capabilities", &[b"--capabilities", b"--name", b"\xff"]),
        (
            "--profile-json",
            &[b"--profile-json", b"p\xff.json", b"-e", b"1"],
        ),
        ("an option", &[b"--\xff", b"-e", b"1"]),
    ];
    for (what, args) in cases {
        let args: Vec<&OsStr> = args.iter().map(|a| bytes(a)).collect();
        assert_usage_error(&pscat(&args), what);
    }
}

#[test]
fn a_non_utf8_define_value_is_a_usage_error() {
    // `--define` takes text (#1564): a name is an identifier and a value is
    // an integer, a real or a string.
    for define in [&b"v=\xff"[..], b"\xff=1", b"v=1\xff"] {
        let out = pscat(&[
            OsStr::new("--call"),
            OsStr::new("redraw"),
            OsStr::new("--define"),
            bytes(define),
            OsStr::new("-e"),
            OsStr::new("/redraw {} def"),
        ]);
        assert_usage_error(&out, "--define");
        assert!(stderr(&out).contains("--define"), "{}", stderr(&out));
    }
    // The same flag with text still draws.
    let out = pscat(&[
        OsStr::new("--call"),
        OsStr::new("redraw"),
        OsStr::new("--define"),
        OsStr::new("v=é"),
        OsStr::new("-e"),
        OsStr::new("/v 0 def /redraw {} def"),
    ]);
    assert!(out.status.success(), "{}", stderr(&out));
}

#[test]
fn every_subcommand_refuses_a_non_utf8_argument_with_status_2() {
    // The first argument that follows the name: a value, or a stray word.
    for cmd in [
        "handwrite",
        "typewrite",
        "photo-etch",
        "chalk",
        "sheet",
        "lib",
        "fonts",
        "mcp",
    ] {
        let arg_sets: [&[&[u8]]; 3] = [&[b"\xff"], &[b"-o", b"x\xff.png"], &[b"--dpi", b"\xff"]];
        for args in arg_sets {
            let mut argv: Vec<&OsStr> = vec![OsStr::new(cmd)];
            argv.extend(args.iter().map(|a| bytes(a)));
            assert_usage_error(&pscat(&argv), &format!("{cmd} {args:?}"));
        }
    }
}

#[test]
fn a_subcommand_name_is_not_a_file_name_that_is_not_utf8() {
    // `handwrite` followed by bytes is the subcommand's error; bytes alone
    // are an input file, not a subcommand.
    let out = pscat(&[bytes(b"handwrit\xff"), OsStr::new("--headless")]);
    let err = stderr(&out);
    assert!(err.contains("cannot read"), "{err}");
}

#[test]
fn the_pscat_mcp_binary_refuses_a_non_utf8_argument_with_status_2() {
    let out = Command::new(env!("CARGO_BIN_EXE_pscat-mcp"))
        .arg(bytes(b"--timeout=\xff"))
        .stdin(Stdio::null())
        .output_deadline()
        .expect("spawn pscat-mcp");
    assert_usage_error(&out, "pscat-mcp");
}
