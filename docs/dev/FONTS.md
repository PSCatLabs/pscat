# FONTS.md — font architecture (Stage 6; catalog addendum, Stage 18)

The `docs/archive/ROADMAP.md` Stage 6 item 1 writeup: how fonts plug into the object
model, the execution machine, and the rendering pipeline. Like
`docs/dev/ARCHITECTURE.md`, this documents the decisions that are expensive to
reverse; cheap-to-change details are marked as deferrals.

## The shape of the problem

PostScript fonts are *dictionaries*. Programs do `/Helvetica findfont
12 scalefont setfont`, but they also do `font /FontMatrix get`, copy
font dicts, swap `/Encoding` arrays wholesale, and define brand-new
fonts whose glyphs are PostScript procedures (`Type 3`). So a font
cannot be an opaque Rust value: **the font dict the program sees must be
a real `Dict`**, and the interpreter must treat its contents as the
source of truth wherever the PLRM says programs may replace them
(`Encoding`, most of all).

At the same time, glyph *outlines* for the standard names come from
font files, which are a Rust-side parsing concern the object model
should never see. The design problem is the seam between those two
worlds.

## Decision 1 — outline source: bundled Liberation TTFs via `ttf-parser`

Per the roadmap: bundled open fonts mapped to the standard names is v1;
Type 1 parsing is its own later line item (Stage 6 task 6).

- **Liberation Sans / Serif / Mono** (SIL OFL 1.1) are *metrically
  compatible* with Helvetica, Times, and Courier — the same advance
  widths, which is what layout code depends on. Twelve faces cover the
  regular/bold/italic/bold-italic variants of all three families —
   12 of the standard 13 base fonts.
- The TTFs live in `fonts/` in the repo (~2.8 MB total, license file
  alongside) and are compiled in with `include_bytes!`, so the binary
  stays self-contained — no runtime font discovery, no system font
  dependency, reproducible rendering everywhere.
- **`ttf-parser`** does the parsing: pure Rust, zero-copy, no
  rasterizer (we already have one), outlines delivered through an
  `OutlineBuilder` callback that maps 1:1 onto our path segment types.
- **Symbol has no metric-compatible open TTF**; it is *not* mapped in
  v1. `findfont` on `/Symbol` (or any unknown name) substitutes
  Liberation Sans rather than raising `invalidfont` — Ghostscript-style
  substitution keeps found files running, which is this project's
  priority. Documented deviation; a real Symbol source (URW Standard
  Symbols, Type 1) can ride in with the Type 1 work. *(Superseded in
  Stage 18: the runtime catalog maps `/Symbol` and `/ZapfDingbats` to
  the URW OTFs — see the addendum below.)*

## Decision 2 — the font dict / Rust seam is `FID`

`definefont` in real PostScript installs a `FID` (fontID-type) entry in
the dict. We use the same slot as our seam:

- A **font registry** owns the Rust-side glyph sources. v1: a static
  table of the 12 bundled faces (name, style, `&'static [u8]`).
  `FID` in the font dict is an **integer index into the registry**.
- The registry hands out glyph outlines and advances through one
  interface (`GlyphSource`), so Type 1 (parsed from program data) and
  Type 42 sources slot in later as new registry entry kinds without
  touching `show`.
- `ttf_parser::Face` borrows the byte data it parses, which makes
  storing it alongside owned bytes a self-referential struct. We
  **re-parse the `Face` per `show`/`stringwidth` call** instead —
  parsing is table-directory validation, microseconds — and let the
  Stage 6 glyph-cache task (#7) measure whether a per-glyph path cache
  makes even that irrelevant.

Deviation, documented: `FID` has type `integertype`, not the PLRM's
`fonttype`. Nothing in found code inspects the type; adding a distinct
`Value` variant for it would touch the object model for zero behavior.
If a conformance suite ever cares, that's the escalation path.

## Decision 3 — what `setfont` caches vs. reads live

`setfont` validates the dict and snapshots what the PLRM treats as
fixed at set-time; `show` reads the rest live:

- **Cached in `FontState` at `setfont`:** the dict handle, the `FID`,
  and the composed `FontMatrix` (as an `[f64; 6]`). The PLRM says
  mutating `FontMatrix` after `setfont` has no defined effect, and
  caching it keeps the per-glyph transform arithmetic allocation-free.
- **Read live from the dict at each `show`:** the `/Encoding` array.
  Re-encoding a font — the single most common font-dict surgery in
  found files — therefore just works, even when done after `setfont`.

`FontState` lives in `GraphicsState` (new `font: Option<FontState>`
field), so `gsave`/`grestore` snapshot the current font for free and
`currentfont` is a field read. `FontState` is defined in a new
`src/font.rs`; `gfx.rs` gains an import of it (module-level cycles are
fine within a crate, and `gfx` stays ignorant of everything except the
type's existence).

## Decision 4 — glyphs render through the existing path pipeline

`show` per glyph:

1. byte → `Encoding[byte]` (live dict read) → glyph name.
2. glyph name → `GlyphId`: try the face's `post`/CFF name table
   (`glyph_index_by_name`); fall back to an Adobe Glyph List subset
   (name → Unicode → `cmap`). Missing glyphs render as `.notdef`
   (conventionally blank) and still advance. On the standard 35 the advance is the `space` glyph's
   (278 Helvetica, 250 Times, 600 Courier, ...), as in Ghostscript, not
   the face's own wide `.notdef` box (#1115).
3. Outline points go **glyph units → font space → user space →
   device space**: scale by 1000/upem into the Type 1 convention
   (so bundled font dicts carry the familiar
   `FontMatrix [0.001 0 0 0.001 0 0]`), then through the composed
   FontMatrix, then translate to the current point, then the CTM.
   One affine composition per glyph; the outline callback feeds
   device-space segments straight into a `PsPath`.
4. The glyph path is filled with the current color through the normal
   paint path (clip mask included), **without disturbing the current
   path**; the current point advances by the glyph's transformed
   advance vector. Rotated/sheared text falls out of the CTM step;
   `makefont` with a shear matrix falls out of the FontMatrix step.

`stringwidth` runs steps 1–3 accumulating advances only. `charpath`
runs 1–3 but *appends* to the current path instead of painting —
the "text as clipping/stroking geometry" idiom. (v1 treats the
`bool` operand's false/true variants identically — outline fonts have
no separate stroke-path form worth distinguishing; documented.)

## Decision 5 — `FontDirectory`, `findfont`, and the operator set

- `FontDirectory` is a real dict in systemdict. The 12 built-in names
  (plus aliases) are **materialized lazily**: `findfont` on a known
  built-in name builds the font dict on first use (constructing 13×256
  encoding arrays at interpreter startup would be pure waste for
  non-text programs), then installs it in `FontDirectory` so repeated
  `findfont` returns the *same* dict, per the PLRM.
- Built-in font dicts contain: `FontType 42`(TrueType outlines — hidden
  behind the registry either way), `FontName`, `FontMatrix
  [0.001 0 0 0.001 0 0]`, `Encoding` (a fresh 256-element
  StandardEncoding array per font dict — each font must own its
  Encoding so re-encoding one font can't poison another), `FontBBox`,
  `PSCatFace` (the registry index again, see the next bullet) and `FID`.
- `scalefont`/`makefont` make a **shallow copy** of the dict (entries
  shared — including the `Encoding` array object, per the PLRM; only
  `FontMatrix` is replaced) and compose the matrix: glyph space → old
  FontMatrix → supplied matrix. `scalefont s` ≡ `makefont
  [s 0 0 s 0 0]`, and is implemented as exactly that. The
  "each font owns its Encoding" rule above is about *distinct built-in
  fonts*; scaled copies of one font sharing their parent's Encoding is
  spec behavior.
- `definefont` adds `FID` (registry passthrough if the dict already
  came from a built-in — the re-encode-and-redefine idiom — or a
  substitute FID otherwise), installs into `FontDirectory`, returns
  the dict. The PLRM's idiom copies every entry *except* `FID`; a real
  Type 42 copy keeps its face through `sfnts`, ours had nothing and came
  out Helvetica (#1022). So built-in dicts also carry `/PSCatFace`, the
  registry index, which the copy keeps: `definefont` takes a missing
  `FID` from it when it names a loaded face (`font::face_entry_fid`), and
  substitutes otherwise. `FontName` can't serve, since the idiom often
  renames it. Type 3 dicts (`BuildChar` present, no outline source) are
  accepted and stored but glyphs error `invalidfont` at `show` time
  until task 5 lands.
- Operator set for tasks 2–4: `findfont scalefont makefont setfont
  currentfont definefont selectfont show ashow widthshow awidthshow
  stringwidth charpath` plus the `StandardEncoding` /
  `ISOLatin1Encoding` systemdict arrays. (`selectfont` is Level 2 but
  ubiquitous in found files and one line here.)
- `glyphshow` (Level 2, #1023) is a one-glyph `Frame::Show` whose name
  replaces the Encoding lookup: outline faces resolve it like an encoded
  name (`post` table, then AGL → `cmap`, Unicode-mode faces included),
  Type 1 looks it up in `CharStrings` (`.notdef` fallback), Type 3 hands
  it to `BuildGlyph`. A `BuildChar`-only Type 3 font gets the first
  Encoding slot holding the name, else 0 (Ghostscript's behaviour; the
  PLRM defines glyphshow through `BuildGlyph`). Name operand only, as in
  gs: a string is a typecheck.
- `xshow`, `yshow`, `xyshow` and `cshow` (Level 2, #1180) are more
  `Frame::Show`s; see Decision 6. The numbers of the first three are an
  array or an encoded number string (PLRM 3.14.5, `src/numstring.rs`).

## Decision 6 — the show family is an execution-stack frame

*(Task 5 implemented this; tasks 2–4 originally shipped `show` as a
synchronous operator, which the frame subsumed.)*

Every show variant (`show` family, `stringwidth`, `charpath`, `kshow`)
pushes a **`Frame::Show`** onto the execution stack and returns; the
machine then processes **one glyph per step**:

- **Outline glyphs** paint synchronously within a step (the per-glyph
  engine from tasks 2–3, unchanged).
- **Type 3 glyphs** open a *sealed glyph context* — a full
  graphics-state snapshot plus gsave-stack watermark, the CTM set to
  glyph space at the pen, a fresh path — and yield to the font's
  `BuildGlyph` (preferred, gets the encoded name) or `BuildChar` (gets
  the code) as an ordinary procedure frame. When it finishes, the
  context is restored no matter what the procedure did to the graphics
  state, and the pen advances by the `setcachedevice`/`setcharwidth`
  width through FontMatrix and CTM. Unwinding (`stop`, an uncaught
  error) seals open contexts too; `exit` can't cross a show
  (`invalidexit`).
- **`kshow`** yields to its proc between character pairs with both
  codes pushed; the pen is re-read from the current point afterwards,
  so the proc can kern (that's the point) — or even change the font.
- **`xshow`/`yshow`/`xyshow`** (#1180) are `show` with a
  `Displacements` list: after each glyph the pen moves by the next dx,
  dy or dx dy in user space, and the glyph's own width is ignored. Every
  check runs before anything paints, in Ghostscript's order: both
  operand types, an encoded string's header and count, too few numbers
  for the glyph count (`rangecheck`; the count is `font::glyph_count`,
  so a Unicode-mode font counts UTF-8 scalars), the current point, then
  the values: every array element a number (`typecheck`, unused ones
  too) and every encoded real finite (`undefinedresult`). The count can
  be taken up front because nothing can change the font mid-show: there
  is no kshow proc, and a BuildChar's `setfont` is rolled back.
- **`cshow`** (#1180) runs in `ShowMode::Width`: each character is
  measured (a Type 3 BuildChar runs with painting suppressed, as for
  `stringwidth`), then the proc is called with `code wx wy`. Nothing
  paints, no current point is needed and it never moves. The proc sees
  the base font, which without composite fonts is the current font; it
  is set again after every call, at the end, and by `ShowCtx::cleanup`
  when a `stop` or an error leaves the proc, all as in Ghostscript. Like
  gs, the operands may come in either order (`string proc cshow` too).

Why frames make everything easy: the frame runs to completion *before
the token after the operator*, so `stringwidth` pushing its results at
frame-pop preserves program order exactly; nested shows inside
BuildChar are just frames above frames; and the live window gets
glyph-by-glyph rendering for free.

`stringwidth`/`charpath` on Type 3 fonts execute the glyph procedure
with **painting suppressed** (a counter on `Gfx`, since shows nest) —
that's where a Type 3 width comes from, per the PLRM. `charpath` on
Type 3 advances without contributing outlines (capturing BuildChar's
paints as paths is not attempted; documented deviation).

## What "done" looks like for tasks 2–4

- `(Hello, LaserWriter) show` paints through the live window and
  `--png`, in all 12 faces, at any size/rotation/shear, clipped and
  colored like any other fill.
- `stringwidth` returns Helvetica/Times/Courier-compatible metrics.
- Re-encoding idiom from the PLRM (copy dict, swap `/Encoding`,
  `definefont`) renders the remapped glyphs.
- `charpath` feeds `clip`/`stroke`/`pathbbox`.
- Tests: eval tests for dict plumbing and metrics, pixel tests for
  `show` ink coverage and re-encoding, a golden-style example. The gs
  cross-check compares *coverage*, not glyph shapes — Liberation and
  gs's URW faces are metric-compatible, not shape-identical.

## Deferred, explicitly

- **Type 1** (task 6) — waits on `eexec`/charstring parsing (Stage 7's
  file machinery helps).
- **Glyph cache** (task 7) — measure first; the re-parse-per-show
  choice above is the thing it would obsolete. For Type 3, a cache
  keyed on (font, size, glyph) is what would make `setcachedevice`'s
  bbox meaningful.
- **`charpath` capturing Type 3 outlines** — see Decision 6.
- **FontID as a distinct object type** — see Decision 2.
- **Symbol** — substituted, not mapped; revisit with Type 1.
- **Composite (Type 0) fonts, CID fonts, `composefont`** — Level 2/3
  machinery (CMap and CIDFont resources, Type 0 decoding in `show`).
  `findencoding`, `rootfont` and `undefinefont` exist (#1272,
  `notes/1272-composite-font-operators.md`); `rootfont` gives the Type 0
  font inside its `cshow` procedure (#1657), else the current font. CMap resources and the
  CIDInit procedure set exist (#1655, `src/cmap.rs`,
  `src/ops/cidinit.rs`): a CMap's `CodeMap` decodes a string to CIDs as
  gs does, for `show` to use once CIDFonts (#1656) and `composefont`
  (#1657) land (`notes/1655-cmap-resources.md`). The `CIDFont` category
  exists (#1656, `src/font/cidfont.rs`): `CIDFallBack`, gs's CJK
  substitute, and a CIDFont of each of `NotoSansKR-Regular` and
  `NotoSansJP-Regular`, all CIDFontType 2 with the `Adobe-Identity-0`
  collection, so a CID is the face's glyph index
  (`cidfont::glyph_for_cid`, the seam #1657 draws by). A dict is built
  from its catalog face on the first `findresource` (the read is charged);
  `resourcestatus` and `resourceforall` read no face. `setfont` takes a
  CIDFont, the show family refuses it (`typecheck`, as gs), and `cid
  glyphshow` draws by CID (#1657). Program-defined
  CIDFontType 0/2 fonts (gs's `.buildcidfont` checks, `StartData`) and the
  Adobe orderings (Japan1, Korea1: CID to Unicode to the face's `cmap`) are
  still to come (`notes/1656-cidfont-resources.md`).
- **Type 0 fonts (`FMapType` 9) and `composefont`** (#1657,
  `src/font/composite.rs`, `notes/1657-composefont.md`). `composefont`
  builds gs's dict (`FontType` 0, `FMapType` 9, `CMap`, `FDepVector`,
  `Encoding`, `WMode`, ...; no `OrigFont`) and files it as `definefont`
  does. `setfont` recognises a Type 0 dict with `FMapType` 9 and a built
  CMap (`FontState::composite`, behind an `Rc`); any other Type 0 dict keeps
  the stand-in face. `show` and its family decode one code a step through
  `CMap::decode_next`, charging the lookup's work a step per record and
  entry visited, and draw the CID through `cidfont::glyph_for_cid` with the
  descendant's `FontMatrix` composed with the Type 0 font's, its linear part
  divided by 1000 (a CIDFont glyph space is one unit an em; the painter
  takes 1000). A no-glyph tail and a code nothing maps draw CID 0, as gs.
  `widthshow` compares the whole code (any integer), `cshow` hands its
  procedure the code's last byte with the scaled descendant as the current
  font (`rootfont` gives the Type 0 font there), `kshow` is `invalidfont`,
  `xshow` counts codes. The glyphs paint as a catalog face's do, so PDF
  output embeds them as a subset with `ToUnicode` text and SVG draws
  outlines; the character a glyph draws comes from the face's `cmap` read
  backwards once per face (`composite::char_of_glyph`, charged), for PDF
  text and the page's recorded text. Not yet: vertical writing (`WMode` 1
  draws horizontally), base-font descendants (`invalidfont`), `usefont`
  and other `FMapType`s.

## Stage 18 addendum — the runtime catalog

Stage 18 widened the registry without touching the seam: `findfont`
still hands `show` an `FID`, but the integer space now extends past
the twelve builtins into a **runtime catalog** loaded from
`fonts/catalog/` on first use.

- **Resolution order** (`font::resolve`): builtin names → an alias
  table (the rest of the standard 35 — Palatino, Bookman,
  NewCenturySchlbk, AvantGarde, ZapfChancery, Helvetica-Narrow,
  Symbol, ZapfDingbats — plus a few shorthands like `/Garamond`) →
  a case-insensitive file-stem scan of `fonts/catalog/*/`, with a
  `-Regular` fallback so a bare family name means its regular cut →
  the Stage 6 substitution, unchanged. wasm builds have no
  filesystem and stop at the builtins.
- **Never compiled in.** Catalog bytes are read at findfont time,
  leaked (`Box::leak`) so the parsed `Face<'static>` matches the
  builtins' shape, and registered once per process — bounded,
  process-lifetime, the systemdict-cycle doctrine. The binary and
  the ~5.5 MB wasm are unchanged by however many faces the catalog
  holds.
- **CFF just works**: the TeX Gyre and URW faces are CFF-flavored
  OTFs; `ttf-parser` outlines them through the same
  `outline_glyph`/`PathSink` pipeline as the builtins' glyf tables.
- **Encodings**: catalog dicts get StandardEncoding except
  StandardSymbolsPS and D050000L, which carry SymbolEncoding and
  DingbatsEncoding (`src/encodings.rs`: dumped from Ghostscript, then
  checked against PLRM 3 Appendix E.12 for Symbol and Adobe's ZapfDingbats
  table for Dingbats, #563) so `(a)` in `/Symbol` is α, per the PLRM.
- **Discovery**: `$PSCAT_HOME` (or `$PSCAT_ROOT`), the per-user data
  directory, the exe's directory, the checkout (debug-assertion builds
  only), then the cwd (`paths::catalog_dir`; the full order is in
  `docs/guides/getting-started.md`, "Where pscat finds its files").
  `pscat --fonts` lists everything reachable, then `#` lines: one
  `# font-search override|pack-dir exists|missing <path>` per directory
  searched, in lookup order (`fontpacks::search_dirs`, built on
  `Roots::catalog_dirs_with` and `pack_dirs`, so it cannot drift from the
  real order), so a dropped-in font that is not picked up can be traced to
  the directory pscat did not look in (#1113).
- **Font packs (#599)**: outside a checkout the catalog arrives as
  downloadable packs (`src/fontpacks/`, `pscat fonts install`), unpacked
  to `<root>/fonts/packs/<pack>/` in the same `<Family>/<file>` layout.
  `catalog_fid` scans every `fonts/catalog/` override first, then the
  installed packs (`fontpacks::font_dirs`); the first file found wins.
  `fonts/packs.json` (compiled in) maps every catalog file to its pack,
  so a pack face that is on no disk stands in as the closest built-in
  face with one stderr note naming the pack (`font::resolve`,
  `font::stand_in_for`; #728 replaced the `invalidfont` this used to
  raise); names no pack lists substitute Helvetica silently. Release procedure: `docs/dev/RELEASING-FONTS.md`.

- **The standard 35 compiled in (#757)**: the 23 TeX Gyre and URW faces
  behind the alias table moved out of the catalog into `fonts/base35/`
  and are embedded (`font::EMBEDDED`, `include_bytes!`, native and wasm).
  They are not builtins: `font::embedded_fid` registers one through
  `register_face` under the pack file's stem the first time a name needs
  it, exactly as a disk file of that stem would load, so `FontName`, the
  Symbol/Dingbats encodings and the pixels are what the `texgyre` pack
  gave. It runs after the disk lookup (an override or installed pack of
  the same stem still wins) and before the stand-in. `--fonts` and
  `--capabilities` list them as `builtin`. Cost: +3.3 MiB binary and
  wasm, +1.7 MiB crate. The `texgyre` pack is retired
  (`fontpacks::RETIRED_PACKS`); `pscat fonts install` skips it with a
  note.

`fonts/catalog/README.md` is the curated manifest with licenses;
`examples/font_catalog.ps` renders the specimen sheets. The library
of *programmatic* faces lives on in `lib/fonts/` (seven now: Neon,
Marquee, Constellation, Lapidary, Circuitry, Stitchwork, Confetti).

## Post-roadmap addendum — Unicode-mode catalog faces (Korean, Japanese, Thai)

Every face above — builtins and catalog alike — is byte-oriented:
`show` reads one byte, looks it up in a 256-entry `Encoding` array to
get a glyph name, and resolves that name to a glyph id. That ceiling
is structural, not incidental (`ShowCtx`'s codes were, until now,
literally the string's raw bytes). Thai's ~90 codepoints fit under it;
Hangul (11,172 precomposed syllables) and Japanese kanji (thousands)
do not, by two orders of magnitude. Real, general support for those
scripts is Type 0/composite/CID fonts — still explicitly out of scope
(Decision 5, Deferred list above).

Instead, three catalog faces — **Noto Sans KR, Noto Sans JP, Noto Sans
Thai** (SIL OFL 1.1, `google/fonts`) — get a **documented, narrow
deviation**: a new `CatalogEncoding::Unicode` variant (`src/font.rs`),
assigned by file stem in `load_catalog_face` alongside the existing
Symbol/Dingbats special cases. When the font in effect at `begin_show`
is Unicode-mode (`font::is_unicode_font`, keyed on `FID` — so derived
dicts from `scalefont`/`makefont`/the re-encoding idiom stay
Unicode-mode too, since FID is the seam per Decision 2), `ShowCtx`
decodes the string as UTF-8 into Unicode scalars instead of raw bytes,
and each scalar maps straight to a glyph via the face's `cmap`
(`unicode_glyph`), skipping Encoding/glyph-name resolution entirely.
Byte-mode fonts are untouched — same bytes, same `Encoding` reads,
same `outline_glyph` path (the two now share the actual paint/measure
math via `paint_resolved_glyph`; only glyph-id resolution differs).

Consequences, by design:

- **`(가나다) show` just works** in a UTF-8-saved `.ps` file on a
  Unicode-mode font — no per-document byte-remapping, no `uniXXXX`
  Encoding surgery. Latin text in the same string works too (Noto Sans
  covers it), so scripts can mix within one `show` call as long as the
  one active font covers all of them.
- **`/Encoding` is vestigial on these three dicts.** It's still a
  well-formed `StandardEncoding` array (dict-shape consistency,
  `dup length dict copy` idioms keep working structurally), but `show`
  never reads it for a Unicode-mode font — the classic re-encoding
  idiom (copy dict, swap `/Encoding`, `definefont`) has no effect here.
- **`kshow`'s proc** now receives the actual Unicode scalars of the
  surrounding pair, not byte-truncated values — strictly additive for
  existing byte-mode text (values under 256 are unaffected).
  `widthshow`/`awidthshow`'s `char` operand stays capped at `u8`
  (`pop_char_code`, `src/ops/font.rs`): its one real use — widening
  space (code 32) to justify a line — is well under 256 regardless of
  font, so there was no case for admitting codepoints past 255 there.
- **No shaping.** Glyph advance is still the bare `hor_advance` used
  everywhere else — no GPOS/mark-attachment. Thai's above/below
  combining vowel and tone marks stack using their own advance widths,
  not shaped attachment; visually adequate for short strings, not a
  substitute for a real shaper.
- **Variable-font pinning.** Noto Sans KR/JP ship only as variable
  TTFs whose *default* named instance is Thin (wght 100), not Regular
  — confirmed via the `fvar` table, not assumed. `load_catalog_face`
  pins `wght` to 400 (clamped to the face's axis range) for any
  variable-font catalog entry, and uses the file stem as `FontName`
  for Unicode-mode faces rather than the name table's PostScript name
  (which stays "…-Thin" regardless of the pinned instance — it's a
  static string, not recomputed from variation coordinates). This is a
  general policy, not special-cased to today's three files: any future
  variable-font catalog addition gets the same Regular default.
- **`.ttc` is now a recognized catalog extension** (`catalog_fid`'s
  scan and `available_fonts()` both accept `.ttf`/`.otf`/`.ttc`), but
  `load_catalog_face` always parses face index 0 — there's no naming
  convention for picking a different face out of a collection, so a
  multi-face `.ttc` only ever exposes its first face. Verified against
  a synthetic two-face `.ttc` (built with `fonttools`, not checked in):
  face 0's outlines render correctly. One caveat that verification
  surfaced: `face.names()` came back empty for the synthetic
  collection's sub-face, so `FontName` fell back to the file stem
  rather than the face's own PostScript name — cosmetic only, but
  means a real bundled `.ttc` should have its `FontName` spot-checked
  rather than assumed. No collection is bundled today.

A fourth Unicode-mode face, **Nanum Brush Script** (issue #5), gives
Korean a second option with a handwritten/brush-calligraphy look
rather than Noto Sans KR's plain sans — same mechanism, no new code
beyond the `CatalogEncoding::Unicode` match arm. It's a static font
(no `fvar` table), so the variable-font weight-pinning above doesn't
apply to it.

Tests: `tests/catalog.rs`'s Unicode-mode section — resolution by file
stem, ink-coverage rendering for Hangul/kana-kanji/Thai/Nanum Brush
Script, `stringwidth` scaling, ASCII+Hangul mixed in one string, and a
`kshow` test asserting the proc sees Unicode scalars rather than
byte-truncated codes. The existing byte-mode suite (this file's tasks
2–4, Stage 18's addendum) is the regression gate — it must keep
passing unchanged, since it's what would catch a mistake that let
UTF-8 decoding leak into StandardEncoding/ISOLatin1Encoding text.

`examples/international_text.ps` is the specimen for this addendum.

## Post-roadmap addendum — Unicode-mode Type 3 BuildChar (issue #6)

The Unicode-mode addendum above only ever covered *bundled TrueType*
faces: `show` decodes UTF-8 and maps each scalar to a glyph id via the
face's `cmap`, which has nothing to do with Type 3 dicts (procedural
fonts with no outline source, `FID < 0`). Issue #6 wanted a genuinely
*procedural* Hangul face in `lib/handscript.ps`'s style — jittered
stroke skeletons, not bundled outlines — which needs the codepoint
itself inside `BuildChar`, since Hangul syllable composition is
arithmetic on the codepoint (Unicode's Hangul Syllables block:
`si = cp - 0xAC00`, `L = si/588`, `V = si%588/28`, `T = si%28`). Type
3's `BuildChar` is otherwise hard-wired to a byte per glyph — `code as
u8` was the only path `ShowCtx::step` had for `FID < 0` fonts.

**The extension**: a Type 3 font dict with `/UnicodeBuildChar true`
opts into the same UTF-8-decode `show` does for Unicode-mode catalog
faces, but hands `BuildChar` the *full codepoint* as an `Object::int`
instead of narrowing it to a byte (`font::is_unicode_type3`, checked in
`ops/font.rs`'s `begin_show` alongside the existing `is_unicode_font`
— either one sets `ShowCtx`'s `unicode_mode`, which is what makes
`ShowCtx::new` decode the string as UTF-8 in the first place).
`begin_type3_glyph` and `PendingGlyph` widened their byte parameter to
`code: u32` to carry this through glyph-context teardown. `BuildGlyph`
(the Level 2, name-driven alternative) still resolves through the
byte-indexed `Encoding` array, so it needs the codepoint to fit a byte
regardless of the flag; a Unicode-mode dict whose codepoint doesn't fit
one gets `rangecheck` from `BuildGlyph` rather than a silently wrong
name — moot for every face in this repo, since none of them define
`BuildGlyph` on a `/UnicodeBuildChar true` dict.

Consequences, by design:

- **Ordinary Type 3 fonts are completely unaffected.** No dict gets
  `unicode_mode` unless it explicitly sets `/UnicodeBuildChar true`;
  an ordinary font's codes are already ≤255 (raw bytes widened to
  `u32`), so passing the whole `code` through instead of a pre-narrowed
  `byte` is a no-op for them. Verified by a regression test asserting
  an unflagged dict fed a 3-byte UTF-8 sequence still receives three
  separate byte-sized `BuildChar` calls, not one decoded codepoint.
- **No Ghostscript equivalent.** This is a pscat-only deviation, same
  as the bundled-TrueType Unicode-mode addendum above but one level
  further from standard PostScript: gs's Type 3 `BuildChar` has no
  concept of a codepoint past 255. `lib/hangul.ps` (below) documents
  this in its own header rather than claiming gs compatibility the way
  `lib/handscript.ps` does.
- **`widthshow`/`awidthshow`'s `char` operand** stays capped at `u8`
  (`pop_char_code`) for the same reason noted in the TrueType addendum
  — its one real use (widening space) never needs more.

**`lib/hangul.ps`** is the face this unlocks: `/HangulScript`, a
jamo-composition Type 3 font in `lib/handscript.ps`'s dynamic-jitter
style. 19 choseong + 28 jongseong reduce to 14 atomic consonant stroke
shapes plus a side-by-side compositor (doubled consonants and
two-consonant clusters are the same shape twice, or two different
shapes, never independently hand-authored); all 21 jungseong reduce to
a vertical or horizontal bar with a tick, or — for the 7 diphthongs — a
real composition of one of each (ㅘ is literally ㅗ + ㅏ). Six standard
syllable-block layout classes place the choseong/jungseong/jongseong
cells in the glyph's 1000-unit em square. Its `hg-write`/`hg-linecount`
wrap engine mirrors `HSLayout`'s buffer/callback shape but measures by
decoding UTF-8 (Hangul syllables are 3 bytes, not 1) with a uniform
per-syllable advance (0.9em Hangul, 0.45em anything else) rather than a
per-glyph width table. Full story, including two real bugs a render-
and-look pass caught that reasoning about the PostScript wouldn't have,
in docs/archive/NOTES.md's entry.

Tests: `tests/type3.rs`'s two `/UnicodeBuildChar` tests (flagged dict
gets the full codepoint; unflagged dict still gets raw bytes);
`tests/hangul.rs` (decomposition arithmetic at both ends of the Hangul
block, ink from each of the six layout classes, the jitter and
same-seed invariants, non-Hangul codepoints not erroring, and the
linecount/write agreement `lib/handscript.ps`'s own tests establish the
same pattern for). `examples/hangul_handscript.ps` is the specimen.

## Post-roadmap addendum — per-glyph segmentation for mid-show font switches (issue #31)

Both Unicode-mode addenda above described `unicode_mode` as "decided
once, from the font in effect when the show began" — `ShowCtx::new`
eagerly decoded the *entire* string into `Vec<u32>` codes under that
single decision, even though the font itself is legitimately re-read
per glyph (a `kshow` proc, or a nested `show` inside `BuildChar`, can
switch fonts mid-string). The per-glyph rechecks that already existed
(`is_unicode_font`/`is_unicode_type3`) could only pick the right
*resolution function* for whatever code was already sitting in that
pre-decoded vector — they couldn't undo a segmentation decision made
before the switch was known about. Concretely: a kshow proc switching
from an ordinary byte-mode font to a Unicode-mode one mid-string would
find U+AC00's three UTF-8 bytes (`EA B0 80`) already split into three
separate byte-codes, unrecoverable as one codepoint.

**The fix**: `ShowCtx` now holds the raw `Vec<u8>` and a byte cursor
(`pos`) instead of a pre-decoded code vector. Each glyph step decodes
exactly one code from `text[pos..]` — one raw byte in byte mode, one
UTF-8 scalar in Unicode mode — against whichever font is live *at that
point*, then advances `pos` by however many bytes that consumed. With
no mid-string font switch this is byte-identical to the old eager
decode, so the byte-mode regression gate and all of `tests/catalog.rs`
pass unchanged.

**Deliberately asymmetric, not a bug**: fixing the switch-*into*-
Unicode-mode direction changed behavior for the reverse
(Unicode-mode-*out*-to-byte-mode) direction too, in a way worth calling
out explicitly. Switching a byte-mode font in mid-string can't "know"
three leftover UTF-8 continuation bytes were meant to be one codepoint
— an ordinary font always receives raw bytes, one glyph per byte (same
invariant `unflagged_type3_still_gets_raw_bytes_not_utf8_decoded`
pins). So a switch that lands *inside* a multi-byte codepoint rather
than on a clean boundary now correctly produces one BuildChar/glyph
call per leftover raw byte, not one call with a truncated scalar. Two
existing `tests/type3.rs` tests previously asserted the latter — an
artifact of the old bug (the byte-mode font received a pre-decoded
full scalar, narrowed via `code as u8`, rather than the actual raw byte
sitting at that position in the string) — and were updated to land the
switch on a clean ASCII byte boundary instead, which is what makes
their original assertions meaningful again. A new test
(`kshow_font_switch_leaves_leftover_utf8_bytes_as_separate_glyphs`)
pins the corrected mid-codepoint-switch behavior explicitly.

Tests: `tests/type3.rs`'s switch-direction tests (both directions, plus
the mid-codepoint-switch case above) and
`tests/catalog.rs::kshow_font_switch_into_unicode_catalog_font_recombines_utf8_bytes`
(the same fix for bundled-TrueType Unicode-mode faces, not just Type 3).

## Post-roadmap addendum — display lettering from catalog faces (issue #144)

`lib/lettering.ps` renders text as geometry (`charpath`) filled and clipped
with a multicolor interior. Two limits to know: `charpath` on a **Type 3**
face does not capture painted glyph outlines, so only outline faces
(builtins and `fonts/catalog/` TrueType/OpenType) work; and `findfont`
answers `/Helvetica` for any name it cannot find, so the library checks
the resolved `/FontName` against the request and raises
`lettering-font-not-found` instead of quietly substituting. Catalog faces
exist only in pscat's own loader — Ghostscript silently substitutes
Courier for them (observed: `/PermanentMarker findfont /FontName get`
gives `/Courier`) — so the library rejects both known fallbacks
(`/Helvetica` in pscat, `/Courier` in gs) unless requested, and a
catalog-face render is a pscat render.

## Post-roadmap addendum — groovy rounded display faces (issue #155)

`fonts/catalog/Chewy/` (Apache 2.0) and `fonts/catalog/BagelFatOne/`
(OFL 1.1) stand in for the soft, blobby 1960s/70s face on the original
"Keepin' it Real" shirt. Both are plain outline TrueType, so `charpath`
capture works (`lib/lettering.ps`) and `lib/headline.ps` measures them
like any catalog face; resolve them by file stem (`/Chewy-Regular`,
`/BagelFatOne-Regular`, `ltfontcheck` compares `/FontName` to the stem).
Both licences permit embedding and redistribution. The choice, the
candidate sheet and the caveat that the photo does not identify the
original font are in `docs/archive/groovy_font_choice.md`; the specimen is
`examples/groovy_faces.ps`, tested by `tests/groovy_faces.rs`.

## Post-roadmap addendum — retro screen and printer faces (issue #1426)

`lib/fonts/phosphor.ps`, `pinpoint.ps`, `diode7.ps` and `diode5.ps` are
bitmap Type 3 faces (terminal, nine-pin dot matrix, LED rows) drawn by one
pixel renderer, copied verbatim into each file so each stays self-contained
(`tests/retro_fonts.rs` checks the copies match). Choices that differ from the
older display library:

- **The caller's colour.** BuildChar sets no colour and calls
  `setcachedevice`, widened by the overhang of a mark larger than the pitch,
  so the faces cache in gs and print in any ink.
- **Dials in the font dict, variants by copy.** The display faces keep their
  dials in a scratch dict (`/work`) the caller mutates. These read `/DotShape`,
  `/DotSize`, `/ScanGap` and `/Interpolate` from the font dict itself, and a
  variant is a copy defined under a new name (`pf-variant`). A mutated dial
  would leave gs serving stale cached glyphs; a copy gets a new font and a new
  cache. Do not move the dials back into `/work`.
- **Precomputed at load.** Each `/Bitmaps` entry (rows of `#` and `.`, the
  source of truth, editable in place) becomes `[advance runs dots mids]` once,
  when the file runs. BuildChar builds one path of counterclockwise squares or
  discs and fills it once: no seams between abutting rows, and overlapping
  marks union under the nonzero rule.
- **The em is the cell.** FontMatrix is 1/rows, so `rows scalefont` puts one
  font pixel on one unit; at 72 dpi and integer coordinates a square-mark
  glyph is pixel-exact (tested against `/Bitmaps`).
- **One name left behind (#1492).** The font dict is built anonymously
  (`40 dict begin ... currentdict end /Name exch definefont pop`), so a file
  leaves only `pf-variant` in the dictionary current when it runs. psanim's
  `pixelvariant` calls `pf-variant` by that name from the private dictionary
  it ran the file in: keep its name, its `/New /Base << dials >>` form and
  that place. Every face, and every `pf-variant` copy, carries `/FontName`
  (its registered name). `/Bitmaps /space` is one row of `.` as wide as
  the glyph box (advance less the gap: `(.......)` on the 8-column monospaced
  faces, `(..)` with `/Gap 1` on the Diode faces); psanim's `pkpixel.ps` pads
  monospaced columns to 7, so a wider row would widen its space.
- **A face with its own grid in the same file (#1539).** `/Pinpoint-Sparse`
  is a `pf-variant` of `/Pinpoint-Draft` whose dials include its own
  `/Cell 6`, `/FontBBox`, `/Bitmaps` and `/Glyphs`. The glyphs are prepared
  with the shared `prep` while Draft's font dict and then the new face's
  key dict are on the dictionary stack (in that order, so `/Cell 6` wins);
  the key dict is anonymous, so the file still leaves only `pf-variant`.
  Every row of its glyphs is exactly 5 wide, `(.....)` for `/space`: a host
  that takes a glyph's width from its first row and pads to `/Cell` - 1
  (pkpixel) sees five dot columns, the same cell as psanim's own 9-pin font.
  Its name is written once in the file, on the `pf-variant` line, while the
  owner's face-naming decision is open.

All the work is PostScript, so it counts against `--max-steps`,
`--max-time` and `--max-memory` like any program. `pscat fonts list` now
also lists every Type 3 face with the `run` line that defines it
(`capabilities::type3_faces`); `--fonts` does not, since it lists what
`findfont` reaches with nothing loaded.

## Post-roadmap addendum — Unicode text, fallback faces and colour emoji (issue #1425)

The Unicode-mode addenda above covered four catalog faces, each on its
own: a character the face lacked advanced blank and nothing said so.
#1425 opens Unicode mode to every outline font and gives it somewhere to
go for a missing character.

- **Opt-in by dict key.** `/PSCatUnicode true` (`font::UNICODE_KEY`) in an
  outline font dict (`fid >= 0`) makes it Unicode-mode, alongside the
  FID-keyed `CatalogEncoding::Unicode` faces (`font::outline_unicode`).
  It rides `scalefont`/`makefont`'s shallow copy and the copy-and-
  `definefont` idiom, so derived fonts keep it. Byte-mode fonts are
  untouched: same bytes, same `Encoding` reads, so Ghostscript parity
  holds (gs ignores the key). Type 1 dicts are not covered.
- **Per scalar** (`src/font/unicode.rs`, `show_scalar`): the font's own
  `cmap`; then a default-ignorable character (ZWJ, variation selectors,
  bidi controls, tags) is zero width and a C0/C1 control blank with the
  missing-glyph advance (as byte mode gives `\n`), neither reported; then
  the compiled-in chain: Liberation Sans, Serif, Mono by `cmap`, and URW
  Symbol and ZapfDingbats by glyph name through their encodings (their
  `cmap`s hold only byte codes; a reverse map built once, so one hash
  probe). A Symbol or Dingbats *primary* face is read the same way, so
  `A` in a Unicode-mode Symbol falls back to a Latin A rather than the
  byte-code Alpha; then the emoji face; then the font's own
  `.notdef` (glyph 0, a box on Liberation) with its own advance, and a
  report. The emoji face goes first instead when the character has
  `Emoji_Presentation` (Unicode 14 table), or U+FE0F, a skin-tone modifier
  or U+20E3 follows; U+FE0E keeps it last.
- **The catalog's Korean/Japanese/Thai faces are not in the chain.** They
  are font packs, not compiled in, and loading a 10 MB face mid-show (the
  memory and time to charge, the directory scan per glyph to avoid) is a
  follow-up. The warning names the face (and pack) that has the script.
- **Emoji.** `fonts/emoji/TwemojiMozilla.ttf` (Twemoji 14.0.1, Mozilla's
  COLR v0 build, CC BY 4.0; `fonts/emoji/PROVENANCE.md`), `include_bytes!`d
  and parsed once. A colour glyph's layers are collected through
  ttf-parser's `colr::Painter` and each filled with its palette colour by
  `Gfx::fill_path_rgb`, which swaps the state's colour (and colour space,
  pattern, CMYK record; alpha multiplied) for the one fill and puts it
  back, error or not. So emoji are vector in PNG, SVG and PDF, follow the
  clip, CTM and current alpha, and are never written as SVG/PDF text.
  `charpath` appends every layer's outline. Only the bundled face is
  COLR-painted: a user's COLR font as the primary keeps its monochrome
  outlines, so hostile COLR data never reaches the painter. The emoji em
  is the text em (same FontMatrix); Twemoji spans −1/8 to 7/8 em.
- **Sequences.** The face's GSUB type-4 ligatures (one `ccmp` lookup:
  flags, keycaps, skin tones, ZWJ sequences) are matched longest-first
  against at most 16 following scalars, decoded once into a fixed buffer;
  every component compared is charged as work (U+1F468 starts 300-odd
  ligatures). The scalars a ligature takes in stay glyph steps of their
  own (`ShowCtx::absorb_end`), drawing nothing at zero width, so
  `glyph_count`, `kshow`, `cshow` and `xshow` still see one step per
  scalar. A kshow proc that switches to a byte-mode font ends the
  ligature.
- **Reporting.** `ShowCtx` records a missing character with the font's
  name; the interpreter drains it after the step (and when an unwound
  show frame is cleaned up) into `font_warnings` and stderr, once per
  character, at most 32 per interpreter (`MISSING_GLYPH_NOTES`) and one
  "not reported" line after.
- **Limits.** Layer fills go through `fill_path_direct` with the show's
  probe and work; the ligature search and each fallback face tried add to
  `work`; registering an embedded fallback face is held against the
  memory cap. `ShowCtx::take_work` hands over whole KiB and keeps the
  rest, so many cheap glyphs still add up to steps. `charpath` appends
  through `Gfx::append_path_limited`, which holds each glyph's segments
  against the memory cap before adding them and charges them as work
  (byte-mode fonts too: a long `charpath` used to grow the path far past
  `--max-memory` and stop only after the whole string). Nothing is read
  from disk.
- **Not done.** Shaping, GPOS, bidi; COLR v1 (gradients); style-matched
  fallback (the chain is regular weight); Latin-1 recovery of invalid
  UTF-8 (it is U+FFFD, reported).

Size: the face is 1,474,284 bytes, compiled into the binary and wasm
(numbers in `notes/1425-unicode-text-emoji.md`). Tests:
`tests/unicode_text.rs`; specimen `examples/unicode_text.ps`.
