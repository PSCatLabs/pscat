## Object-oriented PostScript, phase 3a: Still Water, a scene graph gallery piece (issue #1784, 2026-12-13)

The first showcase of `lib/oop.ps` (design: `docs/design/oop-postscript.md`,
section 9, use case 1): `gallery/still_water.ps`, a lake at dusk. It grew from
the sketch `examples/oop/scene_graph.ps`, which is left alone (the prototype is
retired separately).

What landed:

- `gallery/still_water.ps`, its 2x still and a manifest entry (category
  "Programs about programs", library `oop`). The manifest gains a `libraries.oop`
  entry whose guide is the design doc for now; point it at the objects guide
  once that is on `main`.
- `tests/oop_scene_graph.rs`: draw and hit must agree. The test runs the piece,
  then asks the root `/hit` at about 11 000 points above the waterline (closely
  over the windmill, the boat and the cabin, coarsely over the sky), and at each
  point whose 3x3 pixel neighbourhood is flat checks that the page shows the
  colour the answering object's `/tint` gives there. Every sample agrees, and the
  sails of the rotor, the boat's sails, the forest silhouette and the clouds are
  all among them. A second test turns the rotor after the page is drawn and
  checks the same probe then disagrees, so the test measures the transforms and
  not only the inks.

### How the piece is built

- `Shape` declares `x y angle sx sy ink tag` and writes `/place` (translate,
  rotate, scale), `/draw` (fill the outline under `/place`), `/hit` and
  `/tint`. A subclass writes only `/outline`: `Disc`, `Slab`, `Poly`, `Pine`,
  `Blade`.
- **The hit point travels in device space.** The root converts the page point
  with `transform` once; every node does `gsave`, its own `/place`, and a leaf
  does `newpath outline itransform infill`. Draw and hit then share both the
  placement and the outline, at any depth, with no matrix inverted by hand. The
  same file renders the gallery still with `2 2 scale` prepended and nothing
  changes, because the query never assumes user space is device space.
- **A `Group`'s outline is its parts' outlines**, each under its own placement.
  The parts add to one path with `matrix currentmatrix ... setmatrix` rather than
  `gsave`/`grestore`, which would throw the path away. A `Group` therefore draws
  and hits through `Shape`'s own methods, as one silhouette: the far forest, the
  near pines, each cloud (discs squashed by the group's `/sy`), the reeds.
- **A `Layer`** is a `Group` that draws its parts in order and asks them topmost
  first: the cabin, the boat (one rotation for hull, mast and sails), the
  windmill (a scaled tower carrying a rotor turned 24 degrees, whose four sails
  are each a `Layer` turned a further quarter), the birds and the root.
- **`Sky` overrides `/tint`** with a piecewise-linear height ramp, and its
  `/draw` clips to its outline and `shfill`s an axial shading whose stitching
  function is built from the same stops, so the sky and its reflection agree.
  The first version painted the ramp as 0.5 pt stripes of `/tint`; the test
  caught it: overlapping antialiased stripe edges let about 9% of the white
  page through, so every sky pixel was lighter than `/tint` said.
- **The water is only questions.** Below the waterline nothing is drawn from the
  scene: each of about 20 000 dabs asks the root which object lies at its
  mirrored, ripple-shifted point and paints that object's `/tint` there, darkened
  toward the water colour (less for bright things: the sun, the sails and the lit
  window come back brighter). Ripple amplitude and dab size grow toward the viewer.

### Cost

About 3 s on pscat (release build, 960x720) and 6 s for the 2x still; about 9 s
of CPU on Ghostscript 10.07 (`gs -dNOSAFER`), which renders the same picture
(its `rand` differs, so the stars and the dab jitter differ). Almost all of it is
the water: every dab is up to a dozen sends down the tree, each building a path
for `infill`. No bounding-box shortcut was needed.

### Things to know when writing a scene like this

- Field names cannot be operators: `angle`, `sx`, `sy` rather than `rotate`,
  `scale`.
- A helper procedure called from a method must not `def` into the current
  dictionary, which is the instance (an undeclared field is an error). The
  constructors (`new-pine`, `cloud`, `blade`, ...) run at top level with their own
  `N dict begin ... end`; `sky-ramp`, called from `Sky`'s `/tint`, works on the
  stack only.
- No library defect was found.
