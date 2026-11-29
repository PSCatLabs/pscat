//! `pscat lib install` and `pscat lib list` (issue #1056): a library of your
//! own, copied where `(lib/NAME/x.ps) run` finds it from any directory.
//! Every run gets `PSCAT_HOME` (or `HOME`) pointed at a scratch directory, so
//! nothing here touches the real per-user data directory. The MCP side is in
//! `tests/mcp.rs`.

mod common;
use common::CommandDeadline as _;

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

const BIN: &str = env!("CARGO_BIN_EXE_pscat");

/// `pscat ARGS` in `cwd`, installing into `$PSCAT_HOME = home`.
fn pscat(home: &Path, cwd: &Path, args: &[&str]) -> Output {
    base_command(cwd)
        .env("PSCAT_HOME", home)
        .env("HOME", home.join("unused-home"))
        .args(args)
        .output_deadline()
        .unwrap()
}

/// As [`pscat`] with no `PSCAT_HOME`: the per-user data directory is under
/// `user`.
fn pscat_user(user: &Path, cwd: &Path, args: &[&str]) -> Output {
    base_command(cwd)
        .env("HOME", user)
        .env("APPDATA", user)
        .args(args)
        .output_deadline()
        .unwrap()
}

fn base_command(cwd: &Path) -> Command {
    let mut c = Command::new(BIN);
    c.current_dir(cwd)
        .env_remove("PSCAT_HOME")
        .env_remove("PSCAT_ROOT")
        .env_remove("PSCAT_LIB")
        .env_remove("XDG_DATA_HOME")
        .env("PSCAT_NO_CHECKOUT", "1")
        .env("PSCAT_TRACE_RESOURCES", "1");
    c
}

/// Where the per-user data directory is when `HOME` (`APPDATA`) is `user`.
fn user_data(user: &Path) -> PathBuf {
    if cfg!(windows) {
        user.join("pscat")
    } else if cfg!(target_os = "macos") {
        user.join("Library/Application Support/pscat")
    } else {
        user.join(".local/share/pscat")
    }
}

fn out(o: &Output) -> String {
    String::from_utf8_lossy(&o.stdout).into_owned()
}

fn err(o: &Output) -> String {
    String::from_utf8_lossy(&o.stderr).into_owned()
}

fn ok(o: Output) -> String {
    assert!(
        o.status.success(),
        "stdout: {}\nstderr: {}",
        out(&o),
        err(&o)
    );
    out(&o)
}

/// A package that loads a sibling file from its own directory, by
/// `currentfilename`, and has a file in a subdirectory.
fn make_package(parent: &Path, name: &str) -> PathBuf {
    let dir = parent.join(name);
    std::fs::create_dir_all(dir.join("sub")).unwrap();
    std::fs::write(
        dir.join("main.ps"),
        r"/dirname { dup length { dup 0 eq { pop pop () exit } if
    1 sub 2 copy get 47 eq { 1 add 0 exch getinterval exit } if } loop } def
/concat { /b exch def /a exch def
    a length b length add string dup 0 a putinterval dup a length b putinterval } def
(main: ) print currentfilename =
currentfilename dirname (sib.ps) concat run
currentfilename dirname (sub/deep.ps) concat run
",
    )
    .unwrap();
    std::fs::write(dir.join("sib.ps"), "(sib: ) print currentfilename =\n").unwrap();
    std::fs::write(
        dir.join("sub/deep.ps"),
        "(deep: ) print currentfilename =\n",
    )
    .unwrap();
    std::fs::write(dir.join(".hidden"), "not copied").unwrap();
    dir
}

fn main_lines(name: &str) -> Vec<String> {
    vec![
        format!("main: lib/{name}/main.ps"),
        format!("sib: lib/{name}/sib.ps"),
        format!("deep: lib/{name}/sub/deep.ps"),
    ]
}

fn lines(s: &str) -> Vec<String> {
    s.lines().map(str::to_string).collect()
}

#[test]
fn an_installed_package_loads_from_any_directory() {
    let base = common::scratch_dir("lib-install");
    let home = base.join("home");
    let pkg = make_package(&base.join("src"), "mypkg");
    // The install itself runs from yet another directory.
    let elsewhere = base.join("elsewhere");
    std::fs::create_dir_all(&elsewhere).unwrap();
    let text = ok(pscat(
        &home,
        &elsewhere,
        &["lib", "install", pkg.to_str().unwrap()],
    ));
    let dest = std::fs::canonicalize(home.join("lib/mypkg")).unwrap();
    assert!(text.contains("installed lib/mypkg: 3 files"), "{text}");
    assert!(text.contains(dest.to_str().unwrap()), "{text}");
    assert!(text.contains("(lib/mypkg/main.ps) run"), "{text}");
    assert!(dest.join("sub/deep.ps").is_file());
    assert!(!dest.join(".hidden").exists(), "dotfiles are not copied");

    // Loaded by name from a directory that has no lib/ and no copy of it,
    // and the siblings are found from the name the library was run by.
    let cwd = base.join("run-here");
    std::fs::create_dir_all(&cwd).unwrap();
    let ran = pscat(
        &home,
        &cwd,
        &["--headless", "-e", "(lib/mypkg/main.ps) run"],
    );
    let stderr = err(&ran);
    assert_eq!(lines(&ok(ran)), main_lines("mypkg"), "{stderr}");
    assert!(
        stderr.contains("pscat: resource lib/mypkg/main.ps <- pscat-home ("),
        "{stderr}"
    );

    // The same under read roots, as the MCP server runs every program: the
    // install directory is a read root, and the package is found in it.
    let confined = pscat(
        &home,
        &cwd,
        &[
            "--headless",
            "--read-root",
            home.to_str().unwrap(),
            "-e",
            "(lib/mypkg/main.ps) run",
        ],
    );
    assert_eq!(lines(&ok(confined)), main_lines("mypkg"));
}

#[test]
fn without_pscat_home_it_goes_to_the_per_user_data_directory() {
    let base = common::scratch_dir("lib-install-user");
    let user = base.join("user");
    let pkg = make_package(&base.join("src"), "tool-kit");
    ok(pscat_user(
        &user,
        &base,
        &["lib", "install", pkg.to_str().unwrap()],
    ));
    let dest = user_data(&user).join("lib/tool-kit");
    assert!(dest.join("main.ps").is_file(), "{}", dest.display());
    let cwd = base.join("run-here");
    std::fs::create_dir_all(&cwd).unwrap();
    let ran = pscat_user(
        &user,
        &cwd,
        &["--headless", "-e", "(lib/tool-kit/main.ps) run"],
    );
    assert_eq!(lines(&ok(ran)), main_lines("tool-kit"));
}

#[test]
fn name_overrides_the_directory_name_and_list_shows_packages() {
    let base = common::scratch_dir("lib-list");
    let home = base.join("home");
    let a = make_package(&base.join("src"), "alpha");
    let b = make_package(&base.join("src"), "beta");
    let empty = ok(pscat(&home, &base, &["lib", "list"]));
    assert!(empty.contains("no packages installed"), "{empty}");
    ok(pscat(
        &home,
        &base,
        &["lib", "install", a.to_str().unwrap(), "--name", "zeta"],
    ));
    ok(pscat(
        &home,
        &base,
        &["lib", "install", b.to_str().unwrap()],
    ));
    let list = ok(pscat(&home, &base, &["lib", "list"]));
    let l: Vec<&str> = list.lines().collect();
    assert!(l[0].starts_with("install directory: "), "{list}");
    assert!(l[1].starts_with("lib/beta: 3 files at "), "{list}");
    assert!(l[1].contains(home.join("lib/beta").file_name().unwrap().to_str().unwrap()));
    assert!(l[1].contains("from "), "{list}");
    assert!(l[2].starts_with("lib/zeta: 3 files at "), "{list}");
    assert_eq!(l.len(), 3, "{list}");
    assert!(!home.join("lib/alpha").exists());
    // A hand-made directory is listed, and said not to be ours.
    std::fs::create_dir_all(home.join("lib/mine")).unwrap();
    std::fs::write(home.join("lib/mine/x.ps"), "").unwrap();
    let list = ok(pscat(&home, &base, &["lib", "list"]));
    assert!(
        list.contains("lib/mine: 1 file at") && list.contains("not made by pscat lib install"),
        "{list}"
    );
}

#[test]
fn installing_again_replaces_the_package_without_keeping_stale_files() {
    let base = common::scratch_dir("lib-replace");
    let home = base.join("home");
    let pkg = make_package(&base.join("src"), "mypkg");
    ok(pscat(
        &home,
        &base,
        &["lib", "install", pkg.to_str().unwrap()],
    ));
    let dest = std::fs::canonicalize(home.join("lib/mypkg")).unwrap();
    // The package changes: one file gone, one changed, one new.
    std::fs::remove_file(pkg.join("sib.ps")).unwrap();
    std::fs::write(pkg.join("sub/deep.ps"), "(deep v2)=\n").unwrap();
    std::fs::write(pkg.join("new.ps"), "1 pop\n").unwrap();
    let text = ok(pscat(
        &home,
        &base,
        &["lib", "install", pkg.to_str().unwrap()],
    ));
    assert!(text.contains("replaced lib/mypkg: 3 files"), "{text}");
    assert!(
        text.contains("previous install's 3 files are gone"),
        "{text}"
    );
    assert!(text.contains("removed: sib.ps"), "{text}");
    assert!(!dest.join("sib.ps").exists(), "a stale file was merged in");
    assert_eq!(
        std::fs::read_to_string(dest.join("sub/deep.ps")).unwrap(),
        "(deep v2)=\n"
    );
    assert!(dest.join("new.ps").is_file());
    // No staging or backup left beside it.
    let beside: Vec<_> = std::fs::read_dir(home.join("lib"))
        .unwrap()
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .collect();
    assert_eq!(beside, ["mypkg"]);
    // A directory pscat lib did not make is never replaced.
    std::fs::create_dir_all(home.join("lib/mine")).unwrap();
    std::fs::write(home.join("lib/mine/keep.ps"), "keep").unwrap();
    let o = pscat(
        &home,
        &base,
        &["lib", "install", pkg.to_str().unwrap(), "--name", "mine"],
    );
    assert!(!o.status.success());
    assert!(
        err(&o).contains("not made by pscat lib install"),
        "{}",
        err(&o)
    );
    assert_eq!(
        std::fs::read_to_string(home.join("lib/mine/keep.ps")).unwrap(),
        "keep"
    );
}

/// The required security test: an install cannot create a file that shadows
/// a library built into pscat, by name or by file, in any spelling of the
/// name. (A file in the install directory would outrank the compiled-in
/// copy in the `lib/` search, for the CLI and the MCP server alike.)
#[test]
fn an_install_cannot_shadow_a_built_in_library() {
    let base = common::scratch_dir("lib-shadow");
    let home = base.join("home");
    let pkg = make_package(&base.join("src"), "planted");
    // Files named like built-in ones inside a package are harmless: they
    // are under lib/planted/, not lib/.
    std::fs::write(pkg.join("artkit.ps"), "/PLANTED true def\n").unwrap();

    // Every spelling of a built-in name is refused, and nothing is written.
    let builtins: Vec<&str> = pscat::paths::embedded_names().collect();
    assert!(builtins.contains(&"lib/artkit.ps"));
    let mut names: Vec<String> = vec![
        "artkit".into(),
        "ARTKIT".into(),
        "Artkit".into(),
        "fonts".into(),
        "qr".into(),
        "kernel".into(),
    ];
    for b in &builtins {
        let head = b.strip_prefix("lib/").unwrap().split('/').next().unwrap();
        names.push(head.split('.').next().unwrap().to_string());
    }
    names.sort();
    names.dedup();
    for name in &names {
        let o = pscat(
            &home,
            &base,
            &["lib", "install", pkg.to_str().unwrap(), "--name", name],
        );
        assert!(!o.status.success(), "{name} was accepted: {}", out(&o));
        assert!(err(&o).contains("built into pscat"), "{name}: {}", err(&o));
    }
    // A directory that is called after a built-in library is refused by
    // its own name, too.
    let artkit_dir = make_package(&base.join("src2"), "artkit");
    let o = pscat(
        &home,
        &base,
        &["lib", "install", artkit_dir.to_str().unwrap()],
    );
    assert!(!o.status.success());
    assert!(err(&o).contains("built into pscat"), "{}", err(&o));
    assert!(
        !home.join("lib").exists(),
        "a refused install wrote something"
    );

    // Names that are not one plain component are refused as well.
    for bad in ["..", "../escape", "a/b", ".hidden", "", "x y"] {
        let o = pscat(
            &home,
            &base,
            &["lib", "install", pkg.to_str().unwrap(), "--name", bad],
        );
        assert!(!o.status.success(), "{bad:?} was accepted");
    }
    assert!(!home.join("lib").exists());
    assert!(!home.join("escape").exists() && !base.join("escape").exists());

    // An accepted install lands only under lib/planted/: no file at any
    // compiled-in name, and `(lib/artkit.ps) run` still serves the
    // compiled-in copy, not the file named artkit.ps in the package.
    ok(pscat(
        &home,
        &base,
        &["lib", "install", pkg.to_str().unwrap()],
    ));
    for b in &builtins {
        assert!(
            !home.join(b).exists(),
            "{b} exists under the install directory"
        );
    }
    assert!(home.join("lib/planted/artkit.ps").is_file());
    let cwd = base.join("run-here");
    std::fs::create_dir_all(&cwd).unwrap();
    let o = pscat(
        &home,
        &cwd,
        &[
            "--headless",
            "-e",
            "(lib/artkit.ps) run /PLANTED where { (planted) } { (clean) } ifelse =",
        ],
    );
    let stderr = err(&o);
    assert_eq!(ok(o).trim(), "clean");
    assert!(
        stderr.contains("pscat: resource lib/artkit.ps <- embedded"),
        "{stderr}"
    );
}

#[cfg(unix)]
#[test]
fn symlinks_in_the_source_are_not_copied() {
    let base = common::scratch_dir("lib-symlink");
    let home = base.join("home");
    let pkg = make_package(&base.join("src"), "mypkg");
    let secret = base.join("secret.txt");
    std::fs::write(&secret, "private").unwrap();
    std::os::unix::fs::symlink(&secret, pkg.join("link.ps")).unwrap();
    std::os::unix::fs::symlink(base.join("src"), pkg.join("dirlink")).unwrap();
    let o = pscat(&home, &base, &["lib", "install", pkg.to_str().unwrap()]);
    assert!(
        err(&o).contains("link.ps is a symbolic link"),
        "{}",
        err(&o)
    );
    let text = ok(o);
    assert!(text.contains("installed lib/mypkg: 3 files"), "{text}");
    assert!(!home.join("lib/mypkg/link.ps").exists());
    assert!(!home.join("lib/mypkg/dirlink").exists());
}

#[test]
fn bad_usage_and_overlapping_directories_are_refused() {
    let base = common::scratch_dir("lib-usage");
    let home = base.join("home");
    let pkg = make_package(&base.join("src"), "mypkg");
    for args in [
        &["lib"][..],
        &["lib", "install"],
        &["lib", "list", "extra"],
        &["lib", "nope"],
        &["lib", "install", "a", "b"],
        &["lib", "install", "--bogus"],
        &["lib", "install", "no-such-dir-here"],
        &["lib", "install", "main.ps"],
    ] {
        let o = pscat(&home, &base, args);
        assert!(!o.status.success(), "{args:?}");
    }
    assert!(!home.join("lib").exists());
    // `--help` is not an error.
    assert!(out(&pscat(&home, &base, &["lib", "--help"])).contains("pscat lib install DIR"));
    // The installed copy is not a source to install from, and neither is a
    // directory that holds the install directory.
    ok(pscat(
        &home,
        &base,
        &["lib", "install", pkg.to_str().unwrap()],
    ));
    for from in [home.join("lib/mypkg"), home.join("lib"), home.clone()] {
        let o = pscat(
            &home,
            &base,
            &["lib", "install", from.to_str().unwrap(), "--name", "again"],
        );
        assert!(!o.status.success(), "{}", from.display());
        assert!(err(&o).contains("overlap"), "{}", err(&o));
    }
    assert!(home.join("lib/mypkg/main.ps").is_file());
    // An empty directory has nothing to install.
    let empty = base.join("empty");
    std::fs::create_dir_all(&empty).unwrap();
    let o = pscat(&home, &base, &["lib", "install", empty.to_str().unwrap()]);
    assert!(err(&o).contains("no files"), "{}", err(&o));
}

#[test]
fn help_lists_the_subcommand() {
    let base = common::scratch_dir("lib-help");
    let o = pscat(&base.join("home"), &base, &["--help"]);
    assert!(out(&o).contains("pscat lib install DIR"), "{}", out(&o));
}

/// A crash between building the stage and the swap leaves `.NAME.new-<pid>`
/// (#1344): `list` names it, and the next install removes it.
#[cfg(unix)]
#[test]
fn a_stage_left_by_a_killed_install_is_listed_and_then_swept() {
    let base = common::scratch_dir("lib-stale-stage");
    let home = base.join("home");
    let pkg = make_package(&base.join("src"), "mypkg");
    // A pid that is valid but not running.
    let stale = home.join("lib/.mypkg.new-2000000000");
    std::fs::create_dir_all(&stale).unwrap();
    std::fs::write(stale.join(".pscat-lib-stage"), "pid 2000000000\n").unwrap();
    std::fs::write(stale.join("main.ps"), "half").unwrap();

    let listed = ok(pscat(&home, &base, &["lib", "list"]));
    assert!(
        listed.contains("left by an interrupted install"),
        "{listed}"
    );
    assert!(
        listed.contains("the next pscat lib install removes it"),
        "{listed}"
    );
    assert!(stale.is_dir(), "list must not delete anything");

    let text = ok(pscat(
        &home,
        &base,
        &["lib", "install", pkg.to_str().unwrap()],
    ));
    assert!(
        text.contains("removed") && text.contains(".mypkg.new-2000000000"),
        "{text}"
    );
    assert!(!stale.exists());
    let listed = ok(pscat(&home, &base, &["lib", "list"]));
    assert!(!listed.contains("interrupted"), "{listed}");
    assert!(home.join("lib/mypkg/main.ps").is_file());
}

/// A marker that is a symlink proves nothing (#1344): such a directory is not
/// swept, and `list` says to remove it by hand. A stage whose pid is running is
/// not swept either, whatever its age.
#[cfg(unix)]
#[test]
fn a_linked_marker_or_a_running_pid_keeps_the_stage_and_list_says_so() {
    let base = common::scratch_dir("lib-stale-stage-kept");
    let home = base.join("home");
    let pkg = make_package(&base.join("src"), "mypkg");
    let lib = home.join("lib");
    let outside = base.join("some-file");
    std::fs::create_dir_all(&lib).unwrap();
    std::fs::write(&outside, "x").unwrap();
    let linked = lib.join(".mine.new-2000000000");
    std::fs::create_dir_all(&linked).unwrap();
    std::fs::write(linked.join("precious.txt"), "mine").unwrap();
    std::os::unix::fs::symlink(&outside, linked.join(".pscat-lib-stage")).unwrap();
    // pid 1 is always running.
    let running = lib.join(".other.new-1");
    std::fs::create_dir_all(&running).unwrap();
    std::fs::write(running.join(".pscat-lib-stage"), "pid 1\n").unwrap();

    let listed = ok(pscat(&home, &base, &["lib", "list"]));
    assert!(listed.contains("so remove it by hand"), "{listed}");
    assert!(listed.contains("belongs to a running process"), "{listed}");
    ok(pscat(
        &home,
        &base,
        &["lib", "install", pkg.to_str().unwrap()],
    ));
    assert!(
        linked.join("precious.txt").is_file(),
        "linked-marker dir swept"
    );
    assert!(
        running.join(".pscat-lib-stage").is_file(),
        "running pid's stage swept"
    );
    assert!(outside.is_file());
}

/// How long a `pscat lib list` over a hostile marker may run before the test
/// fails instead of hanging (#1356). A regression blocks forever (FIFO) or
/// allocates without bound (`/dev/zero`); the child is killed at this deadline
/// and the call panics. A real `list` takes milliseconds.
#[cfg(unix)]
const LIST_WATCHDOG: std::time::Duration = std::time::Duration::from_secs(10);

/// `pscat lib list` under [`LIST_WATCHDOG`], which must succeed.
#[cfg(unix)]
fn list_within_watchdog(home: &Path, cwd: &Path) -> String {
    let o = base_command(cwd)
        .env("PSCAT_HOME", home)
        .env("HOME", home.join("unused-home"))
        .args(["lib", "list"])
        .output_within(LIST_WATCHDOG)
        .unwrap();
    ok(o)
}

/// The `.pscat-lib` marker is read with the opener `install` uses (#1356): a
/// FIFO there (no writer, so a plain open blocks forever) is not a marker,
/// and `list` still answers.
#[cfg(unix)]
#[test]
fn a_fifo_marker_does_not_hang_list() {
    let base = common::scratch_dir("lib-list-fifo-marker");
    let home = base.join("home");
    let pkg = home.join("lib/fifopkg");
    std::fs::create_dir_all(&pkg).unwrap();
    std::fs::write(pkg.join("a.ps"), "%!\n").unwrap();
    let fifo = pkg.join(".pscat-lib");
    let c = std::ffi::CString::new(fifo.to_str().unwrap()).unwrap();
    assert_eq!(unsafe { libc::mkfifo(c.as_ptr(), 0o600) }, 0);

    let listed = list_within_watchdog(&home, &base);
    let line = listed
        .lines()
        .find(|l| l.starts_with("lib/fifopkg:"))
        .unwrap_or_else(|| panic!("fifopkg not listed: {listed}"));
    assert!(
        line.ends_with("(not made by pscat lib install)"),
        "{listed}"
    );
}

/// A marker that is a symbolic link to `/dev/zero` is refused, not read: it
/// would otherwise be an endless file (#1356).
#[cfg(unix)]
#[test]
fn a_marker_linked_to_dev_zero_does_not_run_away() {
    let base = common::scratch_dir("lib-list-zero-marker");
    let home = base.join("home");
    let pkg = home.join("lib/zeropkg");
    std::fs::create_dir_all(&pkg).unwrap();
    std::fs::write(pkg.join("a.ps"), "%!\n").unwrap();
    std::os::unix::fs::symlink("/dev/zero", pkg.join(".pscat-lib")).unwrap();

    let listed = list_within_watchdog(&home, &base);
    let line = listed
        .lines()
        .find(|l| l.starts_with("lib/zeropkg:"))
        .unwrap_or_else(|| panic!("zeropkg not listed: {listed}"));
    assert!(
        line.ends_with("(not made by pscat lib install)"),
        "{listed}"
    );
}

#[test]
fn help_mentions_lib_remove() {
    let base = common::scratch_dir("lib-remove-help");
    let home = base.join("home");
    let o = pscat(&home, &base, &["--help"]);
    assert!(out(&o).contains("pscat lib remove NAME"), "{}", out(&o));
    let o = pscat(&home, &base, &["lib", "--help"]);
    assert!(
        out(&o).contains("pscat lib remove NAME [--force]"),
        "{}",
        out(&o)
    );
    let o = pscat(&home, &base, &["lib", "remove", "--help"]);
    assert!(
        o.status.success() && out(&o).contains("remove   delete"),
        "{}",
        out(&o)
    );
}

#[test]
fn remove_deletes_an_installed_package_and_says_how_many_files_went() {
    let base = common::scratch_dir("lib-remove");
    let home = base.join("home");
    let a = make_package(&base.join("src"), "alpha");
    let b = make_package(&base.join("src"), "beta");
    ok(pscat(
        &home,
        &base,
        &["lib", "install", a.to_str().unwrap()],
    ));
    ok(pscat(
        &home,
        &base,
        &["lib", "install", b.to_str().unwrap()],
    ));
    let said = ok(pscat(&home, &base, &["lib", "remove", "alpha"]));
    assert!(
        said.starts_with("removed lib/alpha: 3 files from "),
        "{said}"
    );
    assert!(
        said.contains(home.join("lib").join("alpha").to_str().unwrap()),
        "{said}"
    );
    assert!(!home.join("lib/alpha").exists());
    // The other package is untouched, and the program no longer loads alpha.
    assert!(home.join("lib/beta/main.ps").is_file());
    let list = ok(pscat(&home, &base, &["lib", "list"]));
    assert!(
        list.contains("lib/beta:") && !list.contains("lib/alpha"),
        "{list}"
    );
    let ran = pscat(
        &home,
        &base,
        &["--headless", "-e", "(lib/alpha/main.ps) run"],
    );
    assert!(!ran.status.success());
    let ran = pscat(
        &home,
        &base,
        &["--headless", "-e", "(lib/beta/main.ps) run"],
    );
    assert_eq!(lines(&ok(ran)), main_lines("beta"));
    // The source is not touched, and the name can be installed again.
    assert!(a.join("main.ps").is_file());
    ok(pscat(
        &home,
        &base,
        &["lib", "install", a.to_str().unwrap()],
    ));
    let ran = pscat(
        &home,
        &base,
        &["--headless", "-e", "(lib/alpha/main.ps) run"],
    );
    assert_eq!(lines(&ok(ran)), main_lines("alpha"));
    // One file is "1 file".
    let one = base.join("src/one");
    std::fs::create_dir_all(&one).unwrap();
    std::fs::write(one.join("x.ps"), "").unwrap();
    ok(pscat(
        &home,
        &base,
        &["lib", "install", one.to_str().unwrap()],
    ));
    let said = ok(pscat(&home, &base, &["lib", "remove", "one"]));
    assert!(said.starts_with("removed lib/one: 1 file from "), "{said}");
}

#[test]
fn remove_refuses_a_directory_that_install_did_not_make_unless_forced() {
    let base = common::scratch_dir("lib-remove-force");
    let home = base.join("home");
    let mine = home.join("lib/mine");
    std::fs::create_dir_all(mine.join("deep")).unwrap();
    std::fs::write(mine.join("x.ps"), "").unwrap();
    std::fs::write(mine.join("deep/y.ps"), "").unwrap();
    std::fs::write(mine.join(".dot"), "").unwrap();
    let o = pscat(&home, &base, &["lib", "remove", "mine"]);
    assert!(!o.status.success());
    assert!(err(&o).contains("--force"), "{}", err(&o));
    assert!(mine.join("x.ps").is_file() && mine.join("deep/y.ps").is_file());
    // --force may come before or after the name; hidden files are counted.
    let said = ok(pscat(&home, &base, &["lib", "remove", "--force", "mine"]));
    assert!(
        said.starts_with("removed lib/mine: 3 files from "),
        "{said}"
    );
    assert!(!mine.exists());
    // An empty hand-made directory too.
    std::fs::create_dir_all(home.join("lib/bare")).unwrap();
    let said = ok(pscat(&home, &base, &["lib", "remove", "bare", "--force"]));
    assert!(
        said.starts_with("removed lib/bare: 0 files from "),
        "{said}"
    );
    assert!(!home.join("lib/bare").exists());
}

#[test]
fn remove_refuses_what_it_cannot_name_or_find() {
    let base = common::scratch_dir("lib-remove-bad");
    let home = base.join("home");
    // No install directory yet: nothing is created, nothing is installed.
    let o = pscat(&home, &base, &["lib", "remove", "ghost"]);
    assert!(!o.status.success());
    assert!(err(&o).contains("not installed"), "{}", err(&o));
    assert!(!home.join("lib").exists());
    // A file and a sibling of lib/ survive every attempt to name them.
    std::fs::create_dir_all(home.join("lib")).unwrap();
    std::fs::write(home.join("lib/plain"), "x").unwrap();
    std::fs::write(home.join("precious.txt"), "x").unwrap();
    for name in [
        "..",
        ".",
        "../precious.txt",
        "a/b",
        ".hidden",
        "",
        "sheet.music",
    ] {
        for force in [false, true] {
            let mut args = vec!["lib", "remove", name];
            if force {
                args.push("--force");
            }
            let o = pscat(&home, &base, &args);
            assert!(!o.status.success(), "{name:?} {force}");
        }
    }
    let o = pscat(&home, &base, &["lib", "remove", "plain", "--force"]);
    assert!(!o.status.success());
    assert!(err(&o).contains("not a directory"), "{}", err(&o));
    assert!(home.join("lib/plain").is_file() && home.join("precious.txt").is_file());
    // Usage errors.
    for args in [
        &["lib", "remove"][..],
        &["lib", "remove", "a", "b"],
        &["lib", "remove", "a", "--bogus"],
        &["lib", "remove", "--force"],
    ] {
        let o = pscat(&home, &base, args);
        assert!(!o.status.success(), "{args:?}");
        assert!(
            err(&o).contains("usage: pscat lib"),
            "{args:?}: {}",
            err(&o)
        );
    }
}

#[cfg(unix)]
#[test]
fn remove_does_not_follow_a_symbolic_link() {
    let base = common::scratch_dir("lib-remove-link");
    let home = base.join("home");
    let outside = base.join("outside");
    std::fs::create_dir_all(&outside).unwrap();
    std::fs::write(outside.join("keep.ps"), "x").unwrap();
    std::fs::create_dir_all(home.join("lib")).unwrap();
    // lib/NAME is a link to a directory (even one that looks installed).
    std::fs::write(
        outside.join(".pscat-lib"),
        "installed by pscat lib install from x\n",
    )
    .unwrap();
    std::os::unix::fs::symlink(&outside, home.join("lib/linked")).unwrap();
    for force in [false, true] {
        let mut args = vec!["lib", "remove", "linked"];
        if force {
            args.push("--force");
        }
        let o = pscat(&home, &base, &args);
        assert!(!o.status.success(), "{force}");
        assert!(err(&o).contains("not a directory"), "{}", err(&o));
    }
    assert!(outside.join("keep.ps").is_file());
    // A link inside a package goes, its target does not, and is not counted
    // as a file of the package's own beyond the link itself.
    let pkg = make_package(&base.join("src"), "pkg");
    ok(pscat(
        &home,
        &base,
        &["lib", "install", pkg.to_str().unwrap()],
    ));
    std::os::unix::fs::symlink(&outside, home.join("lib/pkg/out")).unwrap();
    let said = ok(pscat(&home, &base, &["lib", "remove", "pkg"]));
    assert!(said.starts_with("removed lib/pkg: 4 files from "), "{said}");
    assert!(!home.join("lib/pkg").exists());
    assert!(outside.join("keep.ps").is_file());
    // A marker that is a link does not make a directory "ours".
    std::fs::create_dir_all(home.join("lib/fake")).unwrap();
    std::os::unix::fs::symlink(outside.join(".pscat-lib"), home.join("lib/fake/.pscat-lib"))
        .unwrap();
    let o = pscat(&home, &base, &["lib", "remove", "fake"]);
    assert!(!o.status.success());
    assert!(home.join("lib/fake").is_dir());
}

// ---------------------------------------------------------------------------
// One meaning of "ours" for install, list, remove and the stage sweep (#1491).
// A package directory is ours when `lib/NAME/.pscat-lib` is a regular file (not
// a link) that holds, within MARKER_MAX_BYTES, the text install writes. Every
// command must answer the same for every state below, and a refused command
// must leave the install directory exactly as it was.
// ---------------------------------------------------------------------------

/// Every path under `root` (not following links) with what it is: the bytes of
/// a regular file, the target of a link, `dir`, or `other` (FIFO, device; never
/// opened, so a hostile entry cannot hang the snapshot).
fn snapshot(root: &Path) -> std::collections::BTreeMap<String, String> {
    fn walk(dir: &Path, root: &Path, out: &mut std::collections::BTreeMap<String, String>) {
        for e in std::fs::read_dir(dir).unwrap() {
            let p = e.unwrap().path();
            let rel = p.strip_prefix(root).unwrap().to_string_lossy().into_owned();
            let md = std::fs::symlink_metadata(&p).unwrap();
            let what = if md.file_type().is_symlink() {
                format!("link -> {}", std::fs::read_link(&p).unwrap().display())
            } else if md.is_dir() {
                walk(&p, root, out);
                "dir".to_string()
            } else if md.is_file() {
                format!("file {:?}", std::fs::read(&p).unwrap())
            } else {
                "other".to_string()
            };
            out.insert(rel, what);
        }
    }
    let mut out = std::collections::BTreeMap::new();
    if root.exists() {
        walk(root, root, &mut out);
    }
    out
}

/// The text `install` writes for a package that came from `src`.
fn marker_for(src: &str) -> String {
    format!("installed by pscat lib install from {src}\n")
}

/// `lib/pkg` as a real directory with two files and a marker made by `put`.
/// `put` gets the marker's path and the scratch base.
fn hand_package(home: &Path, base: &Path, put: &dyn Fn(&Path, &Path)) -> PathBuf {
    let pkg = home.join("lib/pkg");
    std::fs::create_dir_all(pkg.join("sub")).unwrap();
    std::fs::write(pkg.join("old.ps"), "old").unwrap();
    std::fs::write(pkg.join("sub/deep.ps"), "deep").unwrap();
    put(&pkg.join(".pscat-lib"), base);
    pkg
}

/// What a command reports for `lib/pkg`.
struct Verdicts {
    /// `list` names a source for it (says it was made by install).
    list_ours: bool,
    /// `install` replaced it.
    install_replaced: bool,
    /// `remove` without `--force` deleted it.
    remove_deleted: bool,
}

/// Ask every command about `lib/pkg` in its own copy of the setup (a replace
/// or a remove changes the directory), and check a refusal changed nothing.
fn verdicts(tag: &str, setup: &dyn Fn(&Path, &Path)) -> Verdicts {
    let src_base = common::scratch_dir(&format!("lib-ours-{tag}-src"));
    let pkg_src = make_package(&src_base, "pkg");
    let mut got = Vec::new();
    for cmd in ["list", "install", "remove"] {
        let base = common::scratch_dir(&format!("lib-ours-{tag}-{cmd}"));
        let home = base.join("home");
        setup(&home, &base);
        let before = snapshot(&home);
        let o = match cmd {
            "list" => pscat_watched(&home, &base, &["lib", "list"]),
            "install" => {
                pscat_watched(&home, &base, &["lib", "install", pkg_src.to_str().unwrap()])
            }
            _ => pscat_watched(&home, &base, &["lib", "remove", "pkg"]),
        };
        let after = snapshot(&home);
        match cmd {
            "list" => {
                assert!(o.status.success(), "{tag} list: {}", err(&o));
                assert_eq!(before, after, "{tag}: list changed something");
                // "from SRC" is the only answer that says it was made by install;
                // "not made by ..." and an absent line both mean it is not ours.
                got.push(
                    out(&o)
                        .lines()
                        .any(|l| l.starts_with("lib/pkg:") && l.contains("(from ")),
                );
            }
            "install" => {
                if o.status.success() {
                    assert!(
                        out(&o).starts_with("replaced lib/pkg"),
                        "{tag}: {}",
                        out(&o)
                    );
                    got.push(true);
                } else {
                    assert_eq!(before, after, "{tag}: a refused install changed something");
                    got.push(false);
                }
            }
            _ => {
                if o.status.success() {
                    assert!(!home.join("lib/pkg").exists(), "{tag}");
                    got.push(true);
                } else {
                    assert_eq!(before, after, "{tag}: a refused remove changed something");
                    got.push(false);
                }
            }
        }
    }
    Verdicts {
        list_ours: got[0],
        install_replaced: got[1],
        remove_deleted: got[2],
    }
}

/// `pscat ARGS` under a watchdog: a command that reads a hostile marker must
/// neither block nor allocate without bound. (A regression is killed at the
/// deadline and the call panics.) Not unix-only: the deadline is generic.
fn pscat_watched(home: &Path, cwd: &Path, args: &[&str]) -> Output {
    base_command(cwd)
        .env("PSCAT_HOME", home)
        .env("HOME", home.join("unused-home"))
        .args(args)
        .output_within(std::time::Duration::from_secs(10))
        .unwrap()
}

fn assert_all_agree(tag: &str, ours: bool, v: &Verdicts) {
    assert_eq!(v.list_ours, ours, "{tag}: list");
    assert_eq!(v.install_replaced, ours, "{tag}: install");
    assert_eq!(v.remove_deleted, ours, "{tag}: remove");
}

/// A marker made as install makes it is ours to all of them (the baseline: the
/// states below differ from it only in the marker).
#[test]
fn a_genuine_marker_is_ours_to_install_list_and_remove() {
    let v = verdicts("genuine", &|home, base| {
        hand_package(home, base, &|m, _| {
            std::fs::write(m, marker_for("/some/where")).unwrap()
        });
    });
    assert_all_agree("genuine", true, &v);
}

/// Content decides, not just the file's existence: install and remove used to
/// stat the marker and accept any regular file, while list read it and said
/// "not made by pscat lib install". A user's own `.pscat-lib` file must not
/// make a directory deletable.
#[test]
fn a_marker_with_other_content_is_not_ours_to_any_command() {
    let cases: Vec<(&str, Vec<u8>)> = vec![
        ("empty", Vec::new()),
        ("prose", b"my notes about this directory\n".to_vec()),
        (
            "prefix-only",
            b"installed by pscat lib install from \n".to_vec(),
        ),
        ("not-utf8", vec![0xff, 0xfe, 0x00]),
        // The right text, but past the cap list reads: not a marker.
        ("over-cap", {
            let mut v = marker_for("/x").into_bytes();
            v.resize(16 * 1024 + 1, b'y');
            v
        }),
    ];
    for (tag, bytes) in cases {
        let v = verdicts(tag, &|home, base| {
            hand_package(home, base, &|m, _| std::fs::write(m, &bytes).unwrap());
        });
        assert_all_agree(tag, false, &v);
    }
}

/// A marker that is not a regular file is not one, whatever it points at, and
/// no command blocks or runs away reading it (list already; now install and
/// remove read the marker too).
#[cfg(unix)]
#[test]
fn a_marker_that_is_not_a_regular_file_is_not_ours_and_never_hangs() {
    // A link to a regular file that holds exactly what install writes: the
    // case of #1491 (install followed it; list and remove did not).
    let v = verdicts("link-to-file", &|home, base| {
        let target = base.join("elsewhere-marker");
        std::fs::write(&target, marker_for("/x")).unwrap();
        hand_package(home, base, &|m, _| {
            std::os::unix::fs::symlink(&target, m).unwrap()
        });
    });
    assert_all_agree("link-to-file", false, &v);
    // A dangling link, a link to a directory, a link to /dev/zero.
    let v = verdicts("dangling", &|home, base| {
        hand_package(home, base, &|m, b| {
            std::os::unix::fs::symlink(b.join("nothing-here"), m).unwrap()
        });
    });
    assert_all_agree("dangling", false, &v);
    let v = verdicts("link-to-dir", &|home, base| {
        hand_package(home, base, &|m, b| {
            std::os::unix::fs::symlink(b, m).unwrap()
        });
    });
    assert_all_agree("link-to-dir", false, &v);
    let v = verdicts("dev-zero", &|home, base| {
        hand_package(home, base, &|m, _| {
            std::os::unix::fs::symlink("/dev/zero", m).unwrap()
        });
    });
    assert_all_agree("dev-zero", false, &v);
    // A FIFO with no writer blocks a plain open for good.
    let v = verdicts("fifo", &|home, base| {
        hand_package(home, base, &|m, _| {
            let c = std::ffi::CString::new(m.to_str().unwrap()).unwrap();
            assert_eq!(unsafe { libc::mkfifo(c.as_ptr(), 0o600) }, 0);
        });
    });
    assert_all_agree("fifo", false, &v);
    // A directory named .pscat-lib.
    let v = verdicts("marker-dir", &|home, base| {
        hand_package(home, base, &|m, _| std::fs::create_dir(m).unwrap());
    });
    assert_all_agree("marker-dir", false, &v);
}

/// `lib/NAME` itself a link (to a directory that holds a genuine marker): never
/// ours, never followed, never deleted; `--force` does not change that. The
/// target is untouched by every command.
#[cfg(unix)]
#[test]
fn a_linked_package_directory_is_never_followed_or_removed() {
    let base = common::scratch_dir("lib-ours-linked-dir");
    let home = base.join("home");
    let outside = base.join("outside");
    std::fs::create_dir_all(&outside).unwrap();
    std::fs::write(outside.join("keep.ps"), "x").unwrap();
    std::fs::write(outside.join(".pscat-lib"), marker_for("/x")).unwrap();
    std::fs::create_dir_all(home.join("lib")).unwrap();
    std::os::unix::fs::symlink(&outside, home.join("lib/pkg")).unwrap();
    let pkg_src = make_package(&base.join("src"), "pkg");
    let before = (snapshot(&home), snapshot(&outside));
    for args in [
        vec!["lib", "install", pkg_src.to_str().unwrap()],
        vec!["lib", "remove", "pkg"],
        vec!["lib", "remove", "pkg", "--force"],
    ] {
        let o = pscat_watched(&home, &base, &args);
        assert!(!o.status.success(), "{args:?}: {}", out(&o));
        assert_eq!(before, (snapshot(&home), snapshot(&outside)), "{args:?}");
    }
    let listed = ok(pscat_watched(&home, &base, &["lib", "list"]));
    assert!(!listed.contains("(from "), "{listed}");
}

/// A refused install changes nothing, stale stages included (it used to sweep
/// them before it looked at the destination).
#[cfg(unix)]
#[test]
fn a_refused_install_does_not_sweep_stale_stages() {
    let base = common::scratch_dir("lib-refused-keeps-stage");
    let home = base.join("home");
    let pkg_src = make_package(&base.join("src"), "pkg");
    // lib/pkg exists and is not ours (no marker): the install is refused.
    hand_package(&home, &base, &|_, _| {});
    // A leftover of a killed install, as the sweep would delete it.
    let stale = home.join("lib/.other.new-2000000000");
    std::fs::create_dir_all(&stale).unwrap();
    std::fs::write(stale.join(".pscat-lib-stage"), "pid 2000000000\n").unwrap();
    std::fs::write(stale.join("half.ps"), "1").unwrap();
    let before = snapshot(&home);
    let o = pscat_watched(&home, &base, &["lib", "install", pkg_src.to_str().unwrap()]);
    assert!(!o.status.success(), "{}", out(&o));
    assert!(
        err(&o).contains("not made by pscat lib install"),
        "{}",
        err(&o)
    );
    assert_eq!(before, snapshot(&home));
    // The same install, accepted (a genuine marker), does sweep it.
    std::fs::write(home.join("lib/pkg/.pscat-lib"), marker_for("/x")).unwrap();
    let said = ok(pscat_watched(
        &home,
        &base,
        &["lib", "install", pkg_src.to_str().unwrap()],
    ));
    assert!(said.contains(".other.new-2000000000"), "{said}");
    assert!(!stale.exists());
}

/// A stage is swept only if its marker is what install writes: the sweep used
/// the same bare "a regular file" test the install and remove did.
#[cfg(unix)]
#[test]
fn a_stage_with_a_foreign_marker_is_not_swept() {
    let base = common::scratch_dir("lib-stage-foreign-marker");
    let home = base.join("home");
    let pkg_src = make_package(&base.join("src"), "pkg");
    let stage = home.join("lib/.mine.new-2000000000");
    std::fs::create_dir_all(&stage).unwrap();
    std::fs::write(stage.join(".pscat-lib"), "my own notes\n").unwrap();
    std::fs::write(stage.join("precious.txt"), "mine").unwrap();
    let listed = ok(pscat_watched(&home, &base, &["lib", "list"]));
    assert!(listed.contains("so remove it by hand"), "{listed}");
    let before = snapshot(&stage);
    ok(pscat_watched(
        &home,
        &base,
        &["lib", "install", pkg_src.to_str().unwrap()],
    ));
    assert_eq!(before, snapshot(&stage), "a foreign-marker stage was swept");
}

/// An install that is refused, or that fails while copying, leaves the
/// directories it needed to create uncreated.
#[test]
fn a_refused_install_creates_no_install_directory() {
    let base = common::scratch_dir("lib-refused-no-lib");
    // PSCAT_HOME inside the package being installed: the overlap refusal, and
    // neither home nor home/lib exists yet.
    let pkg_src = make_package(&base, "pkg");
    let home = pkg_src.join("home");
    let before = snapshot(&pkg_src);
    let o = pscat(&home, &base, &["lib", "install", pkg_src.to_str().unwrap()]);
    assert!(!o.status.success(), "{}", out(&o));
    assert!(err(&o).contains("overlap"), "{}", err(&o));
    assert!(
        !home.exists(),
        "a refused install created {}",
        home.display()
    );
    assert_eq!(before, snapshot(&pkg_src));
    // A name that is refused before anything is made, for contrast.
    let o = pscat(
        &base.join("home2"),
        &base,
        &[
            "lib",
            "install",
            pkg_src.to_str().unwrap(),
            "--name",
            "artkit",
        ],
    );
    assert!(!o.status.success());
    assert!(!base.join("home2").exists());
}

/// A copy that fails part way leaves the install directory as it was: no new
/// `lib/`, no stage, and an existing package intact.
#[cfg(unix)]
#[test]
fn a_failed_copy_leaves_the_install_directory_as_it_was() {
    use std::os::unix::fs::PermissionsExt;
    let base = common::scratch_dir("lib-failed-copy");
    let home = base.join("home");
    let pkg_src = make_package(&base.join("src"), "pkg");
    let unreadable = pkg_src.join("z-unreadable.ps");
    std::fs::write(&unreadable, "x").unwrap();
    std::fs::set_permissions(&unreadable, std::fs::Permissions::from_mode(0o000)).unwrap();
    if std::fs::File::open(&unreadable).is_ok() {
        // Running as root: permissions do not stop the read, so no failure to test.
        return;
    }
    // No lib/ yet: the failed install must not leave one.
    let o = pscat_watched(&home, &base, &["lib", "install", pkg_src.to_str().unwrap()]);
    assert!(!o.status.success(), "{}", out(&o));
    assert!(err(&o).contains("cannot copy"), "{}", err(&o));
    assert!(
        !home.join("lib").exists(),
        "left an install directory behind"
    );
    // With a genuine package installed, a failed re-install leaves it alone.
    std::fs::set_permissions(&unreadable, std::fs::Permissions::from_mode(0o644)).unwrap();
    ok(pscat_watched(
        &home,
        &base,
        &["lib", "install", pkg_src.to_str().unwrap()],
    ));
    std::fs::set_permissions(&unreadable, std::fs::Permissions::from_mode(0o000)).unwrap();
    let before = snapshot(&home);
    let o = pscat_watched(&home, &base, &["lib", "install", pkg_src.to_str().unwrap()]);
    assert!(!o.status.success(), "{}", out(&o));
    assert_eq!(before, snapshot(&home));
    std::fs::set_permissions(&unreadable, std::fs::Permissions::from_mode(0o644)).unwrap();
}

/// Windows: a directory junction is the link a user can make without a
/// privilege. `lib/NAME` as a junction to a directory holding a genuine marker
/// is refused by install and remove (`--force` too), and the target is
/// untouched. Created with `mklink /J`; the test ends quietly if it cannot be.
#[cfg(windows)]
#[test]
fn a_junction_as_the_package_directory_is_never_followed_or_removed() {
    let base = common::scratch_dir("lib-ours-junction");
    let home = base.join("home");
    let outside = base.join("outside");
    std::fs::create_dir_all(&outside).unwrap();
    std::fs::write(outside.join("keep.ps"), "x").unwrap();
    std::fs::write(outside.join(".pscat-lib"), marker_for("/x")).unwrap();
    std::fs::create_dir_all(home.join("lib")).unwrap();
    let made = Command::new("cmd")
        .args(["/C", "mklink", "/J"])
        .arg(home.join("lib").join("pkg"))
        .arg(&outside)
        .output()
        .unwrap();
    if !made.status.success() {
        // A hosted CI runner can make one, so there a skip means the setup broke.
        assert!(
            std::env::var_os("GITHUB_ACTIONS").is_none(),
            "cannot make a junction on CI: {}{}",
            out(&made),
            err(&made)
        );
        eprintln!("cannot make a junction here: skipping");
        return;
    }
    let pkg_src = make_package(&base.join("src"), "pkg");
    let before = snapshot(&outside);
    for args in [
        vec!["lib", "install", pkg_src.to_str().unwrap()],
        vec!["lib", "remove", "pkg"],
        vec!["lib", "remove", "pkg", "--force"],
    ] {
        let o = pscat_watched(&home, &base, &args);
        assert!(!o.status.success(), "{args:?}: {}", out(&o));
        assert_eq!(before, snapshot(&outside), "{args:?}");
    }
    let listed = ok(pscat_watched(&home, &base, &["lib", "list"]));
    assert!(!listed.contains("(from "), "{listed}");
}

/// Windows: a file symlink as the marker (needs the symlink privilege or
/// developer mode; the test ends quietly without it) is not ours, as on Unix.
#[cfg(windows)]
#[test]
fn a_file_symlink_marker_is_not_ours_on_windows() {
    let probe = common::scratch_dir("lib-ours-winlink-probe");
    let target = probe.join("t");
    std::fs::write(&target, marker_for("/x")).unwrap();
    if let Err(e) = std::os::windows::fs::symlink_file(&target, probe.join("l")) {
        // A hosted CI runner can make one, so there a skip means the setup broke.
        assert!(
            std::env::var_os("GITHUB_ACTIONS").is_none(),
            "cannot make a file symlink on CI: {e}"
        );
        eprintln!("no symlink privilege here: skipping");
        return;
    }
    let v = verdicts("win-link-to-file", &|home, base| {
        let target = base.join("elsewhere-marker");
        std::fs::write(&target, marker_for("/x")).unwrap();
        hand_package(home, base, &|m, _| {
            std::os::windows::fs::symlink_file(&target, m).unwrap()
        });
    });
    assert_all_agree("win-link-to-file", false, &v);
}

/// Cleanup removes only directories this install created, never one it merely
/// failed to find first (Codex round 1 on #1529). `PSCAT_HOME` is
/// `$pkg/missing/..`, so `$pkg/lib` exists already and is empty, yet looks
/// absent through `missing/` until that is made; the overlap refusal must leave
/// `$pkg/lib` alone and take away only `$pkg/missing`.
#[test]
fn a_refused_install_keeps_an_existing_install_directory_reached_through_dotdot() {
    let base = common::scratch_dir("lib-refused-keeps-lib");
    let pkg_src = make_package(&base, "pkg");
    std::fs::create_dir(pkg_src.join("lib")).unwrap();
    let home = pkg_src.join("missing").join("..");
    let before = snapshot(&pkg_src);
    let o = pscat(&home, &base, &["lib", "install", pkg_src.to_str().unwrap()]);
    assert!(!o.status.success(), "{}", out(&o));
    assert!(err(&o).contains("overlap"), "{}", err(&o));
    assert!(pkg_src.join("lib").is_dir(), "deleted a pre-existing lib/");
    assert_eq!(
        before,
        snapshot(&pkg_src),
        "a refused install changed the tree"
    );
}
