## Level 3 coverage: is `languagelevel` 3 honest yet? (issue #1280, 2026-12-04)

Third bullet of #1280. Decision: **not yet**. `languagelevel` stays 2. The operator list is complete, but
PLRM Appendix A.1 defines Level 3 by more than operators, and a handful of those features still stop with an
error where Ghostscript runs them. `tests/level3_features.rs` now holds that list as a table and fails if
`languagelevel` is flipped while a `missing` row is left.

### Re-measured on main (571d55cc, gs 10.07.1)

- **Operators.** `tests/plrm_operators.rs`: 385 PLRM operator entries, 348 defined, **0 `missing`**,
  37 `omitted` with reasons (CIDInit, BitmapFontInit, Trapping and ColorRendering procedure-set members,
  `UserObjects`, the interactive-executive names). The issue's operator checklist is done; the
  checkboxes in the issue body are stale (see "The issue's list" below).
- **Corpus sweep.** `scripts/corpus_sweep.sh`: 35 of 42 pass (83%), 7 `differs`, 0 `error`.
- **The flip, measured.** With `LANGUAGE_LEVEL` set to 3 and nothing else changed: the same 35 of 42, nothing
  moved off the manifest. 16 of the 44 files read `languagelevel` (Photoshop's `languagelevel 3 ge` flag in
  `pillow_1*`, ImageMagick's and Illustrator's `get 2 ge`); none takes a path pscat cannot run, so the sweep
  cannot tell the levels apart. Ghostscript reports 3 on the same files. So the flip is not blocked by the
  files we have, and it is not made safe by them either: the corpus has no program that selects
  `ReusableStreamDecode`, `CIEBasedDEF` or an interleaved `ImageType 3` on `languagelevel 3`, and that is
  exactly the program the flip would break.

### Why the flip waits: what a Level 3 program does on `languagelevel 3 ge`

A prolog that branches on `languagelevel 3 ge` takes the Level 3 path, with no Level 2 fallback. At level 2
pscat sends those programs down the Level 2 path, which it runs. Flipping while a Level 3 feature raises an
error turns a program that works into one that stops. Ghostscript reports 3 because it runs them.

PLRM Appendix A.1 ("LanguageLevel 3 Features", Tables A.1 to A.4) is the definition. Every row below was run
on pscat main and on gs 10.07.1 (`tests/data/level3_features.txt` has the probes).

| A.1 feature | pscat now | gs | Status in the table |
|---|---|---|---|
| The seven systemdict operators (`clipsave`, `cliprestore`, `setsmoothness`, `currentsmoothness`, `composefont`, `shfill`, `findcolorrendering`) | defined | defined | present |
| ShadingType 1, 2, 3 with function types 0, 2, 3; PatternType 2 | runs | runs | present |
| DeviceN; Indexed over Separation or DeviceN; CIEBasedA; CIEBasedABC; ShadingType 4 | runs | runs | present |
| ImageType 3 with InterleaveType 3 | runs | runs | present |
| CIDFont and CMap categories, CIDInit procedure set (a CMap file loads) | runs | runs | present |
| FlateDecode, FlateEncode (to a file), `CloseSource`, CCITTFaxDecode, HalftoneType 10 | runs | runs | present |
| **`ReusableStreamDecode` filter** | `undefined` | runs | **missing, untracked** |
| **CIEBasedDEF, CIEBasedDEFG** colour spaces | `undefined` | run | **missing, #1274** |
| ImageType 3 InterleaveType 1 and 2 | runs (#765) | run | present |
| ImageType 4 colour-key (`/MaskColor`; a pixel row, because the mask is silent) | unpainted (#765) | unpainted | present |
| **`composefont` with a Type 1 base font** (`/Foo /Identity-H [/Helvetica] composefont`; PLRM 8.2 allows fonts as well as CIDFonts in the array) | `invalidfont` | runs | **missing, #1693** |
| **Resource categories** IdiomSet, ControlLanguage, OutputDevice, Localization, PDL, HWOptions, FontSet (PLRM Table A.2; 3.9 calls their *instances* product-dependent, not the categories) | `undefinedresource` | has them | **missing, untracked** |
| **FontSetInit procedure set** (loads FontSet resources, FontType 2) | `undefinedresource` | has it | **missing, untracked** |
| **`*Type` instances** (`42 /FontType`, `9 /FMapType`, `16 /HalftoneType`, `3 /ImageType`, `2 /PatternType`, `2 /ShadingType`, `0 /FunctionType`) | `resourcestatus` false | true | **missing, #1613** |
| **Filter and ColorSpaceFamily instances** (`/FlateDecode /Filter`, `/DeviceN /ColorSpaceFamily`) | false | true | **missing, #1613** |
| ColorRendering and BitmapFontInit procedure sets | `undefinedresource` | has them | omitted: their members are device-specific and already omitted in `plrm_operator_gaps.txt` |
| InkParams, TrapParams categories | `undefinedresource` | `undefined` too | omitted: PLRM 3.9 says present only in products with in-RIP trapping (6.3) |

The `omitted` rows are decisions, not facts: the ColorRendering and BitmapFontInit procedure sets are the one place
pscat diverges from gs on a Level 3 name by choice, and the owner may want them as `missing`.

Decided by the PLRM, so not on the blocking list (the issue listed them):

- **FunctionType 4 (#1273, #1381).** PLRM Table 3.12 defines function types 0, 2 and 3. Type 4 (PostScript
  calculator) is a PDF function type; gs accepts it in a shading as `/Function {proc}`, an extension. pscat
  raised `rangecheck` for that form; it runs since #1273. A gs parity item, not a Level 3 one.
- **Indexed in a function-based shading (#1273).** PLRM 4.9 ("Shading Dictionaries"): "an Indexed color space
  is not allowed in any shading whose color values are generated by a function; this applies to any shading
  dictionary that contains a Function entry". gs and pscat both give `typecheck`. Separation and an array of
  functions work in pscat and gs today. A mesh shading with no Function may use Indexed: that is #1673 (open),
  not probed here.
- **`JBIG2Decode` and `JPXDecode` (#1278).** Not PLRM filters: they are PDF's. gs offers them in PostScript as
  extensions. Not Level 3.
- **Reading PDF (#1279).** A new input format, not a language level. The owner's decision stands.
- **CMYK, Separation and ICC in the output pipeline (#1276).** An output-device concern: `setcmykcolor` and
  Separation colours run today. Not a language feature (#1717 is the colour-profile work).

### The issue's list, re-read against the repo (2026-12-04)

Closed since the issue was filed: #1264, #1265, #1267, #1268, #1269, #1270, #1272, #1218, #1038, #1039,
and #1685 and #1697 (encode and decode filters), #1698 (first slice of #1274).

Open, and what is left of each:

- **#1273.** Per the PLRM it is probably done (Separation and array-of-functions shadings run; the rest is
  not PLRM). Proposed: check the one remaining line ("honour `/Range` per stitching leg"), then close or
  retitle it to the gs extensions. Done in #1273 with the gs extensions (FunctionType 4, Indexed meshes):
  `notes/1273-calculator-functions-indexed-meshes.md`.
- **#1274.** CIEBasedDEF and DEFG remain (blocks Level 3); A and ABC landed in #1698.
- **#1277.** `CCITTFaxDecode` runs (a `present` row) and the encode filters exist since #1685, but the encoders are
  not probed here (an encode filter with a procedure target raises `typecheck` in pscat; gs hung on the same probe,
  so it is not a verified gap). Proposed: confirm the encoders against gs, then close.
- **#1276, #1278, #1279.** Not Level 3 (above).
- New, from this audit: `ReusableStreamDecode`, the Level 3 resource categories and `FontSetInit` (none has an
  issue), and the `*Type` instances (which #1613 already carries).

### What closes the gap

In rough size order, each a ticket-sized change; the proposed follow-ups in the PR hand-back carry these:

1. `*Type`, `Filter` and `ColorSpaceFamily` instances (#1613): small, values match gs.
2. The Level 3 resource categories (IdiomSet, ControlLanguage, OutputDevice, Localization, PDL, HWOptions, FontSet) and
   the FontSetInit procedure set: small for the categories (empty or one-instance), larger for FontSet loading.
   `bind` idiom recognition stays optional.
3. `ReusableStreamDecode` filter: medium (reads its source to the end into a reusable stream; PLRM 3.13.3).
4. ImageType 3 InterleaveType 1 and 2, and ImageType 4 `/MaskColor` (#765): done, `notes/765-imagetype3-interleave-imagetype4-colour-key.md`.
5. CIEBasedDEF and CIEBasedDEFG (#1274): medium to large; the PLRM CIE pipeline plus the table lookup.
6. `composefont` with a font in the array (#1693 item 2).

When the last `missing` row is gone: change `LANGUAGE_LEVEL` to 3 in `src/ops/level2.rs` (`version` follows:
`(3010)`), move the two assertions in `tests/level2.rs` (`languagelevel_is_two`, the `(2017)` checks), and say
so in the release notes: programs that test `languagelevel 3 ge` will take their Level 3 branch, as they do in gs.
`tests/level3_features.rs` fails a flip made too early; it does not force the flip when the last row closes, so
the release-note decision stays with the change that makes it.

### Not probed yet

The table covers what a probe can reach cheaply. `present` means "the probe runs without a PostScript error", which is
weaker than "works" (ImageType 4 accepted `/MaskColor` and ignored it, so it has a pixel row). Not probed, and to be
run before anyone claims Level 3 is done: FontType 2, 9, 10, 11, 14, 32 and 42 as fonts (and Type 42's
`GlyphDirectory`), FMapType 9 showing text, ShadingType 5 to 7, HalftoneType 6, 9, 16 and 100, an integer `glyphshow`
operand, TrappingType, the Table A.4 page device and user parameters, and `bind` idiom recognition.

### How the table is kept honest

Each row is a PostScript probe run in a fresh interpreter. `present` must run; `missing` and `omitted` must still
stop with the named error. A feature that starts working fails the test (`- name: the probe now runs; change
its row ... to present`), a regression in a present one fails it, and a changed error fails it. Every probe was
checked against gs 10.07.1: all run there, except InkParams and TrapParams (gs lacks them as well); the ImageType 4
pixel row was compared by render. One row is a pixel check in Rust (`imagetype4_maskcolor`), because the mask is silent.
