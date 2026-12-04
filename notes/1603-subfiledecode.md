## `SubFileDecode`, the filter that ends at a count or a string (#1603, 2026-12-01)

`source << /EODString (x) /EODCount n >> /SubFileDecode filter` and `source n (x) /SubFileDecode filter`
(`src/file.rs` `SubFileState`, `src/ops/file.rs` `filter`). It passes its source up to an end marker and then
reports end of data, so a program can cut a stream out of itself (`currentfile`) and hand it to the code that
reads it: the PDF reader a Ghostscript `ps2write` file embeds does exactly that for every stream, inline image
and `%%EOF` skip. Every case below was run through gs 10.07.1 first and is pinned in `tests/subfiledecode.rs`
(a string table, and programs that read `currentfile`); `ghostscript_prints_the_pinned_output` re-runs them.

**Semantics** (gs; the issue's "count 0 with an empty string means read to end of file" holds):

| EODString | EODCount n | The filter |
|---|---|---|
| empty | 0 | passes the source to its end |
| empty | n > 0 | passes n bytes, then ends (the source is left right after them) |
| non-empty | 0 | ends at the first match, which it consumes and does not pass |
| non-empty | n > 0 | passes the first n matches along with the data and ends right after the n-th |

Matches never overlap (`(xaaaaaay)` through `(aa)` with a count of 3 is `xaaaaaa`). A partial match that fails
is released as data (a Knuth-Morris-Pratt table over the string, so a long string stays linear); a partial match
the source ends inside is dropped, as gs does (`(abcEO)` through `(EOD)` is `abc`, and a source shorter than its
string gives nothing).

**A rule worth knowing.** For a count n above 0 the filter does not skip n matches and end at the next (one reading of
"EODCount": how many occurrences to skip). gs 10.07.1 passes the first n and ends right after the n-th:
`(xabzabyabw)` through `(ab)` with a count of 1 is `xab`, not `xabz`; pscat follows gs (the PLRM passage was not
consulted for this ticket). The matplotlib prolog's `currentfile 1 (%%EOF) /SubFileDecode filter flushfile` (skip to
the first `%%EOF`) is the idiom that needs it.

**Operands, as gs refuses them.** A dictionary needs `/EODString` (a string; missing or another type is
`rangecheck`); `/EODCount` is optional and a whole number from 0 to 2^31-1 (negative, past the range or with a
fraction: `rangecheck`; a real with no fraction, `3.0`, is taken below 2^31-1; a non-number: `typecheck`). The two-operand form
is `count string` and takes integers and strings only (`typecheck`). Other keys are ignored. A refusal leaves the
operands on the stack, the filter name included (gs drops the name; that is the operand ledger's usual shape here).
A missing or mistyped `/EODString` is `rangecheck` in gs 10.07.1 and `typecheck` in the older gs on the Linux CI runner;
the gs comparison accepts either, the pinned literal is 10.07.1's.

**Limits** (the first-pass checklist in `docs/dev/work-issue/checklist.md`):

- The EODString's copy, its table and the run a failed partial match releases are 6 bytes of heap a byte of
  string, asked of the memory cap and charged (a step per KiB) before any of it is built (`charge_copy` in
  `filter`). Tests: a 16 MB string under a step cap and under `--max-memory`.
- A string source's snapshot copy was never charged, for any filter; it is now (`charge_copy`), tested with
  `ASCIIHexDecode` over a 16 MB string.
- Output bytes are charged by `ensure_output` like every filter's; bytes looked at that have not passed (a long
  partial match) are charged by the filter itself, and one pull looks at no more than 64 KiB before it gives the
  limits a turn. Test: a 5 MB string held back by a 6 MB source stops a step cap inside the first `read`.
  Mutation-checked: each charge removed fails its test. A held byte is charged when it is looked at and again when
  it is released (at most twice, and only for a held run, which is at most one string long).
- Nothing buffers the source: the filter fills the 2048-byte read-ahead every decoder has (#1576) and never reads past
  its own end; what it holds back is a matched prefix, which is a slice of the EODString and so is not stored.

**An image's drain never reads the file being executed** (`ImageCtx::executing`, `Interp::executing_files`). `image`,
`imagemask` and `colorimage` drain a filter chain to each layer's end so the program resumes after the encoded data. A
chain on `currentfile` inside a stream being executed (`currentfile 0 (END) /SubFileDecode filter cvx exec`) has
*that stream*, itself a filter, under it, and the drain read it to its end: the rest of the PDF page stream after its
first inline image was lost, so `matplotlib_usetex_rotation` ran with no text. The drain now stops at any file on the
execution stack when the image began. That was latent for any executed filter (`currentfile /ASCIIHexDecode filter
cvx exec` hits it too) and needed `SubFileDecode` to reach in practice. gs drains the whole chain down to the program,
a `SubFileDecode` layer included (`currentfile /ASCII85Decode filter 1 () /SubFileDecode filter imagemask` leaves the
`~>` consumed), and so does pscat. Pinned in `FILE_CASES`: an inline image through `/ASCIIHexDecode`, through
`/ASCII85Decode` under and over a `SubFileDecode`, and raw, each inside an executed `SubFileDecode`. The mesh shadings
(`shfill` of type 4 to 7 with a file `/DataSource`) have the same drain in `src/mesh.rs` and no access to the executing
files, so it stops after a `SubFileDecode` layer: a shading over `currentfile /ASCII85Decode filter 1 ()
/SubFileDecode filter` leaves the `~>` unread (not probed against gs).

**Sweep.** `matplotlib_usetex_rotation` flips from `error` to `pass` (mean 0.70, the text drawn where gs draws it;
before the drain fix the file "passed" at mean 5.68 with no text at all, a sign the compare is blind to sparse
glyphs). The four Illustrator 10 and CS6 files, which stopped at `undefined SubFileDecode` once #1602 let them past
`/Generic /Category findresource`, flip too (mean 4.15, `currentfile exch 0 exch /SubFileDecode filter` in their
prolog): 34 of 42 (81%) with #1576 and #1602, up from 29 of 42 (69%): `notes/1280-corpus-sweep.md`.

**Known differences from gs, left.**

- `closefile` on a decode filter: gs reads the source on to the filter's end first (`currentfile 10 ()
  /SubFileDecode filter` read for 3 bytes and closed leaves the program after all 10; the same for `ASCIIHexDecode`
  up to its `>`); pscat closes it and the source stays after the last byte read, for every filter. A program that
  reads a `currentfile` filter to its end (every use in the corpus) is not affected.
- A consumer that stops early: gs reads the source ahead in blocks, and since #1576 so does pscat (2048 bytes of
  output); the exact stopping point of a half-read filter is not pinned against gs.
- A procedure as the source of a filter (`{ ... } cvx 0 () /SubFileDecode filter`) was a `typecheck`; it is accepted
  since #1697 (`notes/1697-decode-procedure-source.md`). This note first said `ps2write` builds one only under
  `PDFR_DEBUG`, which was wrong: `MakeStreamReader`, defined unconditionally in its prolog, makes one for every stream
  it reads (a TrueType font's `sfnts`, a function's calculator program, an image's `/File`).
