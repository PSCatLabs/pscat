## `usefont` and the bf operators: more of the CIDInit procedure set (issue #1680, 2026-12-04)

Follow-up to #1655 (`notes/1655-cmap-resources.md`). `usefont`, `beginbfchar`/`endbfchar` and
`beginbfrange`/`endbfrange` are in `/CIDInit /ProcSet findresource`, matched to Ghostscript 10.07.1
(`tests/cmap_resources.rs`: `BF_CASES` pins the result of 136 bodies at the `end...` call and at
`defineresource`, `FONT_DECODES` the descendant font and CID of every code, and both are run through
gs again when it is installed). Every `pdftops` file stopped on `usefont` (#1731); the
end-to-end test of #1731 no longer strips it, and `a_pdftops_file_with_text_runs_whole_...` runs a
`pdftops -level3` file with text (a PDF `gs pdfwrite` makes at test time) and compares its ink box
with gs's.

- **`usefont`** is gs's `/.FontIndex exch def`: it defines `.FontIndex` in the *current dictionary*
  (refused in systemdict and in a built CMap dictionary, journaled under `save`), takes any operand
  and needs no open CMap. `begincmap` defines `.FontIndex 0` (and `Identity-H`/`-V` have it). Every
  `end...` call reads `.FontIndex` through the dictionary stack (`undefined` if nothing has it, but
  only when the call has a record to make) and each record it makes carries that font. A value that
  is not an integer from 0 to 255 is not refused there but at `defineresource`: `typecheck` for a
  non-integer, `rangecheck` for an integer out of range.
- **Typed defects.** `.buildcmap` raises `typecheck` or `rangecheck` for a bad record, so the code
  map notes a `Defect` (`Range`/`Type`) and not a flag. gs's order, measured: the code space ranges,
  then the mappings, then the notdef mappings; inside a map the calls in the order they were made; a
  call with an item left over is `rangecheck` before any of its records; inside one record the
  `typecheck` wins over the `rangecheck`, and a bad font is a defect of every record of its call.
- **The bf records** are what `.addbfrange` makes (`gs_cmap.ps`): a single code (a `bfchar`, a range
  whose ends are `eq`, each element of an array value) is a record whose prefix is the whole code,
  with no key; a range keeps all but the last byte of its low end as the prefix and takes the
  *whole* length of its high end as the key size, so a two-byte range `<0041> <0043>` matches only
  three-byte codes (`<00 00 41>` to `<00 00 43>`) and a three-byte one makes a record of five bytes
  that `defineresource` refuses (`rangecheck`, as for ends of different lengths). That is gs, and it
  is what a `ToUnicode`-style `<0000> <00ff>` range does there. An array value gives each code its
  own destination, counting the last byte up with no carry (`<ff>` goes to `<00>`), the array
  decides how many records and the high end is not read. bf records are never merged. A bf record
  that matches decodes to CID 0 and takes the bytes it matched, in the last-defined-first order of
  the cid records (a `bfchar` after a `cidrange` wins and the other way round). A destination is a
  name, or a string of 1 to 255 bytes; an empty string, an array or a dictionary is built and
  refused at `defineresource` (`rangecheck`, `rangecheck`, `typecheck`), a longer one (over 255 bytes) is
  `rangecheck` at the call, and anything else `typecheck` there.
- **Errors where gs raises them** (all measured): at the call, a destination that has no `length`
  (`typecheck`), a `noaccess` string anywhere it is read (`invalidaccess`), a range whose ends are
  not strings and not `eq` (`typecheck`), an empty low end (`rangecheck`), a high end over 255 bytes;
  at `defineresource`, a code that is not a string (`typecheck`), a code over 4 bytes, an odd
  item left over.

Limits: an `end...` bf call charges the walk to its mark plus one step per 64 records it will make
(an array value makes one record an element, so the array's length counts, not the one operand),
asks the memory cap for the copy of its operands and the records before making them, charges the
copy of its code strings by their bytes (destinations are not copied: only their length is read),
reads the clock every 1024 records, and charges the code map's copy as the cid calls do. `usefont`
charges the journal's copy of the dictionary under a `save`. Mutation-checked: the walk (two tests),
the code copy, the shared-map/journal copy of a bf call, and `usefont`'s copy each fail their test
when removed. Not separately killable: the up-front memory ask (the clock read at the 1024th record
and `look_before_publish` see the same heap afterwards) and the 1024-record clock read (a time test
would be flaky).

Deviations (each a `deviation_*` test):

| What | gs 10.07.1 | pscat |
|---|---|---|
| An empty code in `beginbfchar`/`beginbfrange` (`<> <41>`, `<> <>`) | accepted; `show` then loops forever (the code takes no bytes) | `rangecheck` at the `end...` call, as for an empty cid code |
| A glyph name a bf record maps to (`<43> /A`) | drawn by name: a CIDFont's `BuildGlyph` is given `/A`; `CIDFallBack` draws notdef | CID 0 (the value is not kept); a string value is CID 0 in both |
| A `noaccess` array as a destination list (`[...] noaccess`) | `invalidaccess` | pscat's arrays carry no `noaccess`; read |

Not done (follow-ups): `beginusematrix`/`endusematrix` (composefont does not apply a CMap's
`FontMatrices` yet), rearranged fonts (gs prints "REARRANGED FONTS NOT IMPLEMENTED YET"), read-only CMap
dictionaries (pscat does not model dictionary access: `readonly` on a dictionary is a no-op, so
`def`/`put` into a built CMap's dictionary cannot be refused as gs does; the CIDInit operators
already refuse), shipping gs's CMaps (see the licence findings in the PR).
