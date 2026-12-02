## `dkemit` computes the knuckles with `kernelarray` (issue #1608, 2026-12-02)

The follow-up #1604 proposed (`notes/1604-dkemit-dkcell-stack-carried.md`, follow-up 2). After
#1587 and #1604, about half of a chalk catch was the per-knuckle parameters: paintkit's `pjheight`
(with its memo), `pjmottle` and `pjhash`, and `dkemit`'s size and jitter arithmetic. Under pscat
`dkemit` now computes every cell's knuckle in one compiled `kernelarray` and hands the passing
rows to `.appendovals`. The catch is bit for bit the same. Chalk-proof's poster runs 1.51x fewer
instructions and 1.50x less CPU.

### What changed

- **`lib/paintkit.ps`** gains two `@internal` procedures, and changes nothing that exists:
  - `pjmottlem` (`x y M -> v`) is `pjmottle` with the lattice spacing on the stack. `pjmottle`
    reads `userdict /pjM get`, and a kernel cannot read a dictionary.
  - `pjhpure` (`i j -> h`) is `pjheight`'s miss branch, term for term, with no memo. It reads
    `pjp`, `pjhr`, `pjhw` and `pjhM` by name, which the caller defines.
  - They are copies, not a refactor of `pjheight`. Routing `pjheight`'s miss through them (one
    formula) cost `pkcanvas` + `pkdry /Touch` 1.8% more instructions (24.22 G to 24.65 G for 10
    strokes), because paint's misses paid for the extra call and `def`s. The new `%%SelfTest`
    `pjhpure-is-pjheight` pins the copies to the originals: the same value and type for 72 cells
    (in and past the memo's range) on four surfaces (whole and fractional `/Relief`, a tiny
    `/Mottle`), and `pjmottlem` against `pjmottle`. Adding `1e-12` to `pjhpure` fails it.
- **`lib/drykit.ps`:**
  - `dkknuckle` (`q ci cj d -> cx cy ex ey ea eb`) is the old loop's passing branch, moved out
    unchanged, so the kernel and the interpreted loop share it. It reads the cells' nearest
    segments as `dkSB`.
  - `dkkrow` (`i j -> cx cy ex ey ea eb 1`, or seven 0s) is the kernel: cell `i`'s key, `pjhpure`,
    then `dkknuckle` when `d > 0`.
  - `dkKern` (a procedure, so a test can define it `false`) probes `systemdict` for `kernelarray`
    and `.appendovals`. The shim defines `kernelarray` in the current dictionary, so Ghostscript
    and the shim take the interpreted loop, which is the old loop with the branch now called
    through `dkknuckle`.
  - With `dkKern`, `dkemit` takes `dkkeybuf` and `dksegbuf`'s first `dkn` entries as `dkKB` and
    `dkSB` (the buffers are kept between catches and are longer, so the slices keep the table
    snapshots `dkn` long, and the buffers in `userdict` are not touched), runs
    `dkn 1 /dkkrow load 7 kernelarray`, and gathers the rows whose flag is 1, in order, between
    `[` and `]` for `.appendovals`. Cells that do not pass are dropped there.
  - The kernel path is skipped when `dkn` is 0, or above 2,396,745 (7 values a cell would pass
    `kernelarray`'s 16,777,216 limit; a `dkwhole` test catch may have 4,000,000 cells).
- **The memo.** The kernel path neither reads nor fills `pjmemo`. A height is a pure function of
  the surface (`pkcanvas` is the only writer of `pjP`, `pjW`, `pjM` and `pjR`, and it resets the
  memo with them), so the memo never changed output. The poster's peak memory fell from about
  129 MB to about 79 MB: on main its memo ends the poster holding 159,895 heights, on this
  branch none (drykit no longer fills it), which is probably most of the drop.

### Byte identity

- **The corpus.** `scripts/identity_check.sh <base tree> <one binary> --loader lib/drykit.ps
  --loader lib/drychalk.ps --loader lib/paintkit.ps --control <driver>`: 56 of 56 pages identical
  across 47 files. The control draws a rectangle when `dkkrow` is defined, and differed.
- **The fallback.** The same check (drykit and drychalk loaders) with the head's `dkKern` edited to
  `false`: 13 of 13 identical, control differed.
- **The kernel compiles.** Every `perf1580` stroke workload under `/strict .kernelmode` (a fallback
  is an error) renders, with `.kernelstats` `[2 0 0]` (`dkstroke`), `[7 0 0]` (`dycrayon`),
  `[2 0 0]` (`dhstroke`) and `[14 0 0]` (`dcchalk` with its board's 5), and identical to base.
- **Paths the corpus may miss**, on a scratch page at 144 dpi from both trees, compared with `cmp`:
  identical. A dot, a zero-length run, crossing runs of varying width, a light touch (0.2), a
  rotated and anisotropically scaled CTM, `pjWholePage` (integer `1 0` axes), a stroke under
  `/dkbudget 400`, and all of it again on a canvas translated by -30000 so the cells are past the
  memo's range (cell indices about 50,000).
- **`tests/drykit.rs`** `the_knuckles_through_a_kernel_match_the_interpreted_loop` pins it in CI:
  that page at 2x under `/strict .kernelmode`, with the kernel and with `dkKern` defined `false`,
  pixel for pixel, near and past the memo's range, and `.kernelstats` 7 or more compiled with none
  partly or wholly interpreted. Adding 0.01 to the kernel's height fails it.
- **Ghostscript 10.07.1.** `drystrokes.ps` (`/MEDIUM` 1 to 4) and `pkcanvas_dry.ps` render
  byte-identically from base and head (the interpreted loop).

### Measurements

- **Setup.** One binary (this tree's release build) ran the two library trees, picked by cwd: main
  at `41e682fa` and this branch. `perf1580`'s workloads at 72 dpi. Interleaved A/B pairs, 5 each,
  `/usr/bin/time -l`. CPU (user + sys) is the best of 5, instructions retired the median, peak RSS
  the largest. Load average 5 to 15. Run on the committed head with nothing else running. PNGs identical in every row.

| workload | instructions, main | instructions, #1608 | speed-up | CPU, main | CPU, #1608 | speed-up | peak RSS main / #1608 |
|---|---:|---:|---:|---:|---:|---:|---:|
| chalk-proof's poster (board + 149 `dcchalk` strokes) | 71.85 G | 47.56 G | 1.511x | 3.89 s | 2.59 s | 1.50x | 129 / 79 MB |
| `dkstroke`, one 400 pt stroke | 2.35 G | 1.44 G | 1.633x | 0.12 s | 0.07 s | 1.7x | 58 / 56 MB |
| `dycrayon` | 3.65 G | 2.07 G | 1.766x | 0.19 s | 0.10 s | 1.9x | 57 / 57 MB |
| `dhstroke /Medium /compressed` | 3.34 G | 2.18 G | 1.529x | 0.17 s | 0.11 s | 1.5x | 58 / 59 MB |
| `dcchalk` (with its board) | 4.47 G | 3.74 G | 1.195x | 0.23 s | 0.19 s | 1.21x | 50 / 53 MB |
| chalk-proof's board alone (its ghost writing is chalk) | 8.29 G | 6.79 G | 1.220x | 0.43 s | 0.35 s | 1.23x | 72 / 67 MB |
| 25 growing frames (`grow_frame.ps`) | 26.12 G | 19.81 G | 1.319x | 1.40 s | 1.06 s | 1.32x | 50 / 50 MB |
| 25 clipped whole-stroke frames (`grow_clip.ps`, psanim's way) | 44.37 G | 32.81 G | 1.353x | 2.37 s | 1.76 s | 1.35x | 52 / 51 MB |
| `pkcanvas` + `pkdry /Touch 0.6`, x10 (paint, unchanged) | 24.23 G | 24.23 G | 1.000x | 1.26 s | 1.27 s | 0.99x | 57 / 57 MB |

- **Small and large catches.** 800 strokes 1.5 pt long (small catches, one kernel call each):
  6.91 G to 5.36 G instructions (1.29x), so a call's fixed cost does not outweigh even a small
  catch. One 680 pt stroke 50 pt wide (catches of about 89,000 cells): 25.13 G to 11.88 G
  (2.12x), peak RSS 241 to 255 MB (+6%: the kernel's array of 7 numbers a cell).
- **Peak RSS** is a single largest reading and moves a few MB between runs of one tree. Read only
  the poster's drop and the wide stroke's rise as real.
- The poster's gain (1.51x) is above #1604's estimate of 1.3 to 1.5x: the kernel also replaces
  `dkemit`'s own arithmetic and the memo's dict traffic, not only the three paintkit functions.

### Follow-ups, by expected gain

1. **psanim's chalk film: draw each stroke once** (#1604 follow-up 1). Still the largest lever.
2. **`pjcatch` the same way.** Paint's catch is the same shape: a grid `pji0..pji1` by
   `pjj0..pjj1` that maps straight onto `kernelarray`'s row-major order (`w` the `j` extent), plus
   `pjwander`, which is pure too. Not done here: it is not psanim's workload, and paint's misses
   showed how sensitive that path is. Expect a gain like `dkstroke`'s on `pkdry /Touch`.
3. **The band walk.** With the knuckles compiled, `dkseg1`'s cell walk and its `dkseen` dict are
   most of what is left of the catch (#1604 follow-up 4).
4. **A kernel-built clip mask** (#1580). Not byte-identical.
