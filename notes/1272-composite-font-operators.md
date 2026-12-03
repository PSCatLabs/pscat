## findencoding, rootfont, undefinefont: the first slice of the composite-font operators (issue #1272, 2026-12-02)

Three of the four composite-font names the PLRM coverage check (#1280) listed as `undefined` now
exist, each matched to Ghostscript 10.07.1 (`tests/composite_font_operators.rs` pins every value and
runs the same cases through gs when it is installed). `composefont` is still missing.

- **`findencoding`** (`src/ops/level2.rs`) is `key /Encoding findresource`, as gs defines it: the
  program's own `Encoding` instances (local, then global; global only in global VM mode, #1636), then the built-in `StandardEncoding` and
  `ISOLatin1Encoding`, which survive `undefineresource`. A missing key is `undefinedresource`, a
  `null` key `typecheck`, a string key is the name.
- **`undefinefont`** is `key /Font undefineresource`, as gs defines it: the entry goes from
  `FontDirectory` (journaled, so a `restore` brings it back), any key type is accepted, and a missing
  key is no error. The font dictionary is untouched.
- **`undefineresource` with a `null` key** removes nothing and is no error in every category, as in
  gs (it was `typecheck`, the error `undef` gives, since `null` cannot be a key).
- **`rootfont`** answers the current font. The PLRM's root font differs from the current font only
  while `show` runs a descendant of a Type 0 font, which pscat cannot make yet (a `/FontType 0`
  dictionary is drawn with the stand-in face), and gs gives the same answer outside a composite font:
  after `setfont`, and inside a Type 3 `BuildChar`.

Limits: a string key is made a name (its text copied, up to three times its length for bytes that
are not UTF-8, and interned) before the lookup. `findencoding` and `undefinefont` make that name
themselves (`key_as_name`), after asking the limits for both copies (`charge_copy`) and before a
closing look (`look_before_publish`), so nothing is changed or pushed past a limit; their cost rows
are `linear S@0`, not the known gap `findresource`/`undefineresource` carry. The journal's copy of
`FontDirectory` under a `save`, which `/Font undefineresource` made uncharged too, is now asked of
the limits first (`dict_snapshot_slots`). Both charges were mutation-checked against their tests.

Deviations (each a `deviation_*` test):

| What | gs 10.07.1 | pscat |
|---|---|---|
| `rootfont` (and `currentfont`) with no font set | its default font dictionary | `invalidfont` |
| `systemdict /findencoding get type` | `packedarraytype` (a procedure) | `operatortype` |
| local `undefinefont` of a standard face `findfont` loaded | stays (gs loads it in global VM) | removed (one VM); `findfont` loads it again |
| `Encoding` resources | 15, `SymbolEncoding`, `WinAnsiEncoding`, `MacRomanEncoding`, ... | the two systemdict encodings (all fifteen since #1658, `notes/1658-encoding-resources.md`) |

Still to do for #1272: `composefont`, which needs `CMap` and `CIDFont` resources (the CIDInit
procedure set's `begincmap` ... `endcmap` and `StartData`), a Type 0 font dictionary that `show`
decodes through its CMap (FMapType 9), and CIDFontType 0/2 descendants over the catalog's CJK faces
(Noto Sans KR/JP, today reached by UTF-8 through `cmap`); `rootfont` then answers the Type 0 font
inside a descendant's glyph.
