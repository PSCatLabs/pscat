## open-group query: checked serial, time wording, test gaps (issue #1502, 2026-11-28)

Follow-up of #1494 (`Interp::open_group_count`, `innermost_group_serial`), from the
nonblocking half of Codex's round 1 on PR #1498. Public signatures and documented
semantics are unchanged (psanim relies on them: the page's groups only, a caught
error does not close a group, a serial is per group and never reused).

**Checked serial.** `Gfx::begin_group` took its serial with `groups_opened += 1`:
2^64 groups on one interpreter would have wrapped (release) or panicked (overflow
checks): the 2^64th `begingroup` was the first to overflow, against the "never reused" guarantee. It now takes `checked_add(1)` right
after the depth check, before anything changes (`consume_pending_erase`, `gsave`, the
layer), and stores the counter only when the group is pushed. Serials count from 1, so
`u64::MAX` groups can have one: the group holding `u64::MAX` is the last, and every later `begingroup` is `limitcheck` (the same
error as the 64-deep cap, catchable by `stopped`), for the rest of the interpreter's
life, and a refusal changes nothing (count, serial, `gsave` depth, page). Out of reach
in practice; the point is the guarantee. Failing before: the unit test in `src/gfx.rs`
panics with `attempt to add with overflow` under `--profile ci`.

**Time wording.** "no time is charged" overstated it. The queries have no accounting
of their own (no steps, no memory) but the time they take is not exempt from the time
limit: it passes on the same wall clock as the run (`check_time_and_memory` reads
`run_clock`; `tests/groups.rs` `a_limit_between_slices_ends_the_open_group` shows the clock also runs while a host calls in from Rust between slices). Reworded on `open_group_count`, `innermost_group_serial`, and
`gsave_depth` (#1497, same sentence), in `docs/guides/library.md`, and in HANDOFF.
`notes/1494-open-group-query.md` is history and keeps its old wording.

**Tests** (`tests/host_open_groups_1494.rs`, `tests/host_open_groups_memory_1502.rs`,
`src/gfx.rs`): `grestore`/`grestoreall` never close a group (nor does one that reaches
below it, or a `save` around it); a `begingroup` refused at the pixel cap (2^28 pixels,
17 layers of a 4096 x 4096 page, never painted so the zeroed pages stay untouched)
leaves count, serial and `gsave` depth alone and takes no serial; a time-limit stop and
a `--max-memory` refusal (a separate test binary, the limit needs the tracking
allocator) leave no group counted and the next group has the next unused serial. Each
sets a step limit too, so `steps_used()` is non-vacuous.
