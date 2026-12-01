# #1550: a time stop after the last operator, not a partial SVG

`tests/patterns.rs::the_clock_leaves_a_foreign_use_all_or_nothing` failed once
on CI (macOS, no default features): a run stopped by `--max-time` left an SVG
that was not the one from before the run.

## What the data showed

A sweep of the test's program over budgets from 0.5 ms to 200 ms in 0.1 to
0.25 ms steps (several thousand runs, `--no-default-features`, `ci` profile)
found two runs that ended `TimeExceeded` with a changed SVG, at 53.75 ms and
54.7 ms (the whole run takes about 80 ms). In both:

- the SVG was 39,060 bytes against 260 before, and byte-identical to the
  finished run's;
- the page was the finished run's too.

A backtrace taken where `TimeExceeded` was raised showed
`Interp::check_time_and_memory` ← `Interp::after_slice` ← `step_n` ←
`run_source`: the end-of-slice look, after the program's last operator
(`rectfill`) had returned. That look is by design (#1213): a program that
passes a cap in its last slice is reported, not let through as a clean run.
No partial pattern or image write was seen, so the recorder's writes are
already all or nothing; the test's rule (a stop leaves everything as it was)
missed this third outcome.

## The change (tests only)

- The ladder test appends `userdict /ladder_done true put` after the fill and
  reads it back with the limits lifted (`run_600_marked`). Marker set: the
  page and SVG must be the finished ones. Marker unset: they must be as they
  were. Accepting "before or finished" without the marker would hide an
  operator that commits and then fails its own final look; with a throwaway
  `std::thread::sleep` plus `poll_limits(0)?` at the end of `rectfill`, the
  marker rule failed 7 runs of a 0.1 ms sweep, as it should.
- Failures now name the budget and summarise the SVG difference (`svg_diff`:
  page, lengths, `<image>` counts, first differing byte, excerpts).
- The same three-outcome rule went into the clock ladder in
  `tests/pattern_type2_limits.rs`, which had the same latent flake (a stop
  after the last fill leaves the whole page, not a blank one).

Both programs finish in one limited slice (512 objects; measured with
`begin_source` and `step_n(512)`, and now asserted in each test), so no
slice-end look falls between the fill and the marker.

Not covered: the Type 2 ladder had no sweep or mutation run of its own (its
marker-set branch has not been seen to run), and the dense sweeps ran with
`--no-default-features` only.
