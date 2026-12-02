# #1522: a stroke or a clip of extreme size no longer panics

`1e10 setlinewidth 10 10 moveto 50 50 lineto 50 10 lineto stroke` panicked at
`alpha_runs.rs:189`. That file is **tiny-skia 0.12's**, not this repo's: its
anti-aliased `fill_path` and `Mask::fill_path` supersample 4x4 and keep
coordinates in `i32` after the shift, so they are only sound while a path's
bounds stay under about 2^29 device pixels.

| A path reaching | tiny-skia's anti-aliased fill |
|---|---|
| up to 5e8 px | right |
| from about 2^29 (5e8) px | drops the path (a 3e9 diagonal line vanished where gs draws it) or panics, `unwrap` on a `None` run length: the base panics on a diagonal to 6e8 and 1e10, draws nothing at 1e9 for other shapes |

Since #1560 the panic was contained (exit 101, a poisoned interpreter), but the
input was still a crash. It was not only a wide pen: `-1e10 -1e10 2e10 2e10
rectclip` and `20 setlinewidth 0 0 moveto 1e8 1e8 lineto 20 1e9 lineto stroke`
panicked the same way, and a stroke to a far point, or a clip of 1e9, silently
drew nothing.

## What gs draws (one 612 x 792 canvas, 72 dpi)

The issue's path, ink pixels (any pixel under 250 of 255):

| width | gs | pscat before | pscat now |
|---|---|---|---|
| 1e3 | 428216 | 427340 | 427340 |
| 1e6, 1e7 | 479404 | 479394 | 479394 |
| 3e7, 1e8, 1e10, 1e30 | 141 (a hairline) | panic at 1e10 and up (1e9: 479394) | 479394 |

gs keeps fixed-point coordinates and saturates them at 2^23 (about 8.4e6):
`1e8 setlinewidth ... strokepath pathbbox` reads back `8.38876e+06 150.5 100
-8.38851e+06`. Up to a width of 1e7 gs fills the page as pscat does; from about
3e7 it falls back to a one-pixel line that does not even follow the path
(from the page corner). That is an overflow artefact, not a behaviour to copy.
pscat keeps the mathematically right picture: a pen that reaches farther than
the page covers it. The program prints `done`. Listed in `DEVIATIONS` terms: gs
paints a hairline for a pen over about 3e7; pscat paints the page.

## The fix

- **A path past tiny-skia's range goes to `coverage.rs`** (`RASTER_SAFE_COORD`,
  2^28, half the first failure; `beyond_raster_range`). Two places hand
  tiny-skia a path the program shapes: the stroke outline (`stroke_limited_in`
  now takes `by_coverage` and calls `fill_coverage_limited`, which makes its own
  pattern layer and holds the work and the mask's memory against the limits
  before it paints) and a clip mask (`clip_coverage`). Every path inside the
  range goes the route it always did, so ordinary renders are unchanged
  (checked by the two-binary identity run).
- **`coverage::push_clipped_far`** cuts an edge reaching 2^20 or more from the
  rectangle, in `f64`, to the rows and columns: the old `f32` interpolation put
  a point on a page wrong by tens of pixels along a billion-pixel line, and a
  `t` over 1e18 cannot tell the rows' ends apart (so a fill with corners at
  1e18 painted a part of the page, and at 1e19 nothing; now the whole page).
- **`MAX_STROKE_WIDTH` (2^24 px)** in `stroke_params`: past it `f32` cannot
  place the stroker's outline to a pixel, and the arithmetic overflows (1e30
  squared) or returns nothing (1e38 drew nothing). A wider pen is drawn as this
  one, which covers anything within millions of pixels of the path. The dash
  lengths and phase are clamped only where `f32` cannot hold them (2^60 px, `MAX_DASH_PX`: a first
  version clamped them to 2^24, which moved the dashes of a 1e8 line and made `[1e300 1]` millions of
  pieces, found in review), and a miter limit past `f32` is
  `f32::MAX` (a NaN one is a `rangecheck`): the SVG used to hold
  `stroke-width="inf"` and `stroke-miterlimit="inf"`.

## Call sites of tiny-skia's fill, each marked

| Site | What it fills | Status |
|---|---|---|
| `gfx.rs` `stroke_limited_in`, `StrokeDraw::Outline` | a stroke's outline | **fixed here** (`by_coverage`) |
| `gfx.rs` `StrokeDraw::Device` / `Hairlines`, `stroke_path` | a hairline's dashed path | fine: tiny-skia's hairline scan clips lines itself (probed to 3e10) |
| `gfx.rs` `clip_coverage`, `Mask::fill_path` | every clip mask (`clip`, `rectclip`, `eoclip`, `clippath`, `fit_clip`) | **fixed here** |
| `gfx.rs` `paint_shfill`, `fill_path` (two) | a shading's box | guarded by `bbox_in_guard` (#1324) |
| `gfx.rs` the image footprint, `fill_path` | an image's clipped quad | probed under 1e5 to 1e30 scales, `image` and `imagemask`, rotated or not: no panic |
| `gfx.rs` `shading_layer` masks (two) | a shading pattern's BBox | guarded by `quad_path` (#1322) |
| `mesh.rs` BBox mask | a mesh shading's BBox | guarded by `clip_polygon` |
| `fill`, `rectfill`, glyphs | every fill | not tiny-skia: `coverage.rs` since #692 |

## Limits (#1527's list)

The coverage route allocates a page-sized mask: `coverage_room` asks the heap
before it is made, and a refusal leaves the page, the recorders and the path as
they were (`tests/stroke_extreme_limits_1522.rs`: 12 MB refuses a 4000 x 4000
stroke, 256 MB paints it and the steps are counted). The rasteriser looks at
the clock and the step limit as it goes (`rasterize_limited`), and its work is
added to the stroke's and held against the step limit before anything is
painted. I added no new loop in the stroker: the width clamp is arithmetic, and
the clip of an edge is constant work per edge the rasteriser was already
charging. Mutation checks: setting `RASTER_SAFE_COORD` to `f32::MAX` makes the
limits test, the extreme-clip test, the far-line test and the sweep fail;
setting `MAX_STROKE_WIDTH` to `f32::MAX` makes the wide-pen test fail.

## Tests

`tests/stroke_extreme_1522.rs`: the issue's program (prints `done`, covers the
page); every width from 1e7 to 3e38 and 1e300, over lines, a curve, a closed
rectangle and a circle, with each cap and join, paints what 1e4 paints; dashed
extreme pens; a far line equals its near twin to 1e12; extreme clips equal the
page; the recorders hold no `inf` or `NaN`; and a seeded sweep of 300 programs
(coordinates 50 to 1e20 of either sign, widths 0 to 1e300 and negative,
dashes, miter limits to 1e300, six CTMs including `1e10 1 scale`, a pattern
ink, `stroke`, `strokepath`, `strokepath fill`, `strokepath clip`, `ustroke`,
`ustrokepath`, `rectstroke`, `instroke`, `inustroke`). `tests/operator_extreme_values.rs`
no longer lists #1522 (the file of known gaps is empty), and a plain test runs
the old programs under the sweep's limits.

## Not changed, found on the way

- A stroker call on a huge **curve** with a wide pen is slow and uninterruptible
  (`1e6 setlinewidth 10 10 moveto 1e9 1e9 1e9 -1e9 -1e9 1e9 curveto stroke`:
  1.7 s in a debug build, 7 s at the 2^24 cap and 170 MB; in a release build 0.06 s at 1e6 and 0.24 s, 82 MB at the cap; and `--max-time 2` stops
  it only after the call returns). That is #1523's class (the per-curve price is
  fixed), on the base as well; the cap bounds it.
- A coordinate past `f32` after the CTM (`1e30 1e30 scale`) reaches the SVG as
  `inf`, and a `1e300` clip rectangle is an empty clip (its corners are `inf`).
  Neither panics; gs has no such number (`1e39` is a `limitcheck` there).
- Curves with control points beyond 1e8 are flattened coarsely by the coverage
  rasteriser (at most 1024 chords), so their curvature is approximate; straight
  edges are exact.
- #1582 (the CLI writes no file after a contained panic) used this program as
  its trigger. It needs another: `src/failpoint.rs` only compiles into the
  crate's own unit tests, so a CLI test cannot reach it. See the PR for a
  proposal.

## Review round 1 (agent), what was found and not changed

- Fixed: the dash clamp (above); the rasteriser's work is added to the stroke's before the step
  limit is looked at and the page painted (`fill_coverage_after`; a limit between the two used
  to refuse the call after it painted: `a_step_refusal_of_an_extreme_stroke_leaves_the_page`).
- A pen of 1.7e7 to 5e8 px that the base drew over a page more than about 1e7 px from the path
  now paints nothing (`1e9 setlinewidth 0 -1e7 moveto 100 -1e7 lineto stroke`; at 1e6 and 5e6
  away it is unchanged). f32 cannot place such an outline to a pixel, and gs, from 3e7,
  draws a hairline there; deliberate.
- The SVG and PDF record the clamped width (16777216), not 5e8: the same picture.
- `push_clipped_far` anchors on the edge's first end, so an edge whose first end is 1e18 or
  more away with a 1e30 other end is placed hundreds of pixels off (`-1e18 1e30 moveto 80 0
  lineto 80 100 lineto closepath fill`); base gave the same. Not a regression.
- The coverage branch asks `pattern_source` without the pen's map, as `fill` does; a
  pen-space shading-pattern stroke recorded to SVG at 2^28 px or more may carry a wrong image
  there. Not run.
- `stroke_cost` prices dashes from the raw pattern, so `[1e30 1e30]` on a 3e13 line is priced
  at about 2 pieces but the dasher sees 2^60; tiny-skia's one-million-dash cap bounds it
  (about 18 MB before `charge_made` refuses).
