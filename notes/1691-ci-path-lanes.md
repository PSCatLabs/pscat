## CI lanes by changed path (#1691, 2026-12-03)

The org's Free plan allows 5 concurrent macOS jobs, and every PR ran 5 macOS jobs (`test`,
`perf-regression`, `clean-install`, `capi`, `crate`), plus `npm.yml`'s `install-tarball`. On
2026-12-03 main CI went from 20–30 min to over 1.5 h. Now a `changes` job
(`scripts/ci_changes.py`) picks a lane per PR and the jobs gate on it; `ci-ok` aggregates them.
`docs/dev/CI.md` is the reference. This note records the evidence behind the choices.

### Moving `test` to Linux

`cross-platform (ubuntu-latest)` already ran the whole suite on Linux with `PSCAT_REQUIRE_GS=1`
and poppler required. On main run 47170550755 (2026-12-03) it passed every test binary, and its gs
summary said 253 parity tests ran against a real gs and 0 skipped. The Linux gs is Ubuntu 26.04's
`10.06.0~dfsg-3ubuntu1.2`; the macOS `test` job's was Homebrew's 10.08.0. Neither is 10.07.1:
the byte-pinned gs values live in `tests/data/*` and are compared without running gs. So the move
loses no coverage on Linux. It drops the duplicate Linux leg from `cross-platform` (its poppler
requirement moved into `test`). In that run, `test` took 23.8 min for `cargo test` on macOS and
`cross-platform (ubuntu-latest)` took 16.3 min. Both restored a full-match rust-cache, so the
time is compiling the crate and about 260 test binaries, not a cache miss.

What macOS keeps: on pushes, `cross-platform (macos-latest)` runs the full suite with gs
required and clippy with `--features gpu`, as do the macOS legs of `clean-install`, `capi` and
`crate`. On PRs, the one `macos (platform code)` job runs for the paths in `MACOS_PATHS`.

### The test split

`tests/test_classes.txt` has 107 `postscript` and 156 `interpreter` files. A grep for
PostScript-lane paths, library names and lib-backed subcommands gave the first cut. The check is
empirical. In a scratch worktree of main, every `lib/*.ps` got a first line that fails on load
(`PSCAT_LIB_BROKEN_FOR_1691_PROBE`), and `gallery/`, `examples/`, `selftest/`, `docs/guides/`,
`docs/functional-postscript/`, `art/`, `site/` and `plugin/skills/` were removed. Then
`cargo test --profile ci --no-fail-fast --lib --bins` ran with every `interpreter` test, and
`cargo test --doc` after it. All 156 interpreter-class binaries passed. What failed:

- unit tests: `chalkboard::tests::user_output_drops_exactly_the_lines_explain_tries_to_parse` and
  four `handwriting::tests` (598 passed, 5 failed);
- doctests: `src/chalkboard.rs` (lines 27 and 321) and `src/handwriting.rs` (line 79): 65
  passed, 3 failed.

So "no Rust unit tests on a lib-only PR" cannot hold literally. The manifest's `unit` and `doc`
lines name those modules, plus `ops::ovals` (its tests read `lib/paintkit.ps` and `lib/drykit.ps`
with `include_str!`; prepending a line did not change the procedures they extract) and `paths` and
`filenames` (they list the embedded lib/). The PostScript lane runs them. That costs one extra
compile of the lib test target.

### Simulation on the last 40 merged PRs

Feeding `gh api repos/PSCatLabs/pscat/pulls/N/files --paginate` for #1611–#1690 through
`ci_changes.decide` gives 35 `rust`, 3 `full` (they touch `.github/workflows/`), 1 `postscript`
(#1643, skills) and 1 `docs` (#1641). macOS jobs come to 7 in all, against 200 before (5 per PR,
not counting `npm.yml`). The first cut sent every `scripts/` change to `full`. It caught 6 Rust
PRs that only touched case generators or the allocation baseline, so only CI and release scripts
are `full` now.
