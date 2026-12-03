# CI lanes

How `.github/workflows/ci.yml` decides what a change runs (issue #1691). The
GitHub organisation is on the Free plan: 20 concurrent jobs, 5 of them macOS.
Before #1691 every pull request ran 5 macOS jobs and filled the macOS pool on
its own. Now a pull request runs what its changed paths need, and only
macOS-specific code runs on macOS.

## The lanes

The first job, `changes`, runs [`scripts/ci_changes.py`](../../scripts/ci_changes.py)
over the pull request's changed paths (`git diff --name-only --no-renames
BASE...HEAD`, so both sides of a rename count) and picks one lane. The job
summary lists every path and the area it fell in.

| Lane | When | Pull request runs |
|---|---|---|
| `full` | `.github/`, the CI and release scripts, `docs/dev/work-issue/`, or a path no rule names | every PR job, with the macOS legs of `clean-install` and `macos-platform` |
| `rust` | `src/`, `tests/`, `Cargo.*`, `build.rs`, `fonts/`, `npm/`, `plugin/`, other `scripts/` | `test` (Linux), `cross-platform (windows-latest)`, `clean-install` (Linux, Windows), `crate` (Linux, Windows), `capi` (Linux), `msrv`, `docs`, `deny`, `semver`, `perf-regression`; `macos-platform` only when a macOS path changed |
| `postscript` | only `lib/`, `gallery/`, `examples/`, `selftest/`, `art/`, `site/`, the skills, `docs/guides/`, `docs/functional-postscript/`, root `*.md`, `.claude/` | `postscript-tests` and `clean-install (ubuntu-latest)`; no macOS |
| `docs` | only `docs/` and `notes/` outside the paths above (SDLC.md's light gate) | the Python lints |

Every lane also runs `packaging` (which filters itself), `licences`,
`source-lints`, `release-policy` and `ci-ok`. The rules are ordered; the first
that matches wins. The classifier fails closed: a diff it cannot compute, an
empty file list, a path no rule names, or any event other than
`pull_request` runs everything.

**Pushes** to `main` and `release-*` run everything, on every platform: `test`
on Linux, `cross-platform` on macOS and Windows (macOS with gs and clippy with
the `gpu` feature), and the macOS legs of `clean-install`, `capi` and `crate`.
`npm.yml`'s `install-tarball (macos-latest)` also runs on pushes only.

## macOS paths

`MACOS_PATHS` in `scripts/ci_changes.py` names the code that behaves
differently on macOS: `src/timed_write.rs` (FIFOs, #1646), `src/paths.rs`
(the data directory), the `window` and `gpu` features (`src/window*.rs`,
`src/kernel/{gpu,mod,ir}.rs`, `src/mcp_server.rs`), `src/subcmd/lib_pkg.rs`,
their tests, `tests/common/`, `build.rs` and `Cargo.*`. The ~100 `cfg(unix)`
sites are shared with Linux, which covers them.

A change there adds one job, `macos (platform code)`: clippy with the `gpu`
feature, then, built with that feature, the `timed_write` and `paths` unit tests, `stdout_deadline`,
`stdout_owner`, `gs_helper`, `lib_pkg` and `gpu_preview`, and the clean
install. When you add macOS-only code (`cfg(target_os = "macos")`, a new
platform dependency), add its path to `MACOS_PATHS`.

## Test classes

[`tests/test_classes.txt`](../../tests/test_classes.txt) classes every
`tests/*.rs` file:

- `postscript`: the test reads PostScript the repo ships (lib/, from disk or
  embedded, the subcommands built on it, gallery/, examples/, selftest/, the
  skills, the guides). The PostScript lane runs these.
- `interpreter`: the test brings its own PostScript; only a Rust change can
  break it.

A new test file needs a line. `scripts/check_test_classes.py` fails CI (in
`test` and `source-lints`) on a file with no line, a line for a missing file,
or an `interpreter` file that names a PostScript-lane path. When unsure, pick
`postscript`.

A few `src/` unit tests and doctests read `lib/` too (`chalkboard`,
`handwriting`, `ops::ovals`, `paths`, `filenames`). The manifest lists them as
`unit` and `doc` name filters, and the PostScript lane runs them with
`cargo test --lib -- FILTERS` and `cargo test --doc -- FILTERS`. So a
PostScript-only change does run a handful of Rust unit tests: it has to, since
these break when a library changes. They were found empirically (#1691): every
`lib/*.ps` made to fail on load, `gallery/`, `examples/`, `selftest/`,
`site/`, `art/`, the skills and the guides removed, then every
`interpreter`-class test, all unit tests and all doctests run. Only those
listed failed. Repeat that probe after a large refactor.

## The required check

`ci-ok` is the one check branch protection requires. It runs last with
`if: always()` and fails unless `changes` succeeded and every job it needs
passed or was skipped by its lane. A skipped job counts as passing; a failed
or cancelled one does not. It needs the jobs protection required before #1691
(`test`, `msrv`, `packaging`, `licences`, `release-policy`, `clean-install`)
plus `changes`, `postscript-tests` and `macos-platform`. `perf-regression` and
`semver` stay informational. Adding `cross-platform`, `crate`, `capi`, `deny`,
`docs` or `source-lints` would make them merge blockers; that is the owner's
call.

A matrix job skipped as a whole is expected to report one unexpanded check
name, not one per OS (to confirm on #1691's first runs), and a leg dropped from
the matrix never reports at all, which is why the per-OS names cannot stay
required. Protection on `main` lists `ci-ok` alone (RELEASING.md, step 3).
The `release-*` ruleset keeps the eight old contexts until no live release
branch predates #1691: `release-0.8` runs the old `ci.yml`, which has no
`ci-ok`.

## Caches

`test` and `postscript-tests` share the rust-cache key `linux-ci`, so the
PostScript lane restores what `test`'s push runs on `main` saved.
`cross-platform (macos-latest)` and `macos-platform` share `macos-ci` the same
way.
