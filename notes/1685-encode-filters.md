## Encode filters, as Ghostscript 10.07.1 writes them (#1685, 2026-12-03)

Every encode filter was `undefined`. The first slice of #1685 (PR #1687) added the writable filter
object and the deterministic encoders `NullEncode`, `ASCIIHexEncode`, `ASCII85Encode`,
`RunLengthEncode` and `LZWEncode`. The second slice adds `CCITTFaxEncode` and `LZWEncode`'s
predictors (`Predictor` 2 and 10 to 15). `FlateEncode` and `DCTEncode` are still `undefined`, and a
procedure target is still a `typecheck` (the rest of #1685).

Everything below was measured on gs 10.07.1 and read from its source (`base/sstring.c`,
`base/sfilter2.c`, `base/srle.c`, `base/slzwe.c`, `base/stream.c`, `psi/zfilter.c`,
`psi/zfilter2.c`, `psi/ziodevsc.c`; for the second slice `base/scfe.c`, `base/scf.h`, `base/shc.h`,
`base/scfparam.c`, `base/spdiff.c`, `base/spngp.c`, `psi/zfdecode.c`). `tests/data/encode_cases.txt`
pins 3376 programs (1286 from the first slice, 2090 from the second) to what gs
wrote for them (`scripts/gen_encode_cases.py` regenerates it with gs; CI's gs is 10.06, so the test
compares against the pinned values and never runs gs). `tests/encode_filters.rs` runs them,
round-trips every encoder through pscat's own decoders, and `tests/encode_limits.rs` checks the
limits.

### The encoders

`src/encode.rs` ports each of gs's stream procedures, because what gs writes depends on more than
the data. Each takes what it can of its input, writes at most the room it is given, and keeps its
state for the next call, as gs's does.

- `ASCIIHexEncode`: two uppercase digits a byte, a newline after every 32 bytes, `>` at the end.
  gs writes no newline after the last byte of the call that ends the data; when that call is cut
  short by the room in the target's buffer, the last byte of the piece before the cut gets none
  either (gs's `count != 0 || !last`). So its line breaks depend on the room it had, which is why
  the room is modelled (below).
- `ASCII85Encode`: lines of at most 79 characters (`z` may go one further), never a line that
  starts `%%` or `%!` (gs breaks the line before, or puts a space before a final partial group),
  `~>` at the end.
- `RunLengthEncode`: `target [dict] recordsize`. Runs never cross a record; a record size of 0 is
  none (gs's `max_uint`). The end marker 128 is always written: gs reads `EndOfData` (it must be a
  boolean) and does not use it.
- `LZWEncode`: gs's table and hash, a reset code first and when the table fills at 4095 codes,
  `EarlyChange` 0 or 1 (an integral real is taken). `InitialCodeLength` (2 to 11),
  `FirstBitLowOrder` and `BlockData` are checked and not used, as in gs.
- `NullEncode` copies.
- `CCITTFaxEncode` (`src/encode/ccitt.rs`, a port of `s_CFE_process`): `target dict` (the
  dictionary is required). Its bytes depend on gs's buffers, which are modelled:
  - **The row buffers.** A row goes into a buffer of `raster` bytes with 4 bytes of slack each side,
    and gs rewrites its end so that two colour changes follow the last pixel. A 2-D row reads the
    previous row's buffer, those bits included, to find `b1` and `b2`, so a change just past the end
    decides a code at the end of a row: a `b1` one pixel past it gives `VR1` where a T.6 encoder
    gives `V0`. The first reference row is white with its own end bits, which differ when `Columns`
    is a multiple of 8 (a whole black byte after the row). The buffers swap after each 2-D row.
  - **`raster`** is the row's bytes rounded up to `DecodedByteAlign`, and gs encodes every bit of it
    but the last `-Columns & 7`: with `DecodedByteAlign` above 1 a row is wider than `Columns`
    (12 columns at 4 encode 28 pixels a row).
  - **The code word.** Codes collect in a 32-bit word written out four bytes at a time; the rest is
    written at the end of the data. `FirstBitLowOrder` reverses each byte.
  - **The output.** A row's codes go straight to the target when it has room for the longest row
    (`max_code_bytes`), else into a side buffer copied out as room comes, which decides when they
    reach `%stdout`. A row not complete when the data ends is dropped. `EncodedByteAlign` pads
    before each EOL by an EOL's 12 bits (so a 2-D EOL's tag bit starts the next byte), or, without
    EOLs, before each row. The end of the data is 6 EOLs (RTC; `EOL+1` with `K` > 0), 2 for `K` < 0
    (EOFB), none without `EndOfBlock`.
  - Its parameters are checked as `s_CF_put_params` checks them: every key's type first
    (`typecheck`, and an integer key takes no real), then the ranges (`rangecheck`): `K` and `Rows`
    within a million, `Columns` up to 54613333, `DecodedByteAlign` 1, 2, 4, 8 or 16.
    `Uncompressed`, `Rows`, `ErrsAsEOD` and `DamagedRowsBeforeError` are checked and not used.
- `LZWEncode`'s predictors (`src/encode/predict.rs`): as gs's `filter_write_predictor`, the
  predictor is a filter of its own above the LZW filter, which is marked temporary (closed with it)
  and carries `CloseTarget` up to it. `Predictor` 2 is `PixelDifferenceEncode` (`Colors` 1 to 60),
  10 to 15 `PNGPredictorEncode` (`Colors` 1 to 256; `Columns` an integer only, no real). Both
  take `BitsPerComponent` 1, 2, 4, 8 or 16 (8 by default). The order of errors is gs's: the
  parameters, then the target, then a row too wide (`PixelDifferenceEncode`: its bits pass an
  `int`).
  - `PixelDifferenceEncode` takes a whole pixel at a time until the data ends, when it takes a
    partial one too: at 8 and 16 bits a component the leftover bytes are differenced a byte at a
    time (a 16-bit component as a byte). The bits past the row's last pixel are copied through.
  - `PNGPredictorEncode` writes each row's tag byte and the row; 15 (optimum) is always Sub. It
    does nothing at the end of the data, so a partial last row stays partial. The previous row
    (Up, Average, Paeth) grows as the data comes, so a row of 2^32 pixels costs only what is
    written, and each growth is asked of the memory cap.
  - Whole rows decode back with `LZWDecode` and the PNG or TIFF prediction undone
    (`tests/encode_filters.rs`), so gs's predictors are the standard ones there.

### The filter object

A filter is a write file (`write`, `writestring`, `writehexstring`, `writeobject` work on it;
reading it is an `ioerror`, `fileposition` an `ioerror`, `status` says whether it is open). Its
target is a file open for writing (an output file or another encode filter) or a string, filled
from its start. gs's buffers are modelled where they change the bytes or when they come out:

- **The filter's buffer** is 2048 bytes. Written bytes wait there; the encoder runs when it is full
  and another byte comes (`spputc`), on `flushfile`, and on `closefile`. So output reaches the
  target when gs's does, interleaved with `print` the same way.
- **Compaction.** gs moves the bytes an encoder left (ASCII85's partial group) to the front of a
  buffer only after a filter written to directly has run, and when it moves on to a filter that is
  the target of another. In between, a writer sees only the room left at the end, which decides
  where its encoder breaks off and so how much its target takes next.
- **A file's buffer.** An encoder writing to `%stdout` or `%stderr` has the room left in gs's
  128-byte buffer (`STDOUT_BUF_SIZE`), which everything the program prints fills and `flush` or
  `flushfile` empties; a disk file has gs's 2048-byte buffer. `Interp::gs_stdio_fill` and
  `DiskSink::gs_room` are this model; they never hold output back.
- **A buffer between.** `RunLengthEncode` can need 129 bytes at once, more than `%stdout`'s
  buffer: gs puts a `NullEncode` of 131 bytes between (`filter_ensure_buf`), which decides when
  its output reaches `%stdout`. pscat does the same, and closes it with the filter.
- `resetfile` drops the bytes waiting in the filter's buffer; the encoder keeps its state.
- `flushfile` runs the encoder (no end marker) and flushes the target, down the chain.
  `closefile` ends the data into the target and does not flush it; the target stays open unless
  `CloseTarget` is true. A failed `closefile` leaves the filter open. A filter never closed writes
  nothing more at the end of the job, as in gs.
- A string target too short is an `ioerror`; the filter stays open, and the string holds what the
  encoder wrote before it ran out of room (gs's bytes, since the room is modelled).

The driver (`src/ops/file.rs`, `run_encoder`) is iterative, so a chain thousands deep takes no
stack. `closefile` ends the data down through the temporary filters below a filter (the LZW filter
under a predictor, the buffer between `RunLengthEncode` and `%stdout`) before it closes anything, as
gs's `s_filter_close` does, so a string target too short leaves the filter open.

### Operands

As gs checks them: a `CloseTarget` that is not a boolean is a `typecheck`; a read-only string
target, an input file, a decode filter or a closed file is `invalidaccess`; anything else that is
not a procedure is `typecheck`. `RunLengthEncode`'s record size is an integer (`typecheck`) from 0
to 2^32-1 (`rangecheck`), and it needs two operands (`stackunderflow`).

### Limits

Each run of an encoder charges what it took and what it made to the decode budget (a step per
KiB, the clock and the memory cap every 64 KiB), layer by layer, so a chain of `ASCIIHexEncode`
filters (which doubles the bytes each layer) is charged for all of it and a long `writestring`
stops inside the operator. The buffers and the LZW table (about 30 KiB) are asked of the memory cap
before a filter is made, and so are `CCITTFaxEncode`'s row buffers and side buffer (up to about
55 MB at the widest row). A `CCITTFaxEncode` row is encoded in the run that takes its last byte, so
the row's scan is charged as it goes (a step per KiB of pixels looked at, the clock every 64 KiB):
a row of 54 million pixels stops at a limit inside it. gs rescans the reference row from `a0` for
every code, which is quadratic in a wide row with many changes over a long run; pscat remembers the
last scan of each colour, so the bytes are gs's and the work is linear in practice, and only the
pixels actually looked at are charged. `writestring` and `writehexstring` copy a piece at a time to a filter, so
a filter whose target is the string being written does not write under the reader.

### Deviations and what is not done

- A procedure target (`{ ... } /ASCIIHexEncode filter`) is a `typecheck`; gs calls the procedure
  with each buffer of output. Doing it needs every write operator (`write`, `writestring`,
  `writehexstring`, `writeobject`, `flushfile`, `closefile`) to stop part way, call the procedure
  through the execution stack, and resume, which is a slice of its own.
- An encode filter over a disk file opened for reading is `invalidaccess`; gs says `ioerror`
  (`invalidaccess` for a string-run `currentfile`, as here).
- Writing to a closed filter or reading one is an `ioerror`, as for pscat's other output files;
  gs says `invalidaccess`.
- `CCITTFaxEncode` with `Columns` 0 is a `rangecheck`; gs takes it and loops forever on the first
  write (so it is a Rust test, not a pinned case).
- A `CCITTFaxEncode` row padded by `DecodedByteAlign` to much more than `Columns` (5 columns at
  16: 125 pixels a row) can need more than gs's `max_code_bytes`, sized for `Columns`: gs then
  writes past its buffer. pscat keeps such a row's codes and copies out what fits. At the end of
  the data with `EncodedByteAlign`, gs asks for room for the EOLs without the alignment bits and can
  write a byte past its limit; pscat asks for both. Only the gs cases that stay inside its buffers
  are pinned.
- A `PNGPredictorEncode` row of more than 7 x 2^32 bits is a `rangecheck`; gs's init fails with
  `ERRC`, which its interpreter reports as `dictfull`.
- `PixelDifferenceEncode` over a row whose bytes are not whole pixels (`Colors` 5 at 4 bits and 33
  columns: 83 bytes, 2 a pixel) never takes the row's last byte until the data ends, so once more
  than a buffer is written gs loops forever. pscat says `ioerror` (its writer finds the full buffer
  did not drain).
- pscat's `LZWDecode` and `CCITTFaxDecode` do not take `FirstBitLowOrder` or `DecodedByteAlign`
  yet: the round-trip tests undo those themselves. `LZWDecode` takes `Predictor` since #1704, and
  `predicted_lzw_decodes_back` checks it against these encoders too.
- `FlateEncode` and `DCTEncode` (gs's bytes depend on its zlib and libjpeg builds) are the rest of
  #1685.
