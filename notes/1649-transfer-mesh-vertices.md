## Transfer under a curved function: meshes are mapped where gs maps them (issue #1649, 2026-12-03)

Follow-up of #1595. The issue said gs maps a Type 1 (function-based) or mesh shading at its vertices or function
samples and blends linearly, and pscat's PNG and SVG mapped every pixel, so a curved table (`{dup mul}`) differed
between the outputs. **Decided by gs parity**, which meant probing gs 10.07.1 (`png16m`, 72 dpi) first; the
premise turned out to be only half right.

### What gs does under `{dup mul}`

| shading | gs maps | at (50, 70) of the probe (unmapped blend / mapped blend / what gs painted) |
|---|---|---|
| Type 4 triangles, Type 5 lattice (Gray or RGB) | the vertex colours, then blends linearly | 35% red, 35% green, 30% blue: 31 or 89 / **88, 91, 75** |
| a `/Function` on Type 4 to 7 | the function's stops, read straight between them (a curved function is cut fine, as an axial ramp is) | `t` = 0.3: 23 or 76 / **75** (a linear `N 1` ramp stays linear) |
| Type 6/7 patch whose colour is a plane (corners `0 0 1 1`) | the corners, then blends | 128, not 64 |
| Type 6/7 patch with a cross term in its colour | each pixel (gs cuts it fine) | 63, 23, 65 (per pixel) |
| **Type 1** function-based | **each pixel**, even where the table is a plane (gray = x gives 65 at x = 50, not 128), at 100 and at 400 px | 63, 65, 22 (per pixel) |
| Type 4 in CMYK | neither is clear: gs converts through its own CMYK profile (no model fits, even under `{}`) | pscat is unchanged here |

So **Type 1 already matched gs** (the issue's premise was wrong for it), and only the triangle, lattice,
function-ramp and plane-patch cases change. gs's rule is, in effect, "map the piece's vertices when the colour is
a plane over it, and cut it finer where it is not".

### What pscat does now

`mesh::mesh_layer` takes the transfer and maps inside, so no caller maps a mesh's layer again (each colour goes
through the table once, as `a_mesh_pattern_and_a_shfill_agree_and_every_colour_is_mapped_once` checks with a
halving table):

- **A `/Function`** has its ramp's stops mapped (`apply_stops`, a copy of the stops: never the shading's data) and
  the colour is read from that ramp. The PDF already did this for the same case.
- **A Gray or RGB triangle or lattice, and a patch whose four corner colours are a plane** (`c0 + c2 == c1 + c3`
  within 0.002: `Patch::affine`) have their vertex or corner colours mapped to RGB, and the layer blends those
  linearly. For a patch the mapping is at the *corners*, before the patch is cut into triangles, not at the
  tessellation's own vertices (which would be per pixel again), and the mapped corner colours are blended over the
  two triangles `c0 c1 c3` and `c1 c2 c3` of the patch's (u, v) square, as gs fills it, not bilinearly: a plane
  whose colour varies along both axes (corners `0 0.5 1 0.5`) has mapped corners `0 .25 1 .25`, whose bilinear blend
  has a cross term gs does not paint (Codex round 1: 96 at the middle where gs paints 64).
- **Everything else** (a patch with a cross term, a CMYK or DeviceN mesh) is mapped at each pixel, as before,
  inside the triangle loop whose pixels `mesh_layer` already charges (`PIXEL_WORK`); no separate pass.
- **Type 1** is unchanged: per pixel, `map_layer`.

For a straight table (an inversion, a halving) every case is as it was.

A patch is a plane to gs within a tolerance of its own, not exactly: gray corners `0 0 1 0.999` are still shaded
as a plane (128 at the middle), `0 0 1 0.995` is cut in places (a pixel at 90 where the plane gives 128 and the
cut one 64), and `0 0 1 0.97` or less is cut throughout. pscat's cut-off is a corner sum 0.002 off, between the
first two; a patch gs cuts in only some places is not modelled (it is painted per pixel). The triangle fill is exact
for corners `0 0.5 1 0.5` (within 2 levels of gs) but not for `0 0.25 1 0.75`, where gs paints between it and the
per-pixel value (64 at the middle where the triangles give 82); gs's rule for how far it cuts a patch is not
modelled.

### Limits

The mapped-ramp copy is held by `check_alloc` before it is made (at most 1024 stops, `MAX_RASTER_STOPS`; no test
can tell it from the shading's own allocation, which is far larger). The vertex mapping is three table lookups a
triangle; the per-pixel mapping three lookups a pixel the loop already charges for. So a mesh pattern costs the
same steps mapped or not (`mapping_a_shading_patterns_layer_is_held_against_the_step_limit` now says so, and
still holds a Type 1 pattern's extra pass).

### Tests

`tests/transfer.rs`, constants measured on gs 10.07.1 (CI has 10.06, so none is a live comparison): the triangle,
lattice, function, plane patch, cross-term patch and Type 1 pixels above, each as a `shfill` and as a pattern, a
mapped-once check per kind, a straight table leaving every kind (a CMYK mesh included) as it was, and a CMYK mesh
staying per pixel. Near-planar patches are pinned at both sides of the tolerance. Mutation-checked: disabling the
vertex mapping, mapping the ramp twice, treating every patch as a plane, a tolerance so wide that every patch is
one, and vertex-mapping a CMYK mesh each fail a test.

### Not done (proposed follow-ups)

- The PDF maps a patch's corner colours and a reader blends them, so under a curved table a patch with a cross
  term differs from gs and the PNG (cutting the patch into sub-patches in the PDF would fix it). The same for a
  CMYK mesh, whose PNG converts per pixel.
- gs's CMYK mesh conversion is its own (ICC); not modelled.
- gs's `/TR` is still not written (from #1595).
