## Patterns: what #1477 left unchecked (issue #1505, 2026-11-29)

Follow-up of #1477 (PR #1493), from its Codex reviews. Limits, not rendering:
nothing a program draws under its limits changes (PNG, SVG and PDF byte for
byte; see the PR for the identity runs).

**A tile's first-fill coverage mask** (`begin_pattern`). `cell_bytes` held the
mask's room against the cap at the start, but the mask itself was made at the
first fill, so a `PaintProc` that took the room first (a 2000 x 2000 cell, step
16, cap 32 MiB, `{ pop 12000000 string /big exch def 0 0 1 1 rectfill }`) used
about 36 MB before the refusal. The mask is now made when the capture begins,
so it is in the heap every check inside the `PaintProc` reads and the string is
refused where it asks. A zeroed mask, as the fill would have made, and no work
(the allocator hands out zeroed pages).

**The per-fill coverage mask** (`Gfx::coverage_room`). A first fill on any
canvas made its mask (a byte a pixel) unchecked. `fill_coverage_limited` asks
the cap first, before anything else is done, so a refused fill leaves the page,
the recorders and the path as they were. `imagemask` with a pattern makes the
same mask in `fill_pattern_stencil`, after the SVG and PDF recorders have taken
the stencil, so its ask is made in `image.rs` beside `pattern_source`, before
the recorders: a refusal there would have left a mark in the SVG and PDF that
the page does not have. (An image's operands are taken when its frame starts,
as for every limit that stops one.)

**An uncoloured pattern's recoloured period** (`PatternTile::prepare_recolor`,
called from `pattern_source`). The first mark in each colour cloned the period
without a check. It is now asked of the cap, held against the step limit (a
step per KiB of its pixels, returned as the mark's work), made in rows with the
clock polled every 64 and once after the last, and kept only when it is whole.
`lay`'s own recolour (the fractional TilingType 2 layout) was already in
`lay_out_cost`, so it is polled but not charged twice. The mark's work is also
looked at as a whole (`fill`, `stroke`) before anything paints:
the recolour's steps came on top of the rasteriser's or the stroke's, which
had been held to the limit alone. (`imagemask` has no work of its own before the
recorders take the stencil, so the recolour's own look is all of it there.)

**An uncoloured tile is charged an image it does write (the ticket's "conservative"
note is wrong).** The ticket says an uncoloured tile is charged a made-image write
it never makes. It does make it: the recorder of an uncoloured tile writes a mark
painted with a pattern through an alpha mask (`SvgRecorder::coverage_mask`, #1340),
and that mask's paint is `shading_ref`, which writes the shading's image. Run with
the base and head binaries on a `PaintType 2` tile whose `PaintProc` fills with a
Type 1 shading pattern, the SVG has one `<image>` and one `<mask>`. A guard that
skipped the charge in an uncoloured capture (tried, and reverted) changed the SVG:
the image moved from a shared def into the `<pattern>`, and the charge stopped
paying for a write the recorder still makes. So the charge stays.

**Operands after a limit stops a `PaintProc`** (`Interp::unwind_all(limit)`).
`--max-steps 1000 --pstack-on-error` with a `PaintProc` of `{ pop clear 99 {}
loop }` and an outer `1 2 3 4 rectfill` reported `99`. A limit or an interrupt
(`PsError::is_uncatchable`) now puts the marking operator's operands back as
`finish_pattern` does when it refuses the tile (the copy is the top 256 operands, as `execform`'s, asked of the heap and charged a step per 64 before a `PaintProc` starts; a `PaintProc` that takes operands below the copy loses them, and the copy goes on top of what it left; Codex round 1); with nested patterns the
innermost unwinds first, so the outermost operator's are what is left. An
ordinary error does not: the stack is as the error left it, `99 1 0` for
`{ pop clear 99 1 0 div }`, in pscat and in gs (`tests/patterns.rs` runs both),
and `stopped` hands that on.

**`end_pattern`'s order.** The period and the oriented cell are made before the
PDF capture ends, and a refusal aborts the capture as an error in the
`PaintProc` does. Neither can refuse today: a tile's sides are 1 to 16384 and
its area at most 2^26 (`checked_side`, `checked_area`), so `Pixmap::new` does
not return `None` for a geometry `geometry` accepted, and no input reaches it;
there is no failing-before test. Folding earlier (before `leave_capture`) would
change output: `leave_capture` ends the groups the `PaintProc` left open onto
the canvas first (#1406).

**Ideas left in the notes, not filed** (no crash, wrong output on realistic input or
slowdown): the made image could be shared across pen-space strokes as a `<use>`
(it changes SVG bytes, so it is a deliberate change of its own, and the base SVG of an
uncoloured tile carries an empty `<g transform=...></g>` beside its `<use>`); and an
`imagemask` stopped by a limit has had its operands taken already, as for every limit
that stops an image.

**Not done.**

- The made image is still written inline once per pen-space stroke. Sharing it
  as a `<use>` shrinks the SVG and changes its bytes, which this ticket
  (limits only, output byte-identical) does not do; it needs a deliberate
  change of its own.
- The clip masks (`clip`, `rectclip`, `initclip` and friends) make page-sized
  masks that are not asked of the cap one by one; they are not fills and were
  not in the ticket.

**Tests.** `tests/pattern_use_image_memory.rs` measures the heap peak in the
allocator (`Peak` wraps `TrackingAllocator` and `fetch_max`es on every
allocation) instead of a thread sampling every 50 microseconds, which could
miss a copy made and freed while it was descheduled; every ladder passed
under the exact peak. `tests/pattern_leftovers_memory.rs` (one test, its own
binary: the cap counts the process) has one section for each item above, soft
checks so one run shows every one that fails, and asserts the step count is
real. Each new check or charge was deleted in turn and a test failed (the
PR lists them).
