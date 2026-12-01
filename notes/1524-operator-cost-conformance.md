## Operator cost conformance harness and extreme-value sweep (issue #1524, 2026-11-29)

Codex's commonest blocking finding on the 0.8.0 `src/` PRs was work not
charged against the limits: a scan with no charge, a charge skipped on an
error path, an allocation not preflighted. Two generic tests now look for it
in every operator, found in `systemdict` at test time.

- `tests/operator_cost_conformance.rs` discovers each operator's operand
  tuples from a small alphabet, swaps one operand at a time (and all the
  composite ones at once) for a large fixture (16 MiB string, 1M-element
  array and procedure, 1M-entry dictionary, 16 MiB name, the count 10^7, a
  100000-deep operand stack), and compares `steps_used` with the small run.
  Steps are exact, so they decide `linear` against `O1`; CPU time (best of
  three, thread clock) only flags uncharged work, and fails only past 500 ms
  for a probe nobody classified, ten times the line at which the classify run
  proposes a row. That margin makes a timing failure unlikely on a slower
  runner, not impossible: the steps decide every pinned class, and CPU time
  is only a second signal. Linear
  probes also run a hundred caught calls into a small cap and a halfway stop
  that must leave the operands. Classes are pinned in
  `tests/data/operator_cost_classes.txt`; `docs/dev/OPERATOR_COSTS.md` says
  how to read and extend it. Eight shards run on parallel threads, 10-15 s
  of wall time on the `ci` profile.
- `tests/operator_extreme_values.rs` runs every operator on every tuple of
  zero to three extreme numbers (NaN, inf, -0.0, the integer extremes, ±1e300)
  and a few composite operands, with and without a current path, under
  step, time and memory caps. No single-operator panic turned up; the #1522
  stroke panic was listed in `tests/data/operator_panic_gaps.txt` and checked
  to still panic, so the row went when it was fixed (`notes/1522-stroke-huge-width-panic.md`;
  the list is empty now, and `the_old_known_panic_programs_do_not_panic` keeps
  the program under test). About a second.

Mutation evidence: removing the charge from `token`, `search`, `cvs` or
`rectstroke` fails the harness on the `linear` rows of each (`token S@0`,
`search S@0,S@1,S1+S0`, `cvs S1+S0,N1+S0`, `rectstroke A@0`).

Fixed here, as one-line charges through a new `Interp::charge_slots` (a step
per 64 slots, the `UserObjects` rate): array and dictionary `copy`, array
`putinterval` (its rangecheck now comes before the snapshot, so a refused
copy does no work), `array` (10^7 nulls took 58 ms uncharged) and `aload`.

Left as `exempt (known gap)` rows (40 operators, 130 probes), grouped by
cause:

- a string used as a dictionary key is interned whole, uncharged (about
  10 ms a call for 16 MiB): `def put get known undef load where store
  definefont findfont selectfont`;
- resource operators with a large key or category: `defineresource
  findresource resourcestatus undefineresource`;
- `eexec` decrypts a whole string uncharged (50 ms for 16 MiB);
- a 16 MiB string as a file name (`status`, `readreals`), 6-8 ms a call;
- `setdash` copies its array uncharged (5 ms for 1M);
- `>>` scans the stack for its mark, `n copy` copies the stack (3.5 ms at
  100000, bounded by `MaxOpStack`); `counttomark`, `cleartomark` and `]`
  scan the same way uncharged but too cheaply at this depth for the CPU
  signal, so they read `O1`;
- under 1 ms a call, flagged on some runs and not others (a pinned gap is
  never retimed, so a quicker machine does not fail it): string comparisons (`lt le gt ge`), a large name's text
  (`= == =only eq ne load filter setcolorspace get`), image data strings
  (`image imagemask colorimage`), the `xshow` family, `writereals`.

Not done: a memory-preflight check per operator (the memory cap counts the
whole process, which parallel shards would share), and compound sequences in
the sweep beyond the one known program.

### Codex round 1 (PR #1535)

- Dictionary `copy` asks the memory cap for its peak (the pairs list, the
  destination's grown table, the journal copy) before it writes; array
  `copy` and `putinterval` charge the journal's copy of the destination
  inside a `save` (`Interp::charge_slots_into`); `aload` asks for three times
  the array (snapshot plus the operand stack's growth).
- `Interp::look_before_publish`: `array`, `string`, `aload`, `copy`,
  `putinterval`, `token`, `search` and `cvn` look at the limits after making
  a large result and before publishing it, so a time or memory stop leaves
  the operands. `dict` ignores its capacity, so it allocates nothing to look
  after.
- `bind` under limits walks the procedure once without changing it, charges
  that work (and the journal copies) at once, then binds without stopping:
  a limit never leaves a procedure half bound.
- The harness's procedure fixture holds executable names, the operand check
  compares contents, attributes and shared storage, a clock stop joins the
  step stop for every probe charged a thousand steps or more (a `late` class
  for those that publish anyway: `rectstroke`), and
  `tests/operator_cost_memory.rs` checks the memory cap (`memory (known gap)`
  rows: `kernelcompile`, `writereals`). At most three shards run at once.

### Codex round 2 (confirmation)

- `aload` asks the memory cap for the operand stack's actual growth (its
  length and capacity decide whether pushing doubles its buffer), not a
  fixed multiple: a stack just under a doubling had passed the estimate.
- Left as `late (known gap)` rows: array `copy`, `aload` and array
  `putinterval` look at the clock before they copy the elements, so a time
  stop that lands during the copy can find the operands taken. The effect is
  bounded by one copy of the operand, and how often it happens depends on
  the machine's load.

