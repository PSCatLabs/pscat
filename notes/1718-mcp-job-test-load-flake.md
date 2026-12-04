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

Reproduced deterministically by putting a wrapper in place of `pscat` next to
`pscat-mcp` that sleeps 1.1 s before `exec`ing the real binary (a starved
child start). Before: 3 tests in `tests/mcp.rs` fail. After: 1 fails, the one
that is a 1 s wall-clock test by definition.

## Fix

- The job test runs its comparison render on a second server with the default
  limit. The `--timeout 1` server only runs the job.
- `a_whole_file_read_that_never_ends_hits_the_limits_not_the_timeout_kill`
  used `--timeout 2`, which leaves the child 1.5 s and keeps 0.5 s for its
  start and exit. It now uses `--timeout 6` (4.5 s and 1.5 s), as its sibling
  `zero_turns_a_limit_off_...` does.
- `review_sheet_works_under_the_smallest_timeout` is a 1 s test by design; it
  already retried on `timeout`. Five tries became ten.

## Audit of the other timing-dependent tests (left alone)

- Job-state waits use `eventually(N, ..)`, a bounded count of looks, and
  assert states, not elapsed time.
- `review_sheet_has_one_time_budget_for_all_cells` (`--timeout 3`, bound 12 s):
  the `timeout` error kind is the real check; the bound has 3x headroom.
- `zero_turns_a_limit_off_...` (`--timeout 6`): fails only if the child starts
  more than 1.5 s late.
- `a_finished_job_expires_after_the_ttl`: tolerant of any ordering.
