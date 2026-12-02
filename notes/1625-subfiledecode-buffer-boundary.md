## `SubFileDecode` takes its terminator at the buffer boundary (#1625, 2026-12-02)

Found by the 2026-12-02 Codex batch review on #1612 (the read-ahead of #1576 applied to the `SubFileDecode`
of #1603). When a `SubFileDecode` filter's decoded output filled the 2048-byte read-ahead exactly, the
EODString that came next stayed in the source: `Decoder::take_marker` had a case for ASCIIHex, ASCII85 and
RunLength and none for `SubFileDecode`. 2048 bytes of `a` then `EOD` through `currentfile 0 (EOD)
/SubFileDecode filter` left `EOD` to run as PostScript (`undefined`); gs 10.07.1 consumes it.

## What gs does at a full buffer

gs's `SubFileDecode` needs no output room to hold a byte that extends a match, only to release one. With its
output buffer full it goes on consuming the bytes that match the EODString and stops, unread, at the first
that does not. Measured with gs 10.07.1 over `currentfile`, 2048 bytes of `a` then the tail, a read of 100:

| Tail | Left in the source |
|---|---|
| `EOD` | nothing (the filter ends) |
| `EOx` | `x` |
| `ExEOD` | `xEOD` |
| `EOEOD` | `EOD` (the `E` breaks the match `EO`; no fall-back to a new match) |
| `EEOD` | `EOD` |

The same with an EODCount of 1 (the match is passed and ends the data) and of 2 (the first match is passed,
the filter goes on to the second).

## Fix

`SubFileState::take_marker` (`src/file.rs`), called by `ensure_output` when the buffer is full: peek, consume
while the byte extends the match from the bytes already held, stop at the first that does not or at the end
of the source (the next pull then handles it exactly as before). A whole match ends the data (count 0) or is
passed (count above 0), one match at most. It runs whenever the buffer is at or over 2048 (a released partial
match can overshoot it), so it also takes the `EOD` after `ExEOD` at 2047 bytes, as gs does for a read of the
whole data.

**Limits.** The look-ahead is at most the rest of the EODString, whose copy, table and release run were
asked of the memory cap when the filter was built (#1603). Its bytes are charged as they are looked at, in
slices of 64 KiB (`SUBFILE_PULL_SCAN`), so a 5 MB string that starts right at the boundary stops a step cap
inside the first `read` (`the_look_ahead_at_a_full_buffer_is_charged`). A passed match asks the memory cap
and is charged before its last byte is taken, so a refusal leaves the match partial and the source unmoved
past it (that `check_alloc` repeats the ask the filter's construction made and has no test of its own).
An empty EODString counts bytes and has no terminator: the look-ahead returns at once (without that guard an
empty string read as a whole match and cut the data at the boundary; the empty-string rows pin it).
Mutation-checked: the `take_marker` case removed fails the boundary test, the empty-string guard removed
fails it too, the scan charge removed fails `the_look_ahead_at_a_full_buffer_is_charged`, and the charge for
a passed match removed fails `a_match_the_look_ahead_passes_is_charged`.

**Tests** (`tests/subfiledecode.rs`, every row run through gs 10.07.1 by
`ghostscript_takes_the_terminator_at_the_buffer_boundary`): the terminator at 2047, 2048, 2049, 4095, 4096
and 4097 bytes with counts 0 and 1; the five tails above at 2048 with a read of 100; the `EOD` split across
the 2048-byte buffers of an `ASCIIHexDecode` under the filter (2046 to 2049 and 4094 to 4097 bytes, the inner
filter refilling inside the look-ahead); an empty EODString with byte counts across the boundary and with a
count of 0 over a 3000-byte string; a count of 2; and the issue's repro with no names defined, where a
leftover `EOD` would be `undefined`.

## Known differences left

- **gs's stop depends on the size of the read.** For the same file, a `readstring` of the whole data in gs
  reads on past a partial match at the boundary (`ExEOD` at 2048: nothing left), a read of 100 stops at it
  (`xEOD` left). pscat's read-ahead is fixed, so it matches the short read; the whole-data rows with a
  partial match at the boundary, and a count of 2 read whole, are not pinned.
- **One byte over the buffer.** pscat's pull releases a failed partial match even when it overshoots 2048
  bytes; gs stops first if the release does not fit. 2047 bytes then `ExEOD`, read 100: gs leaves `xEOD`,
  pscat leaves nothing (it released `Ex` and then took the `EOD`). Likewise `EOx` at 2046 and 2047 bytes
  (gs leaves `x`). Pre-existing (#1603) and only for a short read of data that ends within a few bytes of
  the boundary.
