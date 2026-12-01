<!-- cloud: replace-file -->
# Performance: pick the cheap form

Read this when a piece is slow or fails on the time limit, or before writing
one with thousands of marks, a per-pixel picture, or an animation. Back to
[SKILL.md](../SKILL.md). The full guide, with the measurements, is
`docs/guides/performance.md` in the
[pscat repository](https://github.com/PSCatLabs/pscat).

The hosted server has no profiler and no `bands` option: each render runs on
one thread under the time limit `get_renderer_info` reports. Find the slow part
by running `validate_postscript` on the program with sections removed, or by
bracketing a section with `usertime` and printing the difference (the tool
returns what the program prints).
In the art libraries 69-96% of the time is the interpreter running PostScript
(86-96% for strokes) and 2-23% is painting, so: run less PostScript per mark,
or compile per-pixel work. Glow- and blend-heavy pieces (particles, groups) are
the exception: there compositing dominates.

## Cheaper forms

- **`} bind def`** every procedure you call in a loop (a bound call is about
  a third cheaper than an unbound one). Don't name variables after operators.
- **Fewer, larger marks.** A small fill costs as much as 20-50 operators; a
  stroke about twice a fill. Put several shapes in one path and fill once.
- **Clip per group, never per mark.** A clip costs several fills.
- **No dictionary per mark.** `<< >>` or `N dict begin ... end` in a loop costs
  as much as a dozen operators: build option dicts once, outside it.
- Lower the `dpi` for drafts; compute in setup what does not change.

## Per-pixel work: `kernelimage`

A picture computed pixel by pixel (noise skies, terrain, fractals, ray tracing,
filters) belongs in `w h matrix { i j -> colour } ncomp kernelimage`: compiled,
byte for byte the interpreter's result, 60-165x faster on the gallery's
pieces. `kernelarray` does the same for a grid of numbers. It pays when the
work is per pixel, numeric, and has no state carried between pixels (seed
randomness from position: `i j hash srand`). It cannot help with geometry:
paths, strokes, clips, text, scatters drawn from one `rand` stream.
`{ ... } 3 kernelcompile` leaves a bool and a string: whether a procedure
compiles, and why not.

## What the media cost (72 dpi)

| | |
|---|---:|
| `pkdry`, 600 pt stroke / with `/Bristles 100` | 40 ms / 220 ms |
| `pkwash` or `pkpaper` over a 720x480 page | 10 ms |
| `pkdry /Touch 0.6` on a `pkcanvas` | 140 ms |
| `dcboard`, 1224 x 652 pt | 0.65 s |
| one 400 pt stroke: `dkstroke` / `dcchalk` / `dhstroke` (charcoal) / `dycrayon` | 0.14 / 0.17 / 0.21 / 0.24 s |
| a full chalkboard, about 150 strokes | 5.5 s |

Chalk, crayon and charcoal are the expensive media: almost all of a stroke is
its catch (a clip of many small ellipses), and the cost follows stroke length,
mostly not pixels. Paint is cheap unless it catches on a canvas weave.
