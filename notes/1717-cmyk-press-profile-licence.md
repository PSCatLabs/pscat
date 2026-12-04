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
| ICC Characterization Data Registry, guideline on use | Archived copy of `color.org/registry2.xalter`: <https://web.archive.org/web/20231216225350/https://www.color.org/registry2.xalter>. The live URL now redirects to `registry.color.org`, which no longer shows this text. | "Registered characterization data sets may be used for the creation of profiles, subject to the following restriction. [...] any profiles which are produced from registered data must include the charTargetTag with the value "ICCHDAT refer.name" [...]" | **Supporting, not a grant.** The ICC expects derived profiles, and an ICC profile is a derived table. But the ICC does not hold the rights to the data; Fogra does. This also explains why commercial profiles such as ISO Coated v2 are derived from FOGRA39 under their makers' own licences. |
| CGATS21-2 CRPC1 to CRPC7, Idealliance | <https://registry.color.org/cmyk-registry/> lists the data sets with no terms. The profile page <https://registry.color.org/profile-registry/CGATS21_CRPC7> says: | "This profile is made available by IDEAlliance®, with permission of X-Rite, Inc., and may be used, embedded, exchanged, and shared without restriction. It may not be altered, or sold without written permission of IDEAlliance." | **No.** The profiles forbid alteration, and no terms were found for the raw data. |
| CGATS TR 001 (SWOP), ANSI CGATS | <https://www.color.org/chardata/CGATS_TR_001.xalter> | No terms stated. The data comes from an ANSI technical report. | **No.** Nothing grants anything. |
| `CGATS001Compat-v2-micro.icc`, saucecontrol/Compact-ICC-Profiles | <https://github.com/saucecontrol/Compact-ICC-Profiles> (repo licence CC0-1.0) | Its readme says the mapping "is based on the CGATS TR 001-1995 characterization data" and that "the perceptual mapping is modeled on the appearance of Adobe's `U.S. Web Coated (SWOP) v2` profile". | **Not clean.** CC0 itself is compatible, but the author can waive only rights he holds. The upstream data has no stated terms, and he tuned the mapping toward Adobe's profile. Its LUT is also coarse: 6 points per axis. |

### Alternatives for the owner

1. **Ask Fogra in writing.** Ask whether a table fitted from FOGRA39, credited to Fogra and
   shipped under MIT OR Apache-2.0, is acceptable under "free use". If Fogra says yes, this is
   the best source: FOGRA39 is the reference Ghostscript's and Adobe's defaults are close to,
   and the plan in #1717 then applies unchanged.
2. **Accept Fogra's terms as a separate licence component.** Ship `FOGRA39.txt` unmodified,
   with the attribution Fogra asks for. Build the table from it, at build time or with a
   checked-in script, and list the data and the table as their own component in
   `licenses/assets.json` and `THIRD_PARTY_NOTICES.md`, as the fonts are. The component's terms
   would be Fogra's, not MIT OR Apache-2.0. That fits "permissive and commercial-friendly" but
   not "under pscat's licence", and it still relies on reading "free use" as covering the
   fitted table.
3. **A fitted ink model with no measured dataset.** A Neugebauer / Yule-Nielsen model takes the
   16 Neugebauer primaries (paper, C, M, Y, K and their overprints, as Lab) and one dot-gain
   parameter per ink, and generates the full table from about 50 numbers. The numbers could
   come from published process-colour aim values (the ISO 12647-2 solids and overprints are
   widely republished), from a free measurement the project makes itself, or be hand-tuned. A
   handful of physical constants is far less exposed than a 1617-patch dataset. It is also
   pscat's own work, so MIT OR Apache-2.0 is clean. Expect it to land within a few levels of a
   real profile on solids and overprints, and worse in the three-colour and dark regions.
4. **Fitting to Ghostscript renders is ruled out.** Rendering CMYK patches through gs 10.07.1
   and fitting to the output samples Artifex's AGPL profile, which the owner's decision forbids.
   gs output may be used only to compare renders.

The formula-versus-profile switch, the CLI flag and the PostScript-level control in #1717 do
not depend on the data source, so they can go ahead whichever data option is chosen.
