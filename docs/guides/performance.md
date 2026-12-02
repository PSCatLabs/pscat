# Fast PostScript in pscat

How to make a pscat program render quickly: measure first, choose the cheap form, and know where
the two parallel paths (`kernelimage` and `--bands`) pay off. Every figure here is measured, on an
Apple M4 laptop with a release build. The method and the raw numbers are in
[`notes/1580-perf-measure-kernel-texture.md`](../../notes/1580-perf-measure-kernel-texture.md).

## Measure before you change anything

- **Time the CPU, not the clock.** `/usr/bin/time -p pscat --png out.png f.ps`: read `user` plus
  `sys`. Wall time moves with whatever else the machine is running. Take the best of three runs.
- **`--profile`** prints each named procedure's call count and its exclusive and inclusive time:
  `pscat --profile --png out.png f.ps`. `--profile-ops` adds time per built-in operator. That makes
  the run about 3x slower, so read it for proportions, not absolute times.
- **A native profiler** shows what the interpreter itself is doing: `sample <pid>` on macOS,
  `perf record` on Linux. The issue's `split.py` (in
  [`docs/dev/design/drymedia/prototypes/perf1580/`](../dev/design/drymedia/prototypes/perf1580/))
  turns a macOS `sample` file into interpreter, path, raster, compositing, image and output
  shares.
- **Subtract the baseline.** Loading every art library takes about 20 ms, so a 30 ms render is
  mostly setup. Time the same page with nothing drawn and subtract it.

In the drykit and paintkit workloads measured, 69 to 96% of the time is the interpreter running
library PostScript (86 to 96% for chalk and strokes), and painting (fill, stroke, clip) is 2 to 23%.
Pieces built on glow, blur or transparency groups are different: in a particle film the
interpreter was 4%, compositing 28% and PNG output 46%. So the levers are: run less PostScript, or move pure
per-pixel work into a compiled kernel.

## What things cost

Per call, measured over a million calls (approximate, from a loaded machine):

| operation | ns |
|---|---:|
| an arithmetic operator, a name lookup, `rand`, `setrgbcolor` | 15-40 |
| calling a bound procedure / an unbound one | 30-50 / 55-70 |
| a procedure that `def`s its argument | 85-95 |
| `4 dict begin end` | 60-110 |
| `<< /a 1 /b 2 >>` | 175-325 |
| `gsave grestore` | 35-60 a pair |
| a 1 pt `rectfill` | 425-930 |
| a 2 pt disc, `arc fill` / `arc stroke` | 1,200-2,400 / 2,700-5,600 |
| `gsave`, a rectangle `clip`, a small fill, `grestore` | 2,700-4,800 |
| the same with a circle clip | 5,100-7,700 |

What follows from it:

- **Marks are the expensive part.** A small fill costs as much as 20 to 50 operators. Fewer, larger
  marks beat many tiny ones. Several shapes added to one path and filled once beat one fill each.
- **Clips are the most expensive thing to repeat.** A clip costs several fills. Avoid a clip per
  mark ("clip churn"). Clip once around a group of marks.
- **A stroke costs about twice a fill** of the same outline.
- **A dictionary per mark** (`<< >>` or `N dict begin ... end`) costs as much as a dozen operators.
  Build option dicts once, outside the loop.
- **Nested `gsave` is cheap.** Depth adds little per pair; don't restructure a program for it.
- **`rand` is cheap.** In a loop, it matters for determinism (what a seed reproduces), not speed.

## `bind` your procedures

`/name { ... } bind def` replaces each operator name in the body with the operator itself when the
procedure is defined. Without it, every call looks each operator up through the dictionary stack.

- In pscat a bound call measured 30-50 ns against 55-70 unbound. Binding drykit, artkit and paintkit
  made a chalkboard 1.29x faster (#307).
- In Ghostscript it is 1.5 to 3x on the same libraries, since gs's lookups are slower once userdict
  is large.
- The catch: `bind` freezes the operators as they are at that moment. Redefine `fill` later and a
  bound procedure won't see it. Don't name your variables after operators either (`/fill`, `/ln`):
  `bind` turns such a name into the operator.

## Per-pixel work: `kernelimage` and `kernelarray`

A picture computed one pixel at a time (noise skies, terrain, fractals, ray tracing, filters) should
be a [compiled kernel](kernels.md). `kernelimage` compiles a procedure `i j -> colour` and runs it
16 pixels at a time on every core, byte for byte what the interpreter would make: 61 to 165x on
the gallery's per-pixel pieces. `kernelarray` does the same for a grid of numbers (a height map, a
density field) that you then read or draw from.

Use a kernel when the work is:

- **per pixel or per cell,** with no shared state carried from one pixel to the next;
- **numeric:** arithmetic, comparisons, loops, table reads, the noise operators;
- **seeded from position** if it is random (`i j hash srand`), not drawn from one running stream.

A kernel does not help when the work is:

- **geometry:** paths, strokes, fills, clips, text. A kernel paints an image; it cannot draw a path or
  make a clip;
- **a sequential random stream** (scatter, brush jitter), since the next pixel depends on the last;
- **already cheap.** In the issue's measurements, `pkpaper` over a whole page took 10 ms. A kernel
  layer saves nothing there.

Check what compiles with `{ ... } 3 kernelcompile` (it leaves a bool and a string: the reason, or the kernel's size).
Run once with `/strict .kernelmode`, which makes any fallback to the interpreter an error.

Example: drychalk's board haze is a field sampled on a grid. Rewritten as two `kernelarray`s and a
`kernelimage` it rendered byte-identically and took 27 to 29% off a whole `dcboard` (0.65 s to
0.46 s). A chalk stroke's catch is mostly geometry, but the numbers each of its knuckles is built
from (the cell's height, jitter and size) are a pure function of the cell: since #1608 drykit
computes them with one `kernelarray` per catch, byte-identically, and chalk-proof's whole poster
took 1.5x less CPU.

## `--bands N`

`pscat --bands N --png out.png f.ps` renders the page on N threads, as horizontal bands (by default
two per thread, so 2N bands; `--band-rows` picks the height), and stitches the result. The PNG is byte-identical to a plain render.

- **It pays only for a program that reads `/BandBBox` and skips the work outside it.** Each band runs
  the whole program, so a program that doesn't skip does about K times the work, K the number of bands.
- **It pays most for per-row image work:** a `colorimage` or `image` procedure that computes only the
  rows in its band, or `kernelimage`, which skips the other bands' rows natively.
- **It pays little for vector art.** Setup and any stroke that crosses a band edge are repeated in
  each band. A chalkboard whose program skipped every stroke outside its band, with a 40 pt margin,
  rendered byte-identically under `--bands 4` but only 1.2x faster on the clock, for 2.7x the CPU.
  With the default eight bands it was slower than a plain render.

The skeleton of a band-aware image procedure is in the psart skill ("Heavy noise renders") and in
[Getting started](getting-started.md).

## The art libraries' costs

CPU time on a 72 dpi page, from the issue's measurements (rows for a single mark already have the loading and page subtracted; the board rows include
everything):

| what | time |
|---|---:|
| `pkdry`, a 600 pt stroke | 40 ms |
| `pkdry /Bristles 100`, the same stroke | 220 ms |
| `pkwash` over most of a 720x480 page | 10 ms |
| `pkpaper` over a 720x480 page | 10 ms |
| `pkcanvas`, then a `pkdry /Touch 0.6` stroke over it | 140 ms (the catch is 70% of it) |
| `dcboard`, 1224 x 652 pt with ghost writing | 0.65 s |
| one 400 pt stroke: `dkstroke` / `dcchalk` / `dhstroke` (charcoal) / `dycrayon` | 0.14 / 0.17 / 0.21 / 0.24 s |
| a full board: chalk-proof's 149 strokes and its board | 5.5-5.9 s |
| the #283 chalk proxy at 144 dpi | 15.5 s |

- **Chalk, crayon and charcoal are the expensive media.** 94% of a chalk stroke is its catch: a clip
  of thousands of small ellipses, one per knuckle of the board the stick touches. Cost follows
  stroke length and the number of catch cells, not pixels: a board went from 0.65 s to about 0.85 s
  from 72 to 144 dpi.
- **Paint is cheap** unless a `/Touch` below 1 makes it catch on a `pkcanvas` weave, or the bristle
  count is high.

The [painting guide](painting.md) and [dry media guide](dry-media.md) have per-preset notes.

## Animation

A film pays for its pictures once per frame, so what is cheap in a poster can be slow in a film:

- **Draw an expensive mark once.** chalk-proof's film drew each stroke whole in every frame it spanned,
  clipped to the part written in that frame, and so paid for its chalk about 10 times. On a persistent
  canvas, a finished stroke needs no redrawing; a stroke still being written is the only one a frame
  has to touch.
- **Grow a stroke with `/From 0 /To t`.** It redraws the part drawn so far in each frame. It is exact
  and cheaper than clipping the whole stroke, but over 25 frames it still costs about 11 times the whole
  stroke. Drawing only the new piece each frame (`/From prev /To now`) is cheaper still, but pieces
  that small come out 2 to 15% lighter than the whole stroke (crayon heavier; #1419), so it is not the supported way.
- **Compute what does not change in setup:** layouts, scatters, L-system strings, tables, a kernel's
  lookup arrays.
- **Encoding is part of the bill.** Writing PNG frames was 37 to 46% of the two psanim films
  measured.

## Ghostscript

The art libraries run in Ghostscript too. On chalk gs was 2 to 2.5x faster than pscat (its
interpreter is quicker at the dictionary and arithmetic traffic that dominates). On paint at these
sizes the two were level. pscat-only operators (`kernelimage`, the native noise, `setalpha`) need
the shims described in their guides.
