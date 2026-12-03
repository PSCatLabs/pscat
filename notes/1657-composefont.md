## composefont and Type 0 fonts shown through a CMap: part 3 of `composefont` (issue #1657, 2026-12-03)

`composefont` exists, and a Type 0 font with `FMapType` 9 shows its text through its CMap into
CIDFonts, matched to Ghostscript 10.07.1 (`tests/composefont.rs` pins every value and runs the
same cases through gs when it is installed and has `CIDFallBack`). Parts 1 and 2 were CMap
resources (#1655) and CIDFont resources (#1656). With this, `composefont` (#1272) is defined and
the PLRM operator list has no `missing` line left.

- **The font.** `key cmap array composefont` takes a CMap resource key or a CMap dictionary
  `defineresource` has built (an unbuilt one is `invalidfont`), and CIDFont dicts or CIDFont
  resource keys; it makes gs's dict (`FontType` 0, `FMapType` 9, `WMode` from the CMap,
  `FontMatrix` identity, `Encoding` `[0 1 ...]`, `PrefEnc` null, an empty `FontInfo`, `CMap`,
  `FDepVector`, `FontName` the key as given) and files it as `definefont` does. `scalefont` and
  `makefont` scale only the Type 0 font; the descendants keep their identity matrix, as in gs.
- **Showing.** `setfont` keeps the built code map and `FDepVector` (`FontState::composite`);
  each step decodes one code with `CMap::decode_next` and draws its CID through
  `cidfont::glyph_for_cid`. A tail too short to be a code, and a code nothing maps, draw CID 0;
  a CID the font has no glyph for draws CID 0 too. The descendant's em-unit `FontMatrix` is
  composed with the Type 0 font's and divided by 1000 for the outline painter. An empty
  `FDepVector` is `rangecheck` at the first glyph, as gs.
- **The family, as gs.** `stringwidth`, `charpath`, `ashow`, `awidthshow`, `xshow` (it counts
  codes: `<00240025> [1] xshow` is `rangecheck`) all decode the same way. `widthshow`
  compares its character with the whole code, big-endian, and takes any integer (one no code can
  be widens nothing). `cshow` hands its procedure the code's **last byte** (`<00245467ABCD>`
  gives 36, 103, 205) and runs it with the descendant, scaled by the Type 0 font's matrix, as the
  current font (a copy: `currentfont C eq` is false); `rootfont` gives the Type 0 font there, and
  the Type 0 font is back after the call. `kshow` is `invalidfont`; `glyphshow` is `invalidfont`
  for a name and `typecheck` for an integer.
- **`cid glyphshow`** on a CIDFont draws the CID's glyph (#1656 left it `typecheck`): a negative
  CID is `rangecheck`, before the current point is checked; a real is `typecheck`.
- **Output.** The glyphs paint as a catalog face's do: PDF output embeds them in the face's
  subset with a `ToUnicode` map and SVG draws their outlines. The character a glyph draws is
  the face's `cmap` read backwards (`composite::char_of_glyph`), made once per face the first
  time a CID glyph is shown with PDF text or recorded text wanted, by asking the `cmap` for each
  code point of Unicode planes 0 to 2 (about 20 ms; `Subtable::codepoints` cannot be stopped
  and a hostile range can name four billion); it is what the page's recorded text (#1563) and
  PDF text carry. Where code points share a glyph the lowest wins, except that a CJK radical or
  compatibility ideograph gives way to the unified ideograph (Noto draws U+2F00 and U+4E00 with
  one glyph).

The acceptance check (#1272's own) is `a_cjk_line_through_composefont_matches_ghostscript`: the
line 한국어 テキスト 漢字, as glyph indices of Noto Sans KR shown through `Identity-H`, against
gs 10.07.1's render of the same program, fewer than 5 pixels differing by more than 600 (summed
RGB) at 400 x 80 (0 do; antialiasing differs by up to about 570 along edges). The reference,
`tests/data/composefont_cjk_gs10.07.1.png`, was made by giving gs the same face: gs draws a
variable font at its default instance (Thin), so the Regular instance pscat pins was cut with
`python3 -m fontTools.varLib.instancer NotoSansKR-Regular.ttf wght=400`, mapped into gs as a
CIDFont by a `cidfmap` of one line in a directory passed with `-I`:

    /NotoSansKR-Regular << /FileType /TrueType /Path (.../static.ttf) /SubfontID 0 /CSI [(Identity) 0] >> ;

and rendered with `gs -sDEVICE=png16m -dGraphicsAlphaBits=4 -dTextAlphaBits=4 -g400x80 -r72`.
`a_cjk_line_through_composefont_matches_a_fresh_ghostscript_render` does that again when gs is
10.07.1 and fontTools is installed (CI has gs 10.06, so the committed PNG is the check there).

Limits: each glyph's CMap lookup is charged a step per record and entry it visited
(`Decoded::work`, as building the map charged its entries; `Identity-H` is 256 records, so a code
of its last costs 256 steps); `xshow`'s count of the codes is charged the same way, with a look
at the limits every 1024 codes or 1024 steps of lookups (Codex round 2). `composefont` charges its walk of the array (a step per 64 slots,
the memory cap asked first), and a string key, CMap key or descendant key is made a name by
`key_as_name` (charged). The backwards `cmap` asks the memory cap for 16 bytes a glyph before it
is made, counts the code points it asks for as work and looks at the limits every 16384 of them;
a refused one keeps nothing. A `cshow` procedure's scaled descendant asks the memory cap for its
copy and is charged a step per 64 entries (Codex round 1). Each step charge was mutation-checked against its test (`the_lookup_work_is_charged_per_glyph`,
`a_long_descendant_array_is_charged`, `a_cshow_copy_of_a_large_descendant_is_charged`,
`xshow_counting_stops_soon_after_the_step_limit`, `tests/composefont_memory.rs`). The backwards map's
up-front memory ask is not observable by a test: without it, the look after the map is made
refuses the same call (nothing is cached), with the map's memory briefly taken.

Deviations (each a `deviation_*` test):

| What | gs 10.07.1 | pscat |
|---|---|---|
| `OrigFont` | the font itself | absent (a dict holding itself is never freed) |
| A base font (`Font` dict, or a key no CIDFont has) in the array | taken | `invalidfont` |
| `WMode` 1 (`Identity-V`) | glyphs set down the page | `WMode` 1, glyphs set across |
| A CID past the face's glyphs | advances one em | draws CID 0 |
| A `kshow` procedure that sets a Type 0 font | the show carries on through the CMap | `invalidfont` |
| A `show` in a Type 0 `cshow` procedure (descendant current) | depends on the string: `(A)` draws under a one-byte CMap, `(AB)` is `rangecheck` | `typecheck`, as a CIDFont's `show` is |
| `CIDFallBack`'s face (all widths) | DroidSansFallback | Noto Sans KR (#1656) |

Proposed follow-ups (beyond #1272's check): vertical writing (`WMode` 1 metrics,
`setcachedevice2`'s vertical origin), base fonts as descendants (gs draws a CID through a Type 1
or TrueType font), `usefont` and more than one descendant per CMap (`Decoded::font_index` is
always 0 until the CIDInit procedure set has `usefont`), and the `FMapType`s 2 to 8 of
Level 2 composite fonts.
