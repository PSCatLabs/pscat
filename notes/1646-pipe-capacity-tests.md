## Pipe-capacity tests measure the pipe, and cannot hang the gate (issue #1646, 2026-12-03)

**Symptom.** On the owner's Mac under memory pressure the pipe tests failed or
hung (`timed_write::tests::a_full_pipe_stops_at_the_look` with no CPU use,
`a_nearly_full_pipe_takes_a_small_write_at_once` "expected 4096, got 512", three
or more in `tests/stdout_deadline.rs`). Reproduced on this machine: a fresh
pipe takes 512 bytes (non-blocking fill, a page and then single bytes) while
`fstat` says `st_blksize` 16384. CI passes: its pipes are normal.

**What changed (tests only).**

- `tests/common/mod.rs`: `pipe_capacity()` (a non-blocking fill of a fresh
  pipe), `pipe_holds(capacity, needed)` / `pipes_hold(needed)` (the one skip
  rule, as the gs and poppler ones) and the pure `pipe_decision`. A pipe that
  holds less than the test needs skips with a `SKIPPED (a pipe holds N bytes
  here, the test needs M): <test>` line written straight to stderr, or, with
  `PSCAT_REQUIRE_PIPE_TESTS=1`, fails. `NORMAL_PIPE` is 64 KiB (16 Linux
  pages, what a macOS pipe grows to), the need of every pipe test here: they
  fill a pipe and expect a stopped write to find it full at its largest.
- `tests/stdout_deadline.rs`: the tests that fill a pipe gate on a fresh
  pipe or, where they prefill their own, on what that prefill took. They already waited on
  the child with `common::wait_with_deadline`, so none could hang.
- `src/timed_write.rs` unit tests: the same rule (a unit test cannot reach
  `tests/common`, so the few lines are mirrored) and `guarded`, which runs the
  work on a thread and waits 30 s. On a timeout it closes the pipe's read end
  (which wakes a blocked writer with `EPIPE`), then fails the test with a
  message, so a blocked kernel `write` fails the gate instead of leaving a test
  binary running for hours. With the gate forced open on this machine,
  `a_full_pipe_stops_at_the_look` now fails after 30 s with that message.
  `the_watchdog_*` tests pin it.
- `.github/workflows/ci.yml`: `PSCAT_REQUIRE_PIPE_TESTS=1` on the three jobs
  that run `cargo test` (`test`, `cross-platform`, the no-default-features
  job). The release and npm workflows' test steps do not set it: they only
  re-run what CI ran.

**Not fixed here (a product limit; `notes/1457-stdout-write-deadline.md`
"Limits of the guarantee" covers only a full pipe below 64 KiB that cannot
grow, not this case).** `timed_write` takes the room from `fstat`
(`st_blksize - st_size`) on macOS. A pipe that cannot grow reports 16 KiB but
holds 512 bytes, so the blocking `write` of the "free" 15 KiB sleeps in the
kernel and `--max-time` cannot stop it: the hang is the real code behaving as
documented under pipe-memory exhaustion, not only a test assumption. A fix
would cap the write at the bytes known to fit (`PIPE_BUF`, 512 on macOS) when
the pipe has not been seen to hold more, at the price of many more writes; it
is a separate decision, proposed as a follow-up.
