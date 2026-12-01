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

### PR 2: the switch (after #1419)

- **`dkemit`** (`lib/drykit.ps`) checks once per catch for `.appendovals`
  (`/dkPao systemdict /.appendovals known def`, a def at depth 1, since `build.rs` cannot read a
  depth-0 one).
  - Under pscat it opens `[` before the loop over cells, pushes `dkcx dkcy dkex dkey dkea dkeb`
    where it called `dkoval`, and ends with `] 6 0.5523 .appendovals`.
  - Ghostscript, and any interpreter without the operator, runs the old loop unchanged.
- **`pjcatch`** (`lib/paintkit.ps`) does the same with `] 4 0.5523 .appendovals`. The four operands
  it already pushed for `//pjoval exec` stay on the stack.
- **The rows go on the operand stack.**
  - The worst case is drykit's 150,000-cell budget, 900,000 numbers, plus the array `]` makes of
    them.
  - The test-only whole-page catch (`userdict /pjWholePage`) has its own cap of 4,000,000 cells,
    up to 24 million numbers. This is transient memory the old loop never used, and `--max-memory`
    counts it.
  - pscat's operand stack has no fixed limit, and the fallback never builds the rows.

**Identity.** `scripts/identity_check.sh` was run with PR 1's tree as the base, one binary (PR 1's)
for both trees, and `--loader lib/drykit.ps --loader lib/drychalk.ps --loader lib/paintkit.ps`. 56 of
56 pages were identical across 47 files. The control, whose rectangle's width is `/dkemit load
length`, differed. The renders of `drystrokes.ps` (dkstroke) and `pkcanvas_dry.ps` under Ghostscript
10.07.1 were checked by eye: the fallback runs.

**Speed-up against main** (`dbc1f1d7`, with #1419), on the `perf1580` workloads at 72 dpi.
- **Instructions retired** (`/usr/bin/time -l`) do not depend on the machine's load, which ran from
  10 to 150 during these runs.
- **CPU time** is best of 5, run in A/B pairs, at a load average around 10 to 47.

| workload | instructions, main | instructions, PR 2 | speed-up (instructions) | CPU, main | CPU, PR 2 | speed-up (CPU) |
|---|---:|---:|---:|---:|---:|---:|
| chalk-proof's poster (board + 149 `dcchalk` strokes) | 99.22 G | 84.00 G | 1.18x | 6.69 s | 5.93 s | 1.13x |
| `dkstroke`, one 400 pt stroke | 3.06 G | 2.64 G | 1.16x | 0.19 s | 0.17 s | 1.12x |
| `dycrayon` | 4.90 G | 4.08 G | 1.20x | 0.32 s | 0.28 s | 1.14x |
| `dhstroke /Medium /compressed` | 4.32 G | 3.76 G | 1.15x | 0.29 s | 0.25 s | 1.16x |
| `dcchalk` (with its board) | 6.80 G | 6.39 G | 1.06x | 0.44 s | 0.41 s | 1.07x |
| 25 growing frames (`grow_frame.ps`) | 36.37 G | 30.88 G | 1.18x | 2.17 s | 1.93 s | 1.12x |
| 25 clipped whole-stroke frames (`grow_clip.ps`, psanim's way) | 61.85 G | 51.78 G | 1.19x |  |  |  |
| `pkcanvas` + `pkdry /Touch 0.6`, x10 | 25.92 G | 24.11 G | 1.08x | 1.73 s | 1.58 s | 1.09x |
| `pkdry /Bristles 100` (no catch) | 4.35 G | 4.35 G | 1.00x | 0.26 s | 0.25 s | 1.04x |
| the drawing surface alone | 0.43 G | 0.43 G | 1.01x |  |  |  |

The ellipse paths were the cheap part of the catch. What remains is:
- in `dkemit`, the per-cell height, hash and size arithmetic and its `def`s;
- in `dkband`/`dkcell`, the swept-band walk, a dict write per cell visited;
- in `pjcatch`, `pjheight`, `pjhash` and `pjwander`.

So the issue's 1.5 to 2x is not reached. paintkit gains least: its knuckles are fewer and its
per-cell work heavier. Strokes that build no catch (`pkdry` without `/Touch`) are unchanged.

### Follow-ups

1. **`dkemit` without the `def`s.** Compute each knuckle's six numbers straight onto the stack:
   about 8 `def`s per knuckle. It must keep the arithmetic order, and stays byte-identical.
2. **The knuckles' parameters as a `kernelarray`** (#1580 follow-up 2). This needs `pjheight`'s memo
   and the permutation table in the kernel subset. The row layout `.appendovals` takes is
   `kernelarray`'s.
3. **The band walk (`dkcell`)**, the other large share: a dict write per cell visited.
4. **Reuse the arithmetic in `noise.rs`.** Its own `n_op` copies of add/sub/mul could call
   `ops::arith::num_add`, `num_sub` and `num_mul` (a review nitpick).
