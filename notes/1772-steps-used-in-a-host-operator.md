## `steps_used()` inside a host operator counts the running slice (issue #1772, 2026-12-19)

psanim charges a `cachedlayer` hit what its miss cost, so a step budget passes or fails the same frames whatever
the cache holds. It reads `Interp::steps_used()` before and after the miss from inside a host operator, and got 12 for
a miss of about 2770 steps: the method returned the field, which moves only when a slice ends. Its doc already said
the operator sees its own slice's steps; the exact count was the private `steps_so_far()` (#1213).

### What changed

`steps_used()` is now `steps_so_far()` plus the host-side copies not yet charged (`host_steps_pending`, what
`Interp::lookup` adds from inside an operator), while a limit is set. With no limit it still returns the field,
which stays 0, as documented. Signature and public surface unchanged: nothing removed or renamed, so `pscat-mcp`
and the doc(hidden) items it builds on are untouched. Between slices the value is the same as before (the slice
count is back to 0, nothing is pending). The step loop is untouched: `steps_so_far()` reads the counters the loop
keeps anyway (`slice_budget - slice_left`, and `POLL_PERIOD - poll_in`), so the cost is on the reader.

psanim's shape (PR psanim#546): a native operator cannot run a procedure, so it is a pair of operators around the body on
the same execution stack, both reading in the ordinary step loop: that is what the tests below read. (psanim's merged
fix for the step budget stopped keeping layers under a cap, so it does not need the reading itself; the ask stands for
any host that charges one piece of work what another cost.)

### Tests

`tests/host_steps_used_1772.rs` (all under a step cap, as the vacuity lint wants): the reading at the first
`probe` of a program is 1; the readings and the end count are identical for `run_str` and slices of 1, 2, 3, 7, 64,
511, 512, 4095, 4096 and 100000 steps (an empty `for` loop is in the program, so the `tick` term is exercised); with
`step_n(1)` the reading inside the operator equals the exact count between slices straight after; no limit reads 0
inside the operator; a `lookup` of a 20000-element array raises the reading at once. Mutation checks: the old
accessor (`self.steps_used`) fails four of the five; leaving out `host_steps_pending` fails the lookup test.

### Deferred (DEVIATIONS)

| Item | Why |
|---|---|
| The KiB a decode filter has produced, and mesh and transparency-group work since the last look, are not in the reading | They are taken by `sync_decode_budget`, which needs `&mut self`; `steps_used` is `&self` and public. A reading is exact for the work the interpreter's own loop and the host's copies did, and these are folded at the next look at the limits (the same moment the program is charged for them). |
| A run started from inside an operator restarts the count | It always did (`begin_source` resets it, #1213); not changed here. |

No identity check: no PostScript-visible behaviour changes (the figure is read by hosts only), so there is no
control a render could use.
