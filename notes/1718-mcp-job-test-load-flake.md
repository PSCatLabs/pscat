# 1718: tests/mcp.rs timing flakes under load

`a_render_job_outlives_the_call_limit_and_is_polled_and_fetched` failed in
full-suite runs on a loaded machine with `right: []` on the "same pages as
render_postscript" assertion.

## Cause

A test bug, not a server bug. The comparison `render_postscript` ran on the
`--timeout 1` server meant to prove that a *job* outlives the call limit. A
plain call gets the child `--max-time 0.75` and a hard kill at 1 s, both
counted from the child's spawn, so a host that starts the child late enough
returns a `timeout` error and no pages. The render itself takes about 10 ms.

## Evidence

- Real loaded failures: four full-suite gate logs from three other agents'
  runs (#1652, #1698, #1704 twice) each show 106 of 107 `tests/mcp.rs` tests
  passing and only this one failing, with `right: []` on the "same pages as
  render_postscript" assertion. No other mcp test failed in any of them.
- CPU saturation did not reproduce it here (25 solo runs and 12 full-file runs
  next to 40-60 busy loops, load average up to 80). The trigger is a child
  that starts more than ~0.75 s late, which spinners do not cause.
- Fault injection of that trigger: a wrapper in place of `pscat` next to
  `pscat-mcp` that sleeps 1.1 s before `exec`ing the real binary gives the same
  `right: []` failure. With it, before the fix 3 tests in `tests/mcp.rs` fail
  (this one, the whole-file read below, and the 1 s sheet test); after, only
  the 1 s sheet test, which cannot pass with a 1.1 s start by definition.
- Mutation check: making jobs use the per-call timeout in `Config::for_job`
  fails the fixed test (the job is killed at 1 s).

## Fix

- The job test runs its comparison render on a second server with the default
  limit. The `--timeout 1` server only runs the job.
- `a_whole_file_read_that_never_ends_hits_the_limits_not_the_timeout_kill`
  used `--timeout 2`, which leaves the child 1.5 s and keeps 0.5 s for its
  start and exit. It now uses `--timeout 6` (4.5 s and 1.5 s), as its sibling
  `zero_turns_a_limit_off_...` does. Only fault injection showed this one; it
  has not been seen failing in a real run.

## Audit of the other timing-dependent tests (left alone)

- Job-state waits use `eventually(N, ..)`, a bounded count of looks, and
  assert states, not elapsed time.
- `review_sheet_has_one_time_budget_for_all_cells` (`--timeout 3`, bound 12 s):
  the `timeout` error kind is the real check; the bound has 3x headroom.
- `zero_turns_a_limit_off_...` (`--timeout 6`): fails only if the child starts
  more than 1.5 s late.
- `a_finished_job_expires_after_the_ttl`: tolerant of any ordering.
- `review_sheet_works_under_the_smallest_timeout`: a 1 s wall-clock test by
  definition; it retries on `timeout` (5 tries). Left as it is: more tries
  would not help when the whole machine is slow, and no real run has failed it.
