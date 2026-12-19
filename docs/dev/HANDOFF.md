# HANDOFF.md — state of the interpreter and how to continue

> Where the docs live: user guides in [`docs/guides/`](../guides/README.md),
> contributor docs (this file and its neighbours, indexed in
> [`README.md`](README.md)) in `docs/dev/`, and history, including the frozen
> `NOTES.md`, `ROADMAP.md` and `INIT.md`, in [`docs/archive/`](../archive/README.md).
> Per-issue notes are in [`notes/`](../../notes/README.md).
>
> In progress: `lib/qr.ps` is a native QR Model 2 encoder (byte mode,
> versions 1–40, levels L/M/Q/H, automatic or forced masks) with a public
> `qrencode`/`qrdraw` vector API ([guide](../guides/qr-codes.md)). Every
> version and level is checked against an independent encoder, and its
> PNG, SVG and PDF exports, drawn on the pixel grid, decode with two
> independent decoders
> ([testing](design/QR_CODE_TESTING.md)). The gallery's two-sided printable
> business card, `gallery/pscat_card.ps` (#974), carries the repository URL.
> Its exported sides decode and are size-checked in `tests/qr_card.rs`.
> Gotcha: its still is rendered at 300 dpi, not 2x, so the QR stays on whole
> pixels (command in its header). Continue from
> [`design/QR_CODE.md`](design/QR_CODE.md) and epic #966.
>
> Also in progress, on branch `feature/compute-kernels` (#742): compiled
> per-pixel kernels. `kernelimage` compiles a per-pixel procedure
> (`src/kernel/`: an abstract-interpreting compiler, a 16-lane masked
> executor on all cores, an opt-in wgpu GPU preview) and matches the
> interpreter byte for byte, falling back to it per pixel. Design:
> [`design/KERNELS.md`](design/KERNELS.md); measurements and follow-ups:
> `notes/742-compiled-kernels.md`; guide:
> [kernels](../guides/kernels.md). Gotcha: `tests/kernels.rs` compares every
> case against `/interpret .kernelmode`, and a debug-build validator
> (`src/kernel/check.rs`) checks register kinds, so a change to the
> compiler that drops an int/real conversion fails loudly.

Written 2026-07-13 at the completion of Stages 6–7; last updated
2026-08-15. Stages 8–20 are all complete: spool/halftone/Gallery II
(10), perf parity (11), handwriting (12), the handwrite tool (13),
agent integration — skill, `pscat-mcp`, `pscat -` (14), the
font library `lib/fonts/` — /Neon, /Marquee, /Constellation,
/Lapidary + specimen (15), the browser build — wasm + web/pscat.js (16), the Pages site + pipeline — site/, scripts/build_site.sh, .github/workflows/pages.yml (17), and the font catalog —
`fonts/catalog/` runtime loader completing the standard 35, plus
/Circuitry, /Stitchwork, /Confetti (18; and the retro bitmap faces
/Phosphor, /Pinpoint-Draft/-NLQ/-Sparse, /Diode7, /Diode5, #1426, #1539), the art toolkit —
pathforall/flattenpath, lib/artkit.ps, the psart skill, Hortus
Machinalis (19), and the style packs — `lib/styles/`
steampunk/psychedelic/scifi/toon motif libraries over artkit, with
specimen posters in `examples/style_*.ps` (20) — plus
`--interactive` (the windowed
REPL, Stage 8's last sliver) and the Level 2 rect operators. Also
done, unplanned/post-roadmap: Stage 21, standalone installability —
`src/paths.rs` (the resource resolver used by the font catalog,
`run`/`file`, and the `handwrite`/`typewrite`/`photo-etch` subcommands (and `chalk`, #555); since #598 it also
serves a copy of `lib/**/*.ps` compiled into the binary, and a release
build has no checkout heuristics),
`scripts/package_release.sh`, and `.github/workflows/release.yml`,
so pscat can be installed and run without a git checkout (since #602
the tag-driven release pipeline: `scripts/release.sh X.Y.Z` opens the
release PR, a pushed `vX.Y.Z` tag builds five platform archives and the
crate, drafts the GitHub Release and publishes from the approval-gated
`release` environment; every publishing stage in
`scripts/release_stages.py` skips an identical artifact and halts on a
different one, so a failed release resumes by re-running; since #635 the
`publish` job signs build-provenance attestations, and since #638
`release-check.yml` installs every published release from the public
channels; since #854 a `vX.Y.Z-rc.N` tag publishes a GitHub pre-release
only, never crates.io/npm/MCP Registry or "latest"; since #1006 every
release, candidates included, carries the npm tarball `pscat-X.Y.Z.tgz` as
an asset in `SHA256SUMS`, the way to test a candidate from npm/the browser; procedure and owner setup in `docs/dev/RELEASING.md`) (since #599
the font catalog reaches installs as downloadable font packs on their
own `fonts-YYYY.MM` release train: `src/fontpacks/`, `pscat fonts
install`, `.github/workflows/release-fonts.yml`,
`docs/dev/RELEASING-FONTS.md`); and Stage
22, Korean/Japanese/Thai fonts — a `CatalogEncoding::Unicode` face
variant (Noto Sans KR/JP/Thai) whose `show` decodes UTF-8 and maps
codepoints straight to glyphs via `cmap`, since Hangul/kanji exceed
the 256-slot Encoding model everything else uses (see docs/dev/FONTS.md's
"Unicode-mode catalog faces" addendum and docs/archive/NOTES.md's Stage 22 entry);
and Stage 23, the Stage-22 follow-up issues (#3, #5) — gallery/site
entries for the four international faces, `.ttc` as a recognized
catalog extension, and a second Korean face (Nanum Brush Script,
brush-calligraphy style) on the same Unicode-mode mechanism (docs/archive/NOTES.md's
Stage 23 entry). Also done: issue #12, circular/curved-text procedures
in artkit (`ctext`/`ctextctr`), and issue #8, PDF document metadata —
`%%Title:`/`%%For:` DSC header comments now populate the exported
PDF's `/Info` dict, verified against gs's own pdfwrite behavior on the
same comments; also fixed a real pre-existing bug found while building
its demo example, where `stroke`'s PDF recording was silently
no-op'd whenever `--pdf` was used without `--svg` (docs/archive/NOTES.md's entry
has the full story). Also done: issue #20, axial/radial gradient
(shading) fill support — the `shfill` operator (`src/shading.rs`,
`src/ops/shading.rs`, `Gfx::shfill`), `ShadingType` 2/3 with
`FunctionType` 2/3, native SVG `<linearGradient>`/`<radialGradient>`
export, a PDF average-color-fill approximation (real PDF shadings since #1028), and `lib/artkit.ps`'s
"gradients" section (`gradfn`/`axialsh`/`radialsh`/`gradfill`) on top of it
(docs/archive/NOTES.md's entry has the full story). Also done: issue #9, a tiling/tessellation
library for artkit — `lattice`/`hex`/`tri`/`hexgrid`/`trigrid`/
`truchet`, `examples/tiling.ps`, and the gallery piece `Woven
Labyrinth` (docs/archive/NOTES.md's entry has the full story). Also done: issue #6,
a procedural jittered-stroke Hangul face (jamo composition) —
`lib/hangul.ps`'s `/HangulScript`, built on a new interpreter-side
extension (`/UnicodeBuildChar true`, docs/dev/FONTS.md's "Unicode-mode Type 3
BuildChar" addendum) that lets a Type 3 `BuildChar` receive a full
Unicode codepoint instead of a byte; Unicode's Hangul-syllable
arithmetic decomposes each codepoint into its jamo, which compose from
just 14 atomic consonant stroke shapes plus a handful of vowel
primitives (docs/archive/NOTES.md's entry has the full story). Also done:
issue #1425, UTF-8 text and colour emoji in any outline font —
`/PSCatUnicode true` in the font dict, a fallback chain over the
compiled-in faces, the bundled Twemoji COLR face painted layer by layer,
and a once-per-character warning for what nothing covers
(`src/font/unicode.rs`; docs/dev/FONTS.md's "Unicode text, fallback faces
and colour emoji" addendum; `notes/1425-unicode-text-emoji.md`). Gotcha:
the emoji art is CC BY 4.0, so the package licence expression carries
`CC-BY-4.0` and THIRD_PARTY_NOTICES.md the credit. Also done: issue #10,
hyperbolic geometry in the Poincare disk — `lib/artkit.ps`'s
`hpoint`/`hpolar`/`horthocircle`/`hreflect`/`hgeo`/`hpoly`/`httile`
(a breadth-first-reflection generator for regular {p,q} tessellations),
`examples/hyperbolic.ps`, and the gallery piece `Infinite Descent`
(docs/archive/NOTES.md's entry has the full story, including two real bugs a
standalone Python prototype caught before either reached PostScript: a
backwards circumradius convention, and a dedup-tolerance formula that
silently capped tile growth with depth). Also done: issue #11, fractal
/ self-similar-geometry procedures for artkit — `edgefractal`/
`edgepoly` (generalized Koch-style edge replacement, any turn-delta
generator, presets `/koch`/`/quadkoch` in `FractalGens`) and `gasket`/
`carpet` (Sierpinski-style area subdivision, triangle and square),
`examples/fractals.ps`, and the gallery piece `Recursive Peaks`
(docs/archive/NOTES.md's entry has the full story, including why `gasket`/`carpet`
ended up iterative rather than recursive — a recursive version leaves
every ancestor's dict frame open exactly when a leaf invokes the
caller's proc, silently breaking a plain `def`-based counter). Also
done: issue #13, 2D/3D function-graphing procedures — a new sibling
library, `lib/graph.ps` (no dependency on artkit either way):
`setframe`/`gmapx`/`gmapy`/`gmoveto`/`glineto` map a data-space domain
onto a device-space viewport, `plotfn`/`plotparam`/`plotpolar` sample
curves into the current path, `axes` frames them; `setview`/
`project3` add an azimuth/elevation camera and `plotsurface`/
`surfacerow`/`surfacecol`/`axes3` a `z=f(x,y)` wireframe mesh (no
hidden-surface removal — a documented scope cut). `examples/graphing.ps`
is the specimen sheet; the gallery piece Ripple Range demonstrates the
one-piece-specific trick that gets occlusion anyway: back-to-front
filled rows (docs/archive/NOTES.md's entry has the full story). Also done: issue
#14, a data-visualization chart library — `lib/dataviz.ps` (also no
dependency on artkit or graph.ps): `setdvframe`/`dvmapy`/`dvcatx` map
a value domain and category count onto a device viewport for
`barchart`/`linechart`/`areachart`; `setscatterframe` (the same 8-arg
shape as graph.ps's `setframe`) backs `scatterchart`; `piechart` draws
pie wedges or, given a nonzero inner radius, donuts; `dvaxes` frames
the categorical charts. `examples/dataviz.ps` is a six-panel specimen
sheet; the gallery piece Field Notes pairs a bar chart and a line
chart on one shared category axis with a species-mix donut (docs/archive/NOTES.md's
entry has the full story, including two bug classes deliberately
tested for — a donut filled solid to the center, and a pie wedge
sweeping the wrong direction — both invisible to a plain ink-count
check). Also done: issue #15, a photo-to-line-etching utility — a
third sibling library, `lib/etching.ps` (no dependency on artkit,
graph.ps, or dataviz.ps): `et-dims` walks a JPEG's own marker segments
to read width/height/component count without decoding it; `et-draw`
opens the same file through `/DCTDecode` (a general filter here, so a
PS program can `readstring` decoded samples directly, bypassing the
`image` operator entirely — confirmed empirically before writing any
of this, which is what kept the whole feature to a PS library with
zero new Rust) and hatches it into a line engraving: parallel strokes
whose width tracks local darkness, plus a perpendicular crosshatch
pass in the shadows — quantized into a few width buckets with one
stroke per constant-bucket run, not one stroke per sample, since
stroke count (not sample count) is what actually costs render time.
`pscat photo-etch` (`scripts/photo_etch.sh` wraps it) does it end to end; `examples/etching_demo.ps`
is the specimen sheet (docs/archive/NOTES.md's entry has the full story, including
a real upside-down-photo bug the coverage tests caught: PostScript's
y runs bottom-up but decoded JPEG rows run top-down, so the first
version of `et-hatch`'s sample lookup rendered every photo flipped
vertically until that mapping got a `ph y sub`). Also done: issue #16,
paragraph/flowing-text layout for artkit — `lib/artkit.ps`'s
`tfwrap`/`tfdrawline`/`tfflow`/`tfblock`/`tfcols`: greedy word-wrap,
four alignments (including `/justify`'s stretch-to-margin, skipped on
a paragraph's last line), and columns, all built on `tfflow` taking a
`boundsproc` (`{y -> x0 x1}`, called per line) so a region's width can
vary with height instead of being locked to a rectangle — `tfblock`/
`tfcols` are just `tfflow` with a constant-width boundsproc.
`examples/paragraph_layout.ps` and the gallery piece `The Compositor's
Proof` (`gallery/compositors_proof.ps`, a motto flowed into a circular
medallion via a hand-written boundsproc) demonstrate it (docs/archive/NOTES.md's
entry has the full story, including two real bugs caught before
merge — one by `advisor` plan review, one by actually rendering the
example, that a pixel-adjacent-but-not-quite regression test had
missed). Also done: issue #17, a self-check/lint mode for
agent-driven rendering — `src/lint.rs` (`--lint` on the CLI, wired
into `pscat-mcp`'s `render_postscript`) flags a blank page, an
unbalanced `gsave`, and operand-/dict-stack leaks; `error_report`
gained a `Line: N` source-line attribution, scoped to the top-level
program only (see the "Deliberate deviations" list below for why)
(docs/archive/NOTES.md's entry has the full story, including two false-positive
traps `advisor` caught before any code existed, and two real,
previously undetected operand-stack leaks — in `lib/artkit.ps`'s
`tfdrawline` `/justify` and `lib/etching.ps`'s `et-hatch` — that
running `--lint` over `examples/`/`gallery/` found and this issue
fixed alongside the feature). Also done: issue #18, parameterized page
templates -- a fourth sibling library, `lib/pagekit.ps` (depends on
`artkit.ps`, unlike `graph.ps`/`dataviz.ps`/`etching.ps`): `pgcard`/
`pgletter`/`pgcertificate`/`pginvitation`/`pgposter`, each
`x y w h dict pgNAME` filling a region from a content dict of optional
keys and returning `tfblock`'s leftover-text contract.
`examples/template_*.ps` is one specimen per template (docs/archive/NOTES.md's
entry has the full story, including two real bugs `advisor`'s plan
review caught before any template code existed -- artkit's `fitfont`
enlarging as well as shrinking, and two of artkit's mood palettes not
actually being ordered dark-to-light despite looking like they were --
and one real implementation bug `--lint` caught on the first rendered
example, a copy-paste-misaligned `tfblock` call in `pgletter`;
`pgcertificate`'s spacing is laid out by measured ink since #954,
`notes/954-pgcertificate-spacing.md`). Also
done: issue #19, noise and flow-field procedures for artkit —
`noiseinit`/`noise2` (2D gradient/Perlin noise off a `srand`-shuffled
permutation table), `curl2` (turns any `{x y -> n}` scalar field into
a unit-vector flow via its normalized perpendicular gradient), and
`advect` (traces a particle through a `{x y -> dx dy}` field as
`lineto`s). All three use plain global scratch, no caller proc gets a
private dict opened for it during `exec` — an original draft did wrap
`curl2`/`advect` (they take a caller-supplied field proc, so the
gasket/carpet/hexgrid nested-composition gotcha applies), but a
cross-model (Codex) review at the PR stage found that auto-wrapping
silently swallows any ordinary (non-nesting) field proc's own plain
`def`-based state; switched to `gasket`/`carpet`'s own precedent
instead (library stays unwrapped, caller wraps their own nested call).
`examples/noise.ps` and the gallery piece `Lodestone`
(`gallery/lodestone.ps`, 1,400 `advect`-traced iron filings curling
around a jittered rock) demonstrate it (docs/archive/NOTES.md's entry has the full
story, including that Codex review — it also caught `curl2`'s
docstring overclaiming exact divergence-freedom for its normalized
output, measured at ~-0.27 for one test field, now documented
accurately — and two real bugs caught empirically before either
reached a permanent test: `and 255` vs. `mod` for negative lattice
coordinates, and a field proc that doesn't consume its `x y` silently
leaking stack values instead of erroring — the same class of bug
`--lint` also caught directly in `examples/noise.ps`'s first draft).
Also done: issue #21, sweep/contact-sheet rendering — `--sweep-seed`
(overrides every `srand` call transparently, except a restore of an
`rrand` value (#202), via a new
`Interp::set_seed_override`/`seed_override_fired` pair checked in
`ops/arith.rs`'s `srand`, so found art with a hardcoded `N srand` line
sweeps unmodified) and `--sweep NAME=` (predefines `/NAME` in userdict
via a second `run_source` call before the real one, for a source that
opts in to read it — no source-line-shift text-mangling); a new
`src/contact_sheet.rs` composites same-sized frames into one grid PNG,
capped at the same 8000px-per-side ceiling `--page` already enforces.
`examples/sweep_demo.ps` demonstrates both mechanisms (docs/archive/NOTES.md's
entry has the full story, including why a plain `pscat-mcp` tool
wasn't added -- a documented scope cut, not an oversight). Also done:
issue #39, a machine-readable catalog of agent-usable art
capabilities -- `--capabilities` on the CLI and `describe_art_
capabilities` on `pscat-mcp` both print one JSON payload covering
fonts, the Type 3 program faces, artkit's mood palettes, the
`pagekit.ps` templates, and artkit's/the style packs' major
procedures (`src/capabilities.rs`; `--capabilities` takes `--name`,
`--kind`, `--source` and `--brief`, and the tool `names`, `kind`, `source`
and `brief`, #1079: the full payload is over 300 KB). Fonts are the one section built
dynamically, off the same `font::catalog_entries()` `--fonts` and
`findfont` resolution already use, so that section can't drift from
what's actually installed; everything else is hand-maintained (no
docstring convention in PostScript for this module to parse) but kept
honest by `tests/capabilities.rs`, which loads each `.ps` source into
a real `Interp` and checks the name set both ways -- every cataloged
name still exists, and every name a source file actually defines is
either cataloged or on an explicit internal-helper allowlist. See
docs/dev/CAPABILITIES.md for the payload shape and how to register a new
capability (docs/archive/NOTES.md's entry has the full story). Since #94,
files carrying `% @` tags are parsed by `build.rs` instead; see CAPABILITIES.md. Native pscat-extension operators are `kind: "operator"` rows (#754).
Also done: issue
#48, deterministic scatter and distribution primitives for artkit --
the area-shaped counterpart to `alongpath`: `screct`/`scpath` build a
region (a rectangle, or the current path flattened and closed the way
`fill` sees it -- `clippath scpath` for the clip region),
`scin`/`scarea` interrogate one, and `scatter` places a
caller-supplied mark across it by fixed count or by density, with a
`/Weight` procedure for non-uniform distributions, seeded
scale/rotation variation, exact `/MinSpacing` (a sparse hash grid in
an ordinary PostScript dict, cells of MinSpacing/1.5 so at most one
mark per cell, 5x5 neighborhood -- not an O(n^2) scan), and a hard
deposit budget. Containment is a real crossing test over the captured
edges, so candidates outside a shape are *rejected* rather than drawn
and clipped. Three scratch prefixes (`sc-`/`sq-`/`si-`) rather than
one, because the natural way to write a non-uniform scatter is a
`/Weight` proc that calls `scin` from inside scatter's own loop.
`examples/scatter.ps` and the gallery piece `Firefly Census`
(`gallery/firefly_census.ps`, a night meadow where every mark on the
page is scattered and none placed by hand) demonstrate it (docs/archive/NOTES.md's
entry has the full story, including why `/Seed` saves and restores the
caller's random stream with `rrand` instead of just calling `srand`,
and why gs agrees on scatter's counts but not its placements). Also
done: issue #49, a reusable hatching and cross-hatching library — a
sixth sibling, `lib/hatchkit.ps` (no dependency on `artkit.ps` or any
other sibling): one operator, `hatch`, fills whatever region is
currently *clipped* with parallel line strokes, leaning entirely on
the graphics state's own `clip` rather than reimplementing
point-in-polygon math — lines sweep past the region's real boundary
and get cut to shape by the ambient clip, so concave and
self-intersecting regions clip exactly as cleanly as convex ones.
Single or multi-angle (`/Angles`, one full layered pass per angle —
cross-hatching is just two calls 90 degrees apart), seeded
width/wobble/dropout/length variation, and an optional `/Density`
callback (clamped into `[0,1]` regardless of what it returns, and
bounded by two independent deterministic-from-`/BBox`/`/Spacing`
pre-flight checks — `/MaxLines` and `/MaxSamples` — computed and
enforced before any drawing or RNG draw, so a pathological `/Spacing`
or callback can change tone but never spawn unbounded geometry).
`examples/hatching.ps` is a three-panel specimen sheet (flat shading,
a `/Density`-driven tonal band that reads as a curved lit sphere from
perfectly straight strokes, and layered cross-hatching). Tag-migrated
into the doc-comment capability catalog (issue #94) from the start,
rather than added to `build.rs`'s `LEGACY_FILES` (docs/archive/NOTES.md's entry has
the full story, including two real implementation bugs a `--headless`
render actually caught rather than reasoning about the PostScript: an
`hkclipseg` initial range too narrow to ever draw a full-length line,
and `/Density`'s own value stored under a bare name that silently
auto-executed the caller's callback mid-setup — the exact footgun this
file's own default-wrapping helper exists to avoid, applied
inconsistently to a second name in the same file).
Also done: issue #50, density-driven stippling and point-shading — a
seventh sibling, `lib/stipplekit.ps` (`@requires: (lib/artkit.ps) run`,
tag-migrated from the start like hatchkit). One operator, `stipple`, a
thin convenience layer over `scatter` (issue #48) rather than a second
placement engine — the region operand and every option not about
density (`/Count`, `/MinSpacing`, `/Seed`, `/Tries`, `/Budget`,
`/Scale`, `/Rotate`) are `scatter`'s own, forwarded unchanged.
`/Density` is a plain number (forwarded verbatim as `scatter`'s own
`/Density`) or a `{x y -> w}` relative-tone callback paired with a
required `/MaxDensity` (peak marks per area) — internally `stipple`
hands `scatter` `/MaxDensity` as its own `/Density` (driving `Count`)
and the callback, unwrapped, as `scatter`'s own `/Weight` (driving
shape): two existing mechanisms recombined, no new placement
arithmetic. The realized total deliberately tracks that peak times the
region's area, not the field's own spatial integral — `scatter`'s
retry-until-accepted `/Tries` loop makes the two diverge, a design bug
the advisor caught before any code existed (docs/archive/NOTES.md's entry has the
full story, including a second, independent bug hit during manual
smoke testing: the exact same bare-name auto-execution footgun
hatchkit's own entry above describes, in a brand-new file that didn't
reuse hatchkit's code and so didn't inherit its fix). Default `/Mark`
is a filled circle sized by `scatter`'s own `/Scale` range (no new
size-variation vocabulary); a caller-supplied `/Mark` overrides it
entirely for real point-shading. `examples/stippling.ps` is a
three-panel specimen (constant density, a callback-driven sparse-to-
dense tonal ramp, point-shading with a custom rotated-cross mark); no
gallery/site entry, matching hatchkit's own precedent that a primitive
gets an `examples/` specimen, not a gallery card.
Also done: issue #53, reusable halftone screens and misregistration
offsets — an eighth sibling, `lib/halftonekit.ps` (no sibling
dependencies: a halftone is a deterministic lattice, not random
placement, so routing it through `scatter` would add noise the medium
is defined by not having). One operator, `halftone`, fills the current
clip with a dot, line, or cross-line screen (`/Screen`, compared with
the language's own `eq` — a `(dot)` string selects the same screen as
`/dot`, verified identical in Ghostscript): per-cell tone from a
number or `{x y -> w}` callback (clamped before `sqrt` ever sees it),
`/Frequency` in cells per inch, per-layer `/Offset` via an
unconditional `translate`, and a single deterministic `/MaxCells`
pre-flight budget (one tone call and a fixed 1-or-2 marks per cell, so
one count bounds callbacks, geometry, and ink together — hatchkit's
two-budget shape exists only because its per-line sample counts vary).
`examples/halftone.ps` is a four-panel specimen ending in a
misregistered two-plate spread; no gallery/site entry, same primitive
precedent (docs/archive/NOTES.md's entry has the full story, including two real
bugs smoke-rendering caught: a two-operand `exch` on a one-operand
operator, and a normal-vector/count name collision that parked the
whole lattice at (560, 540)).
Also done: issue #51, paper/canvas/print-surface textures — a ninth
sibling, `lib/surfacekit.ps` (`@requires: (lib/artkit.ps) run`,
tag-migrated from the start). Five presets: `grain`/`fiber`/`scuff`/
`misreg` are thin `scatter` wrappers (the same "no new placement
engine" choice `stipplekit.ps` made); `weave` is its own grid-and-`scin`
loop with two independent pre-flight budgets (`/MaxThreads` on cell
count, `/MaxEdgeSamples` on cell-count-times-edge-count for a `scpath`
path region — mirroring `hatchkit.ps`'s own `/MaxLines`/`/MaxSamples`
shape). New `/Color`/`/Strength` options, each preset's call wrapped in
its own `gsave`/`grestore` since every default mark sets color.
`examples/surfacekit.ps` is a six-panel specimen sheet (docs/archive/NOTES.md's
entry has the full story, including why the "scratches and scuffs"
preset is named `scuff` rather than `scratch` — this codebase already
uses "scratch" as a term of art for private working state throughout
every sibling library's own docs, and five review rounds' worth of
auto-execution and unguarded-numeric-conversion hazards a caller-
supplied value could trigger before its type was checked).
Also done: issue #146, apparel template — `lib/apparel.ps` (`apmain`,
config dict -> per-piece front/back/optional sleeve artwork), `examples/
apparel_shirt.ps` + `apparel_second.ps`, `scripts/apparel_export.sh` (finished shirt art, issue #147: `examples/keepin_it_real_shirt.ps`, `art/keepin-it-real/`, `docs/archive/keepin_it_real_shirt.md`)
(PNG/SVG/PDF + manifest + proof), and the new `--transparent` flag (PNG
alpha / SVG without backdrop). Details and the observed pre-fix
transparency behaviour in docs/archive/NOTES.md. Next in this thread (#155 landed: `/Chewy-Regular`, `/BagelFatOne-Regular`, see docs/archive/groovy_font_choice.md): #147 (the actual
shirt) is now just a config.
Also done: issue #167, jersey realism -- `lib/jersey.ps` gained
`/Outline2`, `/Shadow`, `/Tracking`, `/NameWidth`; `gallery/varsity_backs.ps`
draws two jersey backs carrying it (the garment is specimen art, not
library). See docs/archive/NOTES.md for what made it read as a jersey.
Also done: issue #149, arched jersey layout — `lib/jersey.ps`
(`@requires: (lib/artkit.ps) run`, tag-migrated): `jerseylayout` /
`jerseydraw` / `jersey` place an ink-centred, midpoint-tangent arched name
over a dominant number (+ optional caption) in a print rectangle, with
outline + fill, light/dark presets, tilt/dominance limits, and named
rejections (`jersey-name-too-wide`, ...). `jerseyarch` is the reusable
path builder; `ctext`/`ctextctr` are unchanged (docs/archive/NOTES.md says why they
weren't enough). `examples/jersey.ps`, `tests/jersey.rs`, a site card.
Also done: issue #145, headline composition helpers — `lib/headline.ps`
(`@requires: (lib/artkit.ps) run`, tag-migrated): `hllayout` places a
dominant run plus supporting runs by anchors/offsets against measured
*ink* boxes (whole runs or glyph ranges `[i,j)`), sized by `/Size`,
`/Fit*` or `/SizeOf`, and fails with named errors
(`headline-run-outside-region`, `headline-runs-collide`,
`headline-fit-below-minimum-size`, ...) instead of clipping; `hldraw`
draws (per-run `/Draw` proc, so `psyletter` can slot in),
`hlrunink`/`hlcharink`/`hlink` read the geometry back. Gotcha worth
remembering repo-wide: `pathbbox` after `charpath` includes the trailing
advance-point `moveto` (gs ignores a trailing moveto; #316) and
(unflattened) Bezier control points — walk the flattened path instead
(docs/archive/NOTES.md has the details). Under a rotated or skewed CTM `pathbbox` is
gs's box: the user-space box of the *device* bbox, larger than the tight
user-space box (#288, `notes/288-pathbbox-rotated-ctm.md`).
`examples/headline.ps` is the specimen (shirt front + `Tuesday`), with a
site card. The final shirt using #144's treatment is a follow-up.
Also done: issue #144, psychedelic display lettering — `lib/lettering.ps`
(`@requires: (lib/artkit.ps) run`, tag-migrated): `psyletter` draws an
outline face's `charpath` with a clipped multicolor interior
(`/Treatment` `/solid` `/transition` `/patches` `/mottled`) under a dark
contour; `psyletterpath` is the geometry alone. Default face
`/PermanentMarker`; a missing face raises `lettering-font-not-found`
rather than `findfont`'s silent Helvetica. `examples/lettering.ps` is
the specimen, with a site card (docs/archive/NOTES.md's entry has the vector-vs-raster
table and the gs caveats). First slice of the shirt remake; composition
and print assets are follow-up issues.
Also done: issue #154, GIMP-style fills — `lib/fillkit.ps`
(`@requires: (lib/artkit.ps) run`, tag-migrated): `plasmafill`,
`solidnoisefill`, `diffcloudsfill`, `gradshapefill` over `x0 y0 x1 y1 opts`,
each one `colorimage` under the caller's clip. `psyletter` gained
`/Treatment` `/plasma` `/clouds` `/diffclouds` `/conical` (need fillkit
loaded, else `lettering-treatment-needs-fillkit`). `examples/fillkit.ps`
is the specimen; docs/archive/NOTES.md's entry lists what GIMP algorithms were skipped.
Also done: issue #52, woodcut/linocut/engraving mark presets — a
tenth sibling, `lib/printkit.ps`, composing `hatchkit.ps`'s `hatch`,
`artkit.ps`'s `scatter`, and (optionally, `/Paper true`)
`surfacekit.ps`'s `grain` into three presets over one shared options
dict (`/Scale`/`/Density`/`/Roughness`/`/Seed`/`/Color`/`/Budget`/
`/Paper`/`/Angle`). Deliberately breaks from its siblings' `region opts
NAME` convention — each preset takes the *current path* directly (like
`hatch` itself) and manages its own `clip` internally, since
reconstructing an exact `clip`-able path back out of a stored region's
flattened edge soup would be real machinery for no benefit over the
path the caller already has. `examples/printkit.ps` is a four-panel
specimen sheet; the gallery piece *Nightfall, Three Cuts*
(`gallery/nightfall_triptych.ps`) uses all three presets in one
moonlit scene, a deliberate departure from the "primitive gets a
specimen, not a gallery card" precedent its own siblings set, since
issue #52 explicitly asked for a gallery composition (docs/archive/NOTES.md's
entry has the full story, including three design-review findings
`advisor` caught before any code existed — never trust `hatch`'s own
`pathbbox` default across a call that changes the current path first,
clip the true path before flattening one via `scpath`, and a
`/Budget` default that matches `hatch`'s/`scatter`'s own rather than
silently lowering either's ceiling).
Written for whichever model
picks the project up next — read this after `CLAUDE.md` and before
touching code. `docs/archive/ROADMAP.md` has the task list with model routing;
`docs/archive/NOTES.md` and `notes/` have the per-stage histories (`notes/` is newer); this file is the *orientation*.

## Where things stand

**623 tests across 40 suites, clippy clean.** Stages 1–19 are done,
including Stage 8's last sliver, the `--interactive` windowed REPL
(`-i`; stdin reader thread → `EventLoopProxy` user events → chunks
run on the frame budget; line accumulation shared with the terminal
REPL via `src/repl.rs`). Stage 8 delivered: **save/restore** as
object-granularity copy-on-write journaling (`docs/dev/VM.md` is the design
doc and gs-pin record — read it before touching any operator that
mutates array/dict contents; new mutators call
`Interp::journal_array`/`journal_dict` first, strings exempt by
spec); **name interning** (`src/name.rs`, fib 214→137ms);
**Indexed/Separation color spaces** (tint transforms run via the
generic `Frame::PostOp` continuation — copy that pattern for any
operator needing a procedure's result; DeviceN, #1275, adds the
calculator-function and sampled forms of a tint transform in
`src/tint.rs`, for images, shadings and Indexed bases; Separation images
read the same function, and `/All` and `/None` paint as gs paints them,
#1638; an Indexed space over a Separation base and a Pattern space over a
DeviceN or Separation one use it too, #1639, as does a shading over a
Separation space, #1654); **Level 2 odds and ends**
(`ops/level2.rs`); and **corpus round 2** (`tests/corpus.rs`): tiger,
golfer, escher, colorcir, doretree render block-identical to gs.
Stage 9 delivered the output targets: real multi-page `showpage`
(lazy erase — the window keeps the finished page), `--dpi`, and
`--svg`/`--pdf` export (paint-pipeline mirrors; the PDF is verified
by gs rasterizing it back). The interpreter runs found PostScript
with data structures, error recovery, text in three font technologies
(bundled TrueType via ttf-parser, Type 3 glyph procedures, Type 1
charstrings), file objects and decode filters, and sampled images.
Everything is golden-tested against Ghostscript (`tests/golden.rs`
renders eight examples in both and compares block-downsampled output).

## The three ideas that explain most of the code

1. **The machine is an explicit frame stack** (`src/interp.rs`,
   `Frame` enum). Anything that must interleave with PostScript
   execution is a frame: loops, `stopped` boundaries, the show family
   (`Frame::Show` → `font::ShowCtx`), images (`Frame::Image` →
   `image::ImageCtx`). Frame order **is** program order — that's why
   `stringwidth` can push its result at frame-pop, why Type 3
   BuildChar and kshow procs nest arbitrarily, and why the live window
   renders glyph-by-glyph. If a new feature needs to run a PostScript
   procedure mid-operator (patterns, resource callbacks), copy the
   ShowCtx pattern, as `cshow` does (#1180); do NOT call the machine
   recursively.

2. **Files share one read cursor** (`src/file.rs`). The scanner pulls
   bytes through a `FileHandle`; `currentfile` returns the same
   handle; filters are files layered on files, decoding *on demand* so
   a filter consumes exactly the source bytes its consumer needed.
   This single property is what makes `currentfile eexec` (Type 1),
   `N RD <binary>` (charstrings), `currentfile buf readhexstring`
   prologs, and inline image data all work. Two conventions were
   pinned against gs and must not regress:
   - a token terminated by whitespace consumes that one delimiter
     character (`lexer::eat_token_delimiter`);
   - `image` drains a filter-chain source layer-by-layer to each EOD
     marker on completion.
   An image's footprint is ImageMatrix⁻¹ of its source rectangle, not
   the unit square; only the `[w 0 0 ±h …]` idiom keeps the old
   unit-square clip, for byte-identical edges (#534,
   `notes/534-image-matrix-footprint.md`).

3. **Every glyph source feeds one transform pipeline.** Glyph-space
   outline → FontMatrix (composed by scalefont/makefont, cached at
   setfont) → CTM at the pen → device `PsPath` → the ordinary
   fill/clip machinery. TTF outlines (`font::outline_glyph`), Type 1
   charstrings (`font::type1_glyph` + `src/type1.rs`), and Type 3
   procedures (CTM set so BuildChar draws in glyph space) all end in
   the same place. A new glyph source (Type 42-from-program, CFF)
   should too.

## Deliberate deviations (all documented in place)

- `arc`/`arcn` with an angle of -2^53 degrees or below (#1176, `Gfx::arc_limited`)
  are `limitcheck`; gs draws something for `0 -1e17 arc`, but at that size an
  angle has no unit precision left and turning it a full turn at a time cannot
  finish. Positive angles of 2^31 or more are `limitcheck` in both.
- `arcto`/`arct` (#980, `ops/graphics.rs`, `notes/980-arcto-arct.md`) match
  Ghostscript 10.07.1 on the tangent points and the path: one cubic per
  corner whatever its sweep, a line only for collinear points, a line plus
  a zero-length cubic for `r = 0`, a negative `r` mirrored through the
  corner, `undefinedresult` for p0 = p1 or p1 = p2. They differ where
  rounding decides (short legs or exact fold-backs under a rotation, tiny
  scales): the f32 device current point and gs's fixed-point grid give
  different noise. (A failed call leaves its operands, as in gs, since
  #1047.) The decision itself is
  gs's: exact collinearity, no tolerance, `limitcheck` past gs's
  fixed-point range. `tests/arcto.rs` compares against `gs`, including a
  sweep over 32 transforms.
- `FID` is integertype; unknown `findfont` substitutes Helvetica
  (gs-style) instead of erroring. Symbol/ZapfDingbats have real URW
  faces since Stage 18 — via the runtime catalog (`fonts/catalog/`,
  `font::resolve`). Since #599 pscat knows which pack a face is in; a
  face from a pack that is not installed (Symbol and ZapfDingbats
  included) was `invalidfont` with a hint naming the pack. Since #728 it
  stands in as the closest built-in face (`font::stand_in_for`: serifs to
  Times, AvantGarde to Helvetica, ZapfChancery to Times-Italic, Symbol and
  ZapfDingbats to Helvetica) with one stderr note per name naming the pack
  (`Interp::font_notes_shown`), and the run exits 0. `lettering`,
  `headline` and `jersey` still reject a stand-in with their own
  `*-font-not-found`. wasm, which has no packs, substitutes Helvetica
  silently. `tests/skill_blocks.rs` runs the plugin skills' `postscript`
  blocks on a bare install (`PSCAT_NO_CHECKOUT=1`, a debug-build switch that
  hides the checkout's `lib/` and `fonts/catalog/`) and fails on a
  font-pack note, so a skill example cannot need a pack; a fragment is
  fenced `postscript partial`.
- Built-in font dicts carry a pscat-only `/PSCatFace` entry (the registry
  index) so the PLRM re-encoding idiom, which copies every entry but `FID`,
  keeps the face: `definefont` takes a missing `FID` from it (#1022,
  `notes/1022-definefont-copy-keeps-face.md`). Before, such a copy drew as
  Helvetica. `glyphshow` (name only) is implemented for every font kind (#1023).
  `xshow`/`yshow`/`xyshow` (number arrays and PLRM 3.14.5 encoded number
  strings, `src/numstring.rs`) and `cshow` are too (#1180); their checks,
  and cshow's taking its operands in either order, follow Ghostscript.
  `rectfill`/`rectstroke`/`rectclip` take the same operand (`pop_rects`), and the
  scanner reads binary token 149 (homogeneous number array) into a literal array
  (`Token::NumberArray`, #1192; `notes/1192-encoded-number-strings-rects-token-149.md`).
- **Local and global VM are not separated** (#1146). pscat has one VM, so
  `setglobal` only records a flag that `currentglobal` reads back (`false`
  at start): nothing is allocated differently, which is enough for the
  `currentglobal true setglobal ... setglobal` idiom prologs wrap their
  resource definitions in. `restore` follows Ghostscript, which only ever
  drops the mode to local (global afterwards only if it is global now and was
  at every discarded `save`), not the PLRM's reset to the saved value
  (`src/ops/vm.rs`, `VmMode`; `tests/status_setglobal.rs` pins the matrix
  against gs). `globaldict` (a plain dictionary between systemdict and
  userdict on the dictionary stack, so `countdictstack` starts at 3 as in gs,
  never rolled back by `restore`) and `gcheck` (true for simple
  objects, `systemdict` and `globaldict`; false for every other composite)
  stand in for global VM (#1159, `notes/1159-gcheck-globaldict.md`,
  `tests/gcheck_globaldict.rs`): a composite made in global mode reports
  local here, and no `invalidaccess` guards `globaldict`.
  `scheck`, `statusdict`, `serverdict`, `internaldict`, `GlobalFontDirectory` and
  `SharedFontDirectory` (#1469, `notes/1469-statusdict-internaldict-scheck.md`,
  `tests/statusdict_internaldict.rs`) are defined as empty dictionaries (and `scheck` as `gcheck`)
  so a probe finds them; none holds gs's printer or font-hook entries, except that `statusdict`
  has the device-query read-outs a prolog asks (`processcolors` 3, `product`, `revision`,
  `ramsize`, `pagecount`, ...; #1596, `notes/1596-statusdict-device-query.md`).
- **`string status`** (#952) is the file-existence probe: `pages bytes
  referenced created true`, or `false`. It resolves the name through the
  same search order and the same read roots as `file`/`run`
  (`read_roots::open_confined`) but only `stat`s: a name outside the roots,
  `..`, or a link leading out is `false`, never `invalidfileaccess`, so it
  cannot tell a confined program what exists elsewhere (`pscat-mcp` relies
  on this; `tests/mcp.rs`). Like Ghostscript, `pages` is `st_blocks`
  (512-byte disk blocks, filesystem-dependent, not the issue's 1024-byte
  rounding), `referenced` is the mtime and `created` the ctime
  (status-change) time; the embedded `lib/` copy reports 0 for both times.
  Deliberately not gs: a directory or a regular file the process cannot open
  is `false` (gs only stats and says `true`; `run` could not read either), and
  a NUL in the name is `false` (gs cuts it there).
- `charpath` on Type 3 advances without capturing outlines; its bool
  operand is ignored for outline fonts.
- Type 1 hints are ignored entirely; no `/Metrics`, no CID/CFF.
- Composite fonts: `composefont` and Type 0 fonts with `FMapType` 9 exist
  (#1657): `show` and its family decode through the CMap into CIDFonts
  (`src/font/composite.rs`, `notes/1657-composefont.md`); vertical writing,
  base-font descendants and other `FMapType`s do not. `findencoding`
  (`key /Encoding findresource`), `undefinefont` (`key /Font undefineresource`;
  a `null` key, there and in `undefineresource`, is no error, as in gs) and
  `rootfont` (the Type 0 font inside a `cshow` procedure, else the current
  font) are defined; deviations in `notes/1272-composite-font-operators.md`.
  The `Encoding` category has gs's fifteen resources (#1658, `src/encodings/gs.rs`,
  `notes/1658-encoding-resources.md`).
  CMap resources and the CIDInit procedure set exist (#1655): `Identity-H`/`-V`
  built in, a CMap's `CodeMap` an opaque `Value::CMap` that decodes as gs does
  (`src/cmap.rs`, `notes/1655-cmap-resources.md`); `usefont` and the bf operators
  too (#1680, `notes/1680-usefont-bf-operators.md`: pdftops files now run whole).
  CIDFont resources over the
  catalog's Noto KR/JP faces exist (#1656, first slice: `CIDFallBack` and one
  per face, Identity ordering, `src/font/cidfont.rs`,
  `notes/1656-cidfont-resources.md`); program-defined CIDFonts and
  `StartData` are still to come.
- Access control is modelled for arrays and strings, and only the write half (#1189, #1499):
  `readonly`, `executeonly`, `noaccess`, `packedarray` and `bind` (on the
  procedures nested in the one it is given) set a flag on the array or string
  reference, `wcheck` reports it, and `put`, `putinterval`, `astore`, `copy`,
  `cvs`/`cvrs` (the buffer) and `readstring`/`readline`/`readhexstring` into it
  raise `invalidaccess`; the views `getinterval`, `search`, `anchorsearch` and
  `token` cut from a read-only string are read-only too. Not modelled: reading is
  never refused for arrays (`rcheck` is true, `get` on a `noaccess` array works) or
  for an `executeonly` string (gs refuses it); dictionaries and files have no
  attribute except one: `noaccess` on a string or file makes executing it
  `invalidaccess` (#1321, `Object::noaccess`), `rcheck` and `wcheck` false, and on a
  string also `copy`, `cvs`, `cvrs`, `search`, `anchorsearch`, `token` (#1362), `cvi`,
  `cvr`, `cvn`, `get`, `getinterval`, `put` and `putinterval` (#1499) `invalidaccess`
  (`length`, `forall`, `eq`, `=` and `print` still read it, where gs refuses). `cvs`
  and `cvrs` check their operands in gs's order (stack depth, radix, buffer type and
  access, then the number: a non-number is `rangecheck`), and every copy of a string's bytes (`token`, `putinterval`, `copy`,
  `cvs`) is asked of the memory cap and counted as work by `Interp::charge_copy`; `cvi` and
  `cvr` read the string in place and count the scan (`charge_scan`), `cvn` does both. `wcheck` on a name or operator answers true where gs raises
  `typecheck`, and procedures scanned under `true setpacking` stay
  writable arrays. See `notes/1189-bind-read-only.md`, `notes/1499-string-access.md`.
- `systemdict` is the one read-only dictionary (#1337), as in gs: `put`,
  `def` (after `systemdict begin`), `store` of a name it defines, `undef` and
  `copy` into it raise `invalidaccess`, and `systemdict wcheck` is false.
  Rust code writes it directly and is not affected; the check is
  `Interp::is_systemdict`. A refused write of a plain value over an operator
  is kept for the `[shadowed-operator]` lint. See
  `notes/1337-systemdict-read-only.md`.
- Filter parameter dicts accepted and ignored, except `SubFileDecode`'s and `CCITTFaxDecode`'s
  (#1277, `notes/1277-ccittfaxdecode.md`), `LZWDecode`'s and `FlateDecode`'s `Predictor` (#1704,
  `notes/1704-decode-predictors.md`: TIFF 2 and PNG 10-15 undone by a second filter, as in gs; LZW's
  `EarlyChange 0`/code-size keys checked, not yet honoured) and the encode filters'. Encode filters (#1685,
  `notes/1685-encode-filters.md`): `NullEncode`, `ASCIIHexEncode`, `ASCII85Encode`,
  `RunLengthEncode`, `LZWEncode` with its predictors (`Predictor` 2 and 10 to 15) and
  `CCITTFaxEncode` (`src/encode.rs`, `src/encode/`, byte for byte gs 10.07.1, gs's buffers
  modelled); `DCTEncode` (a port of libjpeg-turbo's baseline encoder, IJG licence, byte for byte
  gs, except `HuffTables`, which gs reads one byte off); `FlateEncode` (miniz, not gs's zlib:
  inflates to the input, within about 2 % of gs's size, gs's header). Procedure targets not yet
  (#1703). A decode filter's source may be a
  procedure (#1697, `notes/1697-decode-procedure-source.md`): a read with nothing ready returns the internal
  `PsError::NeedInput`, and `run_op`/`recover` run the procedure and the operator (or frame step) again, so any
  new reader of a filter must be restartable or map it with `PsError::without_feed`.
- `ReusableStreamDecode` (#1739, `notes/1739-reusable-stream-decode.md`, `src/ops/reusable.rs`): reads its source
  through the `Filter`/`DecodeParms` chain to the end when made, and returns an in-memory repositionable file
  (`PsFile::reusable_stream`). Pinned against gs in `tests/data/reusable_cases.txt`. A procedure source is drained by
  a queued operator (`collect`) that the `NeedInput` machinery re-runs.
- Images: nearest-neighbor unless the dict has `/Interpolate true` (#730:
  bilinear on a magnified axis, sample centres at i+0.5, edges clamped,
  colour images only; PDF key and SVG `image-rendering="auto"` follow;
  `notes/730-image-interpolate.md`). Samples are 1, 2, 4, 8, 12 or 16
  bits, `colorimage` `multi true` and `/MultipleDataSources true` read one
  source per component (#781, `notes/781-image-wide-samples-multi-source.md`);
  wide samples are reduced to 8 bits in PNG, SVG and PDF alike. `ImageType 3` has all three
  `InterleaveType`s (#739, `notes/739-imagetype3-nulldevice.md`; 1 and 2 split the mask out
  of the image's own data, #765) and `ImageType 4` keys `/MaskColor` pixels out
  (#765, `notes/765-imagetype3-interleave-imagetype4-colour-key.md`). DCTDecode buffers one
  whole JPEG (marker-aware, stops exactly at EOI); CCITTFaxDecode is `src/ccitt.rs` (G3 1D and 2D, G4, mixed; a bit-serial reader, so the source is left just after the last bit used);
  Adobe inverted-CMYK JPEGs untested.
  `ImageCtx::rgb_at` is the one place a sample becomes a colour; for 8 bits
  or fewer it reads a per-component decode table built from the same
  expression (`decode_value`), so a speed-up there must stay bit-identical
  (#793, #835; `notes/835-image-rgb-at-decode-table.md`).
  `ImageCtx::fill` reads a file source with one `PsFile::read_into` per call
  (#896, `notes/896-image-bulk-read.md`); the decoders under a filter pull their
  input one byte at a time and never read past their own EOD, but a filter fills
  2048 decoded bytes when its output runs dry (`PsFile::ensure_output`), so it
  reads on to its EOD marker, as gs's do (#1576, `notes/1576-filter-read-ahead.md`;
  a `SubFileDecode` whose buffer fills takes on the bytes still matching its EODString, #1625);
  eexec, which has no marker, decodes only what is asked. Procedure planes of a
  multi-source `colorimage` are called in gs's order (`ImageCtx::fill_proc_planes`).
- errordict holds a handler per error name (#372, so `errordict /name
  get exec` re-raises), but a handler a program installs there is not
  consulted on a real error. A failed operator's operands are back on the
  stack (#1047), as a PLRM handler would see them.
- An error inside an image's data procedure names the operator that
  failed in `$error /command`; gs names `image` (#1047,
  `tests/operand_restore.rs`). The image frame holds the operator object
  itself, not its name, so redefining `image` later does not change the
  blame (#1242).
- `nulldevice` is a flag in the graphics state (#739): marking operators
  consume their operands and paint and record nothing, `showpage`/
  `copypage` emit no page, the CTM and `defaultmatrix` are identity.
  There is no `setdevice`/`currentdevice`, so nothing else can install a
  device.
- Hit tests and user paths (#1264, `notes/1264-hit-testing-and-user-paths.md`):
  `infill ineofill instroke inufill inueofill inustroke uappend upath ufill
  ueofill ustroke ustrokepath ucache setbbox` match gs on the 182 programs of
  `tests/upath.rs` (run with stroke adjustment off: with it on gs also hits
  the pixel a stroke edge only touches). `setbbox` is a path property
  (`PsPath::bbox`) the path operators enforce; a hit test is the area-coverage
  rasteriser on one pixel, so it is "would pscat's `fill` paint it". The region
  forms (`userpath infill`, `userpath1 userpath2 inufill`, ...: do the two share
  a painted pixel, tested in bounded 1024-pixel tiles) and encoded user paths
  (a data array or encoded number string plus an operator string) are done too,
  pinned by `tests/upath_region.rs` against `tests/data/upath_region_cases.txt`
  (gs-measured, 21 deviations listed). `stroke`/`ustroke`/`rectstroke` are priced
  before the stroker and charged what it made (a group of subpaths at a time),
  and `setbbox` is carried through `flattenpath` and enforced by `charpath`'s
  advance and by `rectfill`/`rectstroke` on an empty path as gs does
  (`tests/setbbox_builders.rs`; gs drops it in `reversepath` and ignores it in a
  plain `rectfill`). Nothing of #1264 is open.
- `reversepath` (#1266, `notes/1266-reversepath.md`) matches gs on every
  `pathforall` trace pinned in `tests/reversepath.rs`; a trailing lone
  `moveto` is dropped unless it is the whole path (gs does; the PLRM is
  silent), and it is limit-aware like `flattenpath`.
- `showpage`
  doesn't erase; ints are i64; `flattenpath` uses a fixed
  quarter-pixel tolerance (`setflat` not modeled — chord counts
  differ from gs, shapes agree).
- `clippath` under a *nested* clip (issue #120, fixed): exact and
  DPI-invariant when every clip in the chain is a plain axis-aligned
  rectangle (`rectclip`'s shape — the common case), otherwise a pixel
  trace of the raster clip mask (`Gfx::mask_boundary_path`) rather
  than an analytically exact intersection — a superset by construction
  (any nonzero-coverage pixel counts as inside), not a pixel-perfect
  boundary. A single, non-nested clip is unaffected: it still returns
  the exact original path, bit-for-bit. It also drops the `eoclip` rule.
  For an exact capture and replay of the clip in force, use a Level 2
  `gstate` object (#394): `setgstate` restores the same mask and chain.
  An *empty* clip (#1197) is never an empty path, as in gs: `clippath` gives
  one `moveto` at the device origin (`pathbbox` is `0 792 0 792` on a
  Letter page), or, for a zero-area `rectclip` wholly inside the clip it
  was made under, that box. Touching rectangles, a point or line that
  leaves its parent, and anything clipped after a zero-area clip are empty.
  Known gap: gs answers a zero-height line that only partly overlaps its
  parent with a 1-pixel strip (device pixels); pscat says empty.
- `gstate` objects (#394): `gstate`, `currentgstate`, `setgstate`, and
  `copy` between two gstates; `currentgstate`/`copy` are journaled, so
  `restore` undoes them, as in gs. No local/global VM distinction, no
  `invalidaccess` for a read-only gstate. A program that `setgstate`s an
  older clip back makes the exporters reopen that clip's `Rc`; SVG reuses
  its `clipPath` id.
- `clipsave`/`cliprestore` (Level 3, #494), pinned against gs 10.07.1:
  the clip stack is part of the graphics state (gstate objects carry it),
  each `gsave` and each `save` starts a new, empty level, and a
  `cliprestore` with no entry at its level gives back the clip the level
  started with: the clip at that `gsave`/`save`, or no clip at the top
  level. So an unpaired `cliprestore` is not a no-op when a clip is in
  force. `initclip` and `initgraphics` keep the stack; `grestoreall`
  empties it. Only the clip
  changes. A Type 3 `BuildChar` opens its own level, as gs runs it inside
  a `gsave` (#500, `Gfx::glyph_enter`): an empty-stack `cliprestore` or an
  unmatched `grestore` there gives back the state at `show`
  (`notes/494-clipsave-cliprestore.md`, `notes/500-cliprestore-in-buildchar.md`).
- `grestore` with nothing to pop matches gs (#505): at a `save` boundary
  it brings back the save's state without popping (so it repeats); at the
  bottom it, and `grestoreall` with no `save`, bring back the job's
  initial state (`Gfx::initial_state`, no font). Both start an empty
  `clipsave` level. pscat's own paired calls (`rectfill`, ...) use the
  plain popping `Gfx::grestore`; only the operator goes through
  `Interp::do_grestore`. `currentgray`/`currenthsbcolor` report the
  `f32` colour's shortest decimal (`0.5`, not `0.49999999999999994`), and
  so does `currentrgbcolor` since #515 (`0.3 0.6 0.9`, not the widened
  `f32`s). Rounding it moved the alpine_lake still by 1 LSB, because
  paintkit does arithmetic on it, so that still was regenerated
  (`notes/515-currentrgbcolor-readback.md`). Reals in general still print
  shortest-`f64`, where gs prints 9 digits
  (`notes/505-grestore-bottom-currentgray.md`).
- Readbacks added in #513: `currentcmykcolor`, `currentcolor`,
  `currentlinecap`, `currentlinejoin`, `currentmiterlimit` and
  `currentstrokeadjust`, plus a `setstrokeadjust` that only stores its flag
  (`initgraphics` keeps it, as gs does). The state holds the CMYK
  components a colour was set with (`GraphicsState::cmyk`, cleared by
  `set_rgb`) and the Indexed index / Separation tint (`spot`), because the
  painting `rgb` cannot give them back. `setcolorspace` still does not
  reset the painting colour as gs does (`notes/513-readback-operators.md`).
- `shfill` (issue #20): `FunctionType` 0 (sampled, #1039), 2
  (exponential), 3 (stitching) and 4 (calculator, #1273), and the
  array-of-functions form (#1039). A calculator function is compiled to
  `tint::Calc` and run in Rust, not through the machine; an operation is
  a step, an evaluation that fails paints 0 (gs leaves its colour buffer as it
  was, so what gs paints there is undefined and varies between 10.06 and
  10.07.1; not compared), and one is given up
  past 65536 operations (gs has no cap). Its axial/radial ramp is the 64
  uniform samples refined where the colour leaves a straight blend by half
  a level, to 1024 stops and gaps of 1/8192 (`refine_stops`), so a step is
  a hard edge in PNG, SVG and PDF alike; a Type 1 shading evaluates it per
  pixel. gs's `undefined` for an unknown name in the procedure is a
  `rangecheck` here (no dictionary lookup). `ColorSpace`: `/DeviceGray`/
  `/DeviceRGB`/`/DeviceCMYK`, DeviceN and Separation (#1275, #1654), and
  Indexed over a device space on a mesh with no `/Function` (#1273; the
  vertex's index floored and looked up, the mesh blended in the base, as gs;
  gs typechecks Indexed everywhere else; an Indexed space over a DeviceN,
  Separation or CIE base is still a typecheck). `/Range` is honoured on
  every type 2 or 3 function, a stitching leg's included (#1273). gs
  refuses a shading `/Domain` that reaches past a type 0 or 2 function's
  own (rangecheck); pscat clamps it (a calculator function's is refused,
  as in gs). `/Extend` is honoured per end in all three outputs
  (#1040; a missing key is `[false false]`, as in gs; before, always
  `[true true]`): the raster closes an unextended end of the ramp with a
  transparent stop, but only when the painted region (page, `/BBox`,
  clip boxes) can reach past it (`Gfx::shfill_ends_reached`), since a
  transparent stop costs tiny-skia its opaque fast path. A radial whose
  circles are not nested, end unextended, paints from a two-gradient
  layer (`two_root_layer`) so a point takes its smaller root as gs does,
  and a degenerate radial paints gs's disk. SVG gets the same two roots as
  two gradients (#1370, `notes/1370-svg-cone-smaller-root.md`). SVG export gets
  real `<linearGradient>`/`<radialGradient>`, lengthened past an
  unextended end with a transparent run (`extended_for_svg`); PDF export writes a real
  `sh` on a `/Shading` resource (#1028: before, a flat fill in the
  ramp's average colour), its Function built from the same RGB stops the
  raster and SVG paint, with the shading's own `/Extend`
  and `/BBox` as a clip (`src/pdf.rs`, `notes/1028-pdf-real-shadings.md`,
  `notes/1040-shfill-extend.md`). artkit's `axialsh`/`radialsh` put `/Extend [true true]` in
  the dict they build (#1286, `notes/1286-artkit-shading-extend.md`); a raw dict keeps the default.
  Both vector recorders take the shading from `vector_shading` (#1041): the
  raster's sub-unit rescale and its degenerate disk, so SVG and PDF show
  what the PNG shows (`tests/svg_shading.rs` checks every case under
  resvg). An axis that collapses in f32 paints nothing anywhere, as in gs. Equal concentric circles follow gs's disk,
  not its one-pixel ring (`notes/1041-svg-shading-edge-cases.md`).
  A ramp of more than 1024 stops reaches the raster resampled at 1024 even
  positions (#1188, `Shading::raster_stops`: tiny-skia's gradient costs
  pixels x stops), so a leg narrower than 1/1023 of the axis blends into
  its neighbours there; SVG and PDF keep every stop. With no `/BBox` the
  raster paints the page in strips of rows, looking at the limits between
  them (#1219; same pixels, an integer rectangle has no edge to cut). Under
  limits the strips paint a copy of the page that replaces it only once
  they have all painted, so a stopped `shfill` is all or nothing, as `fill`.
  ShadingType 1 (function-based) and FunctionType 0 (sampled) since #1039
  (`notes/1039-function-based-shading.md`): the raster evaluates the
  function at each device pixel into a layer cut by the Domain
  parallelogram and painted by `Gfx::paint_shfill` (the gradient's own
  paint path); SVG embeds that layer as an image; PDF writes a real
  `/ShadingType 1` with a FunctionType 0 RGB table. Sampled `/Order 3` is
  linear (gs is cubic) and DataSource must be a string. ShadingType 4–7
  (meshes) since #1325 (`src/mesh.rs`, `notes/1325-mesh-shadings.md`):
  decoded at `shfill`, every shape cut into triangles (patches tessellated
  on S(u,v)) painted by pixel centre into a layer with 4x4-sample coverage
  (no seams), then the Type 1 paint path; PDF writes a Type 4, 5 or 7 mesh
  stream in RGB.
  tiny-skia's anti-aliased fill panics on a path with corners around 1e9
  device pixels away, so a `/BBox` of that size is cut to a guard rectangle
  (the page grown by its own size) before the raster paints it (#1324,
  `Gfx::bbox_in_guard`; Type 1 clips to its layer, #1039). SVG and PDF
  keep the box as given.
  A stroke with a pen past 2^24 px is drawn as a pen of 2^24 (#1522): it fills
  the page, as gs does up to 1e7. From about 3e7 gs saturates its fixed-point
  coordinates (2^23) and paints a one-pixel line that leaves the path; pscat
  keeps the page fill (`notes/1522-stroke-huge-width-panic.md`).
- Tiling patterns (#1038, `src/pattern.rs`, `notes/1038-tiling-patterns.md`):
  `makepattern` PatternType 1 (PaintType 1 and 2), `setpattern` and the
  `/Pattern` colour space, in PNG, SVG and PDF. `makepattern` runs the
  `PaintProc` at once (gs: at first use), through `Frame::Pattern`, into a
  *capture* (`Gfx::begin_pattern`): page canvas, SVG recorder and PDF page
  state swapped for the tile's. Gotchas: the pattern matrix is adjusted to
  whole-pixel steps and SVG/PDF get the adjusted one, so the outputs agree
  (TilingType 2 is the exception, #1332: the cell keeps its true size and
  the PNG lays cells at `floor(i * step)` per axis, `pattern::Lattice`;
  SVG/PDF get the unadjusted matrix); cells are placed from the device
  top-left corner of the `/BBox` rounded to a pixel, with gs's
  centre-keeping whole-pixel move for an adjusted Type 1/3 cell, not from
  the rounded origin (#1342, `pattern::gs_translation`,
  `notes/1342-pattern-lattice-phase.md`);
  a pattern used in a context (page or capture) other than the one it was
  made in is placed as gs places it, its device matrix read in gs's
  pattern-accumulator coordinates (#1300, `Capture::to_gs`,
  `pattern::foreign_placement`; PDF writes a copy of the pattern stream
  under the new `/Matrix`); a TilingType 2 lattice is laid out in gs's
  device coordinates for the painting context (`to_gs`), so it keeps its
  `floor(i * step)` spacing in any context, a flipped capture included
  (#1373, `pattern::lattice_in_gs`; a context not pixel-aligned with gs's
  device still paints from the period);
  a mark painted with a pattern (of either kind) inside an *uncoloured*
  pattern's `PaintProc` paints that pattern's coverage, as gs's raster
  does (#1340, `notes/1340-uncoloured-paintproc-coverage.md`): SVG draws it
  in `currentColor` through an alpha `<mask>`, and PDF through an `/SMask`
  ExtGState whose form fills the `/BBox` with the inner pattern; gs drops an
  uncoloured pattern whose resources hold a soft mask, so such an outer
  pattern is written PaintType 1 in each colour it is used in
  (`PdfRecorder::colored_variant`);
  the capture's `/BBox` clip mask is whole pixels on its edge rows and
  columns, so a shape ending at the `/BBox` paints its edge once
  (#1375, `Gfx::snap_clip_to_pixels`);
  text output modes keep outlines under a pattern. `imagemask` paints the
  pattern through its stencil (#1299, `Gfx::fill_pattern_stencil`; SVG a
  `<mask>`, PDF the `/ImageMask` after `/Pattern cs`). Anything that reads `gfx.pixmap`
  mid-run for display should use `Gfx::page_pixmap`.
- Shading patterns (#1298, `pattern::ShadingPattern`,
  `notes/1298-shading-patterns.md`): `makepattern` PatternType 2 holds the
  parsed shading, `/Background` and its device matrix; nothing runs. The
  raster paints the shading per mark into a layer over the mark's pixels
  (`gfx::shading_layer`, built from the same pieces as `shfill`:
  `gradient_parts`, `two_root_layer`, `function_layer`, and
  `mesh::mesh_layer` for a mesh, #1378), which
  `pattern_source` hands the fill, stroke or stencil as its shader. SVG is
  the gradient itself, or a canvas-sized `<pattern>` with the background,
  `/BBox` clip or a Type 1 image (cut to the canvas it was made on; a use
  in another context or on a canvas of another size makes its own image in
  `Gfx::pattern_source`, #1368, `ShadingPattern::svg_uses`; the image
  `makepattern` made is held to the steps, clock and cap as that one is, #1477, and so are
  a tile's first-fill coverage mask, every fill's mask and an uncoloured tile's
  recoloured period, #1505, `notes/1505-pattern-leftovers.md`); PDF a
  `/PatternType 2` dictionary on the
  shading (`PdfRecorder::shading_pattern`). Patterns of both kinds share
  the registry and `PatternColor` as `pattern::PatternRef`.
  SVG's two-circle radial
  model only renders faithfully when the focal circle sits entirely
  inside the outer one (`distance(centers) + focal_r <= outer_r`) — an
  off-center `ShadingType` 3 that fails that (valid PostScript; no
  such constraint exists there) isn't detected or worked around, so
  its SVG export can visibly diverge from the raster. With its end not
  extended it also shows a hole where the raster and PDF paint a point's
  smaller root: SVG has no way to ask for that root.
- `setalpha`/`currentalpha` and `setblendmode`/`currentblendmode`
  (issue #47) are **pscat extensions, not PLRM operators** — real
  Ghostscript has no PostScript-callable alpha operator at all
  (`.setfillconstantalpha`, `.setopacityalpha`,
  `.setstrokeconstantalpha`, `setalpha` are all `where`-undefined on
  gs 10.x; gs's transparency lives inside its PDF interpreter). Two
  consequences worth knowing before touching either:
    * **Alpha reaches `image`/`imagemask`/`colorimage` since #766.**
      `src/image.rs` blits samples straight into the pixmap rather than
      through `Gfx::paint()`, so it composites itself: `blend_pixel`
      (premultiplied, tiny-skia's Normal and Multiply formulas, pinned
      by a unit test against a real tiny-skia fill). The default (alpha 1,
      Normal) keeps the old arithmetic verbatim, so existing renders are
      byte-identical. SVG gives the `<image>` `opacity` and the blend on
      the outermost clip group; PDF selects the `ExtGState` before `Do`.
      `selftest/drivers/image_alpha.ps` covers it.
    * **A program using them will not render the same under plain `gs
      file.ps`.** The verification route for alpha-bearing content is
      `--pdf` plus gs rasterizing that PDF back (`tests/pdf.rs`'s
      `alpha_survives_the_round_trip_through_gs`), which is stronger
      than the `ghostscript_accepts_*` pattern, not weaker — it
      compares pixels rather than exit status. `lib/paintkit.ps`'s
      watercolor section carries a flatten-against-white fallback for
      the `gs file.ps` path; see `docs/dev/design/WATERCOLOR.md`.
  Blend modes are deliberately just `Normal`/`Multiply`, on pscat's own
  two-variant enum rather than a re-export of `tiny_skia::BlendMode`:
  each variant has to map to tiny-skia, SVG's `mix-blend-mode` *and*
  PDF's `ExtGState /BM`, and an exhaustive match on a local enum is
  what makes adding a third mode fail to compile until all three
  exporters learn about it.
- `begingroup`/`endgroup` (#1406) are pscat transparency groups: `dict
  begingroup` swaps the canvas (and the 16-bit shadow) for a transparent
  page-sized layer that `endgroup` composites with `currentalpha x /Alpha`
  and `/Blend` (PDF's group semantics: alpha 1 and Normal inside); PDF gets an
  isolated group form XObject, SVG a `<g opacity>`. While a group is open
  `Gfx::pixmap` is the *layer*: a live view reads `page_pixmap()`. Every
  route that unwinds the graphics state past a group ends it first
  (`restore_glyph_snapshot`, `leave_capture`, `showpage`/`copypage`/`erase`,
  `step_n` at the end of a program); a new such route must too.
  `notes/1406-transparency-groups.md`.
  A group's extra cost is the composite at `endgroup` (16-bit, every painted
  pixel), not the layer; it composites each row's painted span only, in a loop
  held bit for bit to the old one by a test (#1495,
  `notes/1495-group-composite-cost.md`). Keep its float operations in order.
  `Interp::open_group_count()` and `innermost_group_serial()` (#1494, `host.rs`,
  `notes/1494-open-group-query.md`) read `Gfx::groups` for a host (psanim): the
  groups with `captures == 0` (the page's, the ones `swap_canvas` and a
  `PaintProc`'s `endgroup` see), and `Group::serial` from the never-reset
  `Gfx::groups_opened` (checked since #1502: `begin_group` takes the next serial with
`checked_add` before anything changes, so after `u64::MAX` groups (the last serial) every
later `begingroup` is `limitcheck`, never a wrap). Keep them pure reads on `&self`;
their run time is on the same wall clock as the run (no explicit accounting, but not
exempt from the time limit).
  `Interp::gsave_depth()` (#1497, `host.rs`, `notes/1497-gsave-depth.md`) is
  `Gfx::saved.len()`: `save` pushes no level, `begingroup`, a `PaintProc` and a
  Type 3 `BuildChar` push one of their own, `endgroup` truncates to the group's
  start. It is the one stack across captures, so inside a `PaintProc` it includes
  the page's levels. Keep it a pure read on `&self`.
  `Interp::clip_coverage()` (#1726, `host.rs`, `notes/1726-clip-coverage.md`) reads
  the clip mask itself (`ClipState::mask`), classified by `ClipShape::of` into full
  (`None`), a solid whole-pixel box (`ClipCoverage::Rect`) or a mask with its bounds
  (`ClipCoverage::Mask`, an `Rc` clone, no copy). The shape is cached in
  `ClipState::shape`, shared by every copy of the state: anything that writes a
  clip mask in place (`snap_clip_to_pixels`) must reset it, and every clip is made
  through `ClipState::new` so the cache starts empty. psanim relies on it.
  `Interp::set_clock_source(ClockSource)` (#1566, `src/clock.rs`, re-exported from
  `host.rs`, `notes/1566-host-clock.md`) chooses what `usertime` and `realtime` read:
  the wall clock (default), one fixed value, or an `Fn(ClockKind) -> i64` closure
  (milliseconds). psanim replaced both operators with the movie's time; this is the
  setting that makes that unnecessary. Only the two operators read it: the run's time
  limit (`run_clock`), the profiler and `--spool` pacing stay on real time, and a
  frozen source must never reach them. `ClockSource`'s representation is private;
  the three constructors (`wall`, `fixed`, `host`) are the surface. `pscat --clock
  wall|fixed:MS` sets it in `Options::new_interp`, which every plain, sweep and band
  interpreter goes through.
  `Interp::redraw_init`, `redraw_named` and `redraw` (#1564, `host.rs`,
  `docs/guides/interactive-programs.md`, `notes/1564-redraw-convention.md`) are the
  `/redraw` convention: the host defines inputs by name, then a job is `initgraphics`,
  `erasepage`, `save`, the procedure, `restore`, so a call is a function of its inputs
  and of what `/init` left. They hold no time, scene or widget concept (psanim's HANDOFF,
  decision 7); the `Interp` carries no new field (the cleanup is `do_save`/`do_restore`
  and the dict and operand stacks' depths read before the call). `restore` does not undo
  string contents or `rand`; pages a `showpage` emits are not dropped. `pscat --call NAME
  --define NAME=VALUE` is the same sequence in `run_headless`. The C ABI (#1562) and hit
  regions (#1565) build on it: see the note.
  Hit regions (#1565, `src/ops/hitregion.rs`, `notes/1565-hit-regions.md`): `key
  hitregion` / `key eohitregion` copy the current path (device space) into
  `Gfx::hit_regions`, and `Interp::hit_regions_at(x, y)` (`host.rs`, with
  `hit_region_count` and `clear_hit_regions`) answers per region with `infill`'s
  geometry (`Gfx::path_inks`), topmost first, each name once. The table is page
  state, not gstate or VM: cleared by `erase()` (after its nulldevice/capture
  guard), by `consume_pending_erase` (so a `showpage`'s regions live as long as its
  lazy-erased picture), by a page-device change and unconditionally in
  `redraw_job`; `swap_canvas` leaves it (psanim's layers swap within a frame). A new
  route that starts a page must clear it too. The tag asks `check_alloc` for the
  copy, charges a step per 64 segments, and looks again before the push; the
  pending erase is consumed only after every check, so a refusal leaves pixels
  and regions alone. `pscat --hit X,Y` prints the answers after the run.
  Shown text (#1563, `notes/1563-shown-text.md`): `Interp::set_text_recording(true)` makes
  `ShowCtx::finish_glyph` (the one place every painted glyph of every font kind
  passes, `record_shown` in `font.rs`) append to `Gfx::shown_text`, an `Option` log
  that is `None` by default (the off cost is one test per glyph). One entry per show,
  font and orientation; the box is the glyph's advance by the face's ascent and
  descent in device pixels. Page state like the hit regions, cleared at the same
  four places and in `redraw_job` (a new route that starts a page clears both).
  `step` asks `check_alloc` (`shown_text_reserve`) before the glyph paints; the push
  after it adds its bytes to the show's work through a carry in the log, so a page
  of one-glyph shows is still charged. `pscat --text-json FILE` writes it.
  Follow-ups (#1652, `notes/1652-shown-text-followups.md`): the log keeps a
  `pages` ledger (a range of `entries` per emitted page, pushed by
  `showpage`/`copypage`; a clear drops only what no emitted page owns) for
  `Interp::shown_text_pages`; an entry has `ink` (the glyphs' tight outline
  bounds, noted in `fill_path_direct`/`paint_glyph`), `visible` (any glyph
  reaches the clip's tight box, measured once per clip in `prepare_shown`) and
  the angle is read from its frame; `Interp::shown_text_json` is the one JSON
  writer (CLI, C API, wasm). A new route that clears the page's text goes
  through `clear_shown_text`; a new route that emits a page calls
  `note_page_text`.
- `gstate .sameclip bool` (issue #488) is a third pscat extension, dot-named
  because it is non-standard (gs has no `.sameclip`): true when the clip in
  force is the very clip chain the gstate holds (both none, or the same
  `Rc<ClipNode>`; `GraphicsState::same_clip`). Identity, not geometry: a
  re-clip with an identical path is false. Library code probes it with
  `systemdict /.sameclip known` (drykit's `dkPsameok`) and keeps the
  standard behaviour without it (`notes/488-sameclip.md`).
- `values stride kappa .appendovals -` (issue #1587, `src/ops/ovals.rs`) is a
  fourth dot-named pscat extension: one ellipse per row of a flat number array
  appended to the current path (stride 4 `cx cy rx ry`, stride 6 `cx cy ux uy a
  b`). Its arithmetic is paintkit's `pjoval` and drykit's `dkoval` term for
  term, through `ops::arith`'s `num_add`/`num_sub`/`num_mul`/`num_neg` (the
  operators' own integer and real rules, so `0 neg` stays an integer and a
  -0.0 comes out where the procedure's would), and the points go through the
  same `Gfx::moveto_checked`/`curveto`/`closepath` the operators use. A unit
  test runs each procedure's body, read from the library source, against it
  bit for bit; **changing either procedure's arithmetic means changing the
  operator to match**, or the libraries' native path stops being identical to
  their fallback. Limits: the path's growth is asked of `check_alloc` before a
  single `reserve`, a step per ellipse polled every 1024, and a last look
  before every return; `path_mark`/`path_finish` take a failed call back whole.
- The noise operators (issue #734, `src/ops/noise.rs`: `noiseseed`,
  `gnoise2`/`gnoise3`, `vnoise2`/`vnoise3`, `gnoise2d`, `fbm2`/`fbm3`,
  `vfbm2`/`vfbm3`, `ridged2`/`ridged3`) are pscat extensions with a
  frozen algorithm: f64 add/sub/mul in a fixed order, `floor` and table
  lookups only, so every platform and WASM give the same bits.
  `lib/noiseref.ps` is the PostScript reference, and `tests/noise.rs`
  holds every operator bit-equal to it and pins a few exact values.
  **Changing any constant or operation order changes every seeded render
  that uses them.** The table lives in `Interp::noise_perm`, apart from
  `rand_state`. `Interp::set_seed_override` (`--sweep-seed`, #753) also builds
  it from the sweep seed (`noise_from_override`); a program's `noiseseed`
  clears that and wins; sampling it counts as the override firing. `x y perm .permnoise2` is artkit's `noise2` formula
  computed with PostScript's int/real promotion, so artkit's `noise2`
  (now `{ Perm .permnoise2 }` when the operator exists) stays
  bit-identical, type included (`notes/734-native-noise.md`).
  `gallery/basin_and_range.ps` (#755) is the visible example: a shaded-relief
  map from `fbm2`/`ridged2` through a `colorimage` procedure that reads
  `/BandBBox` in device space (so it also holds under the 2x still), and is
  the picture where a change to the noise constants shows up (`notes/755-basin-and-range-noise-example.md`).
- `error_report`'s `Line: N` (issue #17) is best-effort, not exact
  source attribution: no `Object` carries a source position, so it
  reports the line of the most recent token scanned from the top-level
  program or a `run` file (`Lexer::line`) — never an eexec stream, an
  executable string or a file object `exec`ed directly, which would
  misattribute to the wrong source — and stays sticky across procedure
  calls, so an error deep inside a previously defined procedure gets the
  call site's line, not the procedure's definition site. Since #1043 a
  `run` file's line names the file, `Line: 5 (inner.ps)`, plus `; Run
  chain: inner.ps:5 <- outer.ps:2 <- line 1` (the `run` frames open when
  the error left the machine, snapshotted by `step_n`, capped at 8 named
  frames); a main-program error's report is unchanged byte for byte, which
  dozens of exact-string tests pin. `pscat-mcp` turns the two into `file`
  and `run_chain` fields, and npm's `PostScriptError` into `file` and
  `runChain` (#1116, parsed the same way). Tagging procedure bodies with scan positions
  would mean a position per array element: not done
  (`notes/1048-identity-operators-run-error-location.md`).
- `languagelevel` (2), `product` `(pscat)`, `version` (`(2017)`, a string `cvr`
  parses; `(3010)` at Level 3) and `revision` (`major*10000 + minor*100 + patch`,
  pre-release dropped) are **values** in systemdict, as in Ghostscript, not
  operators (#1573, #1574); `serialnumber` 0 is an operator, as in Ghostscript
  (#1048, `src/ops/level2.rs`). pscat's own release is `revision`; the exact
  string is `pscat --version`. The Level 3 switch (#1280) is the one constant
  `LANGUAGE_LEVEL`, and `version` follows it (plus the two Level 2 assertions in `tests/level2.rs`);
  it waits on the `missing` rows of `tests/data/level3_features.txt` (below). As PLRM names they are not in the
  capabilities catalog, which lists only pscat extensions.
- `defineuserobject`, `execuserobject` and `undefineuserobject` (#1265,
  `src/ops/level2.rs`) keep objects in `userdict`'s `UserObjects` array,
  copying Ghostscript's `gs_dps2.ps`: indices to 65535, the array grows by its
  rule, and a growth is charged to the step, time and memory limits before it
  is made. `notes/1265-user-objects.md` lists the deliberate differences.
- **Level 3 coverage test** (#1280, `tests/plrm_operators.rs`): every operator in the
  PLRM third edition's "Operator Details" (`tests/data/plrm_operators.txt`,
  derived by `scripts/plrm_operator_index.py`) must be in `systemdict` or listed in
  `tests/data/plrm_operator_gaps.txt` (`missing`, each with its issue, or `omitted`, each
  with a reason). Define an operator on that list and the test fails until you delete its
  line; a new gap fails it until it is listed. No `missing` operator is left (2026-12-04).
  `languagelevel` stays 2 (`notes/1280-plrm-operator-coverage-test.md`).
- **Level 3 feature table** (#1280, `tests/level3_features.rs`, `tests/data/level3_features.txt`):
  PLRM Appendix A.1's Level 3 features that are not operator names (filters, colour space
  families, image forms, resource categories and their instances), each a PostScript probe that
  must run (`present`) or must still stop with a named error (`missing`, with its issue, or
  `omitted`, with a reason). A feature that starts working fails the test until its row moves to
  `present`; `languagelevel` 3 fails it while a `missing` row is left. Close the last `missing`
  row, then flip `LANGUAGE_LEVEL` and say so in the release notes
  (`notes/1280-level3-coverage.md` has the table, the flip experiment and the gs comparison).
- **Corpus sweep** (#1280, `tests/corpus.rs`, `tests/data/corpus_sweep.tsv`,
  `scripts/corpus_sweep.sh`): real-world EPS and PS files from other projects, each pinned by
  sha256 and a commit URL and tagged with its licence, rendered by the pscat CLI and by gs
  and block-compared. A file whose licence lets us check it in is in `tests/corpus_sweep/`
  (recorded in `licenses/assets.json`); the rest are fetched into the gitignored
  `tests/corpus/sweep/`. Each file has the class it should land in (`pass`, `differs`,
  `error`, `timeout`, `noref`), and the test fails when one moves: close a gap and the file
  moves to `pass`, so edit its row. A `pass` is the mean block difference and the sparse check
  (#1615: missing or extra marks, which a mean over mostly white cells cannot see; see
  `notes/1615-corpus-sparse-check.md`). `scripts/corpus_sweep.sh` prints the pass rate;
  `notes/1280-corpus-sweep.md` records it, the cause behind each failure and the gaps still
  open. Add a file by adding its row (pinned URL, sha256, licence) and, if vendored, its
  `assets.json` entry and licence text.

- `execform` (#1271, `src/ops/graphics.rs`, `Frame::Form` in `src/interp.rs`)
  paints a `FormType 1` form as Ghostscript's `.execform1` does: `gsave`,
  `/Matrix`, `/BBox` clip, `/PaintProc` with the form twice on the stack, then
  gs's clean-up and the `grestore`. A failure or `stop` puts the operands (the
  top 256) back and does one `grestore`, so a PaintProc's unmatched `gsave`
  stays, as in gs; everything `execform` allocates is asked of the limits in
  one preflight first; 64 forms open at most. `defineresource` of a
  `Form` is `typecheck` for a non-dictionary (now the `Category` category's
  `InstanceType` check, below). `notes/1271-execform.md` lists
  the deliberate differences.

- `resourcestatus` of a Font (#1214) uses `font::locate`, the lookup
  `findfont` is built on (`font::resolve` = `locate` plus the missing-pack
  stand-in), so the two cannot disagree: not defined but loadable is
  `2 -1 true`, in `FontDirectory` is `0 -1 true`, a name nothing provides,
  or a pack face whose pack is missing, is `false`. Size is -1 in every
  category now, as gs.

- **Resource categories** (#1602, #1218, `src/ops/level2.rs`,
  `notes/1602-category-resource-category.md`). `Category` is a category whose
  instances are the categories' implementation dictionaries (`/Category`,
  `/InstanceType`, and the five PLRM procedures as thin operators), 22 of gs's
  36 (the list and why is `BUILTIN_CATEGORIES`; `CMap` since #1655, `CIDFont` since #1656). A program defines more with
  the Adobe idiom (`/Generic /Category findresource dup length dict copy
  /X exch /Category defineresource`). `defineresource` enforces the category's
  `InstanceType` (`typecheck`). The built-in instances (the listed categories,
  `StandardEncoding`, `ISOLatin1Encoding`) are a second layer
  `undefineresource` cannot remove. `resourceforall` is `filenameforall`'s
  pattern (snapshot the keys, `forall` over `{ scratch copy proc exec }`); `Font`
  lists `FontDirectory` and `font::catalog_entries()`. Instances live in a local
  table (journaled) and a global one (after `true setglobal`: `restore` keeps
  it), as gs's `.LocalInstances` and `.Instances`.
  `lookup_instance` (`findresource`, `resourcestatus`, `findencoding`, `findcolorrendering`) reads the
  local table only in local VM mode, as gs's `.GetInstance` does (#1636); `check_instance_type` reads both.
  A category nobody listed is still accepted by every operator (gs: `undefined`)
  and an overridden procedure in a copy is not called back: both are in the
  note's deviations table.

## Working conventions that matter (beyond AGENTS.md)

- **The dispatcher's loop is four scripts and a template** (#1527, `notes/1527-dispatcher-scripts.md`,
  `docs/dev/DISPATCH.md` "Dispatcher scripts"): `scripts/pr_review_prep.sh` (review worktree, tier,
  owner paths, head binary), `scripts/codex_review_prompt.py` (the Codex prompt; wording avoids the
  words OpenAI's content filter refuses, and the script exits 2 rather than print one),
  `scripts/post_round.py` (the round comment on the PR and the issue), `scripts/pr_merge.sh` (merge
  into `main`, `release-X.Y` or `feature/<name>` with checks, never `--admin`, exact-path cleanup), and `docs/dev/dispatch-prompt-template.md`.
  The first-pass limits checklist lives in three places, `DISPATCH.md` canonical; the test
  `scripts/test_codex_review_prompt.py` fails when they differ. A follow-up is filed as an issue only
  for a crash or panic, wrong output on realistic input, or a repeatable slowdown above 2x; the rest
  goes to the feature's `DEVIATIONS` table or notes.

- **Three source lints run in CI** (#1526, `docs/dev/lint-checks.md`, job `source-lints`):
  `scripts/check_alloc_sites.py` (a program-sized allocation in `src/ops/**` or `src/gfx.rs` has a
  `check_alloc`-family call above it or an `// alloc-checked: <why>` note, else it must be in
  `scripts/alloc_sites_baseline.txt`; adding to the baseline needs a reason in the PR body),
  `scripts/check_test_vacuity.py` (a test that reads `steps_used()` sets a limit, one that reads
  `live_bytes()` has a `#[global_allocator]`; exempt with `// vacuity-ok: <why>`) and
  `scripts/check_notes_numbers.py` ("N cases" in a changed note paragraph equals the rows of the
  `tests/data/*_cases.txt` it names). A new test of a limit therefore sets one, and a note that quotes
  a count gets it right the first time.

- **The CLI's stdout is the program's alone** (#1058, #1059). Reports
  (`pscat: wrote FILE`, notices, lint, errors) go to stderr, and `main.rs`
  shadows `println!`/`print!` so a closed stdout reader sets a flag instead of
  panicking; `main` then exits 141. A new CLI line that is not program output
  is `eprintln!`. The flag, not an early exit, so the page and any open
  `--allow-write` files are still written (`notes/1058-cli-stream-hygiene.md`).
  `pscat fonts` (library crate, `src/fontpacks/cli.rs`) has its own local
  shadow with the same exit 141, and a sweep frame that met the closed pipe
  is not reported or marked failed (#1117,
  `notes/1117-fonts-and-sweep-closed-stdout.md`).

- **Resolver candidates must be regular files** (#1177, `src/paths.rs`). A
  relative name's search-order candidate is opened once by `Probe::open`
  (`O_NONBLOCK`, the handle checked with `is_file()` and, for `lib/` names,
  against 64 MiB) and the reader reads that handle; a FIFO, device, socket or
  directory is "not here". `paths::open` also caps (`size_cap`: 64 MiB for
  `lib/`, 512 MiB otherwise). Absolute names are read as written, and the
  read-root admission comes before `Probe::open`. `font.rs` reads font files
  itself, not through `paths::open`. `tests/resource_candidates.rs` is a
  single-test binary because `PSCAT_HOME` is read once per process
  (`notes/1177-resource-candidates.md`).

- **Test scratch paths: `common::scratch_dir(tag)` only** (#487). A fixed
  temp name makes two parallel `cargo test` runs clobber each other;
  `tests/scratch_paths.rs` enforces it.
  Cleanup (#1481, unix): the process removes `pscat-test-<pid>` at exit
  (`atexit`), the first call sweeps stale ones of dead pids (an hour old, 200
  per process, `PSCAT_KEEP_TEST_TMP=1` keeps yours). Windows leaves its
  directories (no `libc` there). `notes/1481-test-scratch-cleanup.md`.

- **`pscat::syntax::check_syntax` is the supported way to ask "does this
  scan?"** (#1096, `src/syntax.rs`): token count or the first syntax error
  with byte offset and line, braces balanced, nothing executed. pscat-mcp's
  `validate_postscript` can move onto it from the `#[doc(hidden)]` `lexer`
  module, which stays public for now. A scanner change that alters what
  counts as a token or where an error starts shows up in `tests/syntax.rs`,
  which pins the old pscat-mcp loop against it.

- **`SECURITY.md` states what untrusted PostScript and `pscat-mcp` can do
  today, and was checked against the code** (#603). A change that adds or
  removes a file, process, network or MCP capability, or a resource limit,
  must update it in the same PR; #568 added the MCP bounds and #604 the
  interpreter limits (below), #740 and #763 the write and read roots (#772
  brought the file current for 0.7.0). `docs/STABILITY.md` says which surfaces need a deprecation
  period. `.github/CODEOWNERS` paths get the cross-family review and notify the owner, but agents merge them
  (`SDLC.md`, "Who merges"; #1547).

- **Visible changes merge without the owner mid-cycle** (#674). A PR that
  changes how something renders is checked by an independent perceptual
  reviewer agent against the issue's perceptual acceptance check and
  `docs/dev/TASTE.md`, merged by the agent on a pass, and logged in
  `docs/dev/review-log/pending/` for the owner's read before the release
  (`SDLC.md`, "Who merges"). Agents propose follow-ups instead of filing
  them; running many issues at once is `docs/dev/DISPATCH.md`.

- **Tool-choice claims live in one guide** (#994).
  `docs/guides/when-to-use-pscat.md` says when to use pscat, an image model or
  an LLM's own SVG/matplotlib; `site/when-to-use.html` repeats its decision
  table (keep the rows identical), and README, AGENTS.md, CLAUDE.md and the
  plugin skills only point to it. Every pscat claim in it traces to a shipped
  feature (`notes/994-when-to-use-pscat.md`); update it when a capability it
  names changes. Its "Combining them" section links the hybrid guide.

- **The hybrid guide states checked facts, pinned by a test** (#995).
  `docs/guides/pscat-with-image-models.md` (site: `site/hybrid.html`) compares
  an image model alone, pscat alone and the two together on two examples in
  `examples/hybrid/`. `tests/hybrid.rs` decodes every pscat QR code (PNG and
  PDF), checks the painted copy string by string, and pins that the image
  model's own QR codes do not decode. The image-model JPEGs are frozen
  assets with their prompts in `examples/hybrid/README.md`: do not regenerate
  them to change a poster; edit the pscat layer. If one is ever replaced,
  re-check the facts on the comparison sheets (`compare_*.ps`) and the guide.
  The layouts were redesigned in #998 (`notes/998-hybrid-showcase-layouts.md`)
  and use catalog faces (`extras` pack); their tracked labels are `ashow`,
  which the copy test captures alongside `show`.
  #999 added a repeat-run test (results stated by date in the guide; the
  repeat images are not committed, their prompts are in the examples README)
  and a third example, `ferry_timetable.ps`, whose times are computed.

- **The reversed hybrid pins its layout fidelity** (#1001).
  `examples/hybrid/alpine_trail.ps` draws a layout reference
  (`/Stage /Reference`), an image model made it a photograph, and the program
  lays its exact layer on at the reference's coordinates. `alpine_trail_ref.png`
  is the reference exactly as sent; `tests/hybrid_reverse.rs` checks the
  program still draws it and pins the measured drift of both photographs.
  Moving a shape in the block-in means a new photograph: the exact layer's
  coordinates and the photograph must come from the same reference. The one
  deliberate exception (#1029) is the route above the hut: `RouteHigh` is
  read off the photographs, not the layout's `TrailHigh`, because the model
  moved the trail's turns a few pixels. `/Season /Autumn` also changes the
  hut row, since the hut is shut in October.

- **gs is the oracle.** Every semantics question in Stages 5–7 was
  settled by running the snippet in gs first and pinning the answer in
  a test comment. Keep doing that; it caught real design errors twice
  (glyph caching by encoded name; the token-delimiter rule).
- The `.notdef`/substitution philosophy: found files should *render*,
  not error, wherever the PLRM allows latitude — but record every
  such choice in the module docs and docs/archive/NOTES.md.
- Commit per coherent chunk with stage-prefixed messages; update
  the matching `docs/guides/` page and your notes fragment in the same or a closing commit.
- **Notes go in `notes/<issue>-<slug>.md`, one file per issue, not in
  `docs/archive/NOTES.md`** (#273): concurrent PRs each prepending to `docs/archive/NOTES.md`
  conflicted constantly. `docs/archive/NOTES.md` is frozen history up to 2026-10-13;
  `notes/README.md` has the format and how to list fragments newest first.

## Next work, in recommended order

1. **More gallery pieces** — the slot stays open by design. A new piece
   adds an entry to `gallery/manifest.json` (#251: the one list behind
   the site gallery, the README highlights and `show.sh`; never edit
   `gallery.html`) and runs `python3 scripts/gallery.py sync`.
   The entry's source gets its "View source" window on the site for free
   (#461: staged to `_site/source/`, shown by `site/source-viewer.js`).
   `gallery/README.md` is the brief, and Hundred Lines
   (`gallery/hundred_lines.ps`) shows the /HandScript font reused.
   The Stage 15 faces (`lib/fonts/`) and the Stage 20 style packs
   (`lib/styles/` — steampunk, psychedelic, scifi, toon, with
   specimen posters in `examples/style_*.ps`) are ready-made
   material — a neon nocturne, a star-chart page, a carved
   inscription, an orrery of brass.
2. Leftovers when they itch: the remaining fib/fern machine-loop gap
   vs gs (Stage 11 findings in docs/archive/NOTES.md — the untaken levers are
   representation changes), consulting a user-installed errordict
   handler, error-time operand
   restoration, DSC-comment tolerance and more corpus files,
   encode filters with a procedure target (#1703). (`rectfill`/`rectstroke`/`rectclip` landed 2026-07-18,
   found missing by `--interactive`'s first session.)
3. Worth knowing before touching export: SVG (`src/svg.rs`) and PDF
   (`src/pdf.rs`) both mirror the paint pipeline at the same seams
   in `Gfx` (fill, stroke, glyph fill, erase, prepare_paint,
   end_page, plus the image hook in `image.rs`). A third export
   target should promote those seams into a neutral display list
   first — the design note in `src/pdf.rs` says why that wasn't
   done at two. Glyphs have a second seam since #1119:
   `Gfx::paint_glyph` takes the glyph as text (`src/textrun.rs`,
   renderer-neutral) when `--svg-text` is on or PDF text is (the
   default since #1026; `--text-as-paths` turns it off), and each
   recorder decides on its own whether it takes the glyph as text
   (`textrun::svg_eligible`, `pdf_eligible`). SVG writes `<text>` runs
   for the standard faces (`notes/1119-svg-text.md`); PDF writes `TJ`
   runs in Type 0 fonts whose CID-keyed CFF subset `src/pdf_font.rs`
   rebuilds from the outlines pscat paints (variable faces at their
   pinned instance), for any face whose `fsType` allows it
   (`notes/1193-pdf-text.md`; Symbol and Dingbats glyph names get their
   text character from tables in `encodings.rs` that only PDF text reads,
   `notes/1026-pdf-text-symbol-dingbats.md`; text is the default since
   #1026, `notes/1026-pdf-text-default.md`: wasm flag value 16 (bit 4) /
   npm `pdfText: false` is the outline opt-out, value 8 (bit 3) a no-op, and
   `tests/wasm.rs` holds the
   CLI-vs-wasm byte check). The PDF's open text run is written at the
   top of `enter_clip`, so a new PDF hook that goes through `enter_clip`
   keeps paint order for free; one that writes `content` directly must
   call `flush_text` first. Fonts are numbered after the named objects.
   An exporter table keyed by clip-node identity must hold the `Rc`
   (SVG's `clip_ids` stores it, PDF's `open_clip` is one), never a bare
   `Rc::as_ptr` address: a freed node's address is recycled and aliases a
   different clip (#258/#261).
   PDF shares one `q <clip>` group across consecutive elements with
   the same clip `Rc` (#219), so a new PDF hook must go through
   `enter_clip` and keep its own inner `q ... Q`. Page content streams
   are Flate-compressed (#244), so tests reading PDF operators use
   `tests/common/mod.rs::pdf_text`.
   `pdfmark` (#1032, `src/ops/pdfmark.rs`) converts its operands into
   `pdf::PdfValue` trees that the recorder keeps until `finish`. Named
   objects are numbered after the shadings and before `/Info`, and the
   Catalog gets `/Names /EmbeddedFiles` only when something was embedded,
   so a document without pdfmark is byte-identical to before. PostScript
   dict keys are written sorted, because a dict's own order follows
   interned name ids, which the CLI and the wasm build may number
   differently. `tests/pdf_pdfmark.rs` holds the CLI-vs-wasm byte check.
   It skips without the wasm target or node. The `npm` workflow, the only
   CI job that has both, runs only `--test wasm`, so CI does not run this
   check yet; run it locally after touching `src/pdf.rs`.
   `PdfRecorder::finish` writes through `write_document` (#1107): objects
   go to a sink in file order as they are built, offsets come from the
   writer's own count, page content is deflated from the recorder's own
   `String` (`snapshot_tail` gives the open page's suffix, so nothing is
   cloned), and every `PdfValue` is written straight into the sink (a NUL
   byte is four bytes of file). Keep it that way: a new object is written
   in place, never built as a `Vec<Vec<u8>>` first. Under `--max-memory`
   `Out`/`BudgetedVec` ask the cap (plus `pdf::WRITE_MARGIN`, 16 MiB, so a
   run that a limit stopped can still write its page) before a buffer grows
   (`LimitProbe::check_alloc`) and the CLI writes `--pdf` through `Interp::write_pdf`, so a
   refused write is `PdfWriteError::Memory` (stderr
   `%%[ Error: limitexceeded (memory); OffendingCommand: --pdf ]%%`, which
   the MCP server reads as `limit_exceeded`, no file left).
   `pdf_document()` is unlimited by signature; new callers that run under
   limits use `pdf_document_limited`/`write_pdf`. Byte identity of PDF
   output is checked by a `cmp` loop over `examples/` and `gallery/` with
   the base and head binaries; `scripts/identity_check.sh` compares PNG only.
4. Dry media (epic #232): **read `docs/dev/design/DRYMEDIA.md` and
   `docs/dev/design/drymedia/REFERENCES.md` before starting #234–#242.** The design
   (#233) is approved, with every recommended answer to its Q1–Q9.
   drykit reads paintkit's `@internal` `pj-` surface (`pjheight`,
   `pjhash`, `pjCTM`, `pjP`, `pjW`, `pjM`, `pjR`, `pjmemo`) without editing
   paintkit.ps. A change to those names breaks drykit: the
   `drykit-paintkit-contract` self-test in `lib/drykit.ps` pins them (#270
   moves them to `lib/toothkit.ps`). #234 built `lib/drykit.ps`:
   `dksurface`, `dkstroke`, `dkbatch` and `dkclip` (#312) are public, and `dkcatch` and
   `dkrand` are internal. The medium files (#235 chalk, #239 crayon, #241
   charcoal) are presets over `dkstroke`. Measured cost is in
   `notes/234-drykit-core.md` and DRYMEDIA.md 6.1. A full board plus ghost
   text is 25.2s in pscat against a 30s budget, after #307's `bind`
   (`notes/283-drykit-perf-remeasure.md`). #324 made `dkbudget` a soft limit:
   a chunk whose catch overflows is split and drawn again, and only a stroke
   with a single stop too wide for any catch raises, at record time, before
   anything is drawn (`notes/324-drykit-headroom.md`). `dkbatch` keeps each
   stroke's CTM, so hatch layers can be drawn rotated inside it. It allows
   one pigment per batch (an `/After` stroke may differ, #393).
   #241 shipped `lib/drycharcoal.ps` (`dhstroke`, `dhhatch`, `dhsmudge`,
   `dhlift`, `dhsketch`; `notes/241-drycharcoal.md`). `dhhatch` lays lines
   through hatchkit's `/Mark` hook and inks every layer in one `dkbatch`
   inside its own region clip. Inside a caller's batch it joins that batch
   through drykit's `dkclip` (#312, `notes/312-dkbatch-per-record-clip.md`):
   a `dkstroke` made inside `{ ... } dkclip` keeps that region when its
   batch renders later. Since #444 a plain `clip`/`eoclip`/`rectclip`
   inside a batch is kept too: `dkbatch` shadows the clip operators and
   `gsave`/`grestore` in userdict while its procedure runs, and the first
   `dkstroke` after a clip change takes one Level 2 `gstate` (#394), shared
   by the strokes after it, so they still group
   (`notes/444-plain-clip-in-a-batch.md`). Gotcha: a procedure bound before
   the batch calls the operators directly, so neither its clips nor its
   restores are seen; a callback that clips and strokes inside a bound
   `gsave exec grestore` wrapper leaves later strokes under that clip
   under Ghostscript (#459, a documented limit: standard PostScript
   cannot see that restore. Use `dkclip` in the callback, wrap the call in
   a `gsave ... grestore` the batch sees, or bind the wrapper inside the
   batch; `notes/459-bound-wrapper-grestore.md`). pscat is exact there:
   `dkstroke` asks the pscat-only `gstate .sameclip bool` whether its
   capture's clip is still in force and recaptures if not; drykit probes
   it at load (`dkPsameok`), so gs keeps the limit (#488,
   `notes/488-sameclip.md`).
   Where the interpreter has `cliprestore` (gs, and pscat since #494)
   `dkbatch` shadows it too and marks the batch dirty (#454,
   `notes/454-cliprestore-in-a-batch.md`).
   #393: `dkstroke /After true` in a batch is drawn on its own after the
   batch renders, in call order, in its own colour; `dhsmudge` and `dhlift`
   use it, so they run inside a batch, over everything the batch lays
   (`notes/393-smudge-lift-in-a-batch.md`).
   Hatching costs about 0.07 ms per square point per layer in pscat. In gs,
   drykit work after an artkit `scatter` (fallout) runs about 2x slower (#311).
   #313: `/drawing` paper's `/Mottle` is 1.5, so charcoal hatching breaks up in
   specks, not patches, at the default `/Relief 0.65` (`notes/313-drawing-mottle.md`).
   Slice G1 (#236) shipped `lib/strokeglyphs.ps`: skeleton glyphs as paths
   (`sgpath`, `sgwidth`, `sggrow`, `sgmetrics`). In its glyph data a point
   written twice is a sharp corner, and the midpoint rule never passes
   through interior points, so check new glyphs on a `/Jitter 0` render.
   `notes/236-strokeglyphs.md` lists where it departs from the design.
   Since #350 `sgpath` and `sgwidth` are strict by default: a character or
   glyph name with no glyph raises `sg-missing-glyph:<char>` before any
   ink, instead of advancing blank (the superscript two in #238's
   `(i² = -1)` used to vanish silently). `/Strict false` opts out.
   #339 filled the commonest gaps (relations, ∘ ∗ ⋆, ⟨ ⟩ ‖, ℏ ℓ, ι υ Υ,
   ∬ ∭ ∮, superscript digits derived from the digit skeletons):
   `notes/339-board-math-glyphs.md`.
   #366 added subscript digits and letters (the same derivation, lowered
   80 units) and the variant Greek letters, and mapped mathkit's `\varphi`
   and friends to them: `notes/366-subscripts-variant-greek.md`.
   #1051 added the accented Latin letters (Latin-1, Latin Extended-A, ș ț),
   each composed at load from the base glyph plus accent strokes
   (`sgaccents`, `sgcomposed` generated from Unicode decompositions), and
   reads a string that is not valid UTF-8 as Latin-1, so `(caf\351)` is
   `café`. `sgmetrics` (and so mathkit) stays UTF-8 only, since mathkit
   slices bytes by lead byte: `notes/1051-strokeglyphs-accented-latin.md`.
   #237 shipped `lib/mathkit.ps` (`mk-`): TeX-subset math laid out with
   TeX's box model as those skeletons (`mkpath`, `mkmetrics`, `mkalign`,
   and the annotations `mkframe`, `mkunderline`, `mkarrow`), with
   board-hand irregularity under `/Irregular`. TeX backslashes are doubled
   in PostScript strings; a single one is refused by name, never drawn
   as letters. Its layout recursion keeps locals in one small dict per
   call, so its public procedures unwind the dict stack on error
   (`mkentry`). `notes/237-mathkit.md` has the design calls.
   #340 added `\overbrace`/`\underbrace` (strokeglyphs' grown left brace,
   drawn under a CTM turned a quarter, no new grower), `\overset`
   `\underset` `\stackrel` `\substack`, the style switches, `\not`,
   `\bmod` `\pmod`, and TeX align's columns in `mkalign` (several `&` a
   line, `/ColumnGap`): `notes/340-mathkit-structures.md`.
   #439 added `\mod` `\pod`, `\nolimits` on a brace, mkalign's
   `/ColumnWander` (off by default, so older layouts are unchanged) and
   `/ColumnGap 0` as `alignat`, and the `mkbrace` annotation (the same
   turned brace between two points): `notes/439-mathkit-columns-braces.md`.
   #1743 added `mkatoms` (for psanim's equation morphs): `mkpath`'s layout
   returned as one record per TeX atom and part (`/Kind /Path /Box /Ink`, a
   flat depth-first list with `/Parent`), every mark in exactly one record.
   The layout tags parts only while `mkTag` is set, so `mkpath` builds what it
   always did: `notes/1743-mathkit-atoms.md`.
   Chalk (#235) shipped `lib/drychalk.ps`. `dcchalk` is the chalk preset
   over `dkstroke`. `dcboard` dresses a slate or green board: haze,
   `/Ghost` writing, swipes, wipes, ledge dust and a tray. It was tuned
   against the reference photos (`notes/235-drychalk.md` has the numbers,
   `docs/dev/design/drymedia/chalk_compare_235.jpg` the side-by-side).
   Ghostscript gotcha: **don't leave scratch names in userdict.** With
   artkit, paintkit and drykit loaded, userdict is about 80% full, and gs's
   open-hash lookups slow every operator once it fills further. drychalk's
   public procedures run inside a private dict (`dcscratch begin ... end`)
   (#307). drykit's `/Fallout` is slow in gs (#308), so drychalk draws its
   own dust.
   #238 is the chalk gallery piece, `gallery/chalkboard_lecture.ps`: Euler's
   formula on three `dcboard` panels. Draw each panel's chalk right after
   its own `dcboard`, because `dcchalk` takes the last board as its
   surface. A `/Ghost` proc that passes a procedure must `load` it. Never
   `def` an operator's name (`loop`, `lt`) in a piece: handscript and
   strokeglyphs aren't bound and will pick it up
   (`notes/238-chalkboard-lecture.md`). #532 gave it a final pass with
   mathkit's structures (underbraces, a starred `\overset`, `\pmod`,
   wandering columns, `mkbrace`): to place an `mkbrace` inside an `mkalign`
   line, measure the prefix with `mkmetrics` under that line's own seed
   (`/Seed` + 101 i) and add it to the record's `/Origin`
   (`notes/532-chalkboard-final-pass.md`).
   #555 is the front door: `pscat chalk 'LaTeX' -o board.png` (single
   backslashes, `\\` rows, a JSON config). The driver generator is
   `pscat::chalk` (`src/chalk.rs`, pure Rust, wasm-safe); the CLI
   (`src/subcmd/chalk.rs`) only writes what `chalk::render` returns, so the
   MCP tool (`chalkboard_math`, #688, shipped) and a web demo call the
   library, not re-derive the driver. It measures with `mkalign` (ink thrown away) before loading
   drychalk, so a TeX error costs no board, and maps mathkit's
   `mk-<kind>:<token>` to `ChalkError::Latex`. `tests/chalk.rs` pins five
   boards by pixel hash: any mathkit/strokeglyphs/drychalk/drykit change
   that moves a pixel moves them (re-pin after looking)
   (`notes/555-chalk-latex-cli.md`). #700: `chalk::lines` removes every math
   delimiter pair (several side by side, nested), and a stray, unclosed or
   mismatched one, or words outside the pairs, is a one-line `ChalkError::Latex`
   (`notes/700-chalk-separate-inline-pairs.md`). #699: a `gather` wrapper
   (`gather`, `gather*`, `gathered`; the innermost stripped row environment
   decides) centres each row, via mathkit's `mkalign /LineAlign /center`
   (default `/relation`, so `align` and every other caller is unchanged); one
   row, or any other wrapper, never gets the option
   (`notes/699-chalk-gather-centred.md`).
   #936: a `[...]` after a top-level `\\` is TeX's row spacing (dropped)
   only when `chalk::is_tex_length` reads it as a length (`2pt`, `-1.5em`,
   `0.5\baselineskip`); otherwise it is the next row's content, so a
   commutator `\\ [x,y] = 0` survives (`notes/936-chalk-row-bracket.md`).
   #950: the same rule for the `\\` left inside `pmatrix`/`cases`/`\substack`
   (`chalk::drop_row_break_options`, Rust side, before mathkit sees the
   row): the spacing and `*` go, consumed, not honoured. A direct `mkpath`
   caller still gets `[2pt]` as ink (`notes/950-chalk-matrix-row-spacing.md`).
   #934/#935: logic, set and geometry symbols (∧ ∨ ⊢ ⊬ ⊨ ⊤ ↔ ∄ ⊕ ⊗ † ‡ ∅ ∠
   △ ≅ ℜ ℑ) and `\mathbf`/`\mathbb`/`\mathcal`: strokeglyphs' `/x.bf` (each
   stroke re-traced, derived at load), `/R.bb` (a doubled stem from
   `sgbbextra`) and authored `/L.cal`; mathkit's alphabet is `mkFont`, reset
   per formula by `mkparsetop`. `pscat chalk --help` prints the subset
   (`SUBSET`, checked against `mkcmds` by tests/chalk.rs)
   (`notes/934-chalk-logic-symbols-math-alphabets.md`).
   #713: on the no-board overlay (touch 0.34, so grain shows) the radical's
   long bar and small strokes broke into gaps; drychalk's `/Firm` (default 0:
   byte-identical, `identity_check.sh --loader lib/drychalk.ps`) holds the
   taper and lift to the last ten widths, fades the tired middle on long
   strokes and presses short ones harder. `chalk::driver` passes `/Firm 1`
   only with no board, so the board pins never move; the overlay has its own
   (`notes/713-chalk-firm-overlay.md`).
   #1080: one run reports every unsupported character or command, each with
   its line and column. The driver's check pass (`ckcheck`) calls mathkit's
   `mkproblems` (a parse-only entry that steps over lexical errors while a
   flag is set, so `mkpath` and the rest stay fail-fast) and prints one
   `CKPROBLEM` line per problem; `Driver::explain(printed, err)` turns them,
   with an origin map threaded through `chalk::layout` (comments, wrappers,
   delimiters, row breaks), into `ChalkError::Problems`, which the CLI prints
   and `chalkboard_math` returns as `problems`. `code` and `token` stay the
   first problem's, and the failing run still ends in the first problem's
   `mk-` error, so a caller that only reads `chalk::explain` is unchanged.
   #1157: the supported facade has the same list: `chalkboard::Driver::explain(printed, err)`
   and `ChalkError::problems() -> &[chalkboard::Problem]` (empty for config/render/position-less errors).
   The hidden `ChalkError::Problems` stays for pscat-mcp until 0.7.0.
   #1252: `chalkboard::user_output(printed) -> Cow<[u8]>` is the one place that drops the
   `CKPROBLEM` lines (same prefix test as the parser) from program output shown to a user;
   `pscat chalk` and `chalkboard_math` capture stdout and never return it, so they need no call.
   #1111: `chalk.hand` (0..1, default 0) is drychalk's `/Hand`: `pscat chalk --hand` /
   `--hand-amount A`, `chalkboard_math`'s `hand`, and the `chalk` JSON group (so the
   supported `chalkboard::BoardConfig` takes it too). The driver adds ` /Hand A` to
   `ckink` only above 0, so every existing board is byte for byte unchanged. It is
   not the top-level `hand` key (the lettering face, reserved). The hidden
   `chalk::Config` gained a public `hand` field: a downstream struct literal needs
   `..Default::default()` (`notes/1111-chalk-hand.md`).
   #718: an unescaped `$` anywhere is a delimiter (a lone one is "Missing $
   inserted"), prose between pairs says to use `\text{}`, `\bigl\(` is a
   fence. #1087: `\varphi` is a closed loop on a vertical stem
   (`notes/1080-718-1087-chalk-input-checks.md`).
   #1409: dcchalk's `/From`/`/To` (0..1) draw part of each stroke by arc length
   (after /Hand and /Corners). The stroke's variation, profile (`dcT*`, `dcL`, `dcdot`)
   is computed on the WHOLE polyline. drychalk never cuts a polyline itself: a tip
   stroke (#1419) and each `/Tilt` lane (#1420, after its ragged-end `dctrim`) go to
   drykit whole with `/From`/`/To`, and drykit cuts them (see below), so a lane's on-off
   dropout chain is the whole lane's. Dust
   draws every speck's random numbers in order and fills only those whose arc position
   is in `[From, To)` (To 1 closed), so pieces partition the dust. Gotchas:
   dots/zero-length strokes belong to the piece holding t = 0.5; the default
   path (From 0, To 1) is untouched code (`dcPart` false), byte-identical. #1418 gave
   `dkstroke`/`dycrayon`/`dhstroke` the same keys, cut in drykit after the whole subpath
   is resolved (`dkFrun`). #1419 made a growing part exact: the one-frame shimmer was NOT a
   chunk boundary but `dkZink`'s two ink branches (a round-capped `stroke` for a
   constant-width run, a filled disc-and-quad union otherwise) anti-aliasing differently,
   so a cut run flipped branch when it first reached a change of width; and `dkZthin`'s
   step came from the cut run's length. Now a part's stops are `[x y hw ref]`, `ref`
   = `[flags hwmax canvaslength n]` of the WHOLE run (flags: 2 width varies, 1 cut at its
   start), and the ink branch, the thinning step and `dkZgroup`'s chunk reach use it; a run
   cut at its start is clipped flat (`dkZbehind`), so incremental pieces do not paint their
   faint level and halo back over the last piece. Gotchas: anything that destructures a
   stop must take 4 slots (`0 3 getinterval`); a run split into chunks still thins and
   inks each chunk by its own stops when drawn whole, so a stroke long enough to chunk
   (thousands of points) may change once at `/To 1`; incremental pieces under a device
   pixel long lose ~10% weight to AA at every cut (no fix in PostScript), so prefer
   `/From 0 /To t` (`notes/1419-drykit-stable-growing-parts.md`). #1420: `/Tilt` chalk
   pieces used to restart each lane's dropout chain (a seam up to ~110 levels); now
   drykit walks the whole lane, so halves/thirds differ by under ~60 on a few pixels and a
   growing `/Tilt` stroke keeps every drawn pixel (`notes/1420-drychalk-tilt-whole-lanes.md`).
   #1420 part 2: lanes are cut by the stroke's position, not by each lane's trimmed length
   (`dcpmcum`/`dcpmseg`/`dcpmat`: a cut at `f` is the lane's point across the path from `f * dcL`), so
   one line cuts every lane and a growing tip is square across the mark; pixels over 32 from
   the whole at halves/thirds fell about 8x on long strokes (about 2x on 10 to 40pt ones), a
   dab shorter than its own width loses a little weight
   (`notes/1420-drychalk-tilt-lanes-by-position.md`).
   #1444: at a touch-band change within one reach of a `/From` cut the new band's run
   keeps its round start (and the old one its round end), so `dkFrun` (`dkFover`) puts
   the old run's tail before it as an overlap run (flag 16, clipped by `dkZover` to the
   shared stop's reach on the far side of the cut, drawn at every level but the
   faintest; a level is one colour for the whole record, so the brightest level wins): the pieces layer their levels there as
   the whole stroke does (ring of up to 82 levels gone; `notes/1444-drykit-band-change-cut.md`).
   Gotcha: `dkrender` leaves an overlap out of the passes it lacks by `dkZp`/`dkZmax`, so
   nothing it calls before that filter may reuse those names.
   #1483: the overlap's flags end with `j`, the tail's first stop's index in its whole run,
   and `dkZthin` keeps the whole run's own catch stops (multiples of its step) inside the
   tail, so the tail's catch is the whole stroke's (it was thinned from the tail's start: up
   to 46 levels on a pixel on a curve). The "within one reach" test stays a straight
   line: on a tight curl an along-the-path test joined the pieces worse (30-33 against
   42-44 pixels over 32 (`notes/1483-drykit-overlap-nitpicks.md`).
   #1500: an ordinary `/From a` part had the same thinning phase (a curved constant-touch
   stroke in two pieces differed by 77 levels on ~200 pixels along the whole part). A cut
   part's first stop's flags are now `[flags hwmax canvaslength n i]`, `i` the whole run's
   stop at or before the cut, and `dkZthin` aligns any ref longer than 4 (the cut part's 5,
   the overlap's 15) to the whole run's lattice by its last element. Gotchas: only the
   first stop's ref has 5 slots (`dkFref` on the others stays 4), so a `dkZsplit` half or a
   later `dkZgroup` chunk of a cut part thins from its own start (as before); a `/To` end
   still thins on the part's own last window, part of the near-cut residual
   (`notes/1500-drykit-from-part-catch-lattice.md`).
   #1482: walkpath repeats a subpath's last pitch stop when the pitch divides its length
   (a segment of no length); `dkFrun` keeps it in a part that reaches it, because the whole
   run inks that stop twice and pscat's AA counts a coincident disc again (a part used to
   differ by ~40 levels at the far end). Many `/From prev /To now` pieces are heavy at a low
   touch (`/Touch 0.5`: +9-32%) because pscat's clip mask is anti-aliased and each piece's
   round end is repainted by the next few; gs (hard clip) stays within 1%. Not fixable in
   the lib without changing `/From 0 /To t` tips or biting a lone `/From` part; documented
   (`notes/1482-drykit-incremental-pieces.md`).
   #239 shipped `lib/drycrayon.ps` (`dy-`): `dycrayon` (a core and a rim
   `dkstroke` per subpath, one wax level each), `dypaper`, the crayon box
   (`dybox`, `dycolors`, `dycolor`) and six child motions with paintkit's
   #184 contract. dycrayon joins a `dkbatch` the caller opened by reading
   `userdict /dkBatch` (pinned by `drycrayon-drykit-contract`). Passes and
   layering are declared (`/Pass`, `/Over`), because drykit can't read the
   page. `notes/239-drycrayon.md` has the tuning numbers against the crops.
   #240 is the gallery piece on it, `gallery/crayon_drawing.ps` (a child's
   house, family, sun and name); `notes/240-crayon-drawing.md`.
   Typewriter (epic #209): **read `docs/dev/design/TYPEWRITER.md` and
   `docs/dev/design/typewriter/REFERENCES.md` before starting #211–#215.** The
   #210 design (Courier Prime outlines embedded in a Type 3 `/Typewriter`,
   keyed-hash variation, clip-based ribbon ink) is approved. Its gotchas:
   `BuildChar` must use `setcharwidth` (gs replays a `setcachedevice`
   glyph) and stay pure (`stringwidth` runs it), and pscat's `def` rejects
   integer keys (#338; use `put`).
   #211 shipped `lib/typewriter.ps` (`tw-setup`, `tw-set`; state in the
   `TWState` side dict, reached through the font's `/TWS`) over the
   generated `lib/typewriter_outlines.ps` (`scripts/gen_typewriter_outlines.py`
   from `fonts/catalog/CourierPrime`). The ink is flat: fill plus a spread
   stroke of pressure x key weight x `/Ribbon`. The machine table already
   holds each key's clog fraction and one-side angle and strength for #212
   to draw (`tMbuild`). build.rs's catalog scan rejects `/x N dict def` and
   sees every top-level `def`, so the side dict and the font are filled
   inside `{ ... } exec` (`notes/211-typewriter-font.md`).
   #212 shipped the ribbon ink (`tInkStrike` in the "ribbon ink" section
   of `lib/typewriter.ps`): a weave clip (`eoclip` of hashed patches of
   jittered holes, built once at load), a feather pass, the body, clogged
   counters and heavy sides; `/InkModel false` is #211's flat ink, byte for
   byte. At `/StrikeWear 0` the weave is keyed by the key, so quirks-only
   rows still repeat; tests compare such strikes up to a few pixels of
   rounding (`nearly_same` in `tests/typewriter.rs`). Tune against
   `docs/dev/design/typewriter/ink_vs_real.png` (`docs/dev/design/typewriter/tools/ink_compare.py`);
   `notes/212-ribbon-ink.md`.
   #213 shipped the layout (`tw-type`, `tw-linecount`, `tw-pageheight`; the
   "layout" block at the end of `lib/typewriter.ps`, private names `ly*`),
   `pscat typewrite` (`--ps`, `--height fit`, `--reflow`; since #600 `scripts/typewrite.sh` is a thin wrapper that honours `PSCAT_BIN`),
   `-o` picks PNG/SVG/PDF by extension like `photo-etch` and refuses any other name (#614; `output_format` in `src/subcmd/mod.rs`),
   the `Typewriter` catalog row (hand-written: build.rs rejects Type3Face)
   and `examples/typewriter_memo.txt`. One layout makes the line list both
   `tw-linecount` and `tw-type` use. `notes/213-typewriter-layout.md`.
   #214 shipped `lib/released.ps` (`rel-page` wraps any content in aged paper,
   scan skew and lamp, photocopy generations, marks; `rel-paper`, `rel-stamp`,
   `rel-note`, `rel-redact`), the typewriter's `/Copies` key and `<r>`
   redactions. No alpha anywhere: the paper is a field of opaque cells (fine at
   the edges), copies are a chain of transforms with clips, stamps are
   clip-with-holes. The library has its own generator (`rlU`), so it is
   identical in pscat and gs and never touches `rand`. Compare against
   `docs/dev/design/typewriter/release_vs_real.png`
   (`docs/dev/design/typewriter/tools/release_compare.py`); `notes/214-released-look.md`.
   #215 shipped the gallery piece `gallery/released_memo.ps` (*Released in
   Part*) and the blind boards `docs/dev/design/typewriter/blind_grid.png` and
   `memo_vs_real.png` (`docs/dev/design/typewriter/tools/blind_compare.py`; the
   key is in the PR, not the repo); `notes/215-released-memo.md`. #531 gave it its
   final pass: #590's even hand, two copies, an office-use-only marking ruled
   through, exemption codes, a review stamp, a document number and a gem clip, and
   redrew the blind board with a new shuffle seed (`notes/531-released-in-part-final-pass.md`;
   the new key is in a PR comment, not the repo). #590 added a second
   piece, `gallery/time_traveler_memo.ps` (*The Man from 2026*): a never-released
   TOP SECRET original (`/Generation 0`, legal paper), with the red banners and
   control lines typed by `tw-set` after `tw-type` on the same frame
   (the only real marking is TOP SECRET; the regrading box is invented);
   `notes/590-time-traveler-memo.md`. #466 gave a
   copy's paper a grey haze, mottle and grain (`rel-page /Haze`, default 0.6,
   applied after the copier curve in `rlSet`/`rlCol`; `/Haze 0` is the old white
   copy; `notes/466-copy-paper-haze.md`). #467 shipped (`notes/467-misstrike-y-tail.md`).
   #451 redrew `/Clip` as a gem clip of one wire (outer loop on the sheet, inner loop a dent, a rust ghost, `notes/451-paper-clip.md`). #554 made the mis-strike configurable: `/MisStrike` (rate, default 0.01) and
   `/MisStrikeScale` (size multiple of the 4x/2x, default 1), byte-identical at the
   defaults and not set by the presets (`notes/554-misstrike-keys.md`).
   #468 searched for
   two-colour, embossing, worn-lane and confirmed-electric scans and found none:
   `notes/468-typewriter-trait-references.md`. #474 brought the
   haze's fine grain to the scans' strength with two `imagemask` stencils per
   16pt square (`rlHazeGrain`, on `rlFieldSet`'s field colour;
   `notes/474-copy-paper-haze-grain.md`). #528 gave the mottle a crumpled-paper
   wave: four tilted, stretched noise octaves (no axis-aligned lattice), a few
   long creases (`rlHzCrease`) laid before the grain, and the grain's squares
   cut to 8pt (`notes/528-copy-paper-wave.md`). #449 added `rel-page /Dropout`
   (a field of holes in a clip, `notes/449-thin-stroke-dropout.md`); #547 retired
   it for per-glyph erosion in `tInkStrike`: on a copy the feather and body are
   drawn inside the glyph grown by the spread (`tEr`) and shrunk by `tEy` in y
   only (`tGrowClip`, `tECopy`), so thin horizontals go and stems stay; the
   hole clip and the bar replay (`rlBarsAgain`) went with it
   (`notes/547-copy-outline-erosion.md`). #450 added `rel-page /Soften` and a
   per-stamp / per-note `/Soften`: inside a copy the marks get a fringe of five
   stepped rings (the outline stroked wider, in the ink mixed toward the paper),
   scaled by the copy loss; no randomness, an original is unchanged
   (`rlStampRings`, `rlBarRings`, `notes/450-copier-softening-of-marks.md`).
   #595 added the typewriter's `/InkMap` (a proc `r g b -> r g b` run on `/Ink` and
   `/BleedInk` just before `setrgbcolor`; default `{ }`), which `rel-page` sets, with
   `/Copies`, to `{ RelState begin rlCol end }` for the content, so typed ribbon colour
   goes through the copier's curve (`notes/595-copy-ribbon-colour.md`). It changed the
   bytes of every committed render of a copied `rel-page` (near-black ink becomes pure
   black under the curve).
   #448 made `rel-page` multi-page: `tw-type` has a `/PageEnd` hook (as `/PageStart`, after every page), and `rel-page /Paged true` with `/PageStart { rel-page-start } /PageEnd { rel-page-end }` draws each sheet whole (paper, copy layers, marks; the hooks leave the page's frame set by popping and re-pushing tw-type's own gsave); `notes/448-released-multipage.md`.
   #423 tuned the ribbon ink toward T2, T4 and T7: a thinner body and feather
   (`wBodyW`, `fW` in `tInkStrike`), a higher base hole level, a steeper
   pressure-to-density slope, pressure sd 0.12 on `/manual` and `/worn`, and a
   very-light strike drawn from 0.3 to 0.7 deep. The defaults changed, so the
   typewriter and released renders were redone; `notes/423-ink-lighter-uneven.md`.
   #477 made a light strike thin rather than only dot out: the body is clipped to
   the glyph shifted four ways (an erosion, `tErode`), by an amount that grows with
   the pressure shortfall, and the hole slope below pressure 1 fell from 3 to 0.6.
   A copy (`/Copies > 0`) is unchanged. The typewriter and released specimens were
   redone; `notes/477-light-strike-thins.md`.
   #511 gave elite its own ink weight: at `/Pitch` 12 the hole level is higher by
   `tEliteHole` x `/Ribbon` (`tFaceK` is 0 at pitch 10, 1 at 12), against T4's elite
   being about 6% heavy. Pica and a photocopy (`/Copies > 0`) are byte-identical.
   Only the typewriter specimen (pscat and gs) and `ink_vs_real.png` were redone;
   `notes/511-elite-ink-weight.md`.
   #520 raised `/worn`'s `/Ribbon` from 0.35 to 0.55 (T10's worn elite was x0.66 of
   its scan by dark pixels per character, now x0.76); `/manual` and `/electric` are
   byte-identical; `notes/520-worn-elite-weight.md`.
   #422 added two opt-in ribbon extras, both off by default so a page without them is
   byte-identical: `/WornBand` (the lane every x-height strike hits prints lighter) and
   `/Bleed` with `/BleedInk` and `/BleedSide` (a black/red ribbon's other colour past a
   wandering boundary, ragged at the weave). Both are bands at a fixed height in the
   cell (`tYoff` taken out), drawn as overlapping passes by `tRun` / `tZoneDo`. The
   specimen has a new "ribbon extras" block; the bleed is unsourced (no two-colour
   reference on the board, and #468's wider search found none; NBS C431's text is the
   only source); `notes/422-ribbon-ink-extras.md`. #538 added the opt-in `/BleedGap`
   (a white pin stripe at the boundary, in yarns, default 0, byte-identical) and
   documented `/WornBand`'s dark-tops sign as a look, not a measurement; no scan
   was found, so nothing was tuned against one (`notes/538-bleed-gap-and-worn-band.md`).
   #539 routed a clogged counter's fill (`tClogBand`) through `tRun` / `tZoneDo`
   like the feather and body, so it takes the bleed colour, the worn lane's lighter
   weave and the pin stripe where the zones put it; with both extras off the code is
   the same operators (`notes/539-clog-bleed-zone.md`).
   #242 shipped the charcoal gallery piece, `gallery/lincoln_charcoal.ps`
   (*Study after Berger, 1864*), and `lib/etching.ps`'s `et-tonemap`, which
   returns a photo as a grid of darkness for any piece that wants a
   photo's tones as data. The piece passes its tone map to `dhhatch` as a
   `/Value` procedure. It renders in about 23 s in pscat and 22 s in gs, against
   a 60 s budget. Ghostscript needs `--permit-file-read` for the libraries and
   the JPEG. `notes/242-lincoln-charcoal.md` lists what the drycharcoal tools
   could not do: a smudge or lift shows its own outline wherever the
   hatching over it is light, and the hatching is crisper than real
   stumped charcoal.
5. Watercolor (issue #47, gated on the architecture spike in issue
   #46): read `docs/dev/design/WATERCOLOR.md` before starting — it recommends a
   small `alpha: f32` field on `GraphicsState` (already prototyped as
   `pub(crate)`-only in `src/gfx.rs`'s `tests::
   watercolor_prototype_b_alpha_sample`, not yet a public operator) as
   the primary mechanism, plus the SVG/PDF export work that prototype
   deliberately left undone, and names a real gs-portability gap (no
   PostScript-callable alpha operator in gs 10.07.1) to document rather
   than paper over.
6. Shrinking PS-library-only coupling to Rust/CI/gs (architecture
   spike in issue #92): **read `docs/dev/PS_LIBRARY_COUPLING.md` in full
   before starting either of its two remaining follow-ups (a phased
   PS-native verification path, CI diff-shape detection) — do not work
   from a summary of it, including this one.** That document itself
   needed eight rounds of cross-model review to converge (mostly the
   same failure mode each time: a correction made in one section not
   propagating to a shorter restatement elsewhere, including in an
   earlier version of this very docs/dev/HANDOFF.md entry) — a short paraphrase
   here is exactly the kind of restatement that risks going stale the
   next time the source document is revised. Read the whole thing.
   The first follow-up, a doc-comment-driven capabilities catalog, is
   done (issue #94): new `% @kind:`/`% @summary:`/`% @example:`/
   `% @param:`/`% @internal`/`% @requires:` doc-comment tags in
   `lib/*.ps`, parsed at build time by the new `build.rs` into
   `src/capabilities.rs`'s catalog — see `build.rs`'s own module docs
   for the tag grammar and docs/archive/NOTES.md's issue #94 entry for the full
   story. `lib/paintkit.ps` and `lib/hatchkit.ps` (issue #49 — a
   brand-new file, so it started tagged rather than being added to
   `LEGACY_FILES`) are migrated so far; migrating the rest of
   `lib/*.ps` — `artkit.ps`/`pagekit.ps`/the four style packs/
   `handscript.ps`/`hangul.ps` — is itchy-when-you-get-to-it follow-up
   work, not a filed issue. The mechanism already
   handles `Template`/`Dial` generically (same `/name ... def`
   discovery as `Procedure`) — including `lib/styles/*.ps`'s
   `/name /othername def` shape (a Dial bound to another name literal,
   e.g. `/spmetal /brass def`) and `bind def`, both needing a real
   redesign of the definition-name tokenizer to get right, not a
   one-line fix — two rounds of Codex review on PR #97 caught two
   different ways a "which literal is the name" heuristic broke on
   real `lib/styles/steampunk.ps` code; see `build.rs`'s
   `find_top_level_defs` docs and docs/archive/NOTES.md's issue #94 entry for the
   full story before touching that function again.
   Two kinds still need new discovery logic before their file can
   migrate: `Palette` (`Palettes /name [...] put` dict-literal
   mutations, not `def` bindings) and `Type3Face` (`/Name Dict
   definefont pop`, not `/name ... def` either — `@kind: Type3Face` is
   explicitly rejected by `build.rs` until this exists, so
   `handscript.ps`/`hangul.ps` can't migrate yet regardless of
   `Palette`). Migrating a file needs no new test either —
   `tests/capabilities.rs`'s `every_migrated_file_names_
   match_the_catalog_exactly` cross-checks every file
   `capabilities::migrated_files()` reports, generically.
   The second follow-up, a PS-native verification path, has its
   **Phase A** done (issue #95): `%%SelfTest` doc-comment blocks run by
   `pscat --selftest`, plus a strict `--lint` mode that actually fails
   the process, run against rendering drivers under `selftest/drivers/`.
   `./scripts/selftest.sh` runs both, and CI runs it as its own step.
   **Read `docs/dev/SELFTEST.md` before adding self-tests or a driver** —
   same reasoning as above: it records the assertion vocabulary, why
   there is deliberately no "assert something raised" form, and (with
   `docs/dev/GS_CHECK_INVENTORY.md`) exactly which defect classes stay
   uncovered and why. Two pieces remain open, both filed:
   **Phase B** (#134), a pixel-sample operator for the
   geometry/measurement class Phase A structurally can't reach, and the
   `ghostscript_accepts_*` extraction (#135), which #95 inventoried (25
   drivers today, not the decision record's 16) rather than performed.

## Gotchas for the next implementer

- **Timelines (#1827, `lib/timeline.ps`, `docs/design/timeline.md`).** Timers and tweens on a clock
  of whole ticks that only the host moves; pure PostScript on `lib/oop.ps` alone (it reaches a
  `Surface` by message, through `/time` `/on`, and never loads `lib/canvas.ps`). Five things are easy
  to break. (1) The public surface is `Timeline`, `tl-ease` and `tl-easings`; `tests/timeline.rs` pins
  the names a load adds, and no field or message may be a psanim word (`after`, `step`, `now`, `tween`
  and `sequence` are why the messages are `/later`, `/advance`, `/ticks` and `/play`). (2) A tick works
  from a snapshot of the queue, which is replaced and never edited: that is what makes "nothing runs
  on the tick it is set" and "cancel takes effect at the next entry" true, so do not turn the queue
  into an array that is written in place. (3) The order on a tick is (due tick, serial), and a
  repeating timer keeps its serial; nothing may depend on dictionary order, which differs between pscat
  and Ghostscript. (4) A callback runs as a block send, to its owner if that is an object and
  otherwise to a blank object with the caller's top dictionary begun again, so none of the timeline's
  names are in scope in it; user values in a step are fetched with `get` and `load`, never by a bare
  name that would run them. (5) The easing arithmetic is psanim's `ease.rs` and a test holds every
  curve to a Rust port of it; change both or neither. Errors in a callback are held and counted by
  default, which hides mistakes: examples and tests that mean to fail loudly make their timeline with
  `/strict true`.
- **Live-surface showcases (#1828).** `examples/live_frame.ps` (the morning frame, on all three
  libraries), `examples/live_film/film.ps` (the explainer film, which runs two instances of the
  frame, the board and the radio), `site/live-surfaces.html`. Three things to know. (1) The four
  showcase files leave their own page and film out when `/LiveEmbed` is defined; a host that loads
  several must load `lib/oop.ps` once and skip their own loads of it, because a second load breaks
  timelines attached to a surface (the film shows how). (2) `tests/live_showcases.rs` holds the
  film's words to what the programs do and compares four frames with psanim's; a change to the
  frame, board, radio or film means rendering the films and those frames again
  (`site/video/README.md`, `notes/1828-live-surface-showcases.md`). (3) The film says only what is
  true today: the morning is a recorded list of events, not a live feed.
- **Canvases (#1825, `lib/canvas.ps`, `docs/design/live-canvas.md`).** A tree of `lib/oop.ps`
  objects that paints and hit-tests itself, pure PostScript, no engine support. Four things are easy
  to break. (1) The public surface is three names, `Canvas`, `Surface` and `cv-failed`; the helpers
  are global `cv--` procedures and not methods, so `/describe` shows only the interface, and
  `tests/canvas.rs` pins the names a load adds. (2) `/pick` never reads the CTM: it works under its own
  matrix `[16 0 0 16 0 0]` because pscat's `infill` answers for the device pixel; "what is painted at a
  point is what is hit there" is a test. (3) An error in a paint is unwound by miter-limit markers
  (`grestore` until one shows, capped): each canvas being painted sets 7919.0625 before its own
  `gsave`, and its drawing runs in a second level marked 7919.125 that is closed before the kids are
  painted, so a `/draw` cannot move them. A faded canvas always reaches its `endgroup`; the test
  reads `Interp::gsave_depth` and `open_group_count`. (4) It must keep
  running on psanim's pinned pscat (0.8.0 today), load twice without rebuilding its classes, and take
  none of psanim's words (`tests/data/psanim_words.txt`, a copy to refresh when psanim's pin moves).
  The events (#1826) and timeline (#1827) libraries build only on the interface in the design
  document's section 6. `notes/1825-live-canvas.md` has the measurements.
- **Events (#1826, `lib/events.ps`, `docs/design/live-events.md`).** Input for a canvas tree: events
  are dictionaries, interests are templates kept on the canvas (the prop `/ev-interests`), and one
  `Events` object per surface queues, delivers in the surface's `/input` phase, and logs. Five things
  are easy to break. (1) It uses only the canvas library's public messages; `tests/events.rs` fails on
  a `cv--`, `cv.` or `oop--` name in its code, and `lib/canvas.ps` was not changed for it. (2) A
  pointer event goes along the pick's path only, `ev-first` interests on the way down and the rest on
  the way up; nothing falls through to a sibling, on purpose (design section 3, rule 5), which
  differs from the hand-written loop in `canvas_checks.ps` section 8. (3) A method must not hold a
  `//ev--name` of a large private procedure: `classend` copies a method's body with every nested
  procedure, and the load went from 104,000 steps to 1.66 million that way; the methods go through
  the dictionary `ev--do`, and a step ceiling on the load guards it. (4) Everything an `Events` keeps
  is in its `st` dictionary and nothing of the library's is on the operand stack while a handler
  runs; a handler's graphics-state level is found again by a third miter marker, 7919.25. (5)
  `/replay` is exact because posts for the ticks a log covers are dropped (the log already holds
  what handlers posted); `/play` is additive. The corpus must print the same on Ghostscript, and the
  one line it prints that is not a check is the report of a failed handler.
- **Virtual files and host rasters (#1407, `src/virtual_files.rs`, `Interp::draw_page`,
  `Gfx::plan_raster`/`place_raster`).** `read_resource` (`run`, `file`, `readreals`) and
  `status_fields` ask `Interp::virtual_file` first; it is one `HashMap` lookup, skipped when nothing is
  registered, and it sits outside the search order and read roots on purpose (memory, not disk).
  `filenameforall` lists them too (`filenames::matching_names_with`, before the roots' refusal of a
  directory, charged per entry and per 256 files scanned): the rule is that every listed name opens.
  The wasm build keeps them module-level (`FILES` in `src/wasm.rs`, `addFile` in `web/pscat.js`) and
  clones the store into each new interpreter.
  `draw_page` charges before it paints (`plan.area / 1024` plus the recorders' pixels, through
  `host_poll`) and fills the clipped footprint polygon with a tiny-skia `Pattern` shader, never the raw
  unit square: tiny-skia panics on corners about 1e9 pixels away (`bbox_in_guard`'s reason). SVG and PDF
  embed the raster through `svg_image`/`pdf_image`, so a new recorder feature for `image` (a new
  `ImageData` form, a different clip chain) applies here too. A group is closed at the end of a run, so
  a test of the layer must place from a host operator or between `step_n` slices.
  `notes/1407-host-virtual-files-and-raster.md`.

- **Procedure bodies keep their source lines in a side table (#1405, `src/srcpos.rs`).**
  `Object` has no room for a position, so the scanner records, per procedure body read from the main
  program or a `run` file, the first element's line and `(element, line)` runs, keyed by the address of
  the body's storage (a `Weak` keeps the address from being reused; dead entries are swept when the
  table quadruples). `TraceFrame::line`/`file` and the lint's def sites (#1338) read it. A `run` file
  is named by `run`'s argument; the main program only if the host called `set_main_file_name` while it
  was scanned, otherwise its entries go when the next program begins (its line 3 is not the next
  program's). Executable strings, `token` and `eexec` record nothing; `copy`, `astore` and run-time
  arrays have no entry. Do not clear the table per program for named sources: psanim loads its prelude
  in one `run_str` and errors in later ones. The cost is the bytes in `notes/1405-source-positions.md`;
  a new walk over the table must charge `register`'s returned work.

- **halftonekit's faint-tone limit mirrors a renderer floor (#1408).** `hfthresh` (0.1 device px) in
  `lib/halftonekit.ps` is the stroker's minimum width (`device_line_width` / `stroke_params` in
  `src/gfx.rs`). A line/cross rule thinner than it is shortened, not thinned, so a tone fading to 0
  fades. Raise or lower the stroker floor and `hfthresh` must follow (a raised floor fails the fade test).

- **A failed operator's operands come back through the operand ledger**
  (#1047, `notes/1047-operand-ledger.md`). `Interp::run_op` wraps every
  operator dispatch: `pop`, `pop_num` and `pop_int` record the caller's
  values they take (numbers and booleans as bits in fixed slots, anything
  else as a copy in `op_objs`), and an error cuts the stack back and pushes
  them back. A new operator that pops through those gets this for free.
  Rules for one that does not: an operator that changes `ostack` directly
  must check before it changes it (as `roll`, `cleartomark` and `astore`
  do); `pop_settled` is only for operands taken after every check that can
  fail (the hot operators' fast paths: `def`, `get`, `put`, `if`,
  `ifelse`, `exec`); an operator that hands an operand on to run calls
  `exec_object`, which spends the ledger, so an error in what runs is that
  code's own; an operator that sets the stack itself before failing (the
  kernel's fallback) calls `keep_operand_stack`. The ledger costs about 1%
  of instructions on real programs; copying whole `Object`s per pop cost
  30-50% (the copy stops `pop_num` inlining), so keep numbers as bits.
  Errors also name the operator: `$error /command` holds the operator
  object and `OffendingCommand` its name, found from the procedure on top
  of the execution stack or systemdict when the step carried only the
  function. `ProcStep` stays one word plus a tag: adding the name to it
  cost 15% on a step-heavy loop. `exec_room` asks for room by what an
  executable name resolves to, so `exec` of a name at the execution-stack
  limit leaves the name on the stack too (#1242).

- **Ghostscript tests go through `common::gs_available()`** (#985,
  `tests/common/mod.rs`; `notes/985-ci-require-ghostscript.md`). Never probe
  `gs` ad hoc: the helper prints an uncapturable `SKIPPED` line when gs is
  missing and panics under `PSCAT_REQUIRE_GS=1`, which the macOS `test` and
  Linux `cross-platform` CI jobs set after installing gs. The poppler tests
  (`pdftotext`, `pdftoppm`) use `common::poppler_available(tool)` and
  `PSCAT_REQUIRE_POPPLER=1` the same way (#1206), set only on the Linux job
  that installs `poppler-utils`; the other jobs skip them.
- **Pipe-capacity tests measure the pipe** (#1646, `common::pipes_hold`,
  `notes/1646-pipe-capacity-tests.md`). A Mac short of pipe memory has
  512-byte pipes; those tests skip with a `SKIPPED (a pipe holds ...)` line, and
  `PSCAT_REQUIRE_PIPE_TESTS=1` (set on the CI test jobs) makes a small pipe fail
  instead. The `timed_write` unit tests that can block run under a 30 s
  watchdog (`guarded`).

- **An anisotropic CTM strokes in pen space** (#1196, `Gfx::stroke_space`,
  `notes/1196-anisotropic-stroke-pen.md`). `stroke`, `strokepath` and
  `rectstroke`'s matrix draw gs's elliptical pen: the device path is mapped
  by L⁻¹ (CTM linear part = s·L, det L = ±1), stroked with the s-scaled
  width and dashes, mapped back by L. A pen within 1/16 px of round (and of
  its dash boundaries) or a hairline keeps the plain device-space stroke,
  byte for byte. A pen under a pixel every way draws per-segment hairlines
  (`pen_hairlines`). A new stroke consumer goes through `stroke_space` too,
  never `w·√|det|` alone.
  A zero-length subpath under square caps is dropped before either path
  (`Gfx::stroke_dropped`, #1215, `notes/1215-square-cap-zero-length-subpath.md`):
  gs draws nothing for it, tiny-skia and SVG would draw a square.
  `stroke_dropped` also drops a zero-length segment of a subpath that has
  length, at the start, the end or the middle, under every cap (#1224,
  `notes/1224-zero-length-segments-in-a-stroke.md`): gs ignores it, and
  tiny-skia would aim a cap or a join along rounding noise.

- **The page size has a precedence** (#921, #909): `--page` (MCP
  `width`/`height`, any `Interp::with_page` caller) > `setpagedevice
  /PageSize` > `%%BoundingBox` > letter. The
  box is read for an EPSF header by default, and for any header with
  `--bbox`. A box origin other than (0, 0) moves the device's base CTM
  (`Gfx::set_page_origin`), and `Gfx::page_size_source` says which rule chose
  the size. Code that makes a CLI interpreter goes through
  `Options::new_interp` after `Options::resolve_page`. See
  `notes/921-boundingbox-page-size.md`. A non-EPSF file whose box differs
  from the page prints one `pscat: note: %%BoundingBox WxH ignored` line on
  stderr (#1036, `notes/1036-ignored-boundingbox-note.md`); MCP renders
  show it under `Warnings:`.
- **The page can change size mid-job** (#909, `src/ops/pagedevice.rs`).
  `setpagedevice` installs a new `PageDevice` (`Gfx::install_device`: new
  canvas, erased, base CTM rebuilt), and the graphics state holds the device
  it was made under, so `grestore`/`restore`/`setgstate` and a bottom
  `grestore` bring an older one back (`Gfx::sync_device`), as in gs. Anything
  that sizes a buffer from the page must take each page's own size: the PDF
  and SVG recorders keep per-page sizes, `--bands` cuts each page by its own
  height and redefines `/BandBBox` on a resize, and a sweep's contact sheet
  waits for the first frame unless `--page` fixed the size. `Interp::with_page*` is `Explicit`;
  only `Interp::new` and the CLI's `Options::new_interp` let a program resize.
  See `notes/909-setpagedevice-pagesize.md`.

- **Fills don't use tiny-skia's anti-aliasing** (#692). `fill`, `eofill`,
  `rectfill` and glyph fills rasterise through `src/coverage.rs`, an
  exact-area accumulation rasteriser. Its coverage goes into a page-sized
  mask that `Gfx::fill_coverage` composites with `fill_rect`, AA off, one
  call per run. Fully covered runs go without the mask. tiny-skia's own path
  AA supersamples 4x4, so a shape thinner than a quarter pixel vanished.
  Strokes, clip masks and `shfill` still use tiny-skia's rasteriser. A
  consequence for libraries: a 0.01 pt overlap meant to hide a seam is now
  visible as a 1-2% tint (`lib/drychalk.ps`'s tray had one). Overlap away
  from what must stay clean. See `notes/692-subpixel-fill-coverage.md`.

- **tiny-skia's anti-aliased fill cannot take a path far off the page** (#1522).
  From about 2^29 (5e8) device pixels it drops the path or panics (an `unwrap`
  in its `alpha_runs.rs`), so a stroke outline or
  a clip mask whose bounds reach `RASTER_SAFE_COORD` (2^28) in `gfx.rs` goes to
  `coverage.rs` instead (`stroke_limited_in`'s `by_coverage`, `clip_coverage`),
  and `coverage::push_clipped_far` cuts an edge that far out in `f64`. A pen is
  also at most `MAX_STROKE_WIDTH` (2^24 px) wide in `stroke_params`, so a width
  of 1e10 or 1e300 draws as a pen that covers the page and the SVG and PDF never
  hold an `inf`. A new call to tiny-skia's `fill_path` or `Mask::fill_path` on a
  path the program shapes needs the same guard (`notes/1522-stroke-huge-width-panic.md`).

- **Every paint runs tiny-skia's f32 pipeline** (`force_hq_pipeline`, #731).
  The default lowp pipeline rounds each blend with a bias, so a stack of
  faint layers (low `setalpha`, or sub-pixel coverage) stalled early. A new
  `Paint` built anywhere in pscat must set the flag too, or its pixels drift
  by a level from the rest. See `notes/731-hq-compositing-pipeline.md`.

- **Fills and glyphs composite in a 16-bit shadow of the page**
  (`src/deep.rs`, #731 part 2). `fill_coverage_limited` blends every run
  except an opaque, fully covered one at 16 bits with the exact alpha
  (integers for translucent source-over, f32 in tiny-skia's order for the
  rest), and writes both the shadow and the 8-bit `pixmap`, which stays the page every
  reader sees. Strokes, images and `shfill` still write only the 8-bit
  pixmap through tiny-skia; each shadow pixel checks itself against the
  8-bit one and reloads from it when another writer moved it, so a new
  writer needs no hook. Clear the shadow (`self.deep.clear()`) wherever
  the page is erased. A first blend at alpha 1 gives tiny-skia's bytes
  exactly (a test pins it), so only stacked or translucent pixels move
  (an edge a second fill blends over counts as stacked).
  Under `--max-memory` the shadow is off when a page of it (8 bytes a
  pixel) would pass a quarter of the cap; fills then blend on the 8-bit
  page. A `--bands` run keeps a shadow only for its own rows. See
  `notes/731-16bit-compositing-shadow.md`.
  `swap_canvas` clears the shadow (`Gfx::swap_pixmap`); that is pinned and must
  not change quietly (psanim relies on it, #1506). `Interp::drop_fill_shadow()`
  (`Gfx::drop_fill_shadow`, `notes/1506-fill-shadow-drop.md`) clears the same
  shadow (`page_slot_mut`: the page below the outermost page group; nothing in a
  `PaintProc` with no page group) and touches nothing else, so it must stay a pure
  effect on `Deep`. Carrying the shadow with a `Page` was measured and not done
  (the shadow is 8 bytes a pixel, twice the pixmap, so a `Page` that carried it
  would be 3x today's); the numbers are in the note.

- **Transcendental math goes through `src/fmath/`, never `f64::sin` and
  friends** (#738). The platform libm rounds differently on macOS, Linux and
  wasm, and seeded noise/erosion grows that last bit into visible pixels
  (`gallery/mountains.ps` in fractal_clouds: 25,000 of 64,000 pixels differed
  between a Mac and Linux). `fmath` is musl 1.2.5's math on every target: the
  pure-Rust `libm` crate (pinned exactly in `Cargo.toml`) for trig, `log10`,
  `hypot` and the `f32` ones, and a port in `src/fmath/musl.rs` for `exp`, `ln`
  and `powf`, because the crate has the older FreeBSD versions of those three.
  `clippy.toml` bans the direct methods and `Transform::from_rotate`, so clippy
  fails a new one (a test that only needs a reference value may
  `#![allow(clippy::disallowed_methods)]`). Need another function? Check it bit
  for bit against musl first (`scripts/fmath_check.sh`): `libm`'s `cosh`,
  `cbrt`, `log2` and `exp2` do not match, so they are not offered. Not covered:
  tiny-skia's own f32 `acos`/`cos`/`powf` (the cubic-root finder in stroking of
  nearly straight cubics, gamma stages), which use the platform libm; see
  `notes/738-fmath-one-libm.md`. `src/fmath/tables.rs` is generated
  (`scripts/gen_fmath_tables.py`), do not edit it.

- **Handwriting is worded as a style, not as passing for real** (#686).
  Say "handwriting-style notes" or "a natural, hand-drawn script" in the
  skills, the plugin README and the MCP tool description, never
  "human-looking" or anything about passing as real handwriting, and keep the
  one purpose statement (hand-drawn styles for notes, cards and art; not for
  imitating a specific person's handwriting or presenting writing as someone
  else's). The `pscat` skill tells the agent to decline a named person's hand
  and offer a generic one. The sloppy-but-legible glyph guidance in
  `docs/guides/handwriting.md` and `lib/handscript.ps` is unchanged on purpose.
  The `plugin.json` manifests carry no such claim, so they were not edited.

- **Workflows: every action is pinned to a commit SHA, and only the
  `release` environment may hold `id-token: write`** (#602).
  `python3 scripts/check_workflows.py` (CI's `release-policy` job) fails a
  `uses: x@v4` or an OIDC grant anywhere else (the Pages deploy is the one
  allowed exception). Resolve a new pin with
  `gh api repos/OWNER/REPO/commits/TAG --jq .sha`, and write the tag in a
  comment. The release archives are named by target triple
  (`pscat-X.Y.Z-aarch64-apple-darwin.tar.gz`), and the Linux musl ones are
  headless (`docs/dev/RELEASING.md`, "Platforms").
- **A release `pscat` reads its compiled-in `lib/`, not the checkout's,
  unless it runs from the checkout root** (#598). `(lib/x.ps) run`
  tries `$PSCAT_LIB`, `$PSCAT_HOME`, the cwd, the user data dir and the
  exe's dir before the embedded copy, and only debug-assertion builds
  (debug, `--profile ci`) fall back to the checkout. So a lib edit is
  live for anything run from the repo root (tests, `identity_check.sh`,
  `gallery/show.sh`) but not for `target/release/pscat` run elsewhere
  until you rebuild or set `PSCAT_HOME`/`PSCAT_LIB`; the scripts in
  `scripts/` that read the font catalog (`build_site.sh`,
  `build_font_gallery.sh`) export `PSCAT_HOME` to their own tree for that reason.
  `PSCAT_TRACE_RESOURCES=1` shows which copy served each file. The
  order is documented once, in `docs/guides/getting-started.md`.
- **handwrite, typewrite and photo-etch are `pscat` subcommands (#600).**
  `src/subcmd/` (one module each, dispatched from the top of `main`)
  builds the PostScript driver (the library's bytes from `paths::open`,
  then the options dict) and renders it through `run_headless` /
  `finish_headless`, so the output is what `pscat --png driver.ps` makes.
  Keep it that way: don't reimplement rendering there. A numeric option
  must pass `subcmd::number` and its original text is what lands in the
  driver (`36` and `36.0` differ in PostScript); never splice a raw
  option. Exception, since #1135: `handwrite` builds no driver of its own.
  `pscat::handwriting` (`src/handwriting.rs`, supported API) writes both
  programs from typed values (`HandOptions`; a number is written with
  Rust's `{}`, so `36.0` becomes `36`), the subcommand parses its flags
  into a `HandOptions`, calls `validate()` and `measure_source`/
  `height_pt`/`render_source`, and pscat-mcp's worker can do the same
  without the child. Change a handwriting default or range there, not in
  `subcmd/handwrite.rs`; `tests/handwriting_api.rs` pins the library note to
  the subcommand's PNG. The `scripts/*.sh` of the same names are thin wrappers, and
  `pscat-mcp`'s `handwrite` runs `pscat handwrite`. See
  `notes/600-tool-subcommands.md`.
  Output names (#938): `typewrite`, `photo-etch` and `chalk` pick the format
  from `-o`'s extension (`subcmd::output_format`); `--png`, `--svg`, `--pdf` and
  `handwrite -o` always write one format, so they run `subcmd::check_output_name`
  and refuse a name for another known image or document type (no extension or
  an unknown one still works). `photo-etch` sniffs the photo's first bytes and
  names a non-JPEG (#939); it has no PNG input.
- **Interpreter execution limits (#604).** `Limits` (`src/limits.rs`) via
  `Interp::set_limits`; CLI `--max-steps/--max-time/--max-memory`; on by default
  in `pscat-mcp`. The design points that are easy to break:
  - The step cap costs nothing per step: `step_n` (via `limit_budget`) shrinks
    the budget it hands `step_n_inner` and `after_slice` adds it to the count
    afterwards. Keep `step_n_inner` with ONE call site and the new `PsError`
    variants payload-free: either change cost 2 to 12% in instructions retired
    (bisected on `fillkit.ps`, `/usr/bin/time -l`); compare instruction counts,
    not wall time, when you touch that function. A loop with an
    empty body never yields an object, so `next_item` calls `tick()` on every
    `Iterate*` action to poll the limits itself; a new loop-like frame must tick
    too, or `{ } loop` hangs again.
  - A program's stdout/stderr write can block on a reader (#1457), so under a
    time limit or an interrupt flag `Interp::write_stdout`/`write_stderr` take
    `src/timed_write.rs` for an anonymous pipe or a stream socket: a write no
    bigger than the room (Linux: `pwritev2(RWF_NOWAIT)`; macOS: `fstat`'s free
    space, letting a full pipe grow 16 -> 64 KiB; `send(MSG_DONTWAIT)` on a
    Linux socket), never `O_NONBLOCK` (the description is shared). Stdout
    keeps std's `LineWriter` rules exactly in `timed_write::LINE` (1024
    bytes, owned by one `Interp` at a time), so `2>&1` order and the operator
    a write error surfaces in are the plain path's; never flush it at a slice
    end. At the end of a timed run nothing is sent: the deadline is recorded, and
    the bytes leave at the next flush point through the timed writer, never
    after a "has room" prediction (the PR #1465 confirmation round found two
    that were wrong) and never earlier than std would send them (round 4:
    sending at the run's end put them before `--profile`'s table). The CLI's
    interpreters (`leave_stdout_to_process`) leave them in the buffer on
    `Drop`; a finished run's dropped bytes make `main` report
    `limitexceeded (time)` and exit 1. Anything else that writes to stdout sends it first with
    `pscat::hand_over_stdout()` and passes its error on (the CLI's
    `stdout_text`/`flush_stdout`, the window prompt, bands; the owner's `Drop`
    sends its own). A
    new writer to fd 1 or 2 goes through those two methods and passes their
    `PsError` up unchanged (a `map_err` to `Io` would make the stop
    catchable). No limit, a file, a terminal, a datagram socket, a macOS named
    FIFO, Windows: the old blocking write. `tests/stdout_deadline.rs` compares
    merged output with and without a limit; `notes/1457-stdout-write-deadline.md`.
  - A whole-file read (`file`, `run`) is inside one operator, so it polls the
    limits itself (#702): `ops/file.rs` `read_resource` takes
    `file::read_path_limited` (64 KiB chunks, a helper thread for anything that
    is not a regular file) through `paths::open_with_reader` whenever limits
    are set, and `Interp::poll_read` charges a step per KiB and checks time and
    memory. A new operator that reads an unbounded source must do the same;
    with no limits the plain `std::fs::read` path is untouched. See
    `notes/702-whole-file-reads-and-limits.md`.
  - Any other operator whose one call can do far more work than its operands
    or allocation suggest must be linear or look at the limits itself (#1176):
    `Interp::poll_limits(steps)` where it holds `it` (`bind`, `flushfile`; free
    with no limits set), `Interp::limit_probe()` passed down to a loop in
    `Gfx` that cannot borrow the interpreter (`Gfx::arc_limited`,
    `Gfx::fill_limited` into `coverage::rasterize_limited`,
    `Gfx::flatten_path`). Both raise the slice loop's own uncatchable errors.
    The image and show frames build theirs from the split interpreter fields
    (`interp::limit_probe`) for the SVG/PDF recorders and Type 1 glyphs. The
    audit list is in `notes/1176-single-operator-limits.md`; #1187 closed its
    filter-drain rows (the image drain, the skip loops, the scanner, and
    FlateDecode's accidental cap) and #1188 most of the rest
    (`notes/1188-single-operator-limits-remaining.md`).
  - Work in proportion to an operand's size is charged with
    `charge_copy`/`charge_scan` (a step per KiB) or `charge_slots` (a step per
    64 slots), after every other refusal and before the work.
    `tests/operator_cost_conformance.rs` (#1524) measures every systemdict
    operator with large operands and pins the classes in
    `tests/data/operator_cost_classes.txt`; a new operator fails it until it
    has a row, and a lost charge fails it. How to classify:
    [`OPERATOR_COSTS.md`](OPERATOR_COSTS.md). Its `exempt (known gap)` rows are
    the open list of uncharged work.
  - `clip` of a path with very many edges (#1219) is the one place the
    raster's anti-aliasing depends on the path: tiny-skia's `Mask::fill_path`
    cannot be stopped, so `Gfx::clip_coverage` estimates the work first
    (`PsPath::raster_work`: sub-scanlines each edge crosses, plus a setup
    cost per edge, about 2.9 ns a unit) and sends a path of 2^25 units or
    more (`POLLED_CLIP_WORK`, about 0.1 s of tiny-skia; the gallery,
    examples and self-test top out at 6.5M at 300 dpi) through
    `coverage::rasterize_limited`, which polls. Its area coverage differs
    from the 4x4 sampler by a shade on an edge pixel (unit-tested). Below
    the threshold the pixels are tiny-skia's, as before. `fit_clip` uses the
    same helper, so a refit keeps the pixels. Type 1 charstrings decrypt only
    `type1::MAX_CODE_BYTES` (5 x `OP_BUDGET` + 1): the operator budget cannot
    read further. `notes/1219-limits-clip-shfill-type1.md`.
  - Under limits, `rasterize_body::<true>` stops keeping its edges once the
    list is longer than a page-sized accumulator (`Stream::Auto`: 5 bytes a
    cell, at least 65,536 edges, and at most 2^25 cells; #1235). It lays the
    kept edges into that accumulator and each later one as it is flattened,
    each cut at the same band boundaries (`lay_edge`, `band_range`,
    `accumulate_at`), so a cell sums its edges in the same order and the
    coverage is bit for bit the banded walk's (unit-tested against it, work
    count included). 100,000 curves clipped at 300 dpi: 830 MiB to 160. Keep
    it so: the rasteriser's output must not depend on whether a limit is
    set (the one exception, below, is documented). `fit_clip`
    (`cliprestore`) takes the probe and charges its work like `clip`.
    `shfill` with a `/BBox` over `POLLED_BBOX_SHFILL_WORK` paints in strips
    through a coverage mask under limits (`Gfx::shfill_limited`): byte-identical
    without a clip, at most one level on an edge pixel under one.
    `kernelimage`/`kernelarray` hold their retired list to
    `RETIRE_CEILING_BYTES` whenever any limit is set (`Interp::limits_set`).
  - The fill rasteriser's band walk (#1188, `coverage::BandWalk`) must keep
    each band's edges in the original order: the coverage sums are f32 and
    their order is what makes a fill byte-identical to the edges x bands
    loop. It runs only in `rasterize_body::<true>` (limits set); with no
    limits the body is compiled without it or any counting, which cost 4%
    of a fill-heavy render otherwise. Code added to `next_item`'s frame arms
    moved a plain arithmetic loop by 3% in instructions: measure with
    `/usr/bin/time -l` (instructions retired) when touching interp.rs.
  - Decode filters charge the limits themselves (#1187): the interpreter
    holds one `limits::DecodeBudget` and every `filter` and `eexec` it makes
    gets a handle (`PsFile::filtered_limited`), so a drain of any length
    (`image` to EOD, the scanner, `readhexstring`, skip loops inside an
    ASCIIHex filter) stops inside the operator. `sync_decode_budget` takes
    the decoded KiB as steps and refreshes the probe wherever the interpreter
    reads its limits; a new place that reads them should call it. A new
    decoder needs nothing extra (`ensure_output` charges every pull), but
    one that buffers a whole input before decoding it (DCT) should ask
    `check_alloc` for its output size first. `PsFile::filtered` (no budget)
    stays for code outside an interpreter. FlateDecode reads its source in
    bulk through `PsFile::with_input` and consumes only what the inflater
    took, so the source still stops at the byte after the stream; see
    `notes/1187-flatedecode-bulk-decode-and-limits.md`.
  - Step accounting inside a slice (#1213): `step_n_inner` keeps `slice_left`;
    `slice_budget - slice_left` is the steps the running slice has run, and
    `Interp::steps_so_far()` adds them (and the loop iterations `tick` has not
    charged) to `steps_used`. `remaining_budget` / `limit_probe`, `poll_slow`,
    `poll_read` and `poll_limits` use it, so an operator is held to the steps
    left *now*. `after_slice` charges the slice on every exit (more, finish,
    error; the pass that finds the program done is not a step, so those early
    returns give `slice_left` back) and turns an ordinary error past the cap
    into `StepsExceeded`. A new early return from the step loops must keep
    `slice_budget - slice_left` equal to the steps that really ran. The count
    costs the hot loop nothing (one store per slice). `DecodeBudget` still
    holds the figure from the slice's start; the end-of-slice check reports
    what that leaves. `notes/1213-step-limit-slice-overrun.md`. The public
    `Interp::steps_used()` returns that same running count (plus the host
    copies not yet charged) while a limit is set, so a host operator that
    reads it before and after some work gets the work's cost wherever the
    slices end (#1772, `notes/1772-steps-used-in-a-host-operator.md`).
  - A test that sweeps `--max-time` budgets ("a ladder of clocks") has three
    outcomes, not two (#1550): finished; stopped with everything as it was;
    and stopped *after* the last operator returned, because `after_slice`
    reads the clock once more when the program is done. The third leaves the
    finished page and SVG. Tell it apart with a marker the program sets after
    its last mark (`run_600_marked` in `tests/patterns.rs`), never by
    accepting "before or finished" alone, which would let an operator that
    commits and then fails its own last look pass.
    `notes/1550-time-stop-after-the-last-operator.md`.
  - The scanner asks the cap before a token's buffer grows (#1209):
    `Lexer::put` / `room` compare length to capacity and, only then, call
    the interpreter's `DecodeBudget` (`Lexer::with_limits`: every scanner the
    interpreter makes holds it; a filter's own handle is the fallback). A new
    token reader in `lexer.rs` pushes through `put`, reserves through `room`,
    and builds a name with `name_text` (no copy). Hex strings pack pairs as
    they go (no nibble buffer); see
    `notes/1209-scanner-token-buffer-memory-cap.md`.
  - `PsError::StepsExceeded`/`TimeExceeded`/`MemoryExceeded` must stay uncatchable: `recover` returns it before
    looking for a `stopped` frame, and it is never written to `$error`. A new
    place that swallows operator errors must let it through.
  - The memory cap counts process heap growth from `pscat::TrackingAllocator`
    (`src/memtrack.rs`, `#[global_allocator]` in `main.rs`). A new binary or test
    that wants a memory limit installs it; `set_limits` refuses otherwise.
    `Limits::max_interp_memory` (#1567) is one interpreter's own cap: the
    change in `memtrack::thread_net_bytes()` while the interpreter is inside
    its outermost `contained` entry (`Interp::meter_run` / `meter_park`;
    `limits::InterpMeter` is `Running` there, `Parked` between runs). Every
    memory look goes through `Interp::mem_budget()` / `limits::MemBudget`,
    never `limits.max_memory` directly. Memory another thread allocates and
    this one frees must be `memtrack::adopt`ed (the FIFO read, the kernel
    workers), or the interpreter's count drifts low. See
    `notes/1567-per-interpreter-memory-limit.md`.
    Memory tests live alone in `tests/limits_memory.rs` because the count is
    process-wide. An operator that can allocate a lot in one step should call
    `Interp::check_alloc(bytes)` first, as `array`, `string` and `aload` do.
  - Time reads `crate::clock`, never `Instant` (wasm32), so it is a no-op there.
  - Fuzzing: `fuzz/` (own workspace; `cargo +nightly fuzz run interp fuzz/corpus/interp fuzz/seeds/interp`),
    harness bodies in `src/fuzzing.rs`, seeds and crash regressions replayed by
    `tests/fuzz_corpus.rs`, weekly in `.github/workflows/fuzz.yml`. A fixed crash's
    input goes in `fuzz/regressions/<target>/`. Eight targets (#604, #704, #1134): `lexer`,
    `check_syntax` (`syntax::check_syntax`, seeded from the lexer's), `interp`, `truetype` (the font-file loader and glyph outlines; `font::prepare_face`),
    `type1_charstring` (decrypted charstring bytes into `type1::run`), `type1_font` (a
    whole PFA through `eexec`/`definefont`, then text in every defined font), `filters`
    (ASCIIHex/85, RunLength, eexec, Flate, LZW, DCT, chained) and `image` (a `%!`
    program runs as PostScript; anything else is a recipe that builds an
    `image`/`colorimage`/dict/multi-source/ImageType 3 call). A new loader gets a
    function in `src/fuzzing.rs`, a `fuzz/fuzz_targets/` file, a `[[bin]]`, seeds,
    a replay test, and a line in the workflow's matrix (an owner path). The replay
    runs each input on a thread under a 30 s deadline, so a hang fails the test.
    A font loader must use `font::parse_face`, not `Face::parse`. Not fuzzed:
    `readreals` (a path API; its parser is `from_le_bytes` on exact chunks).
  - `--spool` and the subcommands take the limits (#701): one budget per
    program run (`subcmd::Confine`, `take_limit_flag`, `limit_flag` in
    `main.rs`, `window::run_spool_with_limits`, `chalk::run_with_limits`).
- **File writing (#740).** Off by default: `Interp::set_write_roots` (CLI
  `--allow-write DIR`) names the directories, and `src/write_roots.rs` is the
  one place that decides whether a path is writable (`WriteRoots::open`,
  `resolve_entry`; `Interp::writable_path` for new writers such as #733/#735).
  Never open a file for writing anywhere else, and never add an env-var form of
  the flag: `pscat-mcp`'s children inherit the environment, and the MCP layer
  must never write from PostScript (`tests/file_write.rs` asserts it). Output
  files are `file::Sink`s; `%stdout` goes through `Interp::write_stdout` so a
  captured stdout keeps order with `print`. Disk writes are buffered (#762,
  `file::DiskSink`, 64 KiB): the interpreter keeps weak handles to the open
  files (`Interp::flush_outputs`, cap `MAX_OPEN_OUTPUT_FILES` = 64) and the CLI
  flushes them on every exit path (`flush_outputs_or_report` in `main.rs`,
  `window.rs`), because it never tears down the dictionary graph that may hold
  an open file. A new CLI exit path must flush too; `Drop for Interp` is only the
  backstop. `--max-write-bytes` is `Interp::set_max_write_bytes` (1 GiB with
  `--allow-write`). See `notes/740-file-writing.md` and
  `notes/762-file-hardening.md`.
- **`pscat-mcp` limits from the environment (#756).** Every numeric flag has a
  `PSCAT_MCP_<FLAG>` variable, from one table (`NUMERIC_OPTIONS` in
  `src/mcp_server.rs`) that also holds the ranges and defaults, so the two
  cannot drift. Env is read after the flags (so `--help` ignores it), a flag
  wins, a bad value is a startup error. Never add a variable for
  `--allow-read` or `--out-root` (same rule as #740); a hosted server (#689)
  must not read these. Tests build a `Config` with an injected lookup, never
  `std::env::set_var`. See `notes/756-mcp-env-limits.md`.
- **PNGs record their resolution (#982).** Every PNG pscat writes goes through
  `src/png.rs`, which splices one `pHYs` chunk (unit 1, round(dpi / 0.0254)
  pixels per metre, both axes) in before the first `IDAT` of tiny-skia's output.
  `IDAT` is untouched, so decoded pixels never change. Never call
  `Pixmap::save_png` / `encode_png` for a file pscat writes: `clippy.toml` bans
  them, and an SVG-embedded image is the one allowed exception. A `Page` carries
  its scale (dpi / 72), the CLI passes `Options::scale()`, and composite sheets
  (`pscat sheet`, `review_sheet`) mix dpis so they record a nominal 72. A PNG
  made before #982 has no chunk: `scripts/identity_check.sh` ignores `pHYs` when it
  compares the committed gallery still, and a base-versus-head byte comparison
  across that change needs the chunk stripped from the head files. See
  `notes/982-png-phys.md`.
- **`--bands N` (#736).** One PNG rendered as N horizontal bands on N threads
  (`src/bands.rs`, a binary module), each a full run with `/BandIndex`,
  `/BandCount`, `/BandBBox` in userdict, stitched by whole device rows. Byte
  identity with a plain render rests on one rule: the only per-band shortcut
  allowed is one that leaves the band's own rows exactly as a full render paints
  them. Today that is just image rasterization (`Gfx::set_band_rows`, read in
  `image.rs`). Never add a PostScript-visible clip or a tiny-skia mask for it. A
  new shortcut (e.g. culling fills whose bbox misses the band) needs a provably
  conservative bound and a run of `tests/bands.rs`. See
  `notes/736-bands-parallel-render.md`. Since #844 bands are queued work units,
  not threads: `bands::plan` cuts K bands (default 2 per thread, min 8 rows;
  `--band-rows`) and the N threads pull them from an atomic counter, so the
  band names describe the queued band. `--max-memory` uses one shared base
  (`MemoryBase`), which replaced #736's two start gates. The tracking
  allocator batches its count per thread (`memtrack.rs`, 64 KiB): a shared
  atomic per allocation cost band threads ~2.8x CPU. Don't put a per-allocation
  shared atomic back. See `notes/844-bands-work-queue.md`. The band names are
  plain `userdict` entries, so a program that hashes, serialises or `forall`s
  userdict sees per-band values: fractal_clouds' bake cache keyed on userdict
  and missed in every band ([#844 re-test](https://github.com/PSCatLabs/pscat/issues/844#issuecomment-6429744992)).
  The docs tell programs to leave them out of such keys. The preamble
  runs inside `name::detached` (#868): its new names take ids from a separate
  range and no sequential slot until the program first interns them, so the
  program's own names keep a plain run's ids and `forall` order. A new
  per-run preamble that defines names should do the same
  (`notes/868-band-preamble-name-ids.md`). `--sweep NAME=` and `pscat sheet
  --sweep` now do, and every sweep frame and sheet cell runs on a fresh thread
  (`run_on_fresh_thread` in `main.rs`), so names an earlier frame made with
  `cvn` don't shift the next frame's ids (#891,
  `notes/891-sweep-frame-name-isolation.md`). Each `--spool` job runs on a
  thread of its own too (`window.rs` `JobThread`, #895): the event loop
  can't hand the job to `run_on_fresh_thread`, since it steps it a frame at
  a time, so it sends the job's thread one call per step or draw and waits
  (`notes/895-spool-fresh-threads.md`). A new loop that runs several
  programs in one process and promises standalone output needs the same. The
  backup-task / `--band-cuts` work for the tail (#869) was measured, then
  shelved once the re-test showed the queue already beats a cost-balanced
  split there (data on #869). `pscat-mcp` exposes it as a `bands` argument on
  `render_postscript` and `start_render` (#843), capped by `--max-bands`;
  a banded run drops the server's `--progress`, which `--bands` refuses, but
  passes `--lint` again since #847 (see below). `--band-rows` is deliberately
  not exposed. See
  `notes/843-mcp-bands.md`. Bands above 0 also drop stderr
  (`Interp::quiet_stderr`; every program stderr write goes through
  `Interp::write_stderr`, so a new one must too), and their font notes are
  printed once at the end (#877, `notes/877-bands-stderr-once.md`).
  `--lint`/`--lint-strict` work with `--bands` (#847, `notes/847-lint-with-bands.md`):
  band 0 runs `lint::check_band` in its own thread (the `Interp` can't leave
  it) and `bands.rs` runs the blank-page check on the *stitched* pages with the
  ink flag OR'ed across bands, because a band-aware program leaves its own
  canvas empty outside the band. The output is one report after the run
  headed by a `pscat: lint: note:` line (not a finding, so not counted by
  `--lint-strict`); `pscat-mcp`'s `split_lint_findings` keeps the note only
  beside findings. A new lint check that reads the canvas must go through
  the stitched pages, not `check_band`.
  After an error (`[run-error]`) both `--lint` and `split_lint_findings` drop the
  end-of-run findings (#942, #947) except those in
  `lint::ERROR_EXPLAINING_CHECKS` (`shadowed-operator`, #1110, and `shadowed-library-name`, #1456): add a check there
  only if it reads state that survives the abort and can name the cause
  (`notes/1110-lint-notes-in-a-failed-render.md`).
  `[shadowed-library-name]` (#1456, `notes/1456-lint-library-name-clash.md`) is made only for a
  run that ended in an error, and only when it can be shown: under `--lint`,
  `Interp::note_library_name` (in `def`/`store`, next to the operator-shadow note) keeps
  `lint::NameClashes`, the names `run` files define in `userdict` (at most 3584, allocated when
  tracing starts, not charged to `--max-memory`) with their file and kind; `snapshot_error_trace`
  keeps the names library procedure frames had run (the elements up to the running one); the check
  looks each name up through the dictionary stack as the error left it and reports it only if its
  kind differs from the library's. A hook set to the same kind is silent. The static alternative (a
  note on every program that defines a library's name) was swept and rejected: 7 of 124
  library-loading programs do it, correctly.
  `[shadowed-operator]` (#1052, #1109, `notes/1109-shadowed-operator-line-and-systemdict.md`)
  reads the finished `userdict`/`systemdict`; `Interp::trace_operator_shadows` (on
  under `--lint`, via `Options::new_interp`) makes `def`/`store` record the scanner
  line of each binding, nothing else. A name bound in a closed local dictionary stays
  unreported on purpose (the notes have the corpus data).
  `[stack-leak]` (#1081, `notes/1081-stack-leak-location.md`) names the line that left the
  oldest leftover item: `Interp::trace_stack_leaks` (on under `--lint`) samples the operand
  depth at each source-token boundary in `sync_scan_line` into `lint::StackTrace` (runs, not
  per item, at most 1024) and credits what the token left to its line. #1366
  (`notes/1366-stack-leak-own-line.md`) names the leaking *element's* line instead (a loop
  body's, a procedure's), from the #1405 table: while tracing, `step_n` runs `step_n_timed` (the
  `--profile-ops` copy of the step loop; it does not fuse `{ } if`, which is most of the lint's
  cost), and before each step `note_stack_step` keeps the lowest depth since the token boundary
  and the element that pushed the item above it, as a `storage_site` resolved to a line at
  the boundary, and only if it was written in the text being scanned (a library's line is
  not named; its call is), the table of lines has not changed since the site was taken
  (`BodyLines::generation`) and the slot still holds what the element pushed (`Witness`); else the
  token's line. The plain loop is untouched: a third copy of it cost the plain path
  2% in instructions (inlining shifts), so do not add one.
  `[utf8-in-byte-font]` (#1412, `notes/1412-lint-utf8-in-byte-font.md`) reads
  `Interp::trace_utf8_text` (on under `--lint`): `Interp::begin_show`, which every
  show-family operator reaches, passes the string and font to `font::utf8_in_byte_font`,
  which errs toward silence (whole-string UTF-8, outline non-symbolic face, no
  `/PSCatUnicode`; or, #1556, a Type 3 font whose 256-entry `Encoding` leaves every
  high byte of the text at `.notdef`, a finding with `no_glyph` set), into a bounded
  `lint::Utf8TextTrace`. The CLI and this crate's
  `pscat mcp` server (it runs `--lint`) get it; a host that builds its own `Interp`
  (psanim's `check`, the separate pscat-mcp repo) calls the public
  `Interp::set_utf8_text_check(true)` before the run and reads
  `utf8_text_findings()` after it (#1446, `notes/1446-utf8-text-host-api.md`,
  `docs/guides/library.md`); the doc(hidden) `trace_utf8_text()` stays for the CLI
  and pscat-mcp.
- **`--profile` (#737).** Per-procedure call counts and inclusive/exclusive time
  on stderr (`src/profile.rs`, a `Profiler` on `Interp`). `execute_resolved` takes
  the name a body was reached through (`via`, `NO_NAME` for `exec`/`if`) and, with
  profiling on, `prof_call` plants a `Frame::ProfReturn` marker under the body's
  `Proc` frame. The marker is reached after the body and its tail call (a `Proc`
  frame is popped *before* its last element runs, so the frame itself cannot mark
  the return), and `cleanup_unwound_frame` / `exit_loop` close it on `stop`,
  errors, `exit` and `quit`. A call to a name already among the markers on top of
  the exec stack plants none (tail recursion stays at constant depth; non-tail recursion overflows the exec
  stack at about half the plain depth, since a marker takes a slot). Keep the
  hot path as it is: the only cost off is one `profile.is_some()` in
  `execute_resolved`'s `Array` arm (plus, from #799, one operators-on check per
  `step_n` slice), and everything else is `#[cold]`. A first
  version that made `step_n_inner` generic, or added a second caller of
  `execute_resolved`/`push_proc_frame`, slowed a plain `fib` run by 19%; measure
  with `scripts/bench_compare.sh` after touching `interp.rs`. See
  `notes/737-pscat-profile.md`. #799 added `--profile-graph` (caller -> callee
  edges, gated by `Profiler::graph`, recorded in `enter`/`exit`/`count_only`),
  `--profile-json PATH` (main.rs: pre-checked and written through
  `Interp::writable_path`; the path is the next argument only if it ends in
  `.json`), and `--profile-ops` (per-operator time: `step_n` routes to
  `step_n_timed`, a copy of the loop, once per slice when it is on; operators
  are bare `fn` pointers, so `proc_step::<true>` leaves the operator's name in
  `Interp::op_name` and rows are keyed by `Operator::name`, #885). The
  copy is a second caller of `next_item`/`execute_resolved`/`push_proc_frame`/
  `recover`/`execute_element`, which is what cost 19% in #737 until those were
  made `#[inline(always)]`; re-measure `fib` with `bench_compare.sh` if you
  touch them. See `notes/799-profile-followups.md`.
- **Read roots (#763).** Reads are open by default (the CLI). `Interp::set_read_roots`
  (CLI `--read-root DIR`, `--confine-reads` for none) confines them, and
  `src/read_roots.rs` decides: `open_confined` wraps the search order's reader so a
  disk candidate outside the roots is skipped (the embedded `lib/` still answers) and
  a name that only resolved outside is `invalidfileaccess`; `filenameforall` filters
  through `ReadRoots::admit`. Every operator that reads a program-named path must go
  through `ops::file::read_resource` (or `open_confined`), never `std::fs` directly.
  `pscat-mcp` always passes `--confine-reads` plus its roots (cwd unless `/`,
  `$PSCAT_HOME`, the per-user data dir, `--allow-read`) to `pscat` and `pscat
  handwrite` children. Font lookup matches names against file stems and isn't gated.
  See `notes/763-read-roots.md`.
- **`writereals` / `readreals` (#735).** Packed little-endian float64 (or `/f32`) save and
  load of a numeric array, in `src/ops/realsio.rs` (module doc has the error table and the
  `/f32` rules). The writer opens through `WriteRoots::open` like `file` does, and checks every
  element before opening, so a typecheck never truncates. It reads elements with
  `PsArray::peek` (never `snapshot`, which would be an unaccounted copy) and encodes through
  one fixed 64 KiB buffer; the reader `check_alloc`s file plus array before reading. A short file
  is `rangecheck`, not `ioerror` (the PLRM keeps `ioerror` for non-EOF failures). Tests:
  `tests/realsio.rs`, and `tests/realsio_memory.rs` (own binary, tracking allocator). See
  `notes/735-readreals-writereals.md`. #773 added `(path) /all readreals`, `(path) offset n
  readreals` (offset in values) and the file-object forms `array file writereals` / `file
  n|/all readreals`, in the same module (`tests/realsio_files.rs`;
  `notes/773-readreals-all-offset-file.md`). The bulk read is `PsFile::read_into`, which keeps
  `consumed`/`line` exactly as `read_byte` does (for a filter too since #896; the `filters`
  fuzz target reads every chain both ways and asserts they agree).
- **Binary object sequences (#733).** `setobjectformat`/`currentobjectformat`/`printobject`/
  `writeobject` in `src/ops/binobj.rs`, the format itself in `src/binobj.rs` (module doc: header,
  slot layout, what is representable, limits). The lexer frames a token whose first byte is
  128..=131 as `Token::BinarySeq(bytes)` and does no decoding (immediately evaluated names need
  the dictionary stack); the interpreter decodes it (`decode_sequence`) and a scanned sequence
  *runs its top-level objects as tokens* (`Action::RunSequence`, a proc frame), while `token`
  returns the executable array. Every offset is checked, a sequence decodes to at most one object per 8 bytes (so cycles and
  shared layouts run out of budget: `syntaxerror`), nesting is capped at 500, and the fuzz
  `lexer` target decodes what the lexer frames. Native formats 3/4 write as 1/2
  (pscat is always little-endian IEEE, as Ghostscript treats it). Token 149, the homogeneous number
  array, is read too (#1192). Not done: binary tokens 132 to 148 and 150 to 159 (single numbers,
  strings, system name table indices), user and system name tables. Tests:
  `tests/binobj.rs` (byte comparison against gs when installed, local only), unit tests in
  `src/binobj.rs`. See `notes/733-binary-object-operators.md`. The decode charges the
  interpreter's `DecodeBudget` (#1123, `notes/1123-binary-sequence-decode-limits.md`), so a
  step or time limit stops a long decode inside it; keep that charge when changing `decode`.
  An executable string or file met as an element of a running procedure runs as source, as in gs
  (`ProcStep::Src`, `Interp::proc_source`, #1122, `notes/1122-executable-strings-in-procedures.md`), which
  is also why `token`'s array runs a sequence's executable strings. #1321 finished the rule:
  `exit` inside an executable string or file leaves the loop around it (`Lexer::exit_through`;
  `run`, eexec and the main program stay boundaries), `noaccess` on one makes running it
  `invalidaccess`, and `//name` met in a scanned stream runs it (`Interp::execute_element`). One
  deviation stays: tail recursion through a string (`/f [ (f) cvx ] cvx def f`) is
  `execstackoverflow`, where gs loops forever. #1362: `cvs`/`cvrs` into a `noaccess` buffer, `cvs`
  of a `noaccess` string and `search`/`anchorsearch`/`token` on one are `invalidaccess` (no flagged
  views come back, gs refuses); #1499 finished the list (`cvi`, `cvr`, `cvn`, `get`, `getinterval`, `rcheck`, `wcheck`) and gave strings a `readonly` flag. `tests/exec_strings.rs`, `tests/string_access.rs`;
  `notes/1321-executable-string-gs-parity.md`.
- **Parameter, cache, job-control, overprint and smoothness operators (#1270).** `src/ops/params.rs`:
  `setuserparams`/`currentuserparams`, `setsystemparams`/`currentsystemparams`,
  `setdevparams`/`currentdevparams`, the font and path cache operators, `vmreclaim`,
  `setvmthreshold`, `startjob` and `exitserver` (an operator in `serverdict`). The tables of
  parameters (`USER`, `SYSTEM`) carry gs's type and range checks; the user set is an
  `Rc<Vec<PVal>>` in `Interp::params` that each `SaveRecord` holds, so `restore` rolls it
  back and a `save` copies nothing. A parameter that would change a limit or reach outside
  the sandbox is `invalidaccess` (a limit or resource directory unless set to its current value;
  the file-permission arrays and passwords always). `setoverprint` and
  `setsmoothness` are `GraphicsState` fields (`initgraphics` keeps overprint, resets
  smoothness); `shareddict` is the `globaldict` object. Every operand count and error is
  pinned from gs in `tests/data/params_cases.txt` (`tests/params.rs`, with `DEVIATIONS`).
  A new parameter goes in the table with the kind gs checks it by. Details and every
  deviation: `notes/1270-parameter-operators.md`.
- **Transfer functions (#1267).** `settransfer`, `setcolortransfer` and their readbacks, in
  `src/transfer.rs` and `src/ops/color.rs`. As in gs, each procedure is sampled 256 times when it
  is set (gray, blue, green, red for `setcolortransfer`), by a `PostOp::Transfer` continuation
  on the execution stack, so the limits charge it; the three RGB tables are `GraphicsState::transfer`
  (`None` is `{}` and does no arithmetic). The colour set stays in `state.rgb`: **anything that
  paints or records a colour reads `Gfx::paint_rgb()`**, an image's samples go through
  `ImageCtx::rgb_at`, an axial or radial shading's stops through `Transfer::apply_stops` (each stop
  mapped, linear between them, as gs), a function-based layer through `Gfx::transfer_layer` (a
  pattern's through `map_layer`), a mesh's inside `mesh::mesh_layer` (vertices, ramp stops or
  pixels as gs does, #1649: `notes/1649-transfer-mesh-vertices.md`), and the erase after `showpage` fills `transferred_white` (the SVG
  and PDF recorders get the same colour from `Gfx::erase_recorders`). A new place that makes a device
  colour must use one of these. A shading pattern takes the transfer in force at `makepattern`
  (`ShadingPattern::transfer`, #1595); the native PDF Type 1 and mesh shadings map their samples and
  vertex colours. `notes/1267-transfer-functions.md`, `notes/1595-transfer-shading-backdrop.md`,
  `tests/transfer.rs`.
- **Screens and halftones (#1268).** `setscreen`, `setcolorscreen`, `sethalftone` and the three
  readbacks, in `src/screen.rs` (operators registered in `src/ops/color.rs`). A screen is **stored,
  validated and read back, and nothing paints through it**: gs `png16m` draws byte-identical pixels
  under any screen, so pscat does too (`--halftone` is a separate post-pass with one fixed screen and
  does not read them; honouring a screen there is a follow-up). It is `GraphicsState::halftone`
  (`None` is the device default, computed from the page resolution; `initgraphics` keeps it,
  `setpagedevice` resets it, as gs does). Each spot function is *called* when the screen is set, on a
  grid of at most 32 x 32 points, by a `PostOp::Screen` continuation on the execution stack, so the
  limits charge and poll the calls; nothing is installed until the last has run, and a `sethalftone`
  that fails leaves just its dictionary on the stack (`cleanup_unwound_frame`). A type 6 or 16
  `/Thresholds` file is read at set time, charged a step per KiB. `notes/1268-screens-and-halftones.md`
  has every deviation from gs; `tests/screens.rs` pins the errors and readbacks against gs (a
  parity test runs 55 programs through both).
- **Colour reproduction (#1269).** `setblackgeneration`, `setundercolorremoval`, `setcolorrendering`,
  `findcolorrendering` and the readbacks. BG and UCR reuse #1267's sampling (`transfer::Run` with a
  `Mode`; 256 calls, a `Table` of samples; `GraphicsState::black_generation`, `undercolor_removal`,
  `None` is `{pop 0}`). They apply where RGB converts to CMYK, which here is `Gfx::rgb_to_cmyk`, read by
  `currentcmykcolor`; nothing painted changes (gs `png16m` is byte-identical under any of them). A CRD is
  `GraphicsState::color_rendering` (the program's own dictionary, validated in gs's order in
  `src/colorrendering.rs`, read back by `eq`; `None` is the default sRGB CRD, built lazily into
  `Interp::default_crd` and seeded as `/DefaultColorRendering` in the `ColorRendering` resource category
  by `level2::builtin_instances`, #1602). No CIE space uses it: gs paints CIE colour the same under any CRD (#1698). `findcolorrendering` is native (gs's is
  PostScript over a `ProcSet`). `notes/1269-colour-reproduction.md` has every deviation;
  `tests/colour_reproduction.rs` pins them, and runs 975 programs through gs and pscat.
- **CIE-based spaces (#1698, #1731, #1274).** CIEBasedABC and CIEBasedA are the forms poppler's
  `pdftops` writes for ICCBased colour. `src/cie.rs` converts to sRGB as gs does: the PLRM stages to XYZ, Bradford to D50, the
  D50 sRGB matrix and curve, with no CRD and `BlackPoint` ignored. The decode procedures are sampled at
  `setcolorspace` (512 calls each, order N M L C B A) by a `PostOp::Cie` run. `Interp::cie_cache` keeps the
  last 8 spaces by content so a space is sampled once, as gs samples it. Fills, images (`ImageColor::Cie`)
  and an Indexed base are covered, and (#1731) a CIE space as a Separation or DeviceN alternate, a
  Pattern base and a shading's space: the operator samples it first (`ops::color::cie_ready`, retrying
  itself; `Interp::pending_cie` carries the space to the retry), and a tint transform's output goes through
  it clamped into its ranges. The colour readbacks give black there (gs). CIEBasedDEF and CIEBasedDEFG
  (#1274) go through the same machinery (their `DecodeDEF(G)` sampled first, order (G) F E D), but gs does
  not run their stages per colour: it samples the whole pipeline (table looked up multilinearly, then the
  ABC stages) onto an XYZ grid of `max(9, dim)` nodes an axis and interpolates it tetrahedrally, so
  `cie::Grid` does the same, built at `setcolorspace` and charged first (`Spec::space_bytes`,
  `grid_steps`). The dictionary is checked in gs's two stages (`validate`, then the parameter reads:
  nulls, packed arrays, `WhitePoint` X/Z of 0, negative `BlackPoint`, integer Table dimensions), every
  family, with the +-10000 `limitcheck`. `notes/1698-cie-abc-a.md`,
  `notes/1731-cie-alternates-patterns-shadings.md` and `notes/1274-cie-def-defg.md` have the deviations;
  `tests/cie_spaces.rs` and `tests/cie_def_spaces.rs` pin them against gs.
- **`countexecstack`, `execstack`, `dictstack` (#1468).** The native `Frame` stack is shown as gs
  10.07.1 shows the same constructs (`frame_shape` / `frame_entries` at the end of `src/interp.rs`:
  a procedure as its read-only unexecuted rest, a loop as its control values, body and the loop
  operator standing in for gs's internal `--%..._continue--`, `stopped` as `--stopped--`); show,
  image, `PostOp`, `Pattern` and `ProfReturn` frames show nothing. A new `Frame` variant must be
  given a shape there (the matches have no wildcard). Counts differ from gs's by its 38-entry
  startup, so tests pin differences. `notes/1468-execstack-dictstack.md`, `tests/execstack.rs`.
- **`currentfilename` and `pscat lib install` (#1056).** `currentfilename` (a pscat
  extension, `- currentfilename string`) answers with the name of the file the error
  report's `Line:` would name: the innermost `run` file's `Lexer::run_name`, else the main
  program's name, which the CLI hands `Interp::set_main_file_name` from `Options::new_interp`
  (a file argument, not `-e`, not `-`). The main name is deliberately **not** `run_name`: a
  main-program line must stay a bare number in `error_location` and in the MCP server's
  `Line:` parser. Strings, eexec streams and exec'd file objects are skipped, so the answer
  is the file around them; it is the file running *now*, so a library reads it at its top
  level. `pscat lib install DIR [--name NAME]` / `pscat lib list` (`src/subcmd/lib_pkg.rs`)
  copy a package to `lib/NAME/` under `Roots::lib_install_dir` (`$PSCAT_HOME`, else the
  per-user data directory, as `pscat fonts install` chooses). They change **nothing** about
  the `lib/` search order or the read roots (pscat-mcp#87/#92 depend on that): a file in
  that directory outranks the compiled-in copy, which is exactly why `install` refuses any
  NAME (compared case-insensitively) or file that matches a compiled-in `lib/` entry,
  copies only regular files (a symlink would carry a file from outside into a directory
  the MCP server may read), and swaps a re-install in from a staging directory so no stale
  file survives. `tests/lib_pkg.rs` (shadow test included) and the `mcp.rs` test pin it.
  See `notes/1056-currentfilename-and-lib-install.md`.
  `currentfilename` keeps the name as given, backslashes included on Windows; the documented
  `dirname` helper splits on `/` and `\` (#1346, `notes/1346-currentfilename-windows-separators.md`).
  A killed install's `.NAME.new-<pid>` stage is swept by the next install and named by
  `lib list` (#1344, `notes/1344-lib-install-stale-stage.md`); only a stage whose process is
  gone and that carries a pscat marker (a real file, not a link) is deleted.
  One test of "ours" (#1491): `package_source` (a bounded read of `.pscat-lib`, which must be a
  regular file with install's text) decides for `install` (replace), `list`, `remove` (without
  `--force`) and the stage sweep; a refused install changes nothing (the sweep runs after the
  swap, a `lib/` it made is taken away again on failure). See `notes/1491-lib-ours-one-test.md`.
- **`pscat lib remove NAME [--force]` (#1345).** Deletes `lib/NAME/` under the install
  directory (`src/subcmd/lib_pkg.rs`, `remove`). Without `--force` only a directory whose
  `.pscat-lib` marker is a regular file; a symlink or plain file named NAME is never
  removed, and NAME is one plain component so nothing outside `lib/` is reachable. One
  `fs::remove_dir_all(lib/NAME)` (never a hand-written walk: a `read_dir` of the path would
  follow a link swapped in after the check); a killed run may leave a partial directory,
  which `--force` finishes. Prints the file count and the absolute path. See `notes/1345-lib-remove.md`.
- **`pscat sheet` composes finished renders (#693).** Unlike the subcommands above it
  builds no driver: it renders each file itself (a probe `Interp` gives every cell's
  pixel size first), lays the cells out with `contact_sheet::Layout` (pure geometry, so
  an oversized sheet fails before any cell renders), and draws labels with
  `contact_sheet::render_text`, which is PostScript run through `Interp`. The old
  `--contact-sheet` path (`run_sweep` in `main.rs`, `new_sheet`/`blit_cell`) is untouched
  and must stay byte-identical. See `notes/693-contact-sheet-labels.md`.
  `render_text` picks the face per character by script (#707): Latin in Helvetica
  (accents through `ISOLatin1Encoding`), Hangul/kana-kanji/Thai in the Unicode-mode Noto
  faces of the `cjk-thai` pack (missing pack: `?` and one stderr warning, not a failed
  sheet). A Latin-only label keeps the pre-#707 pipeline to the byte. See
  `notes/707-sheet-non-latin-labels.md`.
  #706 added sweeps (`--sweep-seed`/`--sweep`, which call the flag CLI's private
  `parse_seed_spec`/`parse_sweep_spec`/`format_sweep_value` in `main.rs` from the child
  module), a per-cell mat (`DPI@COLOR`, `composite_on_mat`), stacked columns (`+`) and
  `--cols` wrapping, through `Layout::packed` and `PackedRow` (`Layout::new` delegates to
  it and is unchanged for single-cell columns). With none of the new options the sheet is
  byte-identical to before. See `notes/706-sheet-sweeps-mat-cols.md`.
  #1000 added `--captions LIST` (readable words for a sweep's values; next file only, one per
  value, checked in `push`) and `--no-values` (no sweep value in the caption); the failure
  message still names the value (`Sweep::label`). #1339 gave `review_sheet` the same
  options (`sweep`, `captions`, `values`, `mat`, `cols`; see
  `notes/1339-review-sheet-sweeps.md`). The five hybrid comparison sheets use
  `--no-values`: their panels already carry (a), (b), (c). See `notes/1000-sheet-sweep-captions.md`.
- **`pscat-mcp`'s contract (#568).** The server lives in
  `src/mcp_server.rs`, pulled into both binaries with `#[path]` (not the
  library): `pscat-mcp` and `pscat mcp` are the same server (#569).
  `SUPPORTED_VERSIONS` there lists only revisions tested against a real client
  (2025-11-25: Claude Code, Inspector; 2025-06-18: Codex); never echo a
  client's version. `server/discover` must stay -32601 until 2026-07-28 is
  really implemented (#621): -32022 there tells a dual-era client the server
  is modern. Every child goes through `run_child` (timeout, 4 MiB per stream)
  and every `out_path` through `confine` + `Dest::write_pages` (temp file +
  rename; `confine` also requires the render's extension and refuses
  dot-directories, #627); a new tool that writes files or runs a child must too, and gets
  cases in `tests/mcp.rs`. Only JSON-RPC on stdout. Error results carry
  `structuredContent.error` beside the text; success results never do (some
  clients show `structuredContent` instead of `content`, and that would hide
  the image), except the job tools' own facts (`start_render`,
  `render_status`, `cancel_render`: JSON, no image; `render_result` returns
  the render's result as stored). Every tool carries all five annotation hints (#687) through the
  `annotations()` helper; `tests/mcp.rs` `every_tool_has_annotations` has a
  per-tool table and fails for a tool missing from it, so a new tool states
  its `readOnlyHint` (conservative `false` when an argument such as `out_path`
  decides). `scripts/mcp_inspector_check.sh` (workflow `mcp`) is the
  third-party client check. See `notes/568-mcp-skills-cleanup.md`.
  Input schemas keep unions as `anyOf` branches with one `type` each, never a
  `type` array; Codex and Claude Code were checked for real and
  `tool_schemas_use_only_the_portable_union_shape` pins it (#712,
  `notes/712-mcp-schema-codex.md`).
  **Concurrency and jobs (#622, #741).** The stdin thread answers
  `initialize`, `ping`, `tools/list`, `notifications/cancelled` and the job
  tools inline; every other `tools/call` runs on its own thread
  (`Server::spawn_call`), registered in `inflight` *before* it starts, and
  removed (with its cancel flag read, under the same lock as
  `cancel_request`) *before* its reply is written: tests reuse id 100 back to
  back. Replies go through `Server::send` only (one line under the stdout
  lock). Each run's `Config` copy carries its cancel flag, which `run_child`
  polls with the timeout; spawns are serialised by `SPAWN_LOCK` (macOS pipes
  are not created close-on-exec atomically). Jobs live in `JobTable` behind
  one mutex and the `job_wake` condvar (notify under the lock); `JobSlot`'s
  drop releases a slot even on a panic. `shut_down` cancels every job (calls
  in flight finish and answer) and joins every thread when stdin closes, and children get
  `--exit-with-parent <server pid>` for a server killed outright. Locks are
  never nested. Tests avoid elapsed-time assertions: they gate a render on a
  FIFO and count children with `ps` (macOS `pgrep -P` hides zombies). See
  `notes/741-mcp-async-render-jobs.md`.
  `chalkboard_math` (#688) is the pattern for a data-in tool: the program is
  generated in-process (`pscat::chalk::driver`, pure), then run in a `pscat`
  child through `run_child` with `interpreter_args`, never in the server
  (a program's stdout would corrupt JSON-RPC, and the child keeps the limits
  and crash isolation). Its caps (`--max-latex-bytes`, default 4096, and
  `--max-pixels`, default 40 M, shared with `render_postscript`, `handwrite`
  and `review_sheet`, #711; `Config::max_latex`/`max_pixels`) are checked
  before the child starts (`handwrite`'s height is auto-sized in the child, so
  the server passes `pscat handwrite --max-pixels` and maps its refusal,
  `pscat::limits::parse_pixel_cap_message`, to `output_too_large`). The canvas
  (4 bytes a pixel) is allocated before `--max-memory` counts, so the pixel
  cap is what bounds it below the interpreter's 8000-a-side ceiling. A TeX error is mapped back from the
  child's `mk-*` offending command with `chalk::explain`. The output is
  byte-identical to `pscat chalk` and `chalk::render` (`tests/mcp.rs` pins it).
  `review_sheet` (#708) is the pattern for a tool whose CLI twin cannot share
  one `--timeout` across cells (`pscat sheet` takes the limits since #701, but
  per cell, each with the whole budget), so the tool does not shell out to it. It renders each cell in its
  own child (`--page --dpi --png -` under `interpreter_args`, each child given
  what is left of the one `--timeout`) and composes the pictures in-process
  with `pscat::contact_sheet::{SheetPlan, compose_sheet}`, the one composition
  path (#744) that `pscat sheet` draws with too: layout, labels, captions,
  frames, zoom, mats and the two type sizes (`LABEL_PX`, `CAPTION_PX`) live there
  once. Each caller describes its cells (`SheetRow`/`SheetCell`), makes a plan
  (which sizes the text and the layout before any cell renders, so the caller can
  refuse an oversized sheet), and gives `compose_sheet` a closure that renders one
  cell; only the rendering (in process for the CLI, a limited child for the tool)
  and the caller's own size caps and error wording stay separate.
  `tests/mcp.rs` `review_sheet_is_byte_identical_to_pscat_sheet` still pins the
  two together (see `notes/708-mcp-review-sheet.md`, `notes/744-shared-contact-sheet.md`).
- **Published skills are `plugin/skills/<name>/SKILL.md`** (pscat, psart,
  psviz, functional-postscript, object-postscript; #568; top-level `skills` is a symlink there since #569 part b), written for an installed pscat: no `cargo`, `target/`, `scripts/`
  or checkout-relative paths, repo files linked by GitHub URL. `.claude/skills/`
  holds the repo-development skills plus symlinks to the first three, so a
  checkout's Claude Code sessions still load them. psart keeps a short
  `SKILL.md` and puts each medium in `references/`; add new media there.
  pscat does the same since #922: `SKILL.md` is the common path (install,
  render, show the result, debug and lint, fonts, pitfalls, an index) and
  `references/` holds bands/profile, sheets, handwriting and chalk, typewriter,
  extensions and MCP details. `tests/skill_blocks.rs` runs the code fences in the
  reference files too, and fails on a reference file `SKILL.md` does not link.
  The skill loads in full on every request, so put new material in a reference
  file and add one index line to `SKILL.md`.
- **The `pscat-cloud` ChatGPT ZIP rewrites the skills' local-only wording at
  build time (#1256).** `plugin/skills/` is what Claude Code and Codex install
  verbatim, so it carries no cloud markers. `scripts/build_chatgpt_plugin.py
  --remote` applies the edit files under `plugin-chatgpt/cloud/<ZIP path>` (see
  its docstring for the `<!-- cloud: sub|replace|drop|... "anchor" -->` forms)
  and leaves out `scripts/`, `pscat-release` and the setup skill. The hosted
  server has seven tools and no CLI, files, `out_path` or jobs. **When you reword
  a passage in `plugin/skills/`, `python3 scripts/test_build_chatgpt_plugin.py`
  fails if an overlay anchor stops matching: update the overlay's text too.** A
  new reference file in a skill needs no overlay unless it is local-only. See
  `notes/1256-pscat-cloud-profile.md`.
- **The `pscat-cloud` ChatGPT ZIP is a release asset (#1253).** The `assemble`
  job builds `pscat-cloud-chatgpt-plugin-<version>.zip` into `release-inputs/`
  with `build_chatgpt_plugin.py --remote "$PSCAT_MCP_PROD_URL" --production`
  (the URL is the repository variable `PSCAT_MCP_PROD_URL`; a real release
  fails closed when it is unset, not https or a `*.run.app` staging address),
  and `release_stages.py manifest --chatgpt-plugin-from` copies it into `dist/`
  and lists it after the archives and the npm tarball. The name starts
  `pscat-cloud-chatgpt-plugin-`, which `archives_in` skips: it ends in `.zip`
  but is not a binary archive. `check_workflows.py` fails if `release.yml` stops
  wiring it, `release-check.yml` checks the published ZIP, and
  `docs/dev/RELEASING.md` has the variable. Not shipped: the local-server ZIP.
  See `notes/1253-chatgpt-plugin-release-asset.md`.
- **The Claude Code plugin (#569).** The marketplace is
  `.claude-plugin/marketplace.json` at the repo root; the plugin is
  `plugin/` (`.claude-plugin/plugin.json`, a README, and `skills` as a
  symlink to `../skills`, so there is one copy of the skill text). Install
  copies only `plugin/` into the user's plugin cache, following the
  symlink; a repo-root plugin would copy all 136 MB. The MCP server is
  declared inline in plugin.json (the launcher, #853), not
  in a root `.mcp.json`, which would also register it for every checkout
  session. A SessionStart hook says where pscat is, or that the server will
  download it (#853, below). plugin.json's `version` must equal `Cargo.toml`'s
  (`scripts/plugin_check.py`, workflow `plugin`); the release script bumps
  it, and the marketplace entry carries no version. A new skill needs only
  a `plugin/skills/<name>/` directory. See `notes/569-claude-code-plugin.md`.
- **The Codex plugin (#569 part b) is the same `plugin/` directory.** The
  marketplace is `.agents/plugins/marketplace.json`; Codex reads
  `plugin/plugin.json` (portable manifest, version = Cargo's) and
  `plugin/mcp.json` (`type: "stdio"`, the launcher below); Claude Code
  ignores both. **Codex skips symlinks when it copies a plugin**, so the
  skills moved from `skills/` into `plugin/skills/` as real files (the
  old `plugin/skills -> ../skills` symlink installed zero skills in
  Codex); top-level `skills` and `.claude/skills/{pscat,psart,psviz}` are
  now symlinks into it, and `scripts/plugin_check.py` rejects any symlink
  inside a plugin directory. The missing-pscat SessionStart hook moved from
  Claude's plugin.json to `plugin/hooks/hooks.json`, the default path both
  agents read (never declare it in a manifest too: Claude loads both).
- **The plugin installs pscat itself (#853).** Both manifests started the
  server as `sh <root>/scripts/pscat-mcp.sh` (since #866, the entry point
  below), where `<root>` is
  `${CLAUDE_PLUGIN_ROOT}` in `.claude-plugin/plugin.json` and `${PLUGIN_ROOT}`
  in `mcp.json`, because Codex expands only the latter and only in args
  (`plugin_check.py` enforces each host's spelling and that both run the same
  thing). The POSIX sh launcher uses an installed `pscat-mcp` (env, PATH,
  `~/.cargo/bin`, Homebrew) if `--version` is at least the pin. Otherwise it
  downloads the archive for the platform from the release tag in
  `plugin/pscat-release` (matched by suffix in `SHA256SUMS`, so an rc's
  file names don't matter), verifies it, and publishes it into
  `~/Library/Caches/pscat/plugin` or `~/.cache/pscat/plugin` with one
  `ln -sn` (atomic; a mkdir lock only avoids duplicate downloads). stdout
  is the MCP channel: it logs only to stderr. **Paths (#919, #920):**
  `$CACHE/bin/{pscat,pscat-mcp}` are the one stable path (symlinks the
  launcher re-points to the release in use on every lookup); `--locate`,
  the hook and the skills all name them, never the versioned directory. The
  launcher also links both into `~/.local/bin` or `~/bin` (only if already on
  PATH and writable; never a system dir, never overwriting a pscat that is
  not a symlink to `$CACHE/bin/<name>` or the marked shim). Before the first
  download the hook leaves a shim as `pscat` that downloads on first use,
  then swaps itself for the symlink. `PSCAT_NO_PATH_LINK=1` opts out
  (`notes/919-plugin-pscat-on-path.md`). The SessionStart hook is the
  same script with `--hook` (it never downloads), which replaced
  `hooks/check-pscat.sh` (#684); both are held for portal review now
  ("Scripts the validator couldn't follow"). **Never add a top-level
  `plugin/bin/`**: claude.ai and Cowork refuse the plugin. The pin must
  equal the crate version, or name a newer pre-release for a trial;
  `release_stages.py bump-manifests` (so `release.sh`) sets it to
  `v<version>`, rc included (#867). Manifest discovery there is git-tracked
  files only (`notes/959-release-manifests-tracked-only.md`), so an untracked
  nested checkout such as `codex/` is never rewritten. Tests:
  `scripts/test_plugin_launcher.py` (fake file:// release); both install
  checks download from `scripts/fake_plugin_release.py`.
  **The preview is for the model (#1055):** `PREVIEW_NOTE` in
  `src/mcp_server.rs` is in the server instructions and every image tool's
  description; the user gets a file only through `out_path` (its `wrote <path>`
  line). No `path` field exists on purpose: without `out_path` the pages sit in a
  deleted scratch directory. `pscat --help` has an Environment block
  (`PSCAT_HOME`, `PSCAT_LIB`, `PSCAT_TRACE_RESOURCES`) and the own-font drop-in
  (#1024, #1056 part 1; `notes/1024-docs-fonts-mcp-preview-lib.md`).
  See `notes/853-plugin-launcher.md`.
- **Windows (#866): one entry, two launchers.** Neither host has a
  per-platform condition, so both manifests now name the extensionless
  `scripts/pscat-mcp` (`${CLAUDE_PLUGIN_ROOT}/scripts/pscat-mcp` for Claude
  Code, `./scripts/pscat-mcp` for Codex). macOS/Linux exec it (a sh stub
  that hands over to `pscat-mcp.sh`, kept byte-for-byte), so **it must stay
  mode 100755** (`plugin_check.py` checks the index). Windows hosts resolve
  the name through PATHEXT to `pscat-mcp.cmd`, which asks `pscat-mcp.ps1`
  (the PowerShell 5.1 twin: same lookup, pin, SHA256SUMS, cache in
  `%LOCALAPPDATA%\pscat\plugin` published by one directory rename, a
  FileShare.None lock) for the exe and runs it, keeping PowerShell out of
  stdio. The hook is `cd "${CLAUDE_PLUGIN_ROOT}/scripts"; ./pscat-mcp
  --hook`, valid in sh, Git Bash and PowerShell. `.gitattributes` pins LF
  for the sh files and CRLF for `.cmd`/`.ps1`. The twin keeps the output-root
  contract below (#910): `pscat-mcp.cmd` passes its arguments to
  `pscat-mcp.ps1 --exe` (in `PSCAT_LAUNCH_ARGS`), which drops the launcher-only `--plugin-*` ones,
  picks the root the same way (plugin.conf is `%APPDATA%\pscat\plugin.conf`,
  the default root `%APPDATA%\pscat\renders`) and hands it back with the
  exe path; the `.cmd` then runs `pscat-mcp.exe --out-root DIR`. No PATH
  linking (#919) on Windows. Tests:
  `scripts/test_plugin_launcher_windows.py` and
  `scripts/plugin_install_check_windows.py` (job `windows`). See
  `notes/866-plugin-launcher-windows.md`.
  **Output root (#910):** Codex starts a plugin server with cwd
  `${PLUGIN_ROOT}` (the installed copy), so the launcher, not the server,
  picks `--out-root` unless the args name one: Claude Code's `output_dir`
  userConfig (passed as the launcher-only `--plugin-out-root=`), `out-root`
  in `~/.config/pscat/plugin.conf`, `--plugin-project-dir=${CLAUDE_PROJECT_DIR}`,
  the cwd, then `<user data dir>/renders`; never `/` or inside the plugin.
  The `--plugin-*=` args are Claude-only (`plugin_check.py` sets them aside
  when comparing the two manifests). Still no env var for the root.
  `notes/910-plugin-output-root.md`.
  `plugin_check.py` also fails a plugin `.md` that writes a bundled or
  repo-relative image/font path in backticks or a code block (the
  directory checklist holds those; #848, `notes/848-plugin-no-image-paths-in-backticks.md`).
  `scripts/codex_plugin_install_check.sh` (job `codex-install`) installs it
  with the pinned codex CLI. See `notes/569-codex-plugin.md`.
- **The tagline is "PostScript for precision and imagination." (#927)**,
  and every public description leads with it: `Cargo.toml`, `npm/package.json`,
  `server.json` (100-character limit, tested), the plugin manifests, the README
  opening and the site's title, meta and hero. Documents and art are equal
  halves; the live window is a feature, not the headline. Say pscat aims to
  replace Ghostscript for most work and uses it as its correctness reference;
  no speed or memory claims until #929's benchmarks. The social preview is
  `art/brand/social-preview.ps` (it runs the logo, a certificate and Evening
  Stream in cards, so no pixel is pasted); `build_site.sh` copies it and the
  logo into `_site/assets/brand/` for `og:image` and the favicon. The org
  profile draft is `docs/brand/org-profile-README.md`. See
  `notes/927-branding.md`.
- **The plugin icon (#683) is `plugin/.claude-plugin/icon.png`**, the
  1024 px render of `art/logo/pscat-logo-d.ps` (command in its header;
  512 and 48 px renders in `art/logo/renders/`). Claude's plugin.json sets
  `icon` to it (Anthropic's directory reads that field; Claude Code
  ignores it; it is not allowed in a marketplace entry) and Codex's
  `extensions.com.openai.interface` points `composerIcon` and `logo` at
  the same file. The directory takes the icon only once, at the first
  portal save or submit, so redrawing the logo later changes the file but
  not the listing. Never write the icon's path in backticks in the plugin
  README or a SKILL.md: the portal holds that for review. See
  `notes/683-plugin-icon.md`.
- **The MCP Registry entry (#569 part c) is root `server.json`**
  (`io.github.PSCatLabs/pscat`, case-sensitive: it must match the GitHub
  owner login, the README's visible `mcp-name:` line and the OIDC grant).
  One cargo package run as `pscat mcp`. The README line must stay visible
  text (crates.io strips HTML comments) and is frozen per crate version.
  The `registry` release stage publishes it last with the pinned
  `mcp-publisher`; `release.sh` bumps both version fields. See
  `notes/569-mcp-registry.md` and RELEASING.md.
- **Licensing (#563).** The code is MIT OR Apache-2.0. `Cargo.toml`'s
  `include` is an allowlist, so a new `include_bytes!`/`include_str!`
  target, or a file `build.rs` reads, must be added to it or the
  published crate won't build (`cargo package` verifies the build). A new
  tracked file under other terms (a font family, a reference photo, a
  crop) needs a row in `THIRD_PARTY_NOTICES.md` and in
  `licenses/assets.json`, where the first matching entry wins and anything
  unmatched falls to the code licence. Gallery and example art is CC0, but
  code copied in from `lib/` keeps the code licence.
- **CI checks beyond `test` (#601).** `cross-platform (ubuntu/windows)`,
  `msrv`, `packaging`, `licences` and `deny` are separate jobs in
  `ci.yml`; only `test` is required. `deny.toml` is the dependency licence
  allowlist plus advisory ignores (each names the issue that retires it).
  A new font directory under `fonts/catalog/` needs a licence file in it
  and an `assets.json` entry (`python3 scripts/check_licences.py all`).
  A file added to Cargo.toml's `include` must have an `assets.json` entry
  that ships in `crate` (`python3 scripts/check_licences.py package`).
  Windows CI traps: a temp path inside a PostScript string literal loses its
  backslashes (`C:\Users\x` reads as `C:Usersx`), so tests use
  `common::ps_path`; a spawned pscat binary needs `EXE_SUFFIX`; and a
  `/abs/x.ps` literal is not absolute there.
- **The crate's public API is three types (#565).** `Interp`, `Page` and
  `PsError` (modules `interp`, `page`, `error`) are the documented,
  semver-tracked surface, and `#![deny(missing_docs)]` holds them to it.
  Every other `pub mod` in `src/lib.rs` is `#[doc(hidden)]`: public only so
  the binaries, the wasm build and the tests reach it. A new module goes in
  hidden unless it is meant for library users. A new `pub fn` on `Interp`
  needs a doc comment or `#[doc(hidden)]`, or the build fails. `missing_docs`
  does not look inside hidden modules, and it does not check a re-export
  of a hidden item either, so supported items must live in a visible module.
  Since #1098 the supported surface also has `pscat::sheet`,
  `pscat::chalkboard`, `pscat::handwriting` (#1135: written in the open, not a
  facade; `has_glyph`/`drawable`, #1170, ask the font's own tables in
  `lib/handscript.ps` instead of keeping a character list; #1182:
  `Library::Embedded` on `HandOptions::library` pins the compiled-in font for
  `render_source`, `measure_source`, `has_glyph_in` and `drawable_in`, and its
  glyph check reads the const `EMBEDDED_GLYPHS`, which a unit test recomputes by
  discovery, so a change to `lib/handscript.ps`'s character set makes that test
  fail until the const is updated) and `pscat::catalog` (facades over the hidden
  `contact_sheet`, `chalk` and `capabilities`), `Page::halftone`/`blank`, and
  `Interp::page_count`/`page`/`into_last_page`/`set_transparent_background`/
  `set_pdf_info_from_dsc` (in `src/page.rs`, not `interp.rs`). They take and return `Page`, never a tiny-skia type, so
  tiny-skia (0.x) stays a private dependency and its upgrades are not pscat
  API breaks; keep it that way (no `pub use tiny_skia`). pscat-mcp still
  calls the hidden items from before (its `src/pscat_extras.rs`), so do not
  rename or remove them until it has moved. `tests/library_api.rs` pins each
  facade to the hidden path it wraps, byte for byte.
  The `window` feature (default) gates `src/window.rs`; without it
  `src/window_stub.rs` stands in with the same signatures, returning an
  error. The crate is rlib-only: `scripts/build_wasm.sh` asks for the cdylib
  with `cargo rustc --crate-type cdylib`, because a cdylib in `crate-type`
  was also built by every downstream crate. The C library (#1562, the off-by-default
  `capi` feature, `src/capi.rs`, `include/pscat.h`) is asked for the same way,
  `--crate-type staticlib` in `scripts/capi_smoke.sh`; `tests/capi.rs` fails
  when the header and the exports disagree, and only the `capi` CI job builds
  the feature (the required `test` job never compiles it). `scripts/check_package.sh` runs
  the crates.io checks against the packaged crate: the size, a dry run from
  the unpacked tree, a `default-features = false` downstream build with no
  winit, and `cargo install`. CI runs it as `crate (os)`, alongside `docs`
  and the informational `semver` job.
- `PsArray` has a custom `Drop` (iterative teardown of last-handle
  storage; it moved off `Object` in Stage 11 for speed, so
  `obj.value` is movable these days). Don't reintroduce a
  `Drop for Object` — profiling showed it taxing every popped
  operand (~18% of fib).
- `Interp` split-borrows fields in `next_item` (`estack`, `dstack`,
  `gfx`, `ostack`); new frame types plug in there and must decide
  their action before any stack mutation (the `Action` enum).
- **Procedure elements are dispatched by `proc_step`, not `next_item`**
  (#323, #863). Both step loops (`step_n_inner`, `step_n_timed`) look at
  a `Frame::Proc` on top first: the element is inspected in place with
  `PsArray::peek` (one borrow, released before anything executes, so a
  `put` into the running procedure still works); a literal is pushed
  right there (numbers copied by `Object::clone_inline`), and an operator
  or executable name comes back as a fn pointer or interned id. The frame
  is popped as it yields its last element, before that element runs.
  `next_item` never runs a procedure element: when a loop iteration or a
  finished frame leaves a `Proc` on top, it returns `Item::Proc` and the
  loop calls `proc_step` in the same step, so `step_n(1)` granularity
  and the step limit are unchanged (`tests/dispatch_semantics.rs` pins
  step counts and error states). Don't turn the fetch back into
  `body.get(pc)`; that clone and its drop were the largest cost of a
  bound library run. In the same spirit, code holding a `PsName` must not
  go through `&str` (`define`, `load`, `Dict::put`): that allocates and
  re-interns. Use `define_name`, `load_id` and `put_name`.
- **Operator fast paths must succeed or defer, never fail** (#863). The
  arithmetic and relational operators (`binary`, `div`, `relational`,
  `eq`/`ne`) first look at the top two operands with `top2_nums` without
  popping; two numbers (a nonzero divisor, no NaN) are combined in place
  with `replace_top2`. Anything else runs the general path on an
  untouched stack, which pops and checks one operand at a time, so a
  failed `1 (a) add` still leaves `1`. A new fast path must keep that
  shape. `Object::drop_inline` skips the out-of-line `Value` drop glue
  for plain data; `PsArray`'s `Drop` checks the refcount inline and only
  the last handle's teardown is out of line. Measure such changes in
  instructions retired (`/usr/bin/time -l`), not time: two attempts that
  looked obvious (resolving names under the dict borrow, an inline `Array`
  arm in `clone_inline`) made the hot loop slower through inlining and
  register pressure (`notes/863-dispatch-cost.md`).
- **Fused conditionals read the live body; there is no compiled form**
  (#864). In a procedure, `{ } if` and `{ } { } ifelse` with a boolean
  under the first literal run as one step (`Interp::proc_literal`,
  `fused_conditional`). The elements are read from the array at that
  moment, so `put`, `putinterval`, an aliasing `getinterval` view and
  `restore` need no invalidation. Keep these rules if you add a fusion:
  - Fuse only where the run cannot fail (the operand types are checked
    first, and room on the execution stack), so every error comes from
    the unfused elements.
  - Charge each element to `slice_left`, and fuse only when the slice
    has that many steps left, so `step_n(1)`, slice ends and
    `--max-steps` count as before.
  - Never fuse in `step_n_timed` (`--profile-ops` counts operators).
  - Recognise an operator by its registered name (`runs_operator`),
    never by `fn_addr_eq`: function addresses are not unique, and a trial
    fusion matched in the test binary but never in the release build.
    The same rule holds everywhere: `eq`/`ne` on operators and an
    operator as a dictionary key go by `Operator::name` too (#881,
    `notes/881-operator-identity-by-name.md`). Several operators share one
    function body (`readonly`/`noaccess`), so address identity was wrong
    even in a build where addresses were stable.
  - The literal reaches the plain loop as `ProcStep::Op(proc_literal_op)`,
    with no arm of its own: a new arm in `step_n_inner` cost every element
    about 5 instructions.

  A fusion that pulls a common literal (a literal name) out of
  `proc_step`'s inline push costs more than it saves: `/name exch def`
  was measured and dropped (`notes/864-fused-conditionals.md`).
  `tests/dispatch_semantics.rs` pins every case with a positive control
  (`Interp::fused_steps`).
- **Loop bodies keep their per-iteration procedure frame** (#875,
  measured and dropped). Running a `repeat`/`for`/`loop`/`forall` body in
  place saves only 20–35 instructions an iteration: the `Rc` clone and the
  frame push and pop are a small part of an iteration's cost. Every
  variant tried moved register allocation in `step_n`'s hot loop and made
  short loops dearer, so every real file got slower. Don't redo it
  without a new idea for the iteration path itself; see
  `notes/875-loop-frames-in-place.md`. Its loop pins in
  `tests/dispatch_semantics.rs` (`exit`/`stop`/error unwinding, step counts,
  the `execstackoverflow` depth through loop bodies, profiles, a body
  changed mid-loop) hold for any later change to the loop frames.
- **Every `step_n` slice is bounded, empty loop bodies included** (#900).
  An iteration of an empty body yields nothing, so `next_item` runs a row
  of them inside one step; after `EMPTY_RUN` (1024) it returns `Item::Proc`
  with the loop frame on top, which both step loops take as a step that did
  nothing. Before this, `{ } loop` with no limits never left `next_item`,
  freezing the window and `--spool` (only `tick`'s limit poll could stop
  it). Any new path that loops inside `next_item` without yielding needs
  the same bound; see `notes/900-empty-loop-slices.md`. #903 added the two
  other arms that did work in a row: `ExecWith` with an empty procedure
  (`pathforall`, `kshow`, image data procs) and a show frame's glyph steps
  (`Action::Nothing`); they share the loop arms' counter.
- Frames that hold external state (glyph contexts' graphics-state
  snapshot, paint suppression) must clean up in **three** unwind
  paths: normal pop, `do_stop`, and `unwind_all`. `ShowCtx::cleanup`
  is the pattern; `Frame::Image` deliberately holds nothing.
- `exit` must not cross Scanner/StopMark/Show/Image/PostOp frames
  (`invalidexit`) — extend that match if you add frame kinds.
- The systemdict self-reference is an Rc cycle (systemdict holds strong
  references to itself and to `userdict`, per the PLRM idiom), and the
  crate has no cycle collector. `impl Drop for Interp` empties systemdict
  and userdict (contents taken out first, freed after the borrow is
  released), so dropping an `Interp` frees its dictionaries and everything
  a program stored in them (issue #625; before that the CLI's
  sweep/spool/selftest loops had to call a hidden
  `break_permanent_dict_cycle(self)`, which is gone). Proven by
  `dropping_an_interp_frees_its_dictionaries` (`Weak` handles to
  systemdict, userdict, `$error`, `errordict`, `FontDirectory`, user dicts
  after a program that uses `save`, `stopped` and `findfont`, and
  `userdict /me userdict put`). Limits: a program that builds its own cycle
  in a plain dict (`a /me a put`) still leaks that dict; an `Object` for
  systemdict that a caller popped out of the interpreter is emptied by the
  drop, since it is the same dictionary. A new long-lived holder of a dict
  `Rc` (a cache on `Interp`) must be a plain field so it drops with the
  `Interp`; a `thread_local` or `static` holding one would make the test
  fail. The `pscat` CLI's single-run path calls the hidden
  `Interp::leave_dicts_to_process_exit` so exit does not walk the graph
  (80 ms on a 600k-entry program); the sweep and spool loops do not.
- A `Drop` reached from `Drop for Interp` must not use a thread-local with
  `.with()` (#1404): a library user's `Interp` held in its own `thread_local!`
  is dropped at thread exit, after any of this crate's thread-locals may be
  destroyed, and a panic there aborts the process. `PsArray`/`Dict` teardown's
  placeholder store goes through `object::empty_store` (`try_with`, with a
  fresh store as fallback). Test: `tests/interp_thread_local_drop.rs`.
- Panics are contained at the `Interp` run entries (#1560, `host.rs`
  `Interp::contained`, `notes/1560-panic-safety-interp-boundary.md`):
  `run_source`, `begin_source` and `step_n` catch a panic, poison that
  interpreter and return `PsError::Panicked` (uncatchable, name `panic`).
  Only the outermost entry catches (`contain_depth`), so a nested run from a
  host operator cannot swallow one; a nested entry also poisons as the panic
  passes through it, for an operator that catches the unwind itself. Keep what interpreters share unwind-safe:
  the name table writes only after everything that can panic (reserve
  first, `name.rs`), a process-wide lock recovers from poisoning
  (`unwrap_or_else(PoisonError::into_inner)`, never `.lock().unwrap()`), and
  a per-run thread-local scope is reset by a drop guard or in `contained`
  (the mesh pending work). `src/failpoint.rs` lets a unit test panic at a
  named site (`dict-put`, `intern`); it is a no-op outside the crate's own
  tests. The CLI exits 101 after a contained panic (`contained_panics`) and
  writes no PNG, SVG, PDF, `--text-json` or `--profile-json PATH` file for that run (#1582, #1668; the
  test hook is the debug-only `__testpanic` operator, `PSCAT_TEST_PANIC_OPERATOR`), and
  `fuzzing.rs` panics again on one, so neither hides a pscat bug. The
  handwriting glyph-discovery interpreter opts out of the count
  (`Interp::uncount_panics`): its panic is absorbed as an empty glyph table.
- A deep dict chain frees iteratively: `impl Drop for Dict` (`object.rs`,
  next to `PsArray`'s) moves nested uniquely held dicts and arrays to a
  worklist, so a 100000-level chain neither overflows the stack at `Interp`
  drop nor on a mid-run `undef`/`restore` (#631). The guard is on `Dict`,
  never on `Object` (see the `PsArray` note above). It costs about 10% on a
  loop that only creates and frees small dicts.
- `build.rs`'s `% @...` tag scanner models the depth-0 operand stack
  with a **two-slot window**, so it only understands `def` whose key is
  exactly two objects back. `/name systemdict /other known def` is read
  as defining `/other` (issue #47 hit this; same family as issue #104's
  open parser gaps). Write such a definition probe-first —
  `systemdict /other known /name exch def`, all on one line so the tag
  block stays directly above the `def` — or teach the scanner operator
  arities, which is a real change, not a tweak.
- **`lib/paintkit.ps` presets each own a scratch prefix, and the
  reason is not tidiness.** `pkribbon`'s body freely redefines every
  `pk*` name on each call, so any preset that calls it (`pkdry`,
  `pkspray`, `pkoil`) must keep its own state under a distinct prefix
  or have it silently clobbered mid-stroke — hence `pb-`/`pz-`/`po-`,
  and `pt-` for `pktrowel` (issue #111), which is the one preset that
  calls `pkribbon` not at all. Pick a fresh prefix for anything new;
  the file header keeps the list.
- **paintkit's brush motions (issue #184) are path builders that
  *replace* the current path, and consecutive `moveto`s collapse.**
  `pkcrisscross`/`pkscumblein` (region operand) and `pkscumble`/`pktap`/
  `pkpull`/`pkzigzag` (the current path is the guide) all start with
  `newpath`, because `scpath` leaves the region's outline as the path and
  a brush would paint it. A bare point per tap does *not* survive: a
  `moveto` straight after a `moveto` replaces it, in pscat and in
  Ghostscript, so a run of point subpaths collapses to the last one. That
  is why `pktap /Length 0` emits `x y moveto x y lineto` (a zero-length
  stroke, which `walkpath` reports as one stop with atend 3, so `pkdab`
  still reads a clump). Scratch prefix `mh-` for the helpers and one
  letter per motion (`mx` `mc` `ms` `mt` `mp` `mz`); none calls a preset,
  so none is clobbered by `pkribbon`.
- **`pkscumblein /Light` filters, it does not re-scatter** (issue #345). A
  lit pass lays the same grid and the same four draws per cell as the unlit
  call, then keeps a circle only when a step of `/Reach` x depth toward the
  light leaves the region (one `scin`), the step shortened by up to
  `/Feather` on the cell's own phase draw. So `/Count` still counts circles
  over the *whole* region (a lit band keeps a fraction: ask for more), the
  lit circles are a subset of the unlit ones under the same seed, and unset
  it takes no extra draw (byte-identical). The depth is the bounding box's
  chord through its centre along the light, not its projection, which
  nearly doubled the band on a wide mass lit at 45 degrees.
- **A touched mark is clipped in canvas space; set the canvas first** (issue
  #182, slices S1-S4; design in `docs/dev/design/CANVAS_SURFACE.md`). `opts pkcanvas`
  records the CTM in force when it is called as *canvas space* and builds a
  seeded weave of knuckles there; `/Touch` below 1 on `pktrowel`, `pkdry`,
  `pkfan`, `pkbroad` or `pkliner` clips the mark to the knuckles its pressure
  reaches (`pjcatch`, called right after the preset's drawing `gsave`). Call
  `pkcanvas` once, first, in the space the piece is painted in, *before* any
  `translate`, `scale` or `rotate` a panel applies: the catch is then built
  under the saved matrix, so every touched stroke, in any later CTM and
  every `pkwet` pass, catches on the same knuckles. A canvas set up inside a
  moved space is a different, moved canvas, and a second `pkcanvas` call
  replaces the first. `/Touch` with no surface raises `pkX-touch-needs-a-canvas`
  (never a silent full mark), even for `/Touch 1`, which renders exactly as
  unset but still needs the canvas. A caller's own
  clip intersects with the catch. `/Touch` takes no `rand` draws, so turning it
  on never moves anything painted after it. The reach box a preset passes to
  `pjcatch` must cover every emitter it has (`touch_box_contains_the_whole_mark`
  is the test); a new adopter writes the same breakdown beside its code.
  `examples/paintkit_canvas_demo.ps` is the specimen (render at
  `docs/dev/design/paintkit_canvas_demo.png`), and `the_weave_is_in_canvas_points_at_any_dpi`
  pins that the pattern is the same at 72 and 144 dpi. To supersample a piece
  with `2 2 scale`, put it *before* `pkcanvas` so the weave scales with it.
  The knuckles wander along their threads and vary in size (#298,
  `pjwander`), so the catch reads as woven canvas, not a pixel grid;
  drykit's `dkcatch` still uses the ruled lattice (#415).
- **A paintkit key means one thing in every preset** (issue #141).
  `/Spread` is always a 0..1 fraction of `/Width`; `/Load` is always a
  contact rate per `/Width` of travel. A new preset that needs a
  different quantity gets a different name (`/Offset`, `/Cover`,
  `/Scatter`, `/Lean`, `/Charge` are the precedents). Every `@param`
  description starts with a bracketed unit, and
  `tests/capabilities.rs::every_migrated_parameter_states_its_unit` fails a
  new parameter that has none in *any* tag-migrated library (#195), from a
  closed vocabulary (`unit_is_known`). The one deliberate exception is
  fillkit's `/Spread`, `[fraction of the box]`, GIMP's name for a sample
  jitter; the test pins it.
- **Abutting filled polygons leave an anti-aliased hairline seam.**
  Two shapes sharing an exact edge do not composite to a solid mass —
  `pktrowel`'s blade lanes had to be given an 18% overlap or a
  supposedly gapless blade rendered as a striped rectangle. Anything
  that tiles fills to make one surface needs deliberate overlap, and
  no unit test will tell you: this was found by looking at the PNG.
- **Don't reach for `setalpha` to make paintkit marks interact with
  what's beneath them.** Alpha applies to *every* fill the mark makes,
  and several presets are built from deliberately overlapping fills
  (`pkoil`'s ridges over its own base; `pktrowel`'s 18% lane overlap,
  directly above). Under a translucent pass those internal overlaps
  composite against *themselves* and return as blotches and a dark
  stripe at every lane boundary — the striped-rectangle artifact again,
  from the other direction. `pkwet` (issue #113) grades *opaque* passes
  toward a caller-declared backdrop instead, which also spares it
  `pkwash`'s Ghostscript fallback. Both were built and rendered before
  choosing; docs/archive/NOTES.md's #113 entry has the comparison.
- **Reading color back off the canvas is not possible in PostScript
  here.** There is no pixel-sample operator (issue #134 is the deferred
  work), so anything that wants to know what is underneath must be
  *told* — `pkwet`'s `/Under` is the pattern to copy, not a stopgap.
  Directional blends don't need readback either: `pkwet`'s `/Direction`
  (issue #181) pulls, lifts and sweeps by re-running the mark along a
  line. Its wrapped proc must paint in the color it *inherits*, or in
  loaded colours (`/Colors`), which `pkwet` grades for you — a proc that
  sets its own color with `setrgbcolor` turns every graded pass into a
  hard echo — and the direction is in the caller's user space, so a reflection's
  mirror goes inside the proc. To pull one colour out of a multi-colour
  self-seeded scene without re-rolling its marks, log `rrand` at each
  painting step and restore it with `srand` on replay
  (`gallery/alpine_lake.ps`'s `lkdo`, issue #191).
  An element that paints only in loaded colours and the inherited colour
  needs none of that: `gallery/evening_stream.ps` (#187) pulls its whole
  far wood into the stream in one directional pull. Don't mirror an element
  that already holds a directional `pkwet` (its 64x nesting budget).
  A directional pull over a long `/Offset` that must fade as a smooth
  gradient wants `/Layers` about `/Offset` + 1 one-sided, 2 x `/Offset` + 1 two-sided (1pt steps; issue #417): the
  explicit cap is 32, the default depth is capped at 16 and has not moved.
  A pull's side edges staircase because each pass's across-wobble is an independent
  draw; `/Smooth` (0..1, default 0, byte-identical when unset; issue #484) low-passes
  the draws per side along the passes, still one draw per pass. It is opt-in: a default
  would move alpine_lake, evening_stream and every other committed pull.
- **Loaded colours: `pkbroad`, `pktrowel`, `pkfan` and `pkdab` adopt them, the rest do
  not yet** (issue #183, slices L1-L5b; design in `docs/dev/design/PAINT_LOADING.md`).
  `lib/paintkit.ps`'s `pu-` section (`puparse`, `puat`, `puflips`, `puwet`,
  `puspell`, `pulightneedscolors`) turns a head position into a colour.
  A preset keeps the record `puparse` returns under *its own* prefix
  (`pmColorRec`, `ptColorRec`), since nested `pkribbon` calls clobber `pk*`
  names and `pu` names are scratch. It is `null` for an unset `/Colors`, and
  every adopting branch tests `rec null ne`, so an unset key never reaches
  new code. `/Light` is left to the preset (`pkdab` owns one): the adopters
  call `pulightneedscolors`, and `puflips` builds the per-subpath flip array
  from the stops' `atend` bits, with no random draws. The colour is set
  *inside the fill* (`pmemit`/`pmstamp`/`ptemit`, behind `ptk 0 gt`), from
  the head position (`pmnc`, `ptnc`, or +-1 for pktrowel's ridges) and the
  flip of the run's first stop, then passed through `puwet`, which grades it
  by the running `pkwet` pass (L3): frames have 10 slots, and 4-6 are the
  per-pass factors, a copy of `/Under` and the running pass index (slot 7,
  issue #179, holds one backdrop per pass for a procedural `/Under` and is
  null otherwise: `puwet` reads it first, so a loaded colour grades toward
  the pass's own backdrop; slot 8, issue #359, is a banded call's record:
  the cells' clips, backdrops, pass colours and the saved random stream, null
  otherwise; the pass loop tests it, and each cell points slot 5 at its own
  backdrop, so `puwet` needs nothing new; slot 9, issue #403, is a `/PerFill`
  call's `[ /Under procedure, CTM at entry, /FillLength or 0 ]`, null otherwise; the third element, issue #492, is read by `pufilllen`). A new
  adopter must call `puwetat` (`puwet` plus the fill's x y) on every loaded
  colour, or its marks go solid inside a pull. `puwetat` is what lets
  `/PerFill true` ask the backdrop at each fill: the four adopters pass the
  run's middle stop (`pkdab`: the dab's centre), and the point is taken to device space and back through
  the slot-9 CTM, so it is in the user space `pkwet` was called in, pass
  displacement included. It never touches the depth counter (an error leaves
  through the pass's own `stopped`), unlike `pqaskunder`, which runs before the
  passes. The ridge and mix colours of `pkoil` and `pkdab` still use `puwet` (per pass).
  Evening Stream's cloud bodies (`evcwet`, #491) are the one gallery adopter: `/PerFill true` with
  `/Under { evskyat }`, no `/FillLength` (their strokes are short circles); the lit passes stay on one sky colour.
  `/FillLength` (#492) cuts one long run into several fills: `ptemit` (pktrowel)
  and `pmemit` (pkbroad) ask `pufilllen` (the smallest positive length among the
  levels running a softening pass, 0 otherwise) and, when it is positive and
  `pusplit` returns more than one piece, take `ptsplitfill` / `pmsplitfill`
  instead of the code they always had (a single piece, or no length, is that
  code, so every old render is unchanged). `pmsplitfill` computes the whole
  boundary first, with `pmemit`'s own draws in its own order, then fills
  sub-polygons that overlap by one segment; `ptsplitfill` has no draws to keep.
  `pkfan`'s `pfrun` (#497) asks `pffillcuts` first and, for more than one piece,
  takes `pfsplitrun` instead of `pfwholerun` (the old body, renamed): the run's
  displaced centreline is drawn whole, in `pfwholerun`'s own order (`pkribbon` draws
  nothing without `/Jitter`), then each piece, from the stop before its cut to the
  next cut, goes to `pkribbon` with `/StartCap` `/pointed` only on the first, `/EndCap`
  `/pointed` only on the last, `/flat` between, the whole run's pitch, and a
  `/Pressure` (`pfpress`) that maps the piece's `t` to the run's so the `/Flick`
  taper stays the run's. `pkfan`'s pressed rays and `pkdab` are one fill each: a new
  adopter that fills a strip should do what `ptemit` does. `pkfan` adopts it too (L4, `pfColorRec`): its colour is set
  per *run* (`pfrun`) and per pressed ray (`pfray`) by `pfcolor`, from the
  bristle's `pfub` and the stored `/ColorJitter` draw `pfcj` (taken where it
  always was, so the stream doesn't move), because a bristle's runs span every
  subpath and `/Light` flips per subpath. `pkdab` (L5, #226) takes `/Colors` per dab: `pdColorRec`, resolved once
  per dab into slot 14 of the dab array from the slot-5 draw it already had
  (`puat` at `u = 1 - 2*pdd5`, flip false, then `puwet`), so all three layers
  read one colour and no draw is added. `puparse` is called unconditionally
  (its unset branch is the spelling and `/ColorMix`-needs-`/Colors` guards, and
  never reads `/Light`); `pulightneedscolors` is not, because `/Light` is
  pkdab's own. `/HighlightColor` and `/ShadowColor` (`puhue`, on `pkdab` and
  `pkoil`) are mix targets graded once through `puwet` at the top of the call,
  and `pkoil` keeps them as `poHighlightColor`/`poShadowColor`. L5b (#227) is
  the specimen, `examples/paintkit_loading_demo.ps` (render at
  `docs/dev/design/paintkit_loading_demo.png`); it writes branches as real strokes out from
  the trunk, because `/Light` flips by chord and a pressed fan is never
  flipped. `/Light 150` puts the first colour on the upper face of every
  branch, `ghostscript_accepts_paint_loading` drives every new key on every
  adopter inside a directional `pkwet`, and `L6`/`L7` (`/TipColor`, `pkdry`,
  `pkoil` ridges) are what is left of #183.
- **Pigments and `pigmix` (issue #185) are a section of `lib/paintkit.ps`,
  before the `pu-` resolver, and touch no preset.** `Pigments` is
  `name -> [r g b strength]` (the `dybox` pattern: a `@kind: Dial` dict, with
  `PigmentNames` for tube order). `pigmix` is Kubelka-Munk per r/g/b channel:
  K/S = sum(a_i (1-R)^2 / 2R) / sum(a_i) with a_i = weight x strength, then
  R = 1 + K/S - sqrt((K/S)^2 + 2 K/S). Scratch names all start `pgm` (pagekit
  owns `pg`+word, the presets clobber `pk*`). Entries are checked even at
  weight 0; one live entry is returned as stored; no random draws. The
  presets get pigments through `pigcolor`/`pigcolors`, which produce the
  `[r g b]` arrays `/Colors`, `/HighlightColor` and `/ShadowColor` already
  validate. Since #356 `puparse` and `puhue` also accept a literal pigment name
  (`/Colors [ /sapgreen /cadmiumyellow ]`, `/HighlightColor /titaniumwhite`),
  resolved once by `pupig` straight from `Pigments`; a pigmix spec in a colour
  key raises `<preset>-colors-pigmix-spec-needs-pigcolors` (or
  `<prefix>-pigmix-spec-needs-pigcolors`), an unknown name
  `...-unknown-pigment-see-PigmentNames`. Tests are
  `tests/pigment.rs` plus two `%%SelfTest` blocks; the specimen is
  `examples/paintkit_pigment_demo.ps` (render at
  `docs/dev/design/paintkit_pigment_demo.png`). Retuning a pigment moves the pinned
  mixes in `reference_mixes_are_pinned`: change them on purpose.
- **`pktrowelplane` (issue #180) is a sibling of `pktrowel`, not a mode.** It
  runs `pktrowel` once per row across the current path's area and passes its
  own options dict straight through, so every `pktrowel` key keeps its meaning
  (the plane's own keys are `/Direction`, `/Overlap`, `/RowJitter`,
  `/AngleJitter`; `pktrowel` ignores unknown keys). Scratch names start `tpl`
  because `pktrowel` overwrites every `pt*` name on each row. The extent is
  taken from `flattenpath` + `pathforall` projected on the pull axis, not
  `pathbbox` under a rotated CTM. The edge is the clip (`clip` before the first
  row, inside a gsave that also restores the caller's path). Gotchas: `RowJitter`
  and `AngleJitter` default to values that cannot open a seam between rows (a
  first render had a bare full-height line at 20% of the row spacing); a dead
  lane from `/Scrape` is a bare track no neighbouring row covers unless
  `/Overlap` is above about 0.5; a `/Pressure` is read at 17 points of the
  row inside the area and the rows are spaced for the smallest |value|, in
  `[0.25, 1]` times the nominal band (issue #362, `notes/362-*.md`; the stream
  is restored with `rrand`/`srand` only when the proc moved it). Tests are `tests/pktrowelplane.rs` plus a
  `%%SelfTest` block; the specimen is `examples/paintkit_plane_demo.ps`
  (`docs/dev/design/paintkit_plane_demo.png`).
- **`pkbrushedge` / `pkfeather` (issue #347) brush a filled mass's edge.**
  Their own section ("Brushed edges") sits after the brush motions.
  `pkfeather` is a motion (replaces the path, paints nothing, one `frnd`
  draw per call and four per slot, slots at a sixth of `/Spacing` as in `pkpull`). The out
  side is decided once per subpath, never per stop: for a closepath'd
  subpath, seven probes just left of the walk are tested against artkit's
  `scpath` region of the whole path (nonzero, like `fill`), so holes of
  either winding and mirrored CTMs work; an open subpath faces `/Outward`
  by the summed normal. Signed area was rejected: it puts a hole's strokes
  into the mass. `pkbrushedge` paints the inward cuts first (sparser,
  `/InSpacing` 2, `/Overlap` mirrored) and the outward strokes last; inward
  cuts as dense as the outward strokes rule a pale band just inside the
  edge. A procedural `/Under` costs one `/Brush` call per inward stroke.
  Every gsave goes through `pegsave` so an error mid-call unwinds to the
  caller's level. Scratch prefixes `mf`/`pe`. Tests: the `%%SelfTest` block
  (guards plus a ring wound both ways and a ring under `1 -1 scale`); the
  specimen is `examples/paintkit_brushedge_demo.ps`
  (`docs/dev/design/paintkit_brushedge_demo.png`); cookbook recipe 10 uses it.
  **Overlapping blobs (issue #381):** with two or more closed subpaths a
  stroke is skipped where a pair of points either side of its anchor are both
  in the whole-path region (an edge hidden inside the others; asked again at a
  sixty-fourth of the step so a hairline hole is not mistaken for one), and
  the side vote votes over 28 places instead of 7. A
  single closed subpath never probes, so single outlines render byte-identically.
  **`/Mass` (issue #426)** is the pulled-out colour, in `/Under`'s three forms
  (unset: the current colour, the old code path). Both keys parse through
  `pecolkey` and a procedure is painted stroke by stroke through `pestrokes`
  / `pecolat` (guard names keep the key's prefix); a procedural `/Mass` costs
  one `/Brush` call per outward stroke, as a procedural `/Under` does per
  inward one, so even a constant procedure paints differently from the array.
  **Region lists (issue #456):** `/Under` and `/Mass` also take
  `[ [ region colour ] ... default ]` (mode 3 in `pecolkey`, parsed by
  `peregions`, looked up per stroke by `pereglook` through the same
  `pestrokes` / `pecolat`); a `{path}` region is built once per call inside
  its own gsave. A convenience over a procedure calling `scin` on a region
  built beforehand, which paints the same strokes byte for byte.
  `notes/456-pkbrushedge-region-under.md`.
  `notes/381-brushedge-hidden-edges.md`.
- **The landscape cookbook (issue #186) is `docs/guides/landscape-cookbook.md`;
  its snippets are the tests.** `tests/landscape_cookbook.rs` pulls every
  ```` ```postscript ```` block out of the markdown (first line `% recipe: <name>`),
  runs it in-process on a 360x240 page, and fails on an error, a lint finding, a
  dirty operand stack, a near-blank page, 5 s of CPU or a missing thumbnail
  (`docs/guides/landscape/<name>.png`, 2x). Edit a snippet in the markdown, then
  `COOKBOOK_WRITE_THUMBS=1 cargo test --profile ci --test landscape_cookbook`
  and look at the PNG; the test does not compare pictures. When a tool the
  cookbook names as pending lands (#180, #229, #230, #345, #346, #347),
  update the recipe in its "Tools not yet landed" table; when Evening Stream
  (#187, PR #348) merges, link its still from the cookbook.
- **Paintkit slices prove byte identity with `scripts/identity_check.sh
  BASE_WORKTREE [BIN] --control FILE [--gallery-still]`** (issue #263), not
  by hand. It renders every tracked `examples/`, `gallery/` and
  `selftest/drivers/` file that loads paintkit from both trees with one
  binary (PNG only, 72 dpi, gallery at 144 dpi = the committed stills'
  2x), about a minute. The base worktree must be at the branch's base
  commit. Exit 1 = a page differs or pscat errored; exit 2 = the negative
  control rendered identically, so the pages prove nothing. Write the
  control as a tiny driver using a key only the branch has.
  A change to the limit paths (`--max-time`/`--max-memory`/`--max-steps`,
  #604) acts only under those flags: pass them with `--pscat-args "--max-steps
  10000000"` (#724), which goes to the base, head and control renders alike.
  Since #303 it fits any lib change that must render identically:
  `--loader lib/<name>.ps` (repeatable, transitive through the libs built on
  it) or `--files LIST` picks the files, and multi-page output
  (`page-001.png`, ...) is compared page by page.
  Two-binary runs (`--base-bin/--head-bin`) also always compare the
  `selftest/drivers/image_*.ps` drivers (header `%%IdentityCorpus: always`,
  #776), the only tracked programs that call `image`, `colorimage` and
  `imagemask`, so an image-code change is checked whatever `--loader` was.
  **An interpreter (`src/`) change uses `--base-bin PATH --head-bin PATH`**
  (issue #335) instead of the shared binary: the base tree renders with the
  base binary (`scripts/build_base_bin.sh BASE_WORKTREE OUT`), the head tree
  with the head one, and the control must use behaviour only the head binary
  has. `scripts/bench_compare.sh` is the matching CPU-time guard.
  A file that fails identically in both trees (same nonzero exit, same log,
  same canvas) is reported `SKIPPED`, not `ERROR` (issue #504:
  `tw_proto.ps` needs an untracked generated `twglyphs.ps`), with a closing
  WARNING; a failure that differs in any way is still an ERROR, and a run
  that skips every file exits 1. A whole-corpus `--files` list of every
  tracked `.ps` therefore exits 0 on an unchanged tree.
- **A "collect stops, then draw runs" brush must not call the caller's
  `/Pressure` proc inside its per-lane/per-bristle loop.** A caller's
  proc is arbitrary code and may consume randomness (`{ frnd }` is a
  legal pressure profile), so a call count that scales with lanes
  couples texture to the pressure profile and breaks same-seed-same-
  picture. Resolve it once per stop into the collected record
  (`pktrowel`'s slot 6). The same discipline applies to every other
  draw in such a loop: keep the *number* of random draws fixed by the
  loop bounds alone, taking them whether or not they're used, or
  turning one artistic control silently re-rolls another's texture.
- **Ghostscript closes sub-2-pixel gaps in fills and clips** (its fill
  adjust). A fine texture built as a clip of many small shapes (a `pjcatch`
  at a small `/Weave`) renders solid in gs while pscat shows it. Guard
  `/.setfilladjust2 where { pop 0 0 .setfilladjust2 } if` inside the
  mark's `gsave` (`docs/dev/design/DRYMEDIA.md` 2.4). `-dGraphicsAlphaBits` doesn't
  help. `dkcatch` does this itself, just before its `clip`.
- **Dict `forall` order is stable, but it is not insertion order for
  names.** Non-name keys (integers, reals, booleans, array and dict keys)
  come back in insertion order (#277: each exotic entry carries a sequence
  number and `Dict::pairs` sorts by it; redefining keeps the slot,
  `undef` then `put` moves it to the end). Name keys come first, in the
  interned-id hash order: deterministic for a given program but not
  insertion order, because name lookups are the hot path and carry no
  sequence number. Before #277 the non-name half used a randomly seeded
  hash map and changed on every run (#258's symptom). `dkcatch` still
  keeps its own first-seen list (it predates the fix).
- **A dictionary never shrinks, and anything that walks it costs its
  size, not its length** (#1422). `undef` leaves the table at its largest
  size, so `pairs` (`forall`, `copy`, the host value copy) and the error
  backtrace's name scan pass over every empty slot. `capacity()` is no
  measure of that size after removals (tombstones are not free slots: a
  300,000-entry table read 363,000 of 458,752 once emptied, and the gap
  grows with the hash's clustering), so `Dict::undef` records the largest
  `capacity()` it saw, and `Dict::name_overhead` is that minus the live entries
  and minus what a table that only grew has (twice its length), so ordinary
  dictionaries are never charged.
  The host copy (`host.rs` `Walk::scan`) and the name scan
  (`snapshot_error_trace`, from a slot budget of its own, leaving the entry
  budget alone) charge it, four slots to a node or entry. Do not
  shrink on `undef` to fix this: the table size sets the `forall` order of
  name keys. `forall` and `copy` on a sparse dictionary are still not
  charged (steps stand for iterations there).
- tiny-skia `Transform::from_row(sx, ky, kx, sy, tx, ty)` matches the
  PS matrix order `[a b c d tx ty]` — `ops/matrix.rs` documents it;
  don't rediscover this the hard way.
- **artkit, paintkit, drykit, drychalk and drycharcoal define every procedure
  `} bind def`** (#307, #318, #326), and `tests/libbind.rs` fails for any procedure added without
  it. Ghostscript resolves each executable name in a procedure body at
  run time, and with several libraries loaded those lookups are what
  make gs slow (alpine_lake 30 s unbound, 10 s bound). A private scratch
  dictionary (the drychalk pattern) was tried for drykit and paintkit and
  is *slower*: a non-userdict dict on top of the dict stack costs every
  operator lookup about 30% more (`notes/307-*.md` has the numbers). The
  catch is that an operator redefined after a library loads no longer
  reaches its procedures; library names that are not operators are still
  late-bound where a procedure body writes them as a bare name (data such as
  `dkbudget` and `wkmaxsegs`, forward references, recursion). **A helper
  that is already defined when a body is scanned is reached as `//name exec`
  instead** (#1225): a caller's own `/shade` or `/mix3` on the dictionary
  stack can no longer shadow it (that was a `typecheck: shade` inside
  `pkliner`). So write `//helper exec` for a new call to an earlier
  procedure and keep state by name; `tests/lib_helper_shadowing.rs` fails on a
  bare name that the same file also reaches through `//`.
  `notes/1225-library-helpers-by-name.md` lists what stays by name and why.
  Redefining a converted helper such as `frnd` or `walkpath` no longer changes
  what a library does (a test that needs a stand-in overwrites the start of the
  procedure's array in place, `tests/paintkit.rs`'s
  `pre_walkpath_scans_refuse_...`, and only works because the stand-in is never
  meant to return).
  A library loaded without what its `@requires` line names fails at load, and
  says which library: `drykit needs (lib/paintkit.ps) run first` (#1455). The
  check is one line per prerequisite right under the tag (a `where` probe for a
  name the prerequisite defines, then `errordict /undefined get exec`), so it
  defines nothing and costs nothing after load. Add the line when you add a
  prerequisite to a `@requires` line, and a probe name for a new prerequisite
  library to `SENTINELS` in `tests/lib_requires_check.rs`, which checks every
  library's lines against its `@requires` line.
  drychalk's `dcscratch` private dictionary still pays once the library is
  bound (20% to 30% on its specimen), so it stays. drycrayon and the older
  kits are deliberately unbound: drycrayon gained under 1%, and the rest
  take 0.33 s or less in gs or cannot run there (no fonts), so there is
  nothing to win (`notes/318-bind-drychalk.md`). drycharcoal is bound too, but
  it gains little: 0.4% of the instructions on its specimen and, in one
  pair of runs, 3% on the Lincoln portrait in gs (`notes/326-bind-drycharcoal.md`).
- The retro bitmap faces (`lib/fonts/{phosphor,pinpoint,diode7,diode5}.ps`)
  leave exactly one name in the current dictionary, `pf-variant` (#1492):
  psanim calls it by that name from a private dictionary, so its name, form
  and place stay; `tests/retro_fonts.rs` checks nothing else leaks.
  `/Pinpoint-Sparse` (#1539) is a `pf-variant` of Draft carrying its own
  `/Cell 6`, `/Bitmaps` and `/Glyphs`; Draft and NLQ must stay
  byte-identical (psanim's films use them), and its name is written once,
  on its `pf-variant` line, until the owner settles the face names.
- Test Interps at 100×100; golden runs at 500×500/r72. Metric
  assertions use 1e-3 tolerances where the pen is f32.
- **Program output goes through `Interp::write_stdout`** (#252), not
  `println!`. `=`, `==`, `=only`, `==only` (#1413: Ghostscript's newline-less
  forms, one shared `print_top` in src/ops/misc.rs), `stack`, `pstack` and `print` call it
  (#1428: `=`, `stack` and `cvs` print an operator by name and a string's bytes
  raw, as gs does, and `format_real` spells an exponent `1e+20`/`1e-05`; the
  digits stay f64, `notes/1428-print-operators-gs-parity.md`); the wasm
  build turns on `capture_stdout` (a wasm32 module has no stdout) and
  `pscat.js` exposes the buffer as `ps.output`, which the playground
  shows. A new printing operator must use it too, or its output vanishes
  in the browser.
- **Printed stack and operand output is bounded (#703, #745)**: one writer,
  `Object::write_repr` in src/object.rs, spells every `==`-syntax value, so
  `repr()` (unbounded but for depth 32, `UNBOUNDED_LIMITS`), `==` and
  `pstack` (`OPERATOR_LIMITS`: depth 32, 1024 elements, 4096 bytes per
  string/name, 16 KiB per operand; `OPERATOR_STACK_BYTES` 32 KiB across the
  stack, then one `... truncated` line) and the `--pstack-on-error` dump
  (`stack_repr_bounded`, `STACK_DUMP_LIMITS`) cannot drift. `stack` cuts
  strings via `text_bounded`. `=` and `print` are deliberately not bounded
  (a program's own text output). The undefined/offending name in an error
  line is cut to `ERROR_NAME_LIMIT` (512) by `cap_text`. `cvs` and
  `format_real` digits are untouched. Notes: `notes/745-bound-operator-output.md`.
- **The npm package (`npm/`, #566) is that wasm build plus a JS API.**
  `scripts/build_npm.sh` runs `build_wasm.sh` and copies `web/pscat.js` in
  as `core.js`, so a change to the C ABI (`src/wasm.rs`) or to
  `web/pscat.js` ships in the package too: keep `npm/renderer.js` and
  `npm/index.d.ts` in step (the step cap is `maxSteps` / `frameMaxSteps` /
  `stepsUsed`, #1223: `begin()` always re-arms the module instance's cap (kept
  across programs), 0 when the option is absent, so a cap never leaks into the next program), and run the `npm` workflow's steps
  (`build_npm.sh --pack`, `npm test` in `npm/`, `cargo test --test wasm`,
  `test_npm_tarball.sh`). The standard 35 are compiled in (#757: the
  Liberation core plus `fonts/base35/`, `font::EMBEDDED`); fonts beyond
  them reach wasm only through `ps_add_font` (`font::register_font_bytes`),
  keyed by font pack file stem like the disk catalog. A pack face not added
  that way gets the same stand-in as native (#728) and its note, worded for
  `addFont`, goes to `Interp::font_warnings` (no stderr in wasm):
  `ps_warnings_*` in `src/wasm.rs`, `Renderer.warnings` in npm (#750);
  `PostScriptError.warnings` and `web/index.html` show them too (#804);
  `site/playground.html` does too, in an amber `#warn` line (#829).
  `npm/pscat.global.js` (#1025) is generated by
  `scripts/build_npm_global.mjs` from `web/pscat.js` plus `npm/renderer.js`
  (a classic script defining the `pscat` global; the generator fails if a
  source gains an unknown export or module syntax, so a new export in either
  file needs a line there), and `npm/test/global.test.mjs` loads it as a
  classic script. A new `Renderer` method needs no change.
  The script is also a release asset (#1108): `release_stages.py manifest
  --npm-from` unpacks `pscat.global.js` from the npm tarball into `dist/`
  (the same bytes as npm), `npm/global.d.ts` types the `pscat` global (opt-in:
  `pscat/global`), and a new member of the global needs a line in that file
  (`global.test.mjs` compares the two). GitHub serves release assets with no
  CORS headers: `<script src>` works, `fetch` of the wasm does not
  (`notes/1108-global-js-release-asset.md`).
  Vector output (#1003) is opt-in at begin (`ps_begin_vector` flags,
  `{ svg, pdf }` in JS) and reuses the CLI's recorders, including the
  DSC `/Info` scan, so its bytes equal `pscat --svg`/`--pdf`:
  `wasm_vector_output_matches_the_cli` in `tests/wasm.rs` holds that, and
  a change to what the CLI does around the recorders (src/main.rs) must be
  mirrored in `ps_begin_vector`. It started as PSCatLabs/print-shop's
  adapter patch; print-shop has run on this ABI since its #16, and on a
  published pscat package (not a clone) since its #28. Release-status
  sentences go stale: `docs/guides/when-to-use-pscat.md`,
  `site/when-to-use.html` and `docs/guides/browser.md` say SVG/PDF from wasm
  are in 0.7.0 (first in the 0.7.0-rc.4 pre-release) and on npm (#1007);
  recheck them when a release changes that.
  `npm/package.json` moves in lockstep with
  `Cargo.toml` (`release_stages.py bump-manifests`; a test fails if they
  differ), and the release publishes the tarball `verify` packed
  (docs/dev/RELEASING.md). Something new embedded in the wasm shows up as
  a size-budget failure in `build_npm.sh`.
  `Renderer.pageCount()` (#1011, `ps_page_count`) uses the rule `svg_pages`
  and `pdf_document` finish a document by (shown pages, plus the live one if
  it holds art or is the first), so it equals `svgPages().length`; keep it so.
  `index.js` (the browser entry) in Node fails on its `file:` fetch with an
  error naming `node.js` (#1085); `pscat/node.js` is an export for choosing
  the Node entry. `notes/1085-npm-node-entry-and-page-count.md`.
- **The browser build has a step cap, off until a page sets it** (#1210,
  `notes/1210-playground-step-limit.md`). `ps_set_max_steps`
  (`Pscat.maxSteps`) caps steps from now on, for the program in progress and
  the ones begun after; `ps_steps_used` (`stepsUsed`) reads the count. A
  wasm module has no clock, so this is the only thing that stops one
  operator draining a decompression bomb (decoded filter output is a step
  per KiB, #1187), and only a *per-call* cap does: `site/playground.html`
  re-arms 500,000 steps before every `step()`, since a whole-program cap
  that lets the heaviest piece finish (84 million steps) is hours of drain
  at 90,000 KiB a second. `tests/wasm.rs` reads that number from the page
  and drains a bomb under it, so changing the constant keeps the test
  honest. The CLI, npm and `Pscat` defaults are unchanged (no cap). A
  `maxSteps` option on the npm `Renderer` is not done.
- **The standard 35 are all compiled in (#757), but not all in
  `BUILTINS`.** The twelve Liberation faces are builtins (fixed FIDs,
  StandardEncoding, `FontName` = the PostScript name). The other 23
  (`fonts/base35/`, `font::EMBEDDED`) register as catalog faces on first
  use, after the disk lookup, so they keep the encodings and `FontName`
  the `texgyre`/`extras` packs gave them; routing them through
  `BUILTINS` would break Symbol's encoding and every render that names
  them. `fonts/base35/` is in the crate's `include`; `fonts/catalog/` must
  never be (`scripts/check_licences.py package`).
- **The Learn page's examples are files** (#252): `site/learn/NN-name.ps`,
  plus `NN-name.out` with exactly what it prints. `site/learn.html` names
  them with `<!--@example NAME "alt text"-->` markers that
  `scripts/site_examples.py` expands at build time; `tests/learn.rs`
  checks each against its `.out` in pscat and in gs, and
  `scripts/check_learn_examples.mjs` (run by `build_site.sh`) in the wasm
  build. Change an example's output and you must change its `.out` and
  the prose around it. `playground.html?example=learn/NAME.ps` is how
  the "Try it" links open them.
- **The front page's `pscat chalk` boards are a list plus a build step**
  (#849). `site/chalk/boards.json` holds each board's id, LaTeX and extra
  flags; `scripts/site_chalk.py render` draws them with the release binary
  into `_site/assets/chalk/` (the exact argv the page prints), and `expand`
  fills `<!--@chalk-showcase-->` in `index.html` with a figure and the
  `shlex`-quoted command per board, before `site_pages.py` runs. No PNG is
  committed, so the boards re-render with every renderer change. The
  README's picture is `assets/chalk/quadratic.png` on the Pages site (an
  absolute URL, as crates.io needs; the crate's `include` has no images).
  Add a board by adding an entry; `tests/site.rs` checks each is drawn.
- **`tests/site.rs` builds into its own scratch dir** (#767). `build_site.sh`
  wipes and rebuilds its output directory, so two runs in one worktree (the
  gate beside a hand-run `cargo test`) used to delete each other's `_site/`
  and fail with "examples no page shows". The test now sets
  `PSCAT_SITE_OUT` (a `common::scratch_dir`) and `PSCAT_BIN` (its own
  `CARGO_BIN_EXE_pscat`, so the script skips `cargo build --release`); both
  default to the old behaviour for CI and the Pages workflow. Run
  `build_site.sh` by hand with the defaults and it still writes `_site/`.
- **`screct`/`scpath` stamp their region, and `scin` trusts the stamp**
  (#503, `notes/503-artkit-scin-region-stamp.md`). `/Checked` holds the very
  array in the region's `/Edges` (path) or `/BBox` (rect); `scin` skips its
  whole-region check (`scregionvet`) when `eq` says so, and checks a
  hand-built or copied-and-edited region on every call. Don't make the stamp
  point back at the region dict: pscat dicts are `Rc`, a self-referencing
  one is never freed, and 20000 `scpath` regions cost 220 MB. A built
  region's array edited in place after the build keeps the stamp
  (`region /Checked undef` re-arms it). `siinside` has no check; paintkit's
  direct callers are #526.
- **A new `docs/guides/*.md` guide must be added to `site/llms.txt`** (#1125).
  `check_site_links.py` (run by `tests/site.rs`, `site-check.yml` and
  `pages.yml`) fails when a guide is not linked there, or when any link in
  that file is dead. Its links to Markdown use
  `raw.githubusercontent.com/PSCatLabs/pscat/main/...`; the checker accepts
  only a `main` ref, and checks them against the checkout, so a link to a file
  that is not yet on `main` passes in the PR and resolves after the merge.
  See `notes/1125-llms-txt.md`.

## Verification checklist before calling any future stage done

```sh
cargo test --profile ci  # all suites, golden included (needs gs installed);
                         # optimized + debug-assertions, what CI runs (#204)
cargo clippy --all-targets
cargo fmt --check
./scripts/selftest.sh                     # PS-native checks (no gs, no Rust)
cargo run -- examples/postcard.ps         # watch it draw
./gallery/show.sh --live                  # the fun regression suite
```
