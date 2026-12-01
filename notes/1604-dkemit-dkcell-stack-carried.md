## `dkemit` and `dkcell` carry their values on the stack (issue #1604, 2026-12-01)

The follow-up to #1587 (`notes/1587-native-multi-ellipse-path-builder.md`). After `.appendovals` took
the ellipse paths, the rest of drykit's catch was interpreted: `dkemit`'s per-knuckle arithmetic and
the band walk's per-cell `dkcell`. This issue rewrites both to carry their values on the operand
stack. The catch is bit for bit the same. The gain is about 1.11x on chalk strokes and the poster.
That is small, so the bigger options are listed below as follow-ups, not built here.

### What changed (`lib/drykit.ps` only)

- **The band walk.**
  - `dkcell` was called once per cell a segment reaches. It did 5 `def`s on a cell's first visit and 6 on a repeat and recomputed the column's
    terms each time.
  - It is now two bodies, `dkcell` (a segment) and `dkcellpt` (a dot or a zero-length segment).
    `dkseg1` picks one per segment and hands it straight to `for`, with no extra call.
  - The terms that are constant down a column are computed once per column in `dkseg1`:
    `dkxa = dkx - dkax`, `dkxd = dkxa dkdx`, `dkxq = dkxa^2`, and the key base
    `dkkb = (dkci - dki0) 32768 - dkj0`.
  - The cell's projection, distance and key ride on the stack. The shared tail `dkcellput` records a
    cell, or keeps its nearer segment, through the same `dkseen` dict and buffers as before.
  - The budget guard pops its two working values before it raises, so a rejected catch leaves the
    stack as before (checked: `count` is 0 after a `stopped` guard, and `dkOver` is true in both trees).
- **`dkemit`.**
  - Each knuckle was 14 `def`s (13 plus the `dkk` count) and then a push of six names.
  - It now computes `cx cy ex ey ea eb` on the stack above `q ci cj s`, and `10 6 roll` with four
    `pop`s lifts the six out.
  - Under pscat they go into `.appendovals`'s array. `dkk` becomes the array's length, which is 0
    exactly when no knuckle passed.
  - Ghostscript (no `.appendovals`) names the six and runs `dkoval`, unchanged. So one loop holds
    the arithmetic for both interpreters.
- **Byte identity.**
  - Every arithmetic term is the one the named form computed, in the same order.
  - A hoisted term is the same value.
  - The only change is that some commutative `add`s and `mul`s have their operands the other way
    round, which IEEE 754 makes exact. No term was re-associated.
  - The integer pushes stay integers: the clamp's `0` and `1`, and the whole-page cells' `1 0`.
  - The key arithmetic is integer arithmetic, so it is exact.

### Tried and dropped: a stack-carried `pjheight` memo hit

`pjheight` (paintkit) on a memo hit is about 60 operators, and every catch asks it for every cell.
A version that keeps i, j and the key on the stack, and names them only on a miss, moved `dkstroke`
from 1.109x to 1.112x, and `pkcanvas` + `/Touch` from 1.000x to 0.997x: its misses pay for the
extra stack work. It was reverted. `lib/paintkit.ps` is unchanged. `pjcatch`'s per-cell `def`s were
left too: at about 2 `def`s in roughly 120 operators per knuckle, the most it could gain is a few
per cent of the catch.

**Why the gain is small.** A `def` in pscat costs about what one operator costs (a microbenchmark:
`/z 1 def` about 11 ns, `1 2 add pop` about 12 ns, under load). What costs is the number of objects
executed, so dropping a `def` only pays when it also drops the name pushes and lookups around it.
`roll` and `index` are not free either.

### Measurements

- **Setup.** One binary (this tree's `cargo build --release`) ran two library trees, picked by cwd:
  main at `3272ab30` and this branch. The workloads are `perf1580`'s, at 72 dpi.
- **Instructions retired** are the median of 5, from `/usr/bin/time -l`. They do not depend on load.
- **CPU** (user plus system) is the best of 5, in interleaved A/B pairs. The load average was 5 to 13.
  `/usr/bin/time` reports CPU in 10 ms steps, so for rows under about 0.4 s read the instructions.

| workload | instructions, main | instructions, #1604 | speed-up | CPU, main | CPU, #1604 | speed-up |
|---|---:|---:|---:|---:|---:|---:|
| chalk-proof's poster (board + 149 `dcchalk` strokes) | 84.41 G | 75.63 G | 1.116x | 4.62 s | 4.14 s | 1.116x |
| `dkstroke`, one 400 pt stroke | 2.65 G | 2.39 G | 1.108x | 0.13 s | 0.12 s | 1.08x |
| `dycrayon` | 4.09 G | 3.69 G | 1.108x | 0.21 s | 0.19 s | 1.11x |
| `dhstroke /Medium /compressed` | 3.78 G | 3.38 G | 1.118x | 0.19 s | 0.17 s | 1.12x |
| `dcchalk` (with its board) | 6.43 G | 6.18 G | 1.039x | 0.33 s | 0.32 s | 1.03x |
| 25 growing frames (`grow_frame.ps`) | 31.05 G | 27.83 G | 1.116x | 1.65 s | 1.47 s | 1.12x |
| 25 clipped whole-stroke frames (`grow_clip.ps`, psanim's way) | 52.06 G | 46.07 G | 1.130x | 2.86 s | 2.45 s | 1.17x |
| `pkcanvas` + `pkdry /Touch 0.6`, x10 | 24.24 G | 24.24 G | 1.000x | 1.26 s | 1.27 s | 0.99x |
| the drawing surface alone | 0.43 G | 0.43 G | 1.00x | 0.01 s | 0.01 s | |

- **Each half's share** (`dkstroke`, instructions): the band walk alone gave 1.057x, and with
  `dkemit` 1.108x.
- `dcchalk` alone gains least: its board (the haze field and grain) is most of that file.
- Paint is unchanged, as it should be.

**Where the catch's time is now** (`pscat --profile` on the poster under load, so read it as
shares):
- `dkemit` and the band walk (`dkseg1` with its cell bodies) are roughly a fifth (`dkemit`) and
  a third (the walk) less than on main. That is approximate: the two profiles were taken at
  different times and rescaled by their overall inflation.
- More than half of `dkemit`'s inclusive time is now inside paintkit's per-cell functions, which it
  calls through `//`: `pjheight` (668,000 calls, almost all memo hits), `pjmottle` (160,000 misses)
  and `pjhash` (1.15 million calls).
- In #1587's numbers, `dkemit`'s "2.44 s exclusive" counted these functions as its own, about
  1.2 s of it. So the knuckle arithmetic itself was never the bulk of it.

### Identity

- **The corpus.** `scripts/identity_check.sh <main tree> <one binary> --loader lib/drykit.ps
  --loader lib/drychalk.ps --loader lib/paintkit.ps --control <driver>`: 56 of 56 pages identical
  across 47 files.
- **The control.** It draws a rectangle `/dkemit load length` wide and another if `/dkcellput` is
  defined. It differed, as it must.
- **Paths the corpus may miss**, in a scratch page rendered at 144 dpi from both trees and compared
  with `cmp`: identical. It covers:
  - a dot;
  - a zero-length run;
  - three runs that cross, with varying widths (cells reached by several segments);
  - a rotated and anisotropically scaled CTM;
  - `pjWholePage`;
  - a zero-width run at touch 0.9;
  - a `dkstroke` under `/dkbudget 400` (it did not split: `dkZsplit` ran 0 times. The #324 split is
    exercised by `tests/drykit.rs`'s split test in the gate, which asserts the split happens).
- **The budget guard**, under a `stopped`: the same `count`, `dkOver` and `dkn` in both trees.
- **Ghostscript 10.07.1.** `drystrokes.ps` (`/MEDIUM` 1 to 4), `pkcanvas_dry.ps` and the scratch
  page render, and each PNG is byte-identical between main and this branch. Since the gs fallback
  now runs the same stack code, this is its A/B check.

### Follow-ups, by expected gain

1. **psanim's chalk film: draw each stroke once.** It is not pscat's, but it is the largest lever.
   The film redraws a growing stroke whole every frame, about 10 times its chalk (#1580). If each
   stroke were drawn once into a layer and revealed, most of the 57 s would go: up to about 10x on
   the film, more than anything in the catch can give.
2. **The knuckles' parameters as a `kernelarray`** (#1580 follow-up 2, #1587 follow-up 2).
   - It would cover `pjheight`, `pjmottle` and `pjhash`, plus `dkemit`'s size and jitter
     arithmetic: about half of the catch now.
   - It can stay byte-identical, but it needs the memo, or the plain height, and the permutation
     table in the kernel subset.
   - Its rows are what `.appendovals` takes.
   - Estimate: 1.3x to 1.5x on the poster.
3. **A kernel-built clip mask** (#1580). It replaces the catch's geometry as a whole, so it is the
   biggest per-stroke gain inside pscat. It is not byte-identical, so it needs a tolerance and a
   perceptual review.
4. **The band walk's `dkseen` dict.** About half of the walk's cell visits are repeats. A dense
   array over the catch's box would make each a single `get`. By the microbenchmark (`known` about 62 ns, a dict `get`
   about 72 ns, a plain operator about 12 ns) the dict operators are roughly 12 to 16% of the walk, and a dense array costs memory in proportion to the box, so expect
   a few per cent.
5. **`pjcatch` per-cell `def`s.** A few per cent of a paint catch, at most (see above).
