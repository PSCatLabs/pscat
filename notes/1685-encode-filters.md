## Encode filters, as Ghostscript 10.07.1 writes them (#1685, 2026-12-03)

Every encode filter was `undefined`. This first slice of #1685 adds the writable filter object and
the deterministic encoders `NullEncode`, `ASCIIHexEncode`, `ASCII85Encode`, `RunLengthEncode` and
`LZWEncode`. `CCITTFaxEncode`, `FlateEncode` and `DCTEncode` are still `undefined` (the rest of
#1685).

Everything below was measured on gs 10.07.1 and read from its source (`base/sstring.c`,
`base/sfilter2.c`, `base/srle.c`, `base/slzwe.c`, `base/stream.c`, `psi/zfilter.c`,
`psi/zfilter2.c`, `psi/ziodevsc.c`). `tests/data/encode_cases.txt` pins 1286 programs to what gs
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
stack.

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
before a filter is made. `writestring` and `writehexstring` copy a piece at a time to a filter, so
a filter whose target is the string being written does not write under the reader.

### Deviations and what is not done

- A procedure target (`{ ... } /ASCIIHexEncode filter`) is a `typecheck`; gs calls the procedure
  with each buffer of output.
- `LZWEncode` with a `Predictor` of 2 or 10 to 15 is `undefined` (gs puts a predictor filter
  above); other values are a `rangecheck` as in gs.
- An encode filter over a disk file opened for reading is `invalidaccess`; gs says `ioerror`
  (`invalidaccess` for a string-run `currentfile`, as here).
- Writing to a closed filter or reading one is an `ioerror`, as for pscat's other output files;
  gs says `invalidaccess`.
- `CCITTFaxEncode` (scfe.c, deterministic), `FlateEncode` and `DCTEncode` (gs's bytes depend on
  its zlib and libjpeg builds) are the rest of #1685.
