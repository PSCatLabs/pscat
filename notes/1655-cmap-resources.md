## CMap resources and the CIDInit procedure set: part 1 of `composefont` (issue #1655, 2026-12-02)

The `CMap` resource category and the `CIDInit` procedure set now exist, matched to Ghostscript
10.07.1 (`tests/cmap_resources.rs` pins every value and runs the same cases through gs when it is
installed). Parts 2 and 3 of `composefont` (#1272) are CIDFont resources (#1656) and the Type 0
font that `show` decodes through a CMap (#1657).

- **The procedure set.** `/CIDInit /ProcSet findresource` is a dictionary of `begincmap`,
  `endcmap`, `usecmap`, and `begin`/`end` of `codespacerange`, `cidrange`, `cidchar`,
  `notdefrange` and `notdefchar` (`src/ops/cidinit.rs`); they are not in systemdict, as in gs.
  `bfchar`/`bfrange`, `usefont`, `usematrix` and rearranged fonts are not there yet.
- **The representation.** `begincmap` puts an opaque, immutable code map
  (`Value::CMap(Rc<cmap::CMap>)`, `type` answers `gs_cmap_adobe1_t` as gs does) in the current
  dictionary as `CodeMap`; each `end...` call replaces it with one that has the block added
  (copy-on-write, so a `restore` or a program holding the old map sees the old one). A range is its
  two ends, never expanded. `CMap::decode_next(bytes)` gives the CID, the font index, the bytes
  taken (at least 1, at most what is left) and the records it visited, which `show` (#1657) is to
  charge.
- **Decoding is gs's, quirks included** (`gs_cmap_adobe1_decode_next`, `gsfcmap1.c`): the code
  space ranges are not used to decode, only checked at `defineresource`; records are searched
  last-defined first (a later block, or the program's own after `usecmap`, wins), and within one
  block's merged record the first match wins; only the first `endnotdef...` call maps a whole range
  to one CID (later ones add the offset, as `cidrange` does); a code nothing maps is CID 0, as long
  as a partial match (gs's own rule) or the shortest mapping says; a tail shorter than that is no
  glyph (gs's `show` draws CID 0 for it). A four-byte range wraps the CID at 32 bits, as gs's C
  `int` does.
- **Errors where gs raises them.** At the `end...` call: a code that is not a string or a CID that
  is not an integer (`typecheck`), an empty code or a CID outside 0 to 65535 (`rangecheck`); with
  no `begincmap` open, `undefined` (gs's `.TempMaps`). At `defineresource` (gs's `.buildcmap`):
  no code space range, a bad one, an item left over, a code over 4 bytes, ends of different
  lengths (`rangecheck`), and gs's checks of `CMapName`, `CMapType`, `WMode`, `CMapVersion`,
  `XUID`/`UniqueID`, `UIDOffset` and `CIDSystemInfo`. A CMap with no `CMapName` gets the key and
  one with no `CIDSystemInfo` gets `[null]`, as gs's `DefineResource` does.
- **`Identity-H` and `Identity-V`** are built in (the ranges of gs's `Resource/CMap` files), with
  `resourcestatus` 2 -1 as gs answers before it loads them; `CMap` is listed in `Category`.

Limits: an `end...` call charges the walk to its mark and its groups, asks the memory cap for the
records and the copy of its codes before making them, and reads the clock every 1024 groups; every
copy of a code map (because it is shared, or the journal's under a `save`), `usecmap`'s copy of
the parent's maps, `endcmap`'s move of the open blocks into the maps, and `defineresource`'s scan of
an `XUID` are charged before they are made. Nothing is popped or written until every check
has passed, so a refused call leaves the stack and the map as they were. Each charge was
mutation-checked against its test.

Deviations (each a `deviation_*` test):

| What | gs 10.07.1 | pscat |
|---|---|---|
| `resourcestatus` of a loaded built-in CMap | `1` and its size | `2 -1` |
| CMaps listed by `resourceforall` | the 181 of `Resource/CMap` | `Identity-H`, `Identity-V` |
| A CMap dictionary's internals | `.CodeMapData`, `.FontIndex`, `.TempMaps`; `CodeMap` `null` until defined | `CodeMap` only, there from `begincmap` |

Not pinned: a key over 255 bytes in a range (gs also prints a message), ends of mismatched lengths
that happen to cancel out inside one merged record (gs builds a garbled map, pscat refuses it),
and a four-byte offset past 2^31 (gs's arithmetic is signed there).
