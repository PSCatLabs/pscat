## `.appendovals`: many ellipses appended to the path in one call (issue #1587, 2026-12-01)

#1580 found that a drykit stroke spends most of its time building its catch, a clip path of
thousands of small ellipses (knuckles). It also found that one interpreted `dkoval` per knuckle was
1.06 s of chalk-proof's 5.9 s poster. This issue adds the native operator. It lands in two PRs:

1. **The operator** in `src/` with its tests and limits. No library uses it yet.
2. **The switch** of `dkcatch` (`dkemit`) and `pjcatch` to the operator when it exists, keeping the
   interpreted procedure as the fallback. It waits for #1419, which is editing `lib/drykit.ps`.

### The operator

`values stride kappa .appendovals -`. `values` is a flat array of numbers, `stride` (4 or 6)
numbers to an ellipse:

- **stride 4**, `cx cy rx ry`: axis-aligned, built as paintkit's `pjoval` builds it;
- **stride 6**, `cx cy ux uy a b`: semi-axis `a` along `(ux, uy)` and `b` across it, built as
  drykit's `dkoval` builds it.

Each ellipse is a moveto, four curvetos and a closepath in user space. `kappa` places the inner
control points as a fraction of the semi-axis. It is an operand, not a constant, so the operator is
an ordinary ellipse builder and not a drykit recipe. It is dot-named, like `.sameclip`, because
neither the PLRM nor Ghostscript has it.

The row layout is the one `kernelarray` produces (`w × h × n` numbers, row-major, interleaved). So
a later kernel that computes the knuckles' parameters can feed it with no reshaping.

### Byte identity, and how it is held

The operator must make the path the procedures make: the same segments, the same control points, the
same order, bit for bit. Three things hold it:

- **The same arithmetic, term for term.** The coordinates are computed in the procedures' order,
  through `ops::arith`'s `num_add`, `num_sub`, `num_mul` and `num_neg`. These are the functions the
  `add`, `sub`, `mul` and `neg` operators now call too, so the integer rules cannot drift between
  them. An integer stays an integer until it overflows, and `0 neg` is the integer 0, not `-0.0`.
  This matters for signed zeros. drykit's whole-page test cells use `dkex 1 dkey 0` (integers):
  `dkey neg dkeb mul` is then `+0.0`, where a real `-0.0` would give `-0.0`, and `cx + (-0.0)`
  differs from `cx + 0.0` when `cx` is `-0.0`.
- **The same path calls.** The points go through `Gfx::moveto_checked`, `Gfx::curveto` and
  `Gfx::closepath`, which the `moveto`, `curveto` and `closepath` operators use. That covers the f32
  device transform, the `setbbox` box test and the moveto that replaces a pending moveto.
- **Tests against the library source.**
  - `src/ops/ovals.rs`'s unit tests read `pjoval`'s and `dkoval`'s bodies out of `lib/paintkit.ps`
    and `lib/drykit.ps` and run them with `moveto` and `curveto` redefined to collect their operands.
    They compare every coordinate's f64 bits with the operator's arithmetic. The inputs are every
    tuple of a sign-sensitive set (integer 0, `0.0`, `-0.0`, 1, -1.5, 0.3), which is 1296 tuples at
    stride 4 and 46656 at stride 6, plus 4000 seeded tuples of a wider set with overflowing integers.
  - Two mutations that change only a signed zero or an association order fail them:
    `(uy neg) b mul` changed to `(uy b mul) neg`, and `cx + x1` changed to `cx - (x1 neg)`.
  - `tests/appendovals.rs` builds 500 ellipses each way, through the real (bound) library procedures
    under a rotated, scaled CTM, and compares the device-space path's f32 bits.

The f64 comparison is the stronger one. The device transform rounds to f32 first, which hides most
f64 differences, but not one that lands on a rounding boundary.

### Limits (DISPATCH.md's first-pass checklist)

1. **Memory.** `Gfx::path_reserve_bytes` gives the bytes the path's one `reserve` may allocate:
   nothing if there is room, else at least double the old capacity. `check_alloc` gets that figure
   before the reserve. `tests/appendovals_memory.rs` watches the heap with a spinning thread and sees
   a refused call of 400,000 ellipses grow it by under 8 MiB. Without the check it grew 67 MB before
   the first look in the loop refused it.
2. **Work.** A step per ellipse.
3. **Polling.** `poll_limits(1024)` every 1024 ellipses.
4. **The last look.** `poll_limits(rest)` before every return after the operands are taken, the
   error returns included. A limit passed during the call wins over the error that ended it.
5. **Refusal.** The operands come off through `pop`, `pop_int` and `pop_num`, so the operand ledger
   puts them back. `path_mark`/`path_finish` take a failed call back whole: the path, the current
   point and the `setbbox` box are as they were.
6. **Tests.** `every_ellipse_is_a_step` (1, 1023 and 5000 ellipses cost exactly that many steps),
   `the_ellipses_built_before_a_failure_are_charged` (a bad element after 1500 ellipses costs 1500
   steps), `a_step_limit_beats_the_error_that_ended_the_call`, and
   `a_step_limit_stops_the_call_with_the_path_and_operands_as_they_were`.
7. **Mutations.** Taking out the `check_alloc`, the in-loop poll, or the last look each fails at least
   one of these tests.

**The cost harness sees it as `O1`.** Its integer alphabet is 0 and 1, and every stride other than
4 or 6 is a `rangecheck` before the loop. So no probe reaches the ellipses, and the row in
`tests/data/operator_cost_classes.txt` is `O1`. The tests above are what hold the charge.

### What it is worth (measured with the prototype switch)

This is a prototype: the PR 2 switch made in a scratch tree on top of PR 1's binary, against main
at `c7202781`. CPU time (user plus system) is from `perf1580/bench.py`, best of 3, in 3 interleaved
rounds, with the load average between 10 and 44. The table gives the best of each column.

| workload | main | prototype | speed-up |
|---|---:|---:|---:|
| chalk-proof's poster (149 strokes and the board) | 5.51 s | 4.63 s | 1.19x |
| #283 proxy, ghost, 144 dpi | 5.65 s | 4.76 s | 1.19x |

The renders of the poster, `drystrokes.ps` and `pkcanvas_dry.ps` were byte-identical.

The ellipses' share (`dkoval`, 1.06 s in #1580) is gone. `pscat --profile` on the prototype shows
`dkemit` at 2.44 s exclusive and `dkcell` at 1.37 s: the per-cell arithmetic and the band walk,
which are interpreted. So the issue's 1.5 to 2x, which counted the knuckles' parameters as a
`kernelarray` as well, is not reached by the operator alone. PR 2 measures the final switch and the
per-preset numbers.

### PR 2 (after #1419)

- **`dkemit`.** At its start, `/dkPovals systemdict /.appendovals known def`. Put `[` before the loop
  over cells. Push `dkcx dkcy dkex dkey dkea dkeb` in place of `dkoval`, then
  `] 6 0.5523 .appendovals` after the loop.
- **`pjcatch`.** The same, with `] 4 0.5523 .appendovals`, its four operands left on the stack in
  place of `//pjoval exec`.
- **Ghostscript and the kernel shim.** They take the old loop unchanged.
- **The probe's def.** A def at depth 1 inside the procedure, since `build.rs` panics on a depth-0
  `/name systemdict /x known def`.
- **Identity.** `scripts/identity_check.sh` with `--loader lib/drykit.ps --loader lib/drychalk.ps
  --loader lib/paintkit.ps`.
