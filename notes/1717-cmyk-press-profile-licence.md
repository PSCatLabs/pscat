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
profile and no Ghostscript output or source went into the model. All constants were fixed, and
committed, before the first comparison with Ghostscript; gs renders are used below only to report
the result.

| Constant | Value | Source |
|---|---|---|
| Paper, C, M, Y, K, red (M+Y), green (C+Y), blue (C+M) solids, CIELAB D50/2° | paper 95 0 −2; C 55 −37 −50; M 48 74 −3; Y 89 −5 93; K 15 0 0; R 47 68 48; G 50 −68 25; B 24 17 −46 | GRACoL 2006 (coated #1) aims, as printed in *Printer's Guide to G7*, Techkon USA / Datacolor, June 2014, p. 5 (<https://techkon.datacolor.com/wp-content/uploads/2014/06/Techkon-G7-Guide-063014.pdf>). These are the press aims a printer steers to, not characterization data. |
| Tone value increase at 50% | 14.3%, all four inks | ISO 12647-2 paper types 1 and 2 (coated, GRACoL's paper class), as listed in Esko's *Printing Standards* (Color Pilot 20 docs), <https://docs.esko.com/docs/en-us/colorpilot/20/otherdocs/PrintingStandards.pdf>. |
| Yule-Nielsen n | 2 | Yule and Nielsen, TAPPI 34 (1951); for AM halftones on coated paper reported values mostly lie between 1.5 and 2.5 (Wyble and Berns, "A critical review of spectral models applied to binary color printing", *Color Res. Appl.* 25(1), 2000). The round middle value. |
| Print order | K, C, M, Y | The usual offset four-colour order. |
| Colorimetry | D50 PCS white, CIE Lab, Bradford D50→D65, IEC 61966-2-1 sRGB | Textbook. |

**Why GRACoL aims, when gs's default profile is SWOP.** The only full, citable set of solid and
overprint aims found was GRACoL 2006's. SWOP Coated #3 aims (TR 003) were not found in a public
specification or guide; the figures on mailing lists were not used, and lifting the solids out of
the TR 003 characterization file would be using the measured data the owner excluded. The owner's
decision allows "SWOP/GRACoL-style" aims. The dot gain is the coated-paper ISO 12647-2 value, the
class GRACoL's paper belongs to, rather than SWOP's older 20/20/18/22 (McDowell, *Characterization
of SWOP Printing*, IS&T 1998), so aims and gain describe the same paper.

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
