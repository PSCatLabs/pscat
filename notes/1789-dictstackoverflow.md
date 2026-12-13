## `begin` raises `dictstackoverflow` at `MaxDictStack` (issue #1789, 2026-12-12)

`MaxDictStack` (500) was a parameter that read back and was never enforced, so
`{ 1 dict begin } loop` ran until a step or time budget stopped it. Now `begin`
(and the systemdict `eexec` pushes) raise `dictstackoverflow` when the
dictionary stack already holds 500 dictionaries, the three permanent ones
included: 497 user `begin`s fit. `PsError::DictStackOverflow` is a new variant
(the enum is `#[non_exhaustive]`), with an `errordict` handler and a
`from_name` entry like every other catchable error.

- The refused `begin` leaves its dictionary on the operand stack and the
  dictionary stack untouched (the operand ledger puts it back), as in gs.
- Constant work and one stack slot: nothing to charge, no loop, no allocation.
  The step limit still ends a runaway loop only if the loop is not `begin`.
- Deviation from gs 10.07 and the PLRM: gs stops at a `countdictstack` of 510;
  on the error it pushes an array snapshot of the dictionary stack (the PLRM
  says so), not the dictionary, and resets the dictionary stack to the three
  permanent dictionaries, so its `stopped` handler sees a depth of 3. pscat
  stops at the declared 500 and, as the issue asks, leaves the dictionary
  operand and the dictionary stack as they were. A program nesting 501 to 510
  `begin`s runs in gs and raises here.
- The kernel compiler models `begin` with its own static scopes and had no
  such error, so under `/auto` and `/strict` a kernel could succeed where the
  interpreter raised (Codex round 1, PR #1794). Its `begin` now refuses to
  compile when the host's dictionaries, the one each pixel's fallback call
  pushes, the kernel's open scopes and this `begin` could pass 500: `/auto`
  runs the interpreter (and gets its error), `/strict` reports "not
  compiled" as it does for anything else it cannot compile. The check is
  static, so a `begin` in a branch that is never taken still keeps the
  program in the interpreter at that depth.
- Tests: `tests/dictstackoverflow.rs`.
