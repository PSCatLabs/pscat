## A finished run is not stopped; host save and restore (issue #1736, 2026-12-04)

Found by psanim#276. Its engine runs `cleardictstack restore save` under a frame
budget. The time cap, the step cap and the interrupt flag were read at the end of
a slice, so that run could come back `limitexceeded` after `restore` had already
spent the checkpoint's save. Every later frame then failed with `invalidrestore`.
psanim worked around it in `Movie::unbudgeted` (PSCatLabs/psanim#278).

**(1) A run that finished.**

- **Time limit and interrupt flag.** They stop work that is still to do, so
  they are no longer read once the program has run its last object. Two
  places used to read them after the work was done:
  - `after_slice` on a finish. It still reads them at the end of a slice that
    has work left.
  - The trailing flag check after `run_queued_unguarded`'s last slice. It is
    gone.
- **A slice that ended on the last object.** Such a slice still says "more",
  because the scanner has not yet looked for the end. So the look before the
  next slice (`limit_budget`, the pre-slice flag check) and the time look at
  the end of that slice ask `nothing_left()` first. If every frame is a
  procedure at its end, or in-memory program text with only whitespace and
  comments unread, they let a one-object pass find the end. That pass runs no
  object and is not a step.
- **Where `nothing_left()` answers `false`.** It says false, so the old
  behaviour holds, whenever it can't tell without running something: a loop
  frame, a `stopped` context, a `run` file, a filter. That makes it
  sufficient, not necessary: `completed == true` is a promise, while `false`
  means "not known to have finished".
- **Step and memory limits still fail a finished run.** The step count is
  exact however the program is sliced (#1213): a program over the cap is
  reported whether or not it finished, and the memory it holds is still held.
  Instead the error says the work completed:
  - `ErrorDetails::completed` is `true` when the limit was read after the
    program ran to its end.
  - The C API's error JSON has a `completed` key.
  - wasm has `ps_error_completed()`.
  - A canvas that a restore could not bring back within the memory cap
    (`memory_refused`) is a failure of the work, never `completed`.
- **Behaviour change.** `set_interrupt` used to promise that a run during
  which the flag was up fails, however short it is. Now a run that finished
  succeeds, and the flag, which the host owns and which stays raised, stops
  the next run before it starts. A render that finishes just past its
  `max_time` now succeeds instead of reporting `limitexceeded (time)`. That
  includes pscat-mcp's render jobs and CLI `--max-time`.

**(2) Host save and restore.**

- **The calls.** `Interp::host_save() -> Result<Value, PsError>`,
  `Interp::host_restore(&Value) -> Result<(), PsError>`,
  `Interp::clear_dict_stack()` and `Interp::grestore_all()`. The last is for
  psanim's tick checkpoint, `cleardictstack grestoreall save`. They are built on the same
  `save_with_mode`/`restore_with_mode` that `redraw` uses, inside `contained`.
- **What exempts them from the caps and the flag.**
  - They charge no step and read neither the clock nor the flag.
  - They look up no name, so a userdict `restore` is never run.
  - They never touch `set_limits`, so the memory caps keep their base.
  - The meter runs while they do, so what a restore frees is credited to
    `max_interp_memory`.
- **`host_restore`'s errors.** `typecheck`, `invalidaccess` and
  `invalidrestore` (a spent save) change nothing. `limitexceeded (memory)` can
  come from a page device that cannot be brought back; the restore has
  happened by then.

Tests: `tests/host_save_restore_1736.rs`. Finding 4 in `tests/host_api.rs`
(a flag raised in the last slice) is re-pinned to the new behaviour.
