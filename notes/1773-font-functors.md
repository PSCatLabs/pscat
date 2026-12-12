## fontkit: font functors (issue #1773, 2026-12-12)

`lib/fontkit.ps` turns an outline font into a new Type 3 font with an effect,
and folds a list of such functors with `ff-pipe`. The guide section is
`docs/guides/functional.md`, "Font functors"; the specimen is
`examples/fontkit_specimen.ps` and the showcase `gallery/balloon_hello.ps`.

### The composition rule

A Type 3 glyph cannot be read back as a path (`charpath` on a Type 3 font
gives nothing), so a derived font never paints from a painted glyph. Every
derived font holds the original outline font (`/FFBase`, normalised to a
1000-unit em as `/FFUnit`), a list of geometry procedures applied to the
outline (`/FFGeom`) and one paint procedure (`/FFPaint`), built from a core
paint (`/FFCore`) and a list of wrappers (`/FFWraps`, `[params proc]`
pairs, innermost first). Geometry functors append to the list, paint
functors replace the core and re-wrap it, wrappers (shadow, extrude,
distress, ink bleed) add to the wrapper list. So a wrapper survives a
later paint (the review of PR #1775 found the first version dropped it:
`[distress][balloon][shadow]` drew a plain balloon). `ff-material`
records a material (`/FFMaterial`) that `ff-inflate` shades with, so the two
compose in either order (tested). `/FFShaded` marks a paint that uses the
material; a later flat paint functor clears it.

### The balloon

Built from three reference photos of silver foil letter balloons (bright
silver body, dark streaks running along the strokes, a thin light crimped
seam with perpendicular ticks, pinch creases where strokes meet, a soft
reflected horizon). The paint clips to the union of the glyph and its
inflated rim, then strokes the outline many times with shrinking widths,
from the outside in, each band shifted a little toward the light and filled
with a vertical environment shading (floor, dark horizon, bright band, sky)
whose horizon height depends on the band's depth. Crimp ticks are a dashed
butt-capped stroke at the seam, creases are short dark crescents at concave
corners found on the flattened path, and the specular and dark streaks are
even-odd crescents of the glyph and a shifted copy. Band spacing follows
device resolution (about 1.5 device pixels, 3 to 24 glyph units), so the
cost scales with the rendered size.

### Performance

CPU seconds (best of 3, release build, Apple silicon) for one line of 20
glyphs at 120 pt, `Hello World Balloons`, including loading functional,
artkit, paintkit and fontkit:

| functor | s | functor | s |
|---|---|---|---|
| plain show | 0.02 | warp | 0.02 |
| geom-only | 0.02 | handwritten | 0.02 |
| balloon | 0.50 | typewriter | 0.02 |
| inflate | 0.50 | carved | 0.07 |
| material | 0.12 | glass | 0.11 |
| outline | 0.02 | watercolor | 0.47 |
| shadow (blur 30) | 0.02 | embroidered | 0.06 |
| extrude | 0.03 | animate (warp) | 0.02 |
| distress | 0.03 | inkbleed | 0.03 |

The gallery still (five 190 pt balloons at 2x) takes 3.0 s, 0.64 s at 1x.
`setcharwidth` (not `setcachedevice`) keeps glyphs uncached, so every show
and every `stringwidth` repaints.

### DEVIATIONS

| Asked / expected | Shipped | Why |
|---|---|---|
| `charpath` on a derived font gives the effect's outline | no outline (as every Type 3 font) | PostScript cannot recover painted marks as a path; use `ff-geom` stages on the base with `ff-glyphpath` |
| `stringwidth` is cheap | runs BuildChar, so costs as much as a show | `setcharwidth` without a cache; Type 3 semantics |
| fontkit requires paintkit for `ff-watercolor` | `ff-watercolor` checks for `pkwash` when called (`ff-watercolor-needs-paintkit`) | keeps fontkit loadable without artkit and paintkit |
| warp bends the whole line | each glyph is warped in its own glyph space | a font cannot see its neighbours; for a line warp use `lib/warp.ps` |
| glass refracts what is behind it | translucent tint, highlights, a caustic and a rim (`setalpha`; opaque tints in Ghostscript) | no backdrop sampling in PostScript |
| effects stay inside the advance | inflation, shadow, extrusion and ink bleed paint past it and can overlap a neighbour | widths stay the base's, so layout matches; add `ashow` tracking |
| a `makefont` on the base (slant, condense) carries through | dropped: the base is normalised to its design size | the derived font's FontMatrix is fixed at 0.001; slant the derived font instead |
| repeated letters vary | identical unless `/Vary true` | determinism; `/Vary` uses a per-font counter, reset with `ff-reset` |
| Ghostscript renders the same | gs shows a small notch at the union clip on some joins and paints `setalpha` effects opaque | gs differences in `strokepath` union clipping; `setalpha` is pscat-only and guarded |

### Tests

`tests/fontkit.rs`: widths equal the base for every functor on three faces,
pre-scaled and derived-of-derived bases, three-stage pipes, geometry/paint
order independence, material/inflate either order, seed determinism (and a
new seed moving only texture), the caller's `rand` restored, `/Vary`,
measuring before showing, the Type 3 and paintkit guards, and one pinned
pixel hash per functor (not pinned on Windows). The library's
`%%SelfTest: fontkit-guards` block covers the argument guards.
