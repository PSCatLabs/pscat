## Encode filters, as Ghostscript 10.07.1 writes them (#1685, 2026-12-03)

Every encode filter was `undefined`. The first slice of #1685 (PR #1687) added the writable filter
object and the deterministic encoders `NullEncode`, `ASCIIHexEncode`, `ASCII85Encode`,
`RunLengthEncode` and `LZWEncode`. The second slice added `CCITTFaxEncode` and `LZWEncode`'s
predictors (`Predictor` 2 and 10 to 15). The third adds `FlateEncode` and `DCTEncode` (below,
"FlateEncode" and "DCTEncode"). A procedure target is still a `typecheck` (#1703).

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
- `FlateEncode`'s bytes are miniz's, not zlib's (below), and neither it nor `DCTEncode` models gs's
  buffer room: they take everything offered, and their output reaches the target as soon as the
  target has room, so where it falls among `print`s can differ from gs. The bytes do not.

### FlateEncode (third slice, 2026-12-03)

The research for this slice (`git show e7fa5bc4:notes/1685-flate-dct-parity.md`, branch
`research/provenance-parity-2026-12`) found gs's Flate bytes are those of the zlib it links (madler
zlib 1.2.12 and 1.3.1 agree; zlib-ng, Chromium's or an accelerated libz would not), and that only a
port of madler's `deflate.c` and `trees.c` reproduces them. The owner's standard instead: the output
inflates back to exactly the input, and stays within about 2 % of gs's size on a representative
corpus. `src/encode/flate.rs` does that with miniz_oxide (through flate2, already a dependency; no
new crate):

- **Structure as gs.** The deflate stream is raw and pscat writes gs's zlib header for the `Effort`
  (`78 9C` for -1 and 6, `78 01` for 0 and 1, `78 5E` for 2 to 5, `78 DA` for 7
  to 9) and the Adler-32 trailer, so the header matches gs's whatever level miniz runs at.
  `flushfile` writes nothing new (gs calls `deflate` with `Z_NO_FLUSH`); `closefile` finishes.
  `Effort` is an integer -1 to 9 (an integral real is taken, others `rangecheck`); `Predictor` puts
  the same predictor filters above the Flate filter as above `LZWEncode`.
- **Levels.** miniz's levels 1 and 2 are much weaker than zlib's (up to 20 % longer on rendered
  rasters), so `Effort` 1 to 3 all run at miniz's 3; 4 to 9 run at the same level, -1 at 6, 0 is
  stored blocks (gs's stored blocks are 32768 bytes, miniz's 65535: the size differs by bytes).
- **Size, measured** (`tests/data/flate_cases.txt`: 119 cases over text, generated words, runs,
  random and sparse bytes, gs's encodings file, a JSON file, a TrueType font, two synthetic rasters
  and three crops of gallery renders as raw RGB, each at the default `Effort`, nine of them at every
  `Effort`, the renders with `Predictor` 2, 11, 12 and 15): pscat's total over gs's, per `Effort`
  and over every case at it, is 1.0027 at the default, 1.0000 at 0, 0.964 / 0.978 / 0.992 at
  1 / 2 / 3, 0.994 / 1.000 / 1.000 at 4 / 5 / 6 and 1.0004 / 1.0018 / 1.0032 at 7 / 8 / 9. Per file
  at the default the worst are the two synthetic rasters (1.0216 and 1.0207: their statistics change
  along the row, and zlib's 16K-symbol blocks follow them better than miniz's 64 KiB ones; zlib
  itself is 3 to 7 % longer on such data with larger blocks) and the font (1.0085); the rendered
  rasters are 0.94 to 1.0006, with every predictor. At `Effort` 9 the sparse bytes are 1.055 and the
  JSON 1.017. The test asserts each case within 2 % (2.5 % for the two synthetic rasters, 6 % for
  sparse bytes at `Effort` 9) and each `Effort`'s total within 2 %.
- **Checked** by inflating with flate2's decoder (miniz's inflater, a separate code path from its
  deflater) to the same bytes gs's stream inflates to, by pscat's own `FlateDecode` round trip, and
  by four golden hashes of pscat's own output, so a miniz_oxide release or flate2's backend changing
  the stream is seen (the hayro note in `Cargo.toml` already holds flate2 off zlib-rs).
- **Limits.** The deflater (319 326 bytes in miniz_oxide 0.9.1, measured with a counting allocator,
  no more while it runs) is asked of the memory cap before it is made (320 KiB). Its work is charged
  as the other encoders' are: what each run took and made.

### DCTEncode (third slice, 2026-12-03)

`src/encode/dct.rs` ports libjpeg-turbo's baseline compressor (IJG code, licence in
`THIRD_PARTY_NOTICES.md`) and sets it up as gs's `s_DCTE_put_params` does
(`psi/zfdcte.c`, `base/sdeparam.c`, `base/sdcparam.c`, `base/sdcte.c` read at tag
`ghostpdl-10.07.1`), so its bytes are gs's: all 328 cases in `tests/data/dct_cases.txt`
(`scripts/gen_flate_dct_cases.py`; gs 10.07.1 on libjpeg-turbo 3.2.1) match byte for byte, random
content included (the research note's off-the-shelf encoder diverged there). They cover every
colour count at sizes around block and MCU edges, eleven sampling layouts with and without the
colour transform, grey and CMYK sampling, `QFactor` from 0 to 1000, `QuantTables` as strings, arrays
and reals, shared and per component, every `ColorTransform`, `Marker` and `NoMarker`, restart
intervals, writes in pieces with `flushfile`, rows over 2048 bytes, extra data, too little data,
`%stdout`, string and filter targets, what libjpeg refuses when it starts, and the parameter errors.

What gs does, and so pscat:

- The dictionary is required, with `Columns`, `Rows` (1 to 65535) and `Colors` (1, 3 or 4). gs's key
  for the marker string is `Marker`, not `Markers`. Each key's type is checked first (an integer
  takes no real), then the ranges. A name is read as a string where a string is taken. `HuffTables`
  and `QuantTables` that are not arrays are ignored.
- The defaults are Adobe's: no JFIF marker, gs's 14-byte Adobe marker (`ColorTransform` 1 for 3
  colours, 0 otherwise), every sampling factor 1, and with no `QuantTables` the Annex K tables
  scaled by `QFactor` x 100 % (the IJG "quality 50" tables at the default 1.0). `QFactor` is a C
  `float`, which decides how `QuantTables` values round.
- gs calls `jpeg_set_colorspace` after the tables, which resets each component's table numbers:
  for CMYK every component uses table 0 (so `QuantTables` past the first are unused), for YCCK the
  chroma components use slot 1, which is libjpeg's quality-75 default if the given tables were all
  the same. Kept, as gs does it.
- `HSamples` / `VSamples`: a string, an array of integers (each taken as a byte: 257 is 1) or of
  numbers (0 to 255, rounded), anything else all 1; each 1 to 4, and at most 10 blocks in an MCU
  unless `Relax`. Factors that do not divide (3 and 2), more than 10 blocks with `Relax`, or a side
  over 65500 are refused by libjpeg when gs first runs the encoder: an `ioerror` then. So is ending
  the data before `Rows` rows; data after them is taken and dropped.

**Deliberate difference: `HuffTables`.** gs copies each table's 16 counts into libjpeg's `bits[0..15]`
where libjpeg reads `bits[1..16]` (`s_DCT_put_huffman_tables`), so a table in the PLRM's layout (16
counts of codes of lengths 1 to 16, then the symbols) is refused ("Bogus Huffman table definition",
measured with the Annex K tables) or garbled, and a shifted table collides with the default table's
leftover length-16 count. pscat takes the PLRM's layout: the Annex K tables given explicitly write
the same bytes as the defaults, and custom tables decode to the same pixels. DC tables pair with
even entries, AC with odd, as gs reads them; more than 2 tables of a kind needs `Relax` (and makes
the frame SOF1). A symbol the table has no code for is an `ioerror`.

Limits: the row buffers (up to about 9 MB for 65500 columns of four components at the widest
sampling) are asked of the memory cap before the filter is made; each block through the DCT is
charged (64 bytes of the decode budget, so a step per 16 blocks, the clock every 64 KiB), the
padding at the end included; the output is held at most a few MCUs past 4 KiB before the encoder
waits for the target.

Round trips through pscat's `DCTDecode` keep a PSNR floor per mode (`tests/flate_dct_encode.rs`).
pscat's `DCTDecode` could not read a YCCK JPEG (`ColorTransform` 1 with 4 colours: `ioerror`) when this
slice landed, so that mode was checked against gs's bytes only; #1728 fixed that
(`notes/1728-dctdecode-ycck.md`) and the round trip now covers it too.
