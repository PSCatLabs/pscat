# #1661: a huge `max_time` wrapped the deadline

Found while building the C ABI (#1562). `Limits::max_time` could be any `Duration`, and
two places in `src/interp.rs` did arithmetic on it that overflowed:

- `remaining_budget` (the deadline the loops inside one operator and the compiled kernels
  look at) cast `max_time.as_millis()` (a `u128`) to `i64`. `Duration::MAX`, or
  `Duration::from_millis(u64::MAX)`, wrapped to a negative or small number, so the deadline
  was now, and every call that reached a probe failed with `TimeExceeded` at once. The
  slice-end check (`check_time_and_memory`) compares in `u128`, so a plain loop was fine:
  the failure showed only in fills, strokes, images and kernels.
- `stdout_at_end` added the remaining time to `Instant::now()`. `Instant + Duration`
  panics on overflow, so a run that ended under a huge limit with a partial stdout line
  in the timed buffer panicked (and so did the `Drop` of that interpreter).

## Fix

Both use checked or saturating arithmetic in the wide type. A limit too far off for the
clock is a deadline that never fires (`u64::MAX` ns on the probe), which is what "no
effective limit" means; at the end of a run it records no deadline, so the later stdout
send waits as long as it does with no limit. `Limits::max_time` keeps the value it was
given (`interp.limits()` reads it back).

## Entry points

| Entry point | Behaviour |
| --- | --- |
| Rust `Interp::set_limits` | takes any `Duration`; tests in `tests/limits.rs` and `src/interp.rs` |
| CLI `--max-time SECS` | refuses over a year (`31536000`) at the flag, before a program starts; `tests/cli.rs` pins it |
| C ABI `timeout_ms` | clamps to a year as documented in `include/pscat.h`; the clamp stays, its comment says why; `tests/capi.rs` has `u64::MAX` |
| MCP `--timeout` | refuses over 86400 s; the child gets `--max-time` below the CLI's cap |
| wasm / npm | has no clock and no time limit, only `maxSteps` |

No test measures wall time. The new tests fail on the base arithmetic (each hunk was
reverted on its own to check) and pass with the fix.

## Identity

Output is byte-identical by construction: the CLI cannot pass a limit past a year, and for
any limit under `i64::MAX` ms the old and new arithmetic agree. `identity_check.sh` has no
meaningful control, because only the Rust API reaches the changed branch.
