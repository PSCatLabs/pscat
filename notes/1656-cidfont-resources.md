## CIDFont resources over the catalog CJK faces: part 2 of `composefont`, first slice (issue #1656, 2026-12-03)

The `CIDFont` resource category now exists, with CIDFonts over the catalog's Noto Sans KR and JP
faces, matched to Ghostscript 10.07.1 (`tests/cidfont_resources.rs` pins every value and runs the
same cases through gs when it is installed and has `CIDFallBack`). Part 1 was CMap resources
(#1655, `notes/1655-cmap-resources.md`); part 3 is the Type 0 font that `show` decodes through a
CMap (#1657).

- **What gs exposes.** gs 10.07.1 lists two CIDFonts: `CIDFallBack`, its CJK substitute, a
  CIDFontType 2 (`FontType` 11) font over `Resource/CIDFSubst/DroidSansFallback.ttf` with the
  `Adobe-Identity-0` collection, `CIDCount` 65536, `GDBytes` 2, `FontMatrix` identity, `FontBBox`
  in em, an identity `CIDMap` (CID = glyph index); and `ArtifexBullet`, a one-glyph CIDFontType 0
  font. A CIDFont name nothing maps (`/Ryumin-Light`) is `undefinedresource`.
- **What pscat gives.** `CIDFallBack` over Noto Sans KR (it has the Hangul syllables, the kana and
  8,138 ideographs; Noto Sans JP has 12,747 ideographs and no Hangul), and a CIDFont of each face
  under its catalog name (`NotoSansKR-Regular`, `NotoSansJP-Regular`). Each is CIDFontType 2 with
  gs's keys and values for `CIDFallBack` where they do not depend on the face, `FontName` the
  file stem as a string, and `NumGlyphs`, `FontBBox` and `FontInfo` (family, notice, version,
  italic angle, fixed pitch, underline, all from the face) from the Noto face. A name is there
  only when its face is installed (a pack face's pack included).
- **Lazily built.** A CIDFont's dict is made from its face on the first `findresource` and kept in
  the category's built-in layer, so a second `findresource` gives the same dict (`eq`, as gs).
  `resourcestatus` and `resourceforall` only scan the catalog directories for the file: a face is
  about 10 MB (#1214's lesson). A face read here is the one `findfont` reads (one registry, one
  FID per face); a race in `register_face`, where two interpreters in one process could register
  the same file twice under two FIDs, is closed by looking again under the write lock.
- **The seam for #1657.** `font::cidfont::glyph_for_cid(dict, cid)` gives the registry face and
  glyph index a CID draws with, or `None` (draw CID 0): a CIDFontType 2 dict whose face is a
  registry face, `cid < CIDCount`, glyph index `cid + CIDMap` (an integer) inside the face.
  `tests/cidfont_resources.rs` pins it against the face's own `cmap` (U+AC00). These dicts have
  gs's identity `FontMatrix`, a 1-em glyph space, while the outline pipeline works in 1000 units
  an em (`FontState::matrix`): #1657 scales by the face's `unitsPerEm` when it draws through one.
- **The show family refuses a CIDFont**, as gs does: `setfont`, `scalefont`, `makefont`,
  `currentfont` and `rootfont` take one, while `show`, `ashow`, `widthshow`, `awidthshow`,
  `kshow`, `xshow`/`yshow`/`xyshow`, `cshow`, `stringwidth`, `charpath` and a name `glyphshow` are
  `typecheck`, an empty string included, after the current-point check (`nocurrentpoint` first)
  and, for `xshow`, after the number count (`rangecheck` first), which counts bytes on a CIDFont
  (`<e38182> [1] xshow` is `rangecheck`). `FontState::cid` records it at
  `setfont`, as gs records the built font's type.

Limits: the first `findresource` of a CIDFont whose face is not loaded asks the memory cap for the
file's size and counts it as work, a step per KiB (`charge_copy`), before the read; the clock is
read again before the font is published, and a refused call leaves its operands on the stack
(`tests/cidfont_resources_memory.rs`, mutation-checked: without the charge the step-limit case
loads the face and passes). The dict itself is twenty-odd entries whatever the face. A face a
`findfont` already read costs nothing more, and `findfont`'s own read of a face is still not
charged (unchanged here).

Deviations (each a `deviation_*` test):

| What | gs 10.07.1 | pscat |
|---|---|---|
| CIDFonts listed | `CIDFallBack`, `ArtifexBullet` | `CIDFallBack`, `NotoSansJP-Regular`, `NotoSansKR-Regular` |
| `CIDFallBack`'s face | DroidSansFallback | Noto Sans KR (`NumGlyphs`, `FontBBox`, `FontInfo` differ) |
| `resourcestatus` of a loaded catalog CIDFont | `1` and its size | `2 -1` (as a loaded built-in CMap) |
| `CIDMap` | three 44000-byte strings of identity entries | the integer 0 (the PLRM's offset form) |
| `FID` | a `fonttype` | an integer, as every pscat font's |
| gs internals (`Path`, `File`, `sfnts`, `TT_cmap`, `Decoding`, `OrigFont`, `XUID`, ...) | present | absent |
| `definefont` of a built-in CIDFont | `invalidaccess` (read-only) | defined (no dictionary access is modelled); `show` still refuses it |
| `cid glyphshow` | draws the glyph | `typecheck` until #1657 draws by CID |
| a `kshow` procedure that sets a CIDFont | the show carries on | `typecheck` |

Not done in this slice (the rest of #1656):

- **Program-defined CIDFonts.** `defineresource` in `CIDFont` stores any dict (as for a category
  pscat does not interpret); gs's `.buildcidfont` checks it (a copy of `CIDFallBack` without
  `CIDSystemInfo` is `rangecheck`, without `CIDCount` or `GDBytes` `undefined`, without `CIDMap`
  or `FontMatrix` `invalidfont`, measured) and adds `FontType`, `FID`, `OrigFont` and
  `PaintType`.
- **`StartData` and CIDFontType 0** (CFF/Type 1 charstrings read from `GlyphData`, `FDArray`,
  `FDBytes`/`GDBytes` offsets), so a CID-keyed font file runs.
- **Adobe orderings over the catalog faces** (gs's `cidfmap` `/CSI [(Japan1) 6]` form: CID to
  Unicode by the `Adobe-Japan1-UCS2` CMap, then the face's `cmap`), which needs the orderings'
  CID-to-Unicode tables. Until then `CIDSystemInfo` says `Identity`, which is what the fonts do.
