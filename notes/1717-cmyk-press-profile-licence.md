## DeviceCMYK press profile: licence check, stopped before any code (issue #1717, 2026-12-03)

Step 1 of #1717 is a licence check that gates the rest. It asks for openly published press
characterization data whose terms allow building a derived CMYK-to-sRGB table and shipping it
under pscat's licence, MIT OR Apache-2.0. **No dataset clearly allows that**, so no code,
build script or prototype was written. The owner chooses among the alternatives at the end.

No Ghostscript profile, and no AGPL or other copyleft data or code, was opened, sampled or
used for this check.

### Sources checked (all fetched 2026-12-03 unless marked)

| Data | Where | Terms, quoted | Derived table under MIT OR Apache-2.0? |
|---|---|---|---|
| FOGRA39 (and FOGRA40 to FOGRA60), Fogra | <https://fogra.org/en/downloads/work-tools/characterisation-data>, "Terms of use" | "Free use and redistribution of the Fogra characterisation data is permitted, including redistribution as part of commercial and non-commercial software, provided that the data are distributed unmodified and Fogra is identified as the source. The designation FOGRAxx may be used solely to identify the respective reference data. Such use does not imply certification, approval or endorsement by Fogra." | **Unclear.** "Free use" could cover fitting a table, but the only redistribution allowed is of unmodified data. A fitted 17⁴ grid mapped to sRGB is not the unmodified data. Relicensing it as MIT OR Apache-2.0 would also give downstream users a right to modify it, which these terms do not grant. Fogra's Legal Notice and Terms and Conditions pages say nothing about derived works. The download (`FOGRA39_to_FOGRA60_v2.zip`) has no licence file, and `FOGRA39.txt`'s header names only the originator ("Fogra, www.fogra.org"). |
| ICC Characterization Data Registry, guideline on use | Archived copy of `color.org/registry2.xalter`: <https://web.archive.org/web/20231216225350/https://www.color.org/registry2.xalter>. The live URL now redirects to `registry.color.org`, which no longer shows this text. | "Registered characterization data sets may be used for the creation of profiles, subject to the following restriction. [...] any profiles which are produced from registered data must include the charTargetTag with the value "ICCHDAT refer.name" [...]" | **Supporting, not a grant.** The ICC expects derived profiles, and an ICC profile is a derived table. But the ICC does not hold the rights to the data; Fogra does. Profiles such as ECI's ISO Coated v2 are built from FOGRA39 and distributed under their makers' own terms. |
| CGATS21-2 CRPC1 to CRPC7, Idealliance | <https://registry.color.org/cmyk-registry/> lists the data sets with no terms. The profile page <https://registry.color.org/profile-registry/CGATS21_CRPC7> says: | "This profile is made available by IDEAlliance®, with permission of X-Rite, Inc., and may be used, embedded, exchanged, and shared without restriction. It may not be altered, or sold without written permission of IDEAlliance." | **No.** No terms were found for the raw data. Evaluating the profile to build a new table could be argued to be "use" rather than alteration, the same reading as for Fogra. But the profile is X-Rite's copyrighted work, not raw measurements, so sampling it comes too close to the principle behind the Ghostscript ban: don't sample someone else's profile. |
| CGATS TR 001 (SWOP), ANSI CGATS | <https://www.color.org/chardata/CGATS_TR_001.xalter> | No terms stated. The data comes from an ANSI technical report. | **No.** Nothing grants anything. The ICC guideline above covers this registered set too, but ANSI CGATS, not the ICC, holds the rights. |
| `CGATS001Compat-v2-micro.icc`, saucecontrol/Compact-ICC-Profiles | <https://github.com/saucecontrol/Compact-ICC-Profiles> (repo licence CC0-1.0) | Its readme says the mapping "is based on the CGATS TR 001-1995 characterization data" and that "the perceptual mapping is modeled on the appearance of Adobe's `U.S. Web Coated (SWOP) v2` profile". | **Not clean.** CC0 itself is compatible, but the author can waive only rights he holds. The upstream data has no stated terms, and he tuned the mapping toward Adobe's profile. Its LUT is also coarse: 6 points per axis. |

Ghostscript's own documentation (<https://ghostscript.readthedocs.io/en/latest/GhostscriptColorManagement.html>,
"Default profiles") says "the profile default_cmyk.icc is a SWOP CMYK ICC profile". Adobe's
North American default, `U.S. Web Coated (SWOP) v2`, is also SWOP; Coated FOGRA39 is Adobe's
European default. **For the acceptance target, "within a few levels of gs 10.07.1", a
SWOP source (CGATS TR 001, or a SWOP-condition data set from Idealliance) is therefore the closer
fit**. GRACoL (coated sheetfed) has a larger gamut, closer to ISO coated, so it is not obviously
closer to gs than FOGRA39 is. FOGRA39 would leave a systematic difference from gs.

On the legal frame: bare measured values may have only thin copyright protection in some
jurisdictions (in the US, *Feist*), but the EU sui generis database right can cover Fogra, a
German body. The owner asked for clean terms, not a legal argument, so these notes rely only on
what the terms say.

### Alternatives for the owner

1. **Ask a rights holder in writing.** For gs parity, ask Idealliance or ANSI CGATS first,
   about SWOP data (CGATS TR 001, or the SWOP-condition CGATS21 sets). Ask whether a table fitted
   from the data, credited to them and shipped under MIT OR Apache-2.0, is acceptable. Asking
   Fogra about FOGRA39 is the parallel route, with clearer published terms but a European
   (ISO 12647-2) look that is further from gs. With a yes from either, the plan in #1717
   applies unchanged.
2. **Accept Fogra's terms as a separate licence component.** Ship `FOGRA39.txt` unmodified,
   with the attribution Fogra asks for. Build the table from it, at build time or with a
   checked-in script, and list the data and the table as their own component in
   `licenses/assets.json` and `THIRD_PARTY_NOTICES.md`, as the fonts are. The component's terms
   would be Fogra's, not MIT OR Apache-2.0. That fits "permissive and commercial-friendly" but
   not "under pscat's licence", and it still relies on reading "free use" as covering the
   fitted table.
3. **A fitted ink model with no measured dataset.** A Neugebauer / Yule-Nielsen model takes the
   16 Neugebauer primaries (paper, C, M, Y, K and all their overprints), an n-factor, and one
   dot-gain parameter per ink, and mixes them in reflectance or XYZ, not in Lab. That is about 50
   numbers for the whole table.
   - Published process aims typically cover only paper, C, M, Y, K and the two-colour overprints R, G
     and B, whether ISO 12647-2 or SWOP/GRACoL. CMY and every overprint with K would have to be
     estimated, measured by the project, or hand-tuned.
   - SWOP or GRACoL aims suit the gs-parity goal better than the ISO 12647-2 aims, which are
     essentially FOGRA39's solids.
   - A handful of physical constants is far less exposed than a 1617-patch dataset, and the
     model is pscat's own work, so MIT OR Apache-2.0 is clean.
   - What to expect (not measured): the primaries are exact by construction, apart from the
     Lab-to-sRGB gamut handling. Error grows in the estimated primaries, in three-colour mixes
     and in dark tones.
4. **Fitting to Ghostscript renders is ruled out.** Rendering CMYK patches through gs 10.07.1
   and fitting to the output samples Artifex's AGPL profile, which the owner's decision forbids.
   gs output may be used only to compare renders.

The formula-versus-profile switch, the CLI flag and the PostScript-level control in #1717 do
not depend on the data source, so they can go ahead whichever data option is chosen.

## pscat's own ink model: DeviceCMYK through a Neugebauer table, switchable with the formula (issue #1717, 2026-12-03)

The owner picked alternative 3 above. pscat now has its own CMYK ink model, a Yule-Nielsen
modified Neugebauer model of four process inks on coated paper, built from published aims only
and shipped as a fixed-point table. The plain formula stays, byte for byte, and is still the
default; which mode becomes the default is the owner's call after the renders below.

### Sources of every constant

No measured characterization data (FOGRA, CGATS TR 001/003, CGATS21, GRACoL data sets), no ICC
profile and no Ghostscript output or source went into the model. Every constant was written down
and committed before any of Ghostscript's CMYK colours were compared with the model's, and none was
changed afterwards; gs renders are used below only to report the result. (The one gs render before
that commit was a check of how gs's `UseFastColor` switch behaves.)

| Constant | Value | Source |
|---|---|---|
| Paper, C, M, Y, K, red (M+Y), green (C+Y), blue (C+M) solids, CIELAB D50/2° | paper 95 0 −2; C 55 −37 −50; M 48 74 −3; Y 89 −5 93; K 15 0 0; R 47 68 48; G 50 −68 25; B 24 17 −46 | GRACoL 2006 (coated #1) aims, as printed in *Printer's Guide to G7*, Techkon USA / Datacolor, June 2014, the page footed "Page 6" (<https://techkon.datacolor.com/wp-content/uploads/2014/06/Techkon-G7-Guide-063014.pdf>). These are the press aims a printer steers to, not characterization data. |
| Tone value increase at 50% | 14.3%, all four inks | The value for ISO 12647-2 paper types 1 and 2 (gloss and matte coated) in Esko's *Printing Standards* (Color Pilot 20 docs), <https://docs.esko.com/docs/en-us/colorpilot/20/otherdocs/PrintingStandards.pdf>. Pairing it with GRACoL's coated aims, since both describe coated stock, is pscat's choice. |
| Yule-Nielsen n | 2 | pscat's own choice of a round value, not fitted. The n factor is Yule and Nielsen's (TAGA Proceedings, 1951); n = 1 would be the plain Neugebauer model with no optical dot gain. Wyble and Berns review these models ("A critical review of spectral models applied to binary color printing", *Color Res. Appl.* 25(1), 2000). |
| Print order | K, C, M, Y | pscat's choice of a common offset order; it decides only which ink traps onto which in the estimated primaries. |
| Colorimetry | D50 PCS white, CIE Lab, Bradford D50→D65, the IEC 61966-2-1 sRGB curve | Textbook; the 7-digit Bradford and XYZ-to-sRGB matrices as derived and tabulated by Bruce Lindbloom (brucelindbloom.com). |

**Why GRACoL aims, when gs's default profile is SWOP.** The only full, citable set of solid and
overprint aims found was GRACoL 2006's. SWOP Coated #3 aims (TR 003) were not found in a public
specification or guide; the figures on mailing lists were not used, and lifting the solids out of
the TR 003 characterization file would be using the measured data the owner excluded. The owner's
decision allows "SWOP/GRACoL-style" aims. The dot gain is ISO 12647-2's
coated-paper value, rather than SWOP's older 20/20/18/22 (McDowell, *Characterization of SWOP
Printing*, IS&T 1998), so aims and gain both describe coated stock.

### Model (`scripts/gen_cmyk_ink_table.py`)

1. **Primaries.** The 16 Neugebauer primaries are paper and every overprint of C, M, Y, K. Paper,
   the four solids and R, G, B are the published aims, so they are exact by construction. The other
   eight (CMY, and every overprint with K) are not published; they come from density additivity
   with trapping. Each solid's density relative to paper is taken per X, Y, Z channel, and an ink
   printed over earlier ones adds a fraction t of its own density. t = 0.865 is the least-squares
   fit of that rule to the three published two-colour overprints (9 equations), so it too comes
   from the aims alone.
2. **Dot gain.** Yule-Nielsen's n already models the optical part of dot gain. A mechanical part
   `a + 4 g a (1 − a)` is added per ink, with g solved so that the model's Murray-Davies TVI at 50%,
   in the ink's densest channel, is the published 14.3%. It comes out at C 4.2%, M 4.6%, Y 1.1% and
   K 0 (n alone already gives K more than 14.3%; g is never negative).
3. **Mixing.** Demichel weights over the effective coverages, and Yule-Nielsen mixing,
   `XYZ = (Σ wᵢ XYZᵢ^(1/n))ⁿ`, in XYZ.
4. **To sRGB.** Media-relative colorimetric with black-point compensation, the starting point the
   plan named: paper maps to white and the four-ink solid to black, linearly in XYZ. Then Bradford
   D50→D65, linear sRGB clipped per channel to 0..1, and the sRGB curve.

What the model predicts for the primaries (Lab, then sRGB 0..255):

| | Lab | sRGB | | Lab | sRGB |
|---|---|---|---|---|---|
| paper | 95.0 0.0 −2.0 | 255 255 255 | K | 15.0 0.0 0.0 | 38 40 39 |
| C | 55.0 −37.0 −50.0 | 0 160 228 | CK | 5.4 −6.6 −11.5 | 0 22 35 |
| M | 48.0 74.0 −3.0 | 230 9 128 | MK | 4.1 15.2 −0.3 | 34 0 16 |
| Y | 89.0 −5.0 93.0 | 255 238 0 | YK | 13.5 −1.2 19.5 | 40 36 0 |
| MY (red) | 47.0 68.0 48.0 | 227 30 37 | MYK | 3.6 12.3 5.2 | 31 0 0 |
| CY (green) | 50.0 −68.0 25.0 | 0 153 75 | CYK | 4.7 −6.1 5.2 | 0 19 3 |
| CM (blue) | 24.0 17.0 −46.0 | 43 53 134 | CMK | 1.3 1.8 −3.3 | 0 1 13 |
| CMY | 26.0 12.6 17.5 | 89 57 37 | CMYK | 1.1 1.4 1.2 | 0 0 0 |

The estimated primaries are the weak spot, as expected: CMY comes out brown rather than near
neutral, and the overprints with K are very dark (density additivity has no first-surface floor).

### Table

`src/cmyk_ink_table.bin`: 9 points per axis, 9⁴ = 6561 nodes, three little-endian u16 per node
(sRGB-encoded R, G, B), 39,366 bytes. The script reproduces it byte for byte. Its interpolation
error against the model itself, over 3000 random CMYK values (`--report` prints the full grid
study):

| points per axis | bytes | mean ΔE76 | max ΔE76 |
|---|---|---|---|
| 7 | 14,406 | 0.35 | 2.65 |
| **9 (shipped)** | **39,366** | **0.21** | **2.32** |
| 11 | 87,846 | 0.13 | 1.84 |
| 13 | 171,366 | 0.10 | 1.41 |

The largest errors sit where sRGB's red channel clips in deep cyans and teals: a few levels in one
channel, under 2.5 ΔE. Nine points keep the table small for the wasm build.

### The switch

- **CLI:** `--cmyk formula` (the default) or `--cmyk ink`. It holds for every interpreter a run
  makes (plain, sweep frames, bands; a `--bands 2` render of the chart is identical to the plain
  one); `--spool` refuses it, since a spooled job's interpreter is
  made by the window (a job can still choose with `UseFastColor`).
- **PostScript:** `<< /UseFastColor true >> setpagedevice` is the formula and `false` the ink model,
  Ghostscript's parameter with gs's meaning (checked with gs 10.07.1: `-dUseFastColor` and
  `/UseFastColor true` give the formula's 255 26 0 for `0 0.9 1 0`, the default gives gs's profile).
  `currentpagedevice` reports it. pscat's default is `true`, gs's `false`. A non-boolean value is
  ignored with a warning (gs ignores it silently). Like any `setpagedevice` it erases the page and
  does `initgraphics`.
- **Library:** `Gfx::set_cmyk_model(CmykModel::Ink)`.
- It belongs to the page device, as in gs (checked with gs 10.07.1: `gsave << /UseFastColor true >>
  setpagedevice grestore` and the same in `save` ... `restore` bring the earlier value back), so
  `grestore` and `restore` bring an earlier choice back. A colour space keeps the model in force
  when it was made (an Indexed table's image entries, a DeviceN or Separation space, a shading); a
  set colour converts when it is set; an image converts when it is painted.
- **Readback stays the formula's** in either mode: `0 0.9 1 0 setcmykcolor` reads back
  `currentrgbcolor` 1 0.1 0 and `currentgray` 0.359, as gs 10.07.1 reads them whatever its profile
  paints. The ink colour is held beside it for painting only.
- **Every route.** `setcmykcolor` and every colour set through it (Separation and DeviceN tints
  with a CMYK alternate, uncoloured patterns over CMYK), images of every depth, Indexed over
  DeviceCMYK and over a DeviceN space with a CMYK alternate, DeviceN and Separation images, and
  shadings (axial and mesh tested; radial and function shadings share the conversion).
  `tests/cmyk_model.rs` paints one CMYK colour through
  13 routes in both modes and requires the same pixel (mutation-checked: dropping the image or the
  shading branch fails it).
- **Formula mode is unchanged.** Each of the five conversion sites keeps its own expression and
  branches around it. Checked with the two-binary `scripts/identity_check.sh` over every tracked
  `examples/`, `gallery/` and `selftest/drivers/` file plus every tracked file that uses CMYK: 215 of
  215 page renders identical across 176 files (4 `examples/hybrid/compare_*` files fail the same way
  in both trees and are skipped), and the negative control, a file that sets `/UseFastColor false`,
  differs.

### Accuracy against Ghostscript 10.07.1 (comparison only)

Measured after the constants were fixed. gs and pscat render the same file at the same resolution;
the renders are compared in 8 x 8 pixel blocks (so antialiasing and a pixel of offset do not
dominate), over blocks that hold colour in either render, as ΔE76 (sRGB to CIELAB, D65) and the
largest RGB channel difference. `docs/dev/design/cmyk_chart_1717.eps` is a chart of 180 patches
(ramps of each ink, two- and three-colour overprints, each ink under black, rich blacks, a gray
ramp, a skin tone and a teal); the table gives it by the same block method, and per patch below.

| file | formula: mean ΔE / p95 / max, mean RGB | ink: mean ΔE / p95 / max, mean RGB |
|---|---|---|
| cmyk_chart_1717.eps (blocks) | 21.6 / 58.5 / 73.3, 37.1 | 4.5 / 10.1 / 23.3, 9.6 |
| tk_logo.eps | 21.1 / 51.6 / 53.2, 38.2 | 2.3 / 4.1 / 6.6, 4.9 |
| tk_pwrdlogo.eps | 26.0 / 52.9 / 54.5, 43.9 | 2.5 / 4.1 / 6.4, 5.9 |
| xmlgraphics_tiff_preview.eps | 14.7 / 17.5 / 17.5, 29.5 | 2.0 / 3.3 / 3.3, 4.6 |
| ghostpdl_spots.ps | 21.6 / 44.7 / 55.6, 35.8 | 3.6 / 5.7 / 6.7, 9.5 |
| imagemagick_logo.eps | 27.7 / 64.8 / 78.3, 39.8 | 4.2 / 9.2 / 17.1, 12.4 |
| pillow_illu10_no_preview.eps (and its 3 twins) | 12.1 / 12.4 / 20.5, 34.0 | 5.0 / 4.9 / 15.4, 9.5 |
| pillow_pil_sample_cmyk.eps (a CMYK photo) | 2.9 / 12.1 / 16.4, 7.8 | 3.1 / 4.0 / 6.1, 11.3 |

The chart by row, at the 180 patch centres (mean ΔE over all patches 22.0 for the formula, 4.4 for
ink; per row, formula then ink): C 26.9 / 3.4, M 37.4 / 4.0, Y 9.9 / 2.0, K 8.5 / 2.2,
CM 38.0 / 5.8, CY 40.1 / 3.8, MY 13.6 / 2.1, **CMY 9.3 / 8.2 (max 23.3)**, C+K 30.8 / 4.5,
M+K 33.2 / 4.9, Y+K 11.8 / 3.6, **C over red 20.0 / 12.3**, M over C 45.8 / 5.4, Y over M 26.6 / 3.8,
C over Y 39.2 / 3.7, CMYK equal 3.2 / 3.9, rich black 4.7 / 3.3, skin and pastel 2.8 / 4.1, gray
ramp 3.6 / 3.9, teal 34.9 / 3.5. Primaries (sRGB): cyan gs 0 174 239, ink 0 160 228, formula
0 255 255; magenta gs 236 0 140, ink 230 9 128; black gs 35 31 32, ink 38 40 39.

**Where it is weak, as expected.** The three-colour overprint: solid CMY is 54 54 57 in gs and
89 57 37 (brown) in the ink model, and the C-over-red ramp ends there too. The estimated CMY
primary is the cause (density additivity with one trap fraction, no published three-colour aim).
Neutrals made of CMYK in equal parts, skin tones and the gray ramp are about as close as the
formula's (3 to 4 ΔE either way), and the CMYK photo is a little further off on average (mean RGB
difference 7.8 to 11.3) though its worst blocks are much closer. Not retuned: the constants stay
as fixed above.

**The corpus sweep in ink mode** (`PSCAT_CORPUS_CMYK=ink`, report mode; the manifest stays at the
formula's classes): the three files that differed on colour alone pass, `tk_logo` (mean block
difference 23.64 to 2.54), `tk_pwrdlogo` (21.35 to 3.05) and `xmlgraphics_tiff_preview` (21.89 to
3.43). Five passing files come closer (`ghostpdl_spots` 6.19 to 1.61, `imagemagick_logo` 5.63 to
2.28, the four Illustrator 10/CS6 files 4.15 to 0.90). One passing file, `pillow_pil_sample_cmyk`,
goes over the line (5.46 to 9.08, `differs`). Net: 35 of 42 would become 37 of 42.

### Size

The table is 39,366 bytes. The wasm32 build (`--no-default-features`, `build_wasm.sh`) grows from
15,696,194 to 15,746,094 bytes (+49,900). The npm package (`build_npm.sh`, measured with `npm pack
--dry-run`): tarball 7,050,944 to 7,094,186 bytes (+43,242; the cap is 7 MiB, 7,340,032), unpacked
15,921,399 to 15,971,299 (+49,900; the cap is 20 MiB). #1715 can make it optional.

### Swapping in a measured table later

Only `src/cmyk_ink_table.bin` and `GRID` in `src/cmyk.rs` change: the lookup takes any grid size
whose bytes match (the type of the `include_bytes!` static fixes the size at build time). The
`corners_are_the_documented_primaries` test pins the current corners and would be updated with it.

### Deferred

- Which mode is the default: the owner's call, from `docs/dev/design/cmyk_models_1717.png` and the
  numbers above.
- SWOP aims instead of GRACoL's, if a citable source turns up.
- A three-colour (CMY) aim, which would fix the brown CMY.
- A `cmyk` option on the MCP tools and the wasm/npm API (PostScript's `UseFastColor` works there
  already).
