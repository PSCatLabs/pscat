## Transfer functions: shading patterns, native PDF shadings, the SVG/PDF backdrop (issue #1595, 2026-12-02)

Follow-up of #1267 (`notes/1267-transfer-functions.md`). Everything below was measured on Ghostscript 10.07.1
(`png16m`, 72 dpi) and pinned in `tests/transfer.rs` (`ghostscript_paints_shading_patterns_the_same`,
`ghostscript_backdrop_and_shfill_ramps_agree` re-check it where gs is installed).

### What gs does

- **A shading pattern takes the transfer in force when `makepattern` made it**, not the one it is painted
  under (the same as a coloured tiling pattern). Probed for axial, function-based (Type 1) and mesh
  (Type 4) shadings, with and without `/Background`: made under `{1 exch sub}` and painted under `{}` is
  inverted; made under `{}` and painted under the inversion is not; both, inverted once.
- **A ramp is shaded straight between its mapped stops.** A leg that is linear in the source colour
  (`/FunctionType 2` with `/N 1`) is not cut up: `{dup mul}` leaves a 0 to 1 gray ramp a straight line (128
  at the middle) and `{.5 sub abs 2 mul}` makes it 1 throughout. A leg that is curved in the source is
  shaded finely (N 2 under `{dup mul}` gives 17 at the middle: the curve and the table both show).
  A mesh without a function does the same with its vertex colours: `{dup mul}` leaves red, green and blue
  vertices, and so the whole mesh, as it was.

### What pscat does

- **`makepattern` maps what it can once.** A gradient's stops and the `/Background` are mapped when the pattern
  is made (`Gfx::make_shading_pattern`), so the PNG, the SVG and the PDF all read the mapped colours. A Type 1
  or mesh shading's layer is made per pixel (a mesh now maps its own colours, #1649), so the pattern keeps the transfer
  (`ShadingPattern::transfer`) and `shading_layer` maps the shading's own layer before it is laid over the
  background (which is already mapped: nothing goes through the table twice, `a_shading_pattern_is_mapped_once`
  uses a halving table, which an inversion applied twice would hide).
- **`apply_stops` maps each stop and stops there.** It used to cut every leg into up to 32 pieces and map
  each, which differs from gs on a leg that is linear in the source (65 at the middle of a `{dup mul}` ramp
  where gs paints 128) and also missed a band narrower than a piece (Codex nitpick #1629 item 1: it is
  now the same as gs, which misses such a band on a linear leg too). A curved leg already has many stops
  (`shading::build_stops` samples it) and each is mapped, so a curved ramp is the exact per-pixel curve,
  the same before and after (`{dup mul}` on `N 2` paints 171 at x=90 of 100 where the curve is 171; gs
  paints 188, a coarser linear approximation of its own: the gs test allows 24 levels there).
- **The native PDF shadings carry the mapped colours.** A Type 1 shading's FunctionType 0 table has each
  sample mapped, on the same nodes as before (the source table's own, with at least 64 steps between them
  when there are few: `pdf_axis`; a first version swapped in a fixed 65 x 65 grid and lost the stripes of a
  129-node table, Codex round 1 on PR #1644). A mesh's vertex colours are mapped (as gs
  does) and a mesh with a `/Function` has its ramp's stops mapped. A reader blends them linearly. (As first
  written here, the PNG mapped every pixel of a mesh and so differed from the PDF and from gs under a curved
  table; #1649 maps a mesh as gs does, which agrees with the PDF for triangles and lattices.) The SVG embeds the
  PNG's layer.
- **The backdrop agrees.** `Gfx::erase_recorders` gives `SvgRecorder::erase` and `PdfRecorder::erase` the colour
  the raster was erased to when a transfer made it other than the background: the SVG writes its backdrop
  `<rect>` in that colour, the PDF a full-page `q r g b rg 0 0 W H re f Q` first in the page. White (no
  transfer, a transfer that keeps white, `--transparent`) is written as it always was, byte for byte. The first
  page of a job is white in all three outputs, as in gs.

### Limits

Mapping a pattern's Type 1 or mesh layer is the pass `map_layer` already made for `shfill` (#1267): held
against the step limit before the first pixel, a look every `POLL_PIXELS` and one after the last, its work
added to what `shading_layer` returns (so the mark's operator charges it).
`mapping_a_shading_patterns_layer_is_held_against_the_step_limit` asserts the steps and a cap between the two
programs; mutation-checked (each look deleted in turn). `apply_stops` allocates at most the stops it was
given (no longer up to 32 times as many). The PDF sample mapping is a pass over the samples `pdf_samples`
already writes (the source table's own nodes with at least 64 steps between them, at most 257 a side, or 65 x 65
where no table is behind the shading; it has not resampled to a fixed grid since 84e9f4dd) and the vertex mapping
over the mesh stream the recorder already writes; the backdrop is one rectangle.

### Not done

- ~~A curved table on a mesh or Type 1 shading in the PNG maps every pixel; gs maps the vertices and blends
  (a mesh) linearly.~~ Done in #1649, and the premise was only half right for gs: see
  `notes/1649-transfer-mesh-vertices.md` (a mesh is mapped at its vertices, ramp stops or pixels as gs does;
  a Type 1 shading is per pixel in gs too).
- gs's `/TR` is still not written.
