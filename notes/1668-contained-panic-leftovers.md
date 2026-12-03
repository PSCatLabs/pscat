## Contained-panic leftovers (issue #1668, 2026-12-03)

Four loose ends of #1582 (`notes/1582-no-output-after-contained-panic.md`).

- **`--profile-json PATH`** is a written output: after a contained panic
  `print_profile` no longer writes it (the plain `--profile` text on stderr is
  unchanged, it is not a file).
- **The "no output file was written" line** now also covers `--text-json` and
  `--profile-json PATH`, so `--headless --text-json F` on its own says why
  nothing was written. Exit 101 and the error line are as before.
- **The seed sweep's "never called srand" warning** is skipped when any frame
  panicked: that frame never reached its `srand`, so the warning would be a
  guess (and was wrong when every frame panicked).
- **The handwriting glyph-discovery interpreter** (`src/handwriting.rs`)
  no longer counts its contained panic toward the process-wide
  `contained_panics()` latch (`Interp::uncount_panics`, field
  `counts_panics`). The panic still poisons that interpreter, still returns
  `PsError::Panicked` to its caller and is still not cached; the caller absorbs
  it as an empty table, so it must not make the CLI exit 101 and withhold a
  render that does not depend on it. Every other interpreter counts, as before.
  The latch stays process-wide for them (a band or a sweep frame's panic must
  still stop the output); only an interpreter pscat runs for itself, whose
  failure the caller absorbs, opts out.

**Tests.** `tests/cli_panic_no_output_1582.rs` gains the profile, message and
srand cases (each with a no-panic control). The latch has a unit test in
`src/handwriting.rs` (`failpoint` `dict-put` armed on the discovery
interpreter; a per-thread count, `contained_panics_on_thread`, test-only, keeps
it independent of other tests' panics) with a control that an ordinary
interpreter's panic counts. Mutation check: each of the four guards removed
alone failed its test.

**Identity.** `scripts/identity_check.sh` with ci-profile binaries on both
sides and `PSCAT_TEST_PANIC_OPERATOR=1` exported, as #1582 did.
