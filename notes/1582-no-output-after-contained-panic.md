## No output file from a run that ended in a contained panic (issue #1582, 2026-12-02)

Follow-up to #1560 (`notes/1560-panic-safety-interp-boundary.md`). The CLI
exited 101 after a contained panic but still wrote the PNG, PDF or SVG from
the run, a partial page that looks like a valid render.

**What changed (`src/main.rs`, `src/bands.rs`).**

- `panicked()` is `pscat::contained_panics() > 0`, the exact condition `main`
  exits 101 for, so a single run (plain, `-e`, `--bands`, a subcommand) that
  exits 101 for a panic writes no output file. A sweep or a sheet is several
  runs: see below.
- `finish_headless` returns before writing any PNG, SVG or PDF, and
  `run_headless` skips `--text-json`. The error line and exit code 101 are as
  before; a line says no output file was written.
- `--bands` stops before the stitched PNG is written (a band that panicked
  leaves a hole in the page; the band's interpreter is not the main one, so
  `Interp::poisoned()` alone would not have caught it).
- A sweep skips the PNG of a frame whose interpreter panicked, writes the
  other frames, and writes no contact sheet (a hole in it would look whole).
  Exit is still 101.
- `pscat sheet` writes no sheet when any cell panicked (`src/subcmd/sheet.rs`).
- `handwrite`, `typewrite`, `photo-etch` and `pscat file/run` end in
  `finish_headless`, so they are covered; `pscat chalk` already returns an
  error on any run error and writes nothing. The MCP server (`pscat mcp`)
  reaches none of these writers, so the process-wide `panicked()` latch
  cannot silence a long-lived server's later renders.

**How other errors behave, and why this differs.** A PostScript error still
writes the partial canvas, on purpose (a picture of where the program died),
and nothing is removed. A panic is a pscat bug, not the program's error, so
its page is not trusted. All of these paths build the file only after the
run (the PDF goes through an unnamed spool, the PNG and SVG are written in
one call), so there is nothing to delete: the change is to not write. A file
already at the path from an earlier run is left alone, as it is for every
other failure that writes nothing; deleting a user's earlier file would be
the surprise.

**Test hook.** `src/failpoint.rs` is compiled only into the crate's unit
tests, so a CLI test cannot reach it. Instead `Options::new_interp` registers
a host operator `__testpanic` that panics, only in a build with debug
assertions and only when `PSCAT_TEST_PANIC_OPERATOR` is set. A release build
has neither (checked: `PSCAT_TEST_PANIC_OPERATOR=1 target/release/pscat
--headless -e '__testpanic'` is `undefined`), and without the variable no
build has the operator, so no render changes. `tests/cli_panic_no_output_1582.rs` (compiled only with debug
assertions: `--profile ci` and dev) covers single, multi-page, `-e`, `--bands`,
`--text-json`, sweep, contact sheet and `pscat sheet`, plus controls: the same run without a panic writes
its files, the operator is absent without the variable, and `1 0 div` still
leaves its canvas. Mutation check: each of the six guards (`finish_headless`, `--text-json`,
`--bands`, the sweep frame, the contact sheet, `pscat sheet`) was disabled
alone and a test failed every time.

**Identity.** `scripts/identity_check.sh` with ci-profile binaries on both
sides (a release binary has no hook to drive a control), `PSCAT_TEST_PANIC_OPERATOR=1`
exported, and a control that branches on `/__testpanic where`: 127 of 127
pages identical over `--loader lib/artkit.ps`, control differs.

**Not done.** `--profile-json` and the files a program writes itself under
`--allow-write` are left as they are (the latter flush on failure on purpose).
