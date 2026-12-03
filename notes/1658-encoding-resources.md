## Encoding resources: gs's fifteen for `findencoding` and `resourceforall` (issue #1658, 2026-12-02)

Follow-up of #1272's first slice. `Encoding` had two resources, `StandardEncoding` and
`ISOLatin1Encoding`; gs 10.07.1 has fifteen, so `/SymbolEncoding findencoding` was
`undefinedresource` here and fine there.

- **`RESOURCE_ENCODINGS`** (`src/encodings.rs`) is gs's list; **`resource_encoding(name)`** gives a name's 256
  glyphs. The eleven that were not carried (`WinAnsiEncoding`, `MacRomanEncoding`,
  `MacRomanEncodingForTrueType`, `MacExpertEncoding`, `PDFDocEncoding`, `ExpertEncoding`,
  `ExpertSubsetEncoding`, `.GS_extended_SymbolEncoding`, `Wingdings`, `CEEncoding`, `NotDefEncoding`) are
  sparse tables in `src/encodings/gs.rs`, dumped from gs (`THIRD_PARTY_NOTICES.md`). `SymbolEncoding` and
  `DingbatsEncoding` were already in `encodings.rs` (they drive the catalog's Symbol and Dingbats faces)
  and are unchanged, so no render moves.
- **The built-in layer** (`builtin_instances` in `src/ops/level2.rs`) holds all fifteen, made on the first
  lookup or listing: `StandardEncoding` and `ISOLatin1Encoding` are still the systemdict arrays, the other
  thirteen are new read-only arrays, the same object on every `findencoding` (`eq` is true). They are
  asked of the memory cap and counted as work (a step per 64 slots) before they are made
  (`builtin_layer`), so a refused call leaves its operand and the layer unmade; a tight limit no longer
  meets them unasked. `undefineresource` leaves all fifteen, as gs does (probed for `WinAnsiEncoding`,
  `StandardEncoding`, `SymbolEncoding` and `CEEncoding`).
- **`resourceforall`** on `/Encoding` lists the fifteen, sorted, with a program's own definitions.
  gs's order is a hash order, so the tests compare the listing as a set. Five of gs's names come from
  its `Resource/Encoding` directory (`Wingdings`, `ExpertSubsetEncoding`, `ExpertEncoding`,
  `NotDefEncoding`, `CEEncoding`), so a gs installed without its `Resource` tree lists ten; the tests pin
  the stock install.

Tests: `tests/encoding_resources.rs` runs each of the fifteen arrays against `tests/data/gs_encodings.txt`
(the dump, one gs process per name) and, when gs is installed, against gs itself; also length, type and
access, the listing, `findencoding` against `findresource`, and the limit charge (mutation-checked).
`tests/encoding_resources_memory.rs` is the memory-limit case, in a binary of its own.

### Deviations

| What | gs 10.07.1 | pscat |
|---|---|---|
| `ISOLatin1Encoding` code 8#055 | `minus` (as the PLRM's table) | `hyphen`; the other 255 codes agree. Changing it would change what a program that re-encodes a font with `ISOLatin1Encoding` draws for a hyphen (the examples and the font guide use that idiom): a visible change for its own issue, so it is left |
| `SymbolEncoding`, `DingbatsEncoding` in systemdict | there | resources only (two more 256-slot arrays on every `Interp`) |
| `type` of the seven packed ones | `packedarraytype` | `arraytype` (pscat's `type` never says `packedarraytype`) |
| `wcheck` of `StandardEncoding`, `ISOLatin1Encoding` | false | true: the systemdict arrays have always been writable; the thirteen new ones are read-only |
| `gcheck` of every instance | true | false, as for every composite object |
| `resourcestatus` of the five file-backed names | 2 (on disk), then 1 after a `findresource` | 0, like the rest |
