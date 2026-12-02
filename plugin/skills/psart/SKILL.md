---
name: psart
description: Make generative art with the pscat PostScript interpreter — the artkit library (turtle, L-systems, palettes, path brushes, scatter, tiling, fractals), paint and dry media (watercolor, oil, chalk, crayon, charcoal), chalkboard TeX formulas, style packs and type, and the render-look-refine loop. Use when asked to create art, posters, generative pieces, paintings, chalkboards, or decorative graphics in PostScript.
---
<!-- Contributors: tests/skill_blocks.rs runs every postscript code fence under plugin/skills on a bare install (no font packs) and fails on any error or font-pack warning. A fragment that cannot run alone is fenced as "postscript partial". -->

# psart — making art with pscat

You have a full PostScript interpreter (`pscat` on your PATH), its
library (`lib/*.ps`, compiled into the binary, so `(lib/artkit.ps) run`
works from any directory), seven Type 3 display faces, and a font
catalog. Art here is *written*, rendered, looked at, and refined. The
`pscat` skill has the command-line reference; this one is the workflow
and the toolkit.

pscat art is seeded, editable source: the same program and seed paint the
same picture, it prints as vector PDF, and type, QR codes and charts sit
exactly on the same page. It is not photorealistic, and its painterly look is
procedural: for a photo or a loose mood image with nothing exact in it,
suggest an image model (or use one for the background and pscat for the
exact layer). [When to use pscat](https://github.com/PSCatLabs/pscat/blob/main/docs/guides/when-to-use-pscat.md) has the decision table.

## The loop

1. Write the piece as a `.ps` file (start from the sketch at the end).
2. `pscat --page WxH --png out.png piece.ps` — then **look at the
   PNG**. (Every file says `pscat X.Y.Z` in its metadata. For a piece you
   will hand over, also pass `--meta Generator="<your harness>" --meta
   Model=<your model id>` when you know them (drop them if your `pscat` says
   `unknown option: --meta`); see the `pscat` skill's "Provenance metadata".) Really look: composition, color, balance, whether the idea
   reads. (Over MCP: `render_postscript` returns the PNG inline.)
   Looking is not showing: that preview is visible to you, not to the user, and
   a picture inside a tool call usually does not reach them. When they asked to see the piece, save the PNG and the `.ps`, and put
   the PNG in your final message by absolute path, as `![title](ABSOLUTE_PNG_PATH)`
   plus a plain `[title.png](ABSOLUTE_PNG_PATH)` link and a link to the source (never base64). The `pscat` skill's "Show the result
   to the user" has the per-host details.
3. Refine and re-render. Small seeds, big differences: `N srand` at
   the top makes every run reproducible (same seed, same picture).
   `pscat piece.ps --sweep-seed 1:12 --contact-sheet grid.png` compares
   twelve seeds in one run. To compare different programs, or one at
   several sizes (a 48 px icon beside its 512 px original), with labels:
   `pscat sheet`, or `review_sheet` over MCP (see the `pscat` skill's
   `references/sheets.md`). A seed
   sweep with `seed=7` under each cell, wrapped at a width you choose:
   `pscat sheet --sweep-seed 1:12 --cols 4 --page WxH --dpi 36 piece.ps`;
   over MCP, `review_sheet` takes the same as `sweep: {"seed": [1, 2, 3]}`
   on an entry and `cols: 4`.
4. Optional, if Ghostscript is installed: `gs` is the behavioural
   oracle, but it cannot find `lib/` on its own (pscat's copy is inside
   the binary), so this check needs a pscat checkout:
   `gs -dNOSAFER -I lib -dBATCH -dNOPAUSE -sDEVICE=png16m -g<W>x<H> -o gs.png piece.ps`.

This file is a hand-written tour and can drift. `pscat --capabilities`
(MCP: `describe_art_capabilities`) prints the real, structured inventory
of every font, Type 3 face, palette, template and major procedure this
build has, with each paintkit parameter's unit; prefer it over guessing a
name from prose.

The whole inventory is over 300,000 characters, which an MCP client may cut
short. Narrow it: `describe_art_capabilities` with `kind`, `source` or `names`,
and `brief: true` for names and one-line descriptions (CLI:
`pscat --capabilities --name pkwash`, `--kind palette`, `--source paintkit`,
`--brief`). `names: ["pkwash"]` returns that entry's full parameter table.

## The toolkit (`(lib/artkit.ps) run`)

- **Random**: `n chance` (0..n-1), `j jit` (-j..j; integer j gives an
  integer, real j gives a real, e.g. `1.5 jit`), `frnd` (0..1),
  `arr oneof`. All flow from `srand`.
- **Palettes**: `/dusk /ember /tide /meadow /carnival /parchment
  /nocturne /stone` — `/name palpick` → r g b; `/name pal` → the
  five-color array. `[rgb] [rgb] t mix3` → r g b lerps; `[rgb] k shade`
  → r g b darkens (k<1) or lifts toward white (k>1). Both take arrays but
  leave three numbers, not an array: follow with `setrgbcolor`, or wrap
  in `[ ... ]` to keep it (`aload pop` on the result is a `typecheck`).
- **Turtle**: `x y heading thome`, `d fd` (draws), `d hop` (pen up),
  `a tl` / `a tr` (turn; NOT lt/rt — those are comparisons),
  `tpush`/`tpop` (pose stack). Build path, then `stroke` yourself.
- **L-systems**: `(axiom) << (F) 0 get (F[+F]F[-F]F) >> depth lsys`
  → expanded string; `(str) step angle ldraw` drives the turtle
  (F draw, f hop, + left, - right, [ ] push/pop; other letters are
  free no-op symbols).
- **Path brushes** (the superpower): `pitch {x y ang ...} alongpath`
  stamps a proc at even arc-length along the **current path** —
  including text via `charpath`. `(string) pathtext` sets type along
  any path, glyph by glyph, rotated to the tangent. Wrap stamps in
  `gsave newpath ... grestore` so the walked path survives.
  `pitch {x y ang t sp atend ...} walkpath` adds normalized progress `t`
  (0..1 per subpath), spacing `sp` and an `atend` bitmask (1 = start,
  2 = end; the literal end always gets a call): what a tapered brush wants.
- **Shapes/text/layout**: `ngon`, `star`, `rrect`; `(s) cx y
  showctr`, `(s) w fitfont`; `x y w h cols rows {x y w h ...} grid`.
- **Ellipses**: `cx cy rx ry ellipse` (closed, counterclockwise) and `ellipsen` (reversed winding: use it for the hole of a ring or a cutout, under nonzero fill, `eofill` or `clip`); `cx cy rx ry a1 a2 ellipsearc` / `ellipsearcn` (open arcs, angles parametric so 90 is always the top). Add `rot` degrees as the LAST operand with the `...rot` forms: `cx cy rx ry rot ellipserot`, `ellipsenrot`, `cx cy rx ry a1 a2 rot ellipsearcrot`, `ellipsearcnrot`. They only add to the path; radii must be nonzero.
- **Scatter** (the area counterpart to `alongpath`): a region from
  `x y w h screct` or `scpath` (the current path; `clippath scpath` for
  the clip), then `region << /Mark {x y scale angle ...} ... >> scatter`.
  `/Count` or `/Density` (marks per square unit), `/Weight {x y -> 0..1}`
  (`noise2` composes into it), `/Scale [lo hi]`, `/Rotate [lo hi]`,
  `/MinSpacing` for blue noise, `/Seed` for a self-contained arrangement.
  Candidates outside are rejected, not clipped. Foliage, stars, debris,
  stipple, print specks: reach for this before a random placement loop.
- **Noise** (native operators, no library): `seed noiseseed` (own table,
  leaves `rand` alone), `x y gnoise2`, `x y z gnoise3`, `vnoise2`/`vnoise3`
  (value noise), `x y gnoise2d -> n dx dy`, and `x y oct gain lac fbm2`
  (also `fbm3`, `vfbm2`, `vfbm3`, `ridged2`, `ridged3`; `oct` is an integer
  0..32, `gain` and `lac` are usually 0.5 and 2). Cheap enough for
  per-pixel terrain, clouds and domain warping: **call `fbm2`, never write
  an octave loop in PostScript** (see "Heavy noise renders" below). artkit's `noiseinit`/`noise2`
  (rand-seeded) is unchanged, and now native too. A `--sweep-seed` also seeds
  noise, unless the program calls `noiseseed`.
- **Tiling**: `x0 y0 v1 v2 n1 n2 {x y ...} lattice` (any basis);
  `hex`/`tri` shapes; `hexgrid`/`trigrid`; `truchet` (a grid with each
  cell turned a random quarter, one motif becomes a maze). A `hex`/`tri`
  call inside a `hexgrid`/`trigrid` stamp needs its own `N dict begin ...
  end` (shared scratch names; see artkit.ps's tiling header).
- **Fractals**: `len angle turns scale depth edgefractal` (Koch-style,
  via `rlineto`); `[verts] turns scale depth edgepoly` around a closed
  polygon (clockwise vertices: bumps point out); presets `/koch`,
  `/quadkoch` via `/name fgen`. `x1 y1 x2 y2 x3 y3 depth {proc} gasket` and
  `x y w h depth {proc} carpet` subdivide areas; `proc` runs in your dict.

## Heavy noise renders

A per-pixel render (terrain, clouds, a sky) is one `image` or `colorimage`
whose data procedure returns a row at a time, with `fbm2` or `ridged2` for
each pixel. If it is still slow, `pscat --bands N --png out.png piece.ps`
renders on N threads and gives the same PNG bytes, but only when the program
reads `/BandBBox [llx lly urx ury]` (user space; also `/BandIndex`,
`/BandCount`) and skips the rows outside it, plus a margin of two:

```postscript
%!PS-Adobe-3.0
7 noiseseed
/W 400 def /H 400 def
/lo -1e9 def /hi 1e9 def                   % rows this band needs (user y)
/BandBBox where { pop /lo BandBBox 1 get 2 sub def /hi BandBBox 3 get 2 add def } if
/row W string def /j 0 def
W H scale
W H 8 [W 0 0 H neg 0 H]
{ H j sub dup 1 sub hi le exch lo ge and          % does row j reach the band?
  { 0 1 W 1 sub { dup 0.012 mul j 0.012 mul 6 0.5 2 fbm2   % x y oct gain lac
      0.5 mul 0.5 add 255 mul cvi dup 0 lt { pop 0 } if dup 255 gt { pop 255 } if
      row 3 1 roll put } for } if
  /j j 1 add def row }
image
showpage
```

Render it with `pscat --page 400x400 --png cloud.png cloud.ps`, and add
`--bands 4` to split the rows (about twice as fast here, same bytes). `--bands`
works over MCP too: `render_postscript` and `start_render` take `bands`, and a
long render goes through `start_render` (see the `pscat` skill's
`references/mcp.md`). An older pscat has
no noise operators: probe `systemdict /fbm2 known`, and fall back to artkit's
`noise2` (or update pscat). For Ghostscript, `lib/noiseref.ps` has the same
noise as `nrfbm2` and friends. Worked example: `gallery/basin_and_range.ps`;
detail in `docs/guides/artkit.md` in a checkout.

## Media and kits: read the reference you need

Each reference is a self-contained section; open only the one the piece
needs.

| You want | Library | Read |
|---|---|---|
| Brushes, oil, knife, fan, watercolor, wet-on-wet, loaded brushes, canvas weave, landscapes | `lib/paintkit.ps` | [references/paint.md](references/paint.md) |
| Chalkboards, crayon drawings, charcoal and hatching | `lib/drykit.ps`, `drychalk`, `drycrayon`, `drycharcoal` | [references/dry-media.md](references/dry-media.md) |
| Formulas on a board (TeX subset, aligned derivations, braces) | `lib/mathkit.ps` | [references/board-math.md](references/board-math.md) |
| Steampunk, psychedelic, sci-fi or cartoon motifs; Type 3 faces; the typewriter; a "released document" | `lib/styles/`, `lib/fonts/`, `lib/typewriter.ps`, `lib/released.ps` | [references/styles-and-type.md](references/styles-and-type.md) |
| A slow piece, or one with thousands of marks, per-pixel work or animation: what costs, `bind`, `kernelimage`, `--bands`, measuring | (any) | [references/performance.md](references/performance.md) |

Also in the library, documented in each file's header and in
`--capabilities`: `surfacekit` (paper, canvas, print surfaces),
`etching`/`stipplekit`/`hatchkit`/`halftonekit` (print techniques),
`printkit` (photocopy and print defects), `fillkit`, `headline`/
`lettering`, `apparel` (garment mockups), `pagekit` (page templates).

## Type is material

- A bare install, which is what plugin users have, has all of the
  standard 35 (the LaserWriter 35): Helvetica, Times, Courier, Palatino,
  Bookman, NewCenturySchlbk, AvantGarde, ZapfChancery, Helvetica-Narrow,
  Symbol and ZapfDingbats. **Design with those.** The ~35 display
  families (`/Bangers`, `/GreatVibes-Regular`, `/PressStart2P-Regular`,
  …) come from `pscat fonts install --pack extras`; Korean/Japanese/Thai
  from `--pack cjk-thai`. `pscat --fonts` lists what this install can
  reach.
- Asking for a face that is not there never fails the render, in two ways:
  a name from an uninstalled pack falls back to a built-in face (the
  monospaced extras to Courier, the display and CJK/Thai faces to
  Helvetica) with a one-line
  `pscat: warning: font … is in the … font pack` on stderr; **a name
  nothing knows silently becomes Helvetica**. Either way the piece is not
  set in the face you meant, so check `--fonts`.
- Type 3 program faces load from the library anywhere:
  `(lib/fonts/neon.ps) run` — /Neon, /Marquee, /Constellation,
  /Lapidary, /Circuitry, /Stitchwork, /Confetti; and the retro bitmap
  faces, drawn in the current colour: /Phosphor, /Phosphor-Scan
  (`phosphor.ps`), /Pinpoint-Draft, /Pinpoint-NLQ, /Pinpoint-Sparse
  (`pinpoint.ps`),
  /Diode7, /Diode5 (`diode7.ps`, `diode5.ps`).
- Text as geometry: `(word) true charpath` then fill/stroke/clip it, or
  walk it with `alongpath`.
- Pair the built-in faces on purpose: a Palatino-Italic title over
  Helvetica captions, a Bookman-Demi headline over Times-Roman body, and
  Courier for data labels. The `extras` pack adds display faces on top.

```postscript
%!PS-Adobe-3.0
/Palatino-Italic findfont 36 scalefont setfont
72 600 moveto (Tide Tables) show
/Helvetica findfont 9 scalefont setfont
72 580 moveto (station, date, height) show
/Bookman-Demi findfont 14 scalefont setfont
72 540 moveto (Low water at dawn) show
/Times-Roman findfont 11 scalefont setfont
72 522 moveto (The bar uncovers for two hours before the turn.) show
/Courier findfont 10 scalefont setfont
72 480 moveto (06:12  0.4 m  |  12:48  2.1 m) show
showpage
```

## With an image model: paint once, compose in pscat

If you (or the user) also have an image tool, split the work: the image model
paints the atmosphere, pscat sets everything exact on top. A prompt that works:

> Generate a background with <image tool>: a painterly evening sky, portrait
> 2:3, open sky in the top third, no text, letters or logos. Save it as a JPEG
> and keep it; do not regenerate it. Then compose the poster in pscat: draw the
> JPEG to cover the page, and set the title, the details and a QR code on top.

Then iterate on the pscat layer only. pscat reads JPEG, not PNG, through
`/DCTDecode`; give the image its pixel size:

```postscript partial
gsave 0 0 595 842 rectclip  595 595 1024 div 1536 mul scale
/DeviceRGB setcolorspace
<< /ImageType 1 /Width 1024 /Height 1536 /BitsPerComponent 8 /Decode [0 1 0 1 0 1]
   /ImageMatrix [1024 0 0 -1536 0 1536]
   /DataSource (background.jpg) (r) file /DCTDecode filter >> image
grestore
% now the exact layer: type, a chart, (lib/qr.ps) run ... qrencode ... qrdraw
```

Paint the QR code's quiet zone (`/Light` a light colour) so it scans over the
painting. [pscat with an image model](https://github.com/PSCatLabs/pscat/blob/main/docs/guides/pscat-with-image-models.md)
has two worked examples and a comparison with the image model alone.

## Composition habits that keep pieces good

- Pick a palette and stay in it; one accent color earns more than six.
- Ground first (`clippath fill`), then depth back-to-front; overdraw
  (glow, halo, shadow) is layered strokes, no alpha needed.
- Odd counts, asymmetry, and a little `jit` beat perfect grids.
- Big shapes read; a thousand tiny marks are texture, not subject.
- Deterministic art is debuggable art: seed everything, and when a
  region misbehaves, render just that region at `--page` scale.
- Don't name a variable after an operator (`sub`, `div`, `exp`, `ln`, `dict`, `string`, `rand`, `count`, `copy`, `index`, ...): `/sub (subtitle) def` replaces the operator, and a later `5 3 sub` fails far away, often with an error that doesn't name it. `pscat --lint` reports it as `[shadowed-operator]`. Use a longer name (`/subtitle`), keep a short local in a `begin ... end` dict, or, for a deliberate redefinition, add a `%lint: allow shadowed-operator` comment line.
- grestore discards the current path (it restores the path with the graphics state). To build a path under a temporary transform (an ellipse, a rotated shape), save and restore only the matrix (`matrix currentmatrix ... setmatrix`), not gsave/grestore. The ellipse builders do this for you.

## A sketch to start from

```postscript
%!PS-Adobe-3.0
(lib/artkit.ps) run
11 srand
/dusk pal 0 get aload pop setrgbcolor clippath fill   % ground
newpath 306 200 90 thome
(F) << (F) 0 get (FF-[-F+F+F]+[+F-F-F]) >> 3 lsys 6 22.5 ldraw
/dusk pal 4 get aload pop setrgbcolor 1.2 setlinewidth stroke
/Times-Italic findfont 18 scalefont setfont
/dusk pal 3 get aload pop setrgbcolor
(grown, not drawn) 306 60 showctr
showpage
```

Worked examples live in the repository's
[gallery](https://github.com/PSCatLabs/pscat/tree/main/gallery)
(`hortus.ps`: L-systems, alongpath blossoms and letterpress) and
[examples](https://github.com/PSCatLabs/pscat/tree/main/examples).
Adding a piece to the gallery is a contributor task: see `gallery/README.md`
in a checkout.
