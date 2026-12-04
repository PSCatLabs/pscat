## Corpus sweep (issue #1280, 2026-11-30)

Second bullet of #1280: grow the Ghostscript-pinned corpus beyond `tests/corpus` with real-world EPS and
PS files, and track the pass rate here. `languagelevel` stays 2 (see "What is left" below).

**Pass rate, 2026-11-30** (gs 10.07.1; rerun `scripts/corpus_sweep.sh --table`). After #1572 (pscat at the
#1572 branch; before it was `92dbb728` with 4 `differs` and 16 `error`):

| set | files | pass | differs | error | no gs reference |
|---|---|---|---|---|---|
| sweep (this ticket) | 44 | 22 | 5 | 15 | 2 |
| round 2 (`corpus_round2_matches_ghostscript`, the ghostpdl examples) | 7 | 5 | 2 (rand-driven art) | 0 | 0 |
| **both, gs reference only** | 49 | **27 (55%)** | 7 | 15 | 2 |

The sweep's own rate is 22 of 42 (52%): the two files gs draws nothing for are not counted. Skipping the
DOS EPS header (#1572) did not move the rate: each of its files met the next gap in its own file (below).
`waterfal.ps` stays out of round 2 (it reads gs's `QUIET` define). The rate is low on purpose:
real files find what the hand-written suite does not, and most of the errors come from a few causes
(below: `languagelevel`, `version`, `settransfer`), each a small piece of interpreter work, so the
rate should climb in steps.

**After #1573 and #1574** (`languagelevel` an integer, `version` a `cvr`-able string; pscat at the #1573
branch, on top of #1572):

| set | files | pass | differs | error | no gs reference |
|---|---|---|---|---|---|
| sweep | 44 | 22 | 7 | 13 | 2 |

The rate does not move (22 of 42, 52%; both sets together 27 of 49, 55%), because each file that got
past those two causes met the next gap: `tk_logo` and `tk_pwrdlogo` now draw the right shapes
and are `differs` on colour alone (Illustrator's CMYK fills: `0 0.9 1 0 setcmykcolor` is 255,26,0 in
pscat, the plain formula, and 239,65,35 in gs, which converts through its own profile; see #1276);
`imagemagick_logo` stops at `currenthalftone` and the four Illustrator 10/CS6 files at
`currentscreen` (both #1268). `languagelevel` is still 2, and `version` is `(2017)`.

**After #1267 and #1268** (`settransfer` and the screen operators; pscat at the #1268 branch, on top of #1267):

| set | files | pass | differs | error | no gs reference |
|---|---|---|---|---|---|
| sweep | 44 | 26 | 8 | 8 | 2 |

The sweep's rate is 26 of 42 (62%), up from 22 of 42 (52%) after #1572, and with round 2's seven files 31 of 49
(63%). #1267 moved three Photoshop files to `pass` (the fourth, `pillow_binary_preview_map`, runs and is
`differs`). #1268 moved `ghostpdl_ridt91` to `pass` (its `setscreen` with a custom spot function; gs paints the same
pixels with or without it). The other five files that stopped at `currentscreen` or `currenthalftone` now run on to
their next gap and stay `error`: the four Illustrator 10 and CS6 files at `/Generic /Category findresource`
(`undefinedresource`: pscat has no `Category` resource category, gs has it with `Generic` in it), and
`imagemagick_logo` at `shfill` with a `/ColorSpace` given as an array (the `matplotlib_pcolormesh` cause).

**After #1575** (`shfill` reads `/ColorSpace [/DeviceRGB]`; pscat at the #1575 branch):

| set | files | pass | differs | error | no gs reference |
|---|---|---|---|---|---|
| sweep | 44 | 28 | 8 | 6 | 2 |

The sweep's rate is 28 of 42 (67%), up from 26 of 42 (62%), and with round 2's seven files 33 of 49 (67%).
`matplotlib_pcolormesh` and `imagemagick_logo` both pass: the array form was the only thing stopping them
(see `notes/1575-shfill-colorspace-array.md`).

**After #1269** (black generation, undercolor removal, colour rendering): 28 of 42 (67%) still, the rate #1575 left; no file moves (measured: the sweep matched the manifest's classes; "before" is #1575's recorded 28, not a second run). The only
file that stopped at one of these operators, `matplotlib_usetex_rotation` (`currentblackgeneration`), runs past it and now
stops at `undefined SubFileDecode` (a PLRM filter pscat lacks; gs has it). The four Illustrator 10 and CS6 files read
`currentblackgeneration` and `currentundercolorremoval` after `/Generic /Category findresource` (#1602) and so still stop
there; they will meet no `undefined` for these operators once #1602 lets them through.

**After #1602** (the `Category` resource category and `resourceforall`, on top of #1269): the rate does not move (28 of 42,
67%; 33 of 49, 67% with round 2's seven). The four Illustrator 10 and CS6 files run past `/Generic /Category
findresource` and `currentblackgeneration` and now stop at `undefined SubFileDecode` (#1603), found in the sweep and
as predicted by stubbing #1269's operators before it landed.
`notes/1602-category-resource-category.md` has the design and the differences from gs.

**After #1576** (a decoding filter reads ahead to its end marker; pscat at the #1576 branch, on top of #1602):

| set | files | pass | differs | error | no gs reference |
|---|---|---|---|---|---|
| sweep | 44 | 29 | 8 | 5 | 2 |

The sweep's rate is 29 of 42 (69%), up from 28 of 42 (67%), and with round 2's seven files 34 of 49 (69%).
`fop_logo` passes with a mean block difference of 0.00 (see `notes/1576-filter-read-ahead.md`).

**After #1603** (`SubFileDecode`; pscat at the #1603 branch, on #1576 and #1602): 29 of 42 (69%) on main before, 34 of 42
(81%) after; with round 2's seven files (5 pass) 39 of 49 (80%), from 34 of 49 (69%).

| set | files | pass | differs | error | no gs reference |
|---|---|---|---|---|---|
| sweep | 44 | 34 | 8 | 0 | 2 |

Five files move from `error` to `pass`, and no file is `error` any more. `matplotlib_usetex_rotation` (mean 0.70) is a
`ps2write` file whose embedded PDF reader executes every page stream through a `SubFileDecode` over `currentfile`, so it
needed the filter and an image drain that spares the executed stream (`notes/1603-subfiledecode.md`); it drew its markers
but none of its text until the drain was fixed. The four Adobe Illustrator 10 and CS6 files (`pillow_illu10_no_preview`,
`pillow_illu10_preview`, `pillow_illuCS6_no_preview`, `pillow_illuCS6_preview`; mean 4.15) had stopped at `undefined
SubFileDecode` since #1602 let them past `/Generic /Category findresource`.

**After #1596** (`statusdict` device-query entries, on top of #1603): 35 of 42 (83%), up from 34 of 42 (81%, #1603's recorded figure, not a second run of the base), and with
round 2's seven files 40 of 49 (82%, from 39). One file moves, `pillow_binary_preview_map`: `differs` to `pass`. Its
Photoshop prolog picks colour or gray by `statusdict /processcolors get exec 1 gt`; with the entry defined (3, as gs's
`png16m` says) the image draws in colour and matches gs (mean 0.00). Measured with `scripts/corpus_sweep.sh` after merging
#1603: 35 pass, 7 differs, 0 error, 2 no gs reference, nothing off the manifest. The four Illustrator files, which read
`statusdict /product`, stay `pass` with it defined. Values and the entries left out: `notes/1596-statusdict-device-query.md`.

**After #1615** (the sparse check; the harness only): 35 of 42 (83%) still, nothing moves, round 2's five `Pass` files
also pass it (40 of 49, 82%). The mean block difference had passed a page with its text missing
(`matplotlib_usetex_rotation`, mean 5.68 before #1603's drain fix); a second check now fails that row. No `pass` row hid
a missing or extra mark that the new check sees (it sees more than the mean did; a mark within 3 px of other ink all
round is still outside it), so 83% stands. Design and thresholds:
`notes/1615-corpus-sparse-check.md`.

### How it works

- **One engine.** `tests/corpus.rs` owns fetching, checksums, rendering, comparing and the report.
  `scripts/corpus_sweep.sh` only runs its test in report mode and reads the result.
- **The manifest** `tests/data/corpus_sweep.tsv`: name, `vendored` or `fetch`, expected class, SPDX
  licence, sha256, source URL at a pinned commit, note. `corpus_manifest_is_consistent` (no gs
  needed) checks it: unique names, 64-hex sha256, a 40-hex commit in every URL, a known licence, a
  note on every file that is not `pass`, every vendored file present with its sha256 and listed in
  `licenses/assets.json` under the same licence, and nothing unlisted in `tests/corpus_sweep/`.
- **Licences.** A file is checked in only when its licence allows it and it carries no third-party
  content (an embedded font, an Adobe procset): 7 files, in `tests/corpus_sweep/` (Apache-2.0: the
  Barcode4J barcode from xmlgraphics-commons and the FOP logo; the matplotlib licence: five
  baselines that embed no font). Their texts and NOTICE files are in `tests/corpus_sweep/LICENSES/`
  and each has an `assets.json` entry (`scripts/check_licences.py` passes). The other 37 are
  **fetch-only**, into the gitignored `tests/corpus/sweep/`, and checked against their sha256: the
  ghostpdl examples (AGPL-3.0), the Pillow test images (MIT-CMU, but Illustrator and Photoshop
  files that carry Adobe boilerplate), the ImageMagick files (its own licence), the Tk logos
  (Tcl/Tk licence; Illustrator files), the xmlgraphics TIFF-preview file, and the matplotlib files
  that embed fonts. The test fetches a missing file with `curl` (as round 2 does) and skips the
  rest when the first fetch fails (offline); a file with the wrong sha256 fails the test.
- **Rendering.** Both sides render page 1 of the file: pscat through the CLI (`--max-time`, in the
  test's deadline), gs with `-dEPSCrop` for an EPSF file, at a whole number of device pixels per
  point (the box fills about 500 px) so a small logo is not a few blocks. gs rounds the hi-res box
  and pscat the integer one, so the pages can sit a pixel or two apart: the compare tries every
  alignment within 3 px and keeps the best. Pages whose sizes differ by more than that are
  `differs`. The block compare is round 2's (10 px blocks, mean difference under 8, no block inked
  in one render only, with 2 or 0.5% of the cells allowed along an edge), plus the sparse check (#1615):
  no mark pixels in one render with nothing within 3 px in the other, and no more cells than antialiasing explains
  that disagree on how much ink they hold.
- **Classes.** `pass`; `differs`; `error` (pscat stopped with a PostScript error: the note must
  name that error, so a changed error is noticed); `timeout`; `noref` (gs has no page or a blank
  one, so there is nothing to compare: not counted). A `pass` file landing a little over the line
  (mean under 10, no stray ink) is tolerated so a different gs on the Linux CI job does not turn the
  suite red. A `differs` file that now passes clearly, or an `error` file that no longer errors,
  fails the test until its row is updated.
- **Report mode.** `PSCAT_CORPUS_REPORT=<file>` writes `name class expected detail` per file and
  asserts nothing.

### Results by cause

| Cause | Files | Where it is tracked |
|---|---|---|
| ~~DOS EPS binary header (`C5D0D3C6`, a TIFF or WMF preview) is run as PostScript: `undefined`~~ fixed in #1572 (`src/dos_eps.rs`): each file now meets the next cause, in its own row | xmlgraphics_tiff_preview (now `differs`: the CMYK conversion, #1276), pillow_1, pillow_1_boundingbox_after_imagedata, pillow_1_second_imagedata, pillow_binary_preview_map (now `undefined settransfer`, #1267), pillow_illu10_preview, pillow_illuCS6_preview (now the `version` cause, next row) | #1572 |
| ~~`settransfer` undefined (a Photoshop prolog calls it)~~ fixed in #1267: three files `pass`; pillow_binary_preview_map ran and was `differs` on `statusdict /processcolors`, `pass` since #1596 | pillow_1, pillow_1_boundingbox_after_imagedata, pillow_1_second_imagedata, pillow_binary_preview_map | #1267 |
| ~~`systemdict /languagelevel get` leaves an operator~~ fixed in #1573: an integer, as in gs. tk_logo and tk_pwrdlogo now differ on colour only (DeviceCMYK conversion, see #1276); imagemagick_logo stops at `currenthalftone` (#1268) | tk_logo, tk_pwrdlogo, imagemagick_logo | #1573, then #1276 and #1268 |
| ~~`version` returns `(0.7.1)`~~ fixed in #1574: `(2017)`, a string `cvr` reads (gs: `(3010)`); the four Illustrator 10 and CS6 files now stop at `currentscreen` | pillow_illu10_no_preview, pillow_illuCS6_no_preview, pillow_illu10_preview, pillow_illuCS6_preview | #1574, then #1268 |
| ~~`shfill` with `/ColorSpace [/DeviceRGB]` (a device space as an array) is a `typecheck`~~ fixed in #1575: `pass` | matplotlib_pcolormesh, imagemagick_logo | #1575 |
| ~~`colorimage` with three procs that each read `currentfile /ASCII85Decode filter /RunLengthDecode filter`: the data after the sixth line is run as code~~ fixed in #1576: a decoding filter reads its source a buffer ahead, to its end marker, as gs's do; `fop_logo` renders identically | fop_logo (GIMP's PostScript plug-in) | #1576 |
| ~~`currentblackgeneration` undefined~~ fixed in #1269, then ~~`undefined SubFileDecode`~~ fixed in #1603: `pass` | matplotlib_usetex_rotation | #1269, #1603 |
| ~~`setscreen` undefined~~ fixed in #1268: `pass` | ghostpdl_ridt91 | #1268 |
| ~~`currentscreen` and `currenthalftone` undefined~~ fixed in #1268: the Illustrator files then stopped at `/Generic /Category findresource` (`undefinedresource`), fixed in #1602 and #1269, then `undefined SubFileDecode` fixed in #1603: `pass`; imagemagick_logo at `shfill` with a `/ColorSpace` array (fixed in #1575: `pass`) | pillow_illu10_no_preview, pillow_illu10_preview, pillow_illuCS6_no_preview, pillow_illuCS6_preview, imagemagick_logo | proposed follow-ups |
| `%%BoundingBox` edge cases: a blank line before the first comment (pscat misses the box), `(atend)` (neither follows the trailer) | pillow_zero_bb_emptyline, pillow_zero_bb_eof_before_boundingbox, pillow_zero_bb_trailer | `differs`, here only |
| Palatino-Italic stands in as TeX Gyre Pagella here and URW P052 in gs: the glyphs match, the punctuation spacing differs | ghostpdl_alphabet | `differs`, here only |
| gs draws no page (no `showpage`; a DOS header whose section runs past the end of the file, so pscat stops with a clear error too) | pillow_reqd_showpage, pillow_timeout | `noref` |

The numbered ones (the DOS header, (1), is done) are wrong output on realistic input (the filing bar in
`docs/dev/DISPATCH.md`) and none has an issue yet: the repros are the vendored or fetched files
and these one-liners, with gs 10.07.1's answers:

```
systemdict /languagelevel get ==    % pscat then: --languagelevel-- (an operator); gs: 3; now 2
version ==                          % pscat then: (0.7.1); gs: (3010); now (2017)
version cvr ==                      % pscat then: syntaxerror; gs: 3010.0; now 2017.0
```

The DOS header is skipped since #1572, and the Illustrator `*_preview` files did meet the `version` cause
at once, as expected; with #1574 they meet `currentscreen` (#1268). The PLRM allows any colour space in a
shading dictionary's `ColorSpace`, in its name or its array form.

### What is left for #1280

**Superseded 2026-12-04:** every operator is now defined or omitted with a reason, and the live list of what still blocks
`languagelevel` 3 is `notes/1280-level3-coverage.md` (and `tests/data/level3_features.txt`). The text below is the
2026-12-01 state.

**After #1275** (`DeviceN`; pscat at the #1275 branch, on top of #1603): 34 of 42 (81%), the rate #1603 left; no
file moves (no sweep file uses DeviceN; the sweep matched the manifest at both bases the branch was measured on).

Live state of the issue's list (the checkboxes in the issue body are stale). 5 PLRM operators are
still `missing` (22 before #1267, #1268 and #1269) in `tests/data/plrm_operator_gaps.txt`.

Operators and resources:
- [x] #1264 hit-testing and user-path operators (closed 2026-11-30)
- [x] #1265 user objects (closed 2026-11-30)
- [x] #1266 `reversepath`
- [x] #1267 transfer functions (4 operators, 2026-12-01)
- [x] #1268 screens and halftones (6 operators, 2026-12-01)
- [x] #1269 black generation, undercolor removal, colour rendering (7 operators, 2026-12-01)
- [x] #1270 parameter, cache, job-control, overprint and smoothness operators (closed 2026-11-30)
- [x] #1271 `execform`
- [ ] #1272 composite fonts (4 operators)
- [ ] #1218 `resourceforall` (1 operator)
- [x] #1159 `gcheck` and `globaldict`
- [x] #1468 execution and dictionary stack operators, #1469 `statusdict`, `serverdict`, `internaldict`
  (closed 2026-11-30)

Patterns, shadings and colour:
- [x] #1038 `makepattern`, `setpattern`, `/Pattern`
- [x] #1039 ShadingType 1 and 4-7 (closed 2026-11-26; the sweep found the `[/DeviceRGB]` form above)
- [ ] #1273 shading function types 0 and 4, Indexed and Separation in shadings
- [ ] #1274 CIE-based colour spaces
- [x] #1275 `DeviceN` (2026-12-01)
- [ ] #1276 CMYK, Separation and ICC in the output pipeline (with #792)

Filters and input:
- [ ] #1277 `CCITTFaxDecode` and the encode filters (with #1106)
- [ ] #1278 `JBIG2Decode` and `JPXDecode`
- [ ] #1279 reading PDF (owner decision; `deferred`)

11 of the issue's items are open, and `languagelevel` 3 (its third bullet) waits on them, so #1280
stays open: this PR is `Refs`, not `Closes`. The tracking half of the ticket is done (the operator
test and this sweep); what is left is the work the open issues carry, and the switch.

### Adding to the sweep

Add a row to `tests/data/corpus_sweep.tsv` with the pinned URL, the sha256 and the licence. A
file with a licence that allows it, and no third-party content inside, may be `vendored`: copy it
to `tests/corpus_sweep/`, add it to an `assets.json` entry (or a new one) and the licence text to
`tests/corpus_sweep/LICENSES/`. Otherwise `fetch`. Run `scripts/corpus_sweep.sh`, put the class it
lands in on the row and, for anything not `pass`, a note: the gap issue, or the reason (`error`
notes start with pscat's error name). Never time gs.
