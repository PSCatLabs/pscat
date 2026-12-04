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
closer to gs than FOGRA39, and FOGRA39 would leave a systematic difference from gs.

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
