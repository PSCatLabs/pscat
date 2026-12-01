# Performance: pick the cheap form, then measure

Read this when a piece is slow, or before writing one with thousands of marks,
a per-pixel picture, or an animation. Back to [SKILL.md](../SKILL.md). The full
guide, with the measurements, is `docs/guides/performance.md` in the
[pscat repository](https://github.com/PSCatLabs/pscat).

## Measure first

- Time CPU, not the clock: `/usr/bin/time -p pscat --png out.png piece.ps`,
  read `user` + `sys`, best of three. Subtract the same page drawn empty (loading
  every art library is about 20 ms).
- `pscat --profile --png out.png piece.ps` lists the slowest named procedures;
  `--profile-ops` adds built-in operators (about 3x slower: read proportions).
- Change one thing, render again, and check that the picture did not change.

In the art libraries 69-96% of the time is the interpreter running PostScript
(86-96% for strokes) and 2-23% is painting, so: run less PostScript per mark,
or compile per-pixel work. Glow- and blend-heavy pieces (particles, groups) are
the exception: there compositing dominates.

## Cheaper forms

- **`} bind def`** every procedure you call in a loop (a bound call is about
  a third cheaper than an unbound one). Don't name variables after operators.
- **Fewer, larger marks.** A small fill costs 0.4-1 µs, as much as 20-50
  operators; a stroke about twice a fill. Put several shapes in one path and
  fill once.
- **Clip per group, never per mark.** A clip costs several fills.
- **No dictionary per mark.** `<< >>` or `N dict begin ... end` in a loop costs
  as much as a dozen operators: build option dicts once, outside it.
- Nested `gsave` and `rand` are cheap; don't restructure for them.
- Compute in setup what does not change: layouts, scatters, tables.

## Per-pixel work: `kernelimage`

A picture computed pixel by pixel (noise skies, terrain, fractals, ray tracing,
filters) belongs in `w h matrix { i j -> colour } ncomp kernelimage`: compiled,
on every core, byte for byte the interpreter's result, 60-165x faster on the
gallery's pieces. `kernelarray` does the same for a grid of numbers. It pays
when the work is per pixel, numeric, and has no state carried between pixels
(seed randomness from position: `i j hash srand`). It cannot help with
geometry: paths, strokes, clips, text, scatters drawn from one `rand` stream.
`{ ... } 3 kernelcompile` leaves a bool and a string: whether a procedure
compiles, and why not.
Details: `docs/guides/kernels.md`.

## `--bands N`

`pscat --bands 4 --png out.png piece.ps` renders bands on 4 threads, same
bytes. It pays only when the program reads `/BandBBox` and skips work outside
it, which suits per-row images (see "Heavy noise renders" in SKILL.md) and
`kernelimage` (it skips other bands' rows itself). For vector art it rarely
pays: each band repeats the setup and every mark that crosses its edge. A
chalkboard that skipped off-band strokes was only 1.2x faster on the clock, for
2.7x the CPU.

## What the media cost (72 dpi, CPU)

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
mostly not pixels (doubling the dpi added about 30% to a board). Paint is cheap unless it catches on a canvas weave.

## Animation

A film pays per frame. Draw an expensive mark once: on a persistent canvas,
only the stroke being written needs drawing each frame. Redrawing every stroke
whole each frame, clipped to the new part, made a chalk film pay for its chalk
about 10 times. Grow a stroke with `/From 0 /To t` (exact; it redraws the part so
far, about 11 times the whole stroke over 25 frames). Tiny
`/From prev /To now` pieces are cheaper but come out 2-15% lighter (crayon heavier).
