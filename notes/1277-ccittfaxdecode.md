## CCITTFaxDecode, as Ghostscript 10.07.1 runs it (#1277, 2026-12-03)

`CCITTFaxDecode` was `undefined`. It is now a decode filter (`src/ccitt.rs`) for T.4 one- and
two-dimensional coding and T.6 Group 4, with `/K`, `/Columns`, `/Rows`, `/BlackIs1`,
`/EncodedByteAlign`, `/EndOfLine` and `/EndOfBlock`, as an image data source and as a general
filter. This is the first slice of #1277: the Level 2/3 encode filters (`ASCIIHexEncode`,
`ASCII85Encode`, `RunLengthEncode`, `LZWEncode`, `FlateEncode`, `CCITTFaxEncode`, `DCTEncode`) are
not done; the issue stays open (`Refs #1277`).

Every behaviour below was measured on gs 10.07.1, by encoding images with gs's own
`CCITTFaxEncode`, with libtiff (Pillow) and by hand, decoding each with gs and with pscat, and
comparing byte for byte. The 917 cases that remain are in `tests/data/ccitt_cases.txt`
(`scripts/gen_ccitt_cases.py` rewrites them from gs); `tests/ccitt.rs` runs them with no gs.

### What the output is

Rows are packed most significant bit first and padded to a byte. With `BlackIs1` false (the
default) a black pixel is a 0 bit, white a 1, and the padding bits are 1s; `BlackIs1` true swaps
them. `DecodedByteAlign` is not read. The filter without a dictionary takes the defaults (1728
columns, `K` 0).

### Parameter dictionary

Checked as gs checks it, before the filter is made: a real is a `typecheck` where an integer is
wanted, and these are ranges (`rangecheck`): `K` -1000000 to 1000000, `Columns` 1 to 54613333,
`Rows` 0 to 1000000, `DamagedRowsBeforeError` 0 to 1000000. `Uncompressed` and
`DamagedRowsBeforeError` are read and checked and then not used. An unknown key is ignored.

### Rows, end of block and errors

- `Rows` counts only when there is no end-of-block marker to wait for (`EndOfBlock false`); with
  `EndOfBlock true` (the default) gs reads on past `Rows`. After more than `Rows` rows, bad data
  ends the data quietly instead of raising `ioerror`.
- `K` 0 and `K` > 0: an EOL is 11 or more zeros and a one (more zeros are fill). One EOL before a
  row is taken; two to five are bad data; six are the RTC and end the data. `EndOfLine true` makes
  the EOL compulsory. `K` > 0 reads a tag bit after each EOL (1: a 1D row); without EOLs the rows
  go one 1D row to `K - 1` 2D rows. `K` < 0: two EOLs are the EOFB.
- `EncodedByteAlign` skips the rest of the byte before each row, before looking for an EOL, except
  with `EndOfLine true`, where the padding is fill.
- Data that ends inside a row drops that row with no error. Bad data is an `ioerror` after the rows
  before it. Zeros to the end of the data are padding.
- A change of colour at the place of the last one cancels it (gs stores the line as run lengths: a
  vertical code that lands on the last change, or a horizontal code with a zero run, leaves no
  change in the line the next row is coded against).

### Where the source is left

The reader takes a bit at a time and fetches a byte only when it has used the last one, so a
filter over `currentfile` (or any file) leaves the file just after the byte that holds the last bit
of the data, the marker (EOFB, RTC) included, as gs does. Measured by reading what follows the
data. It reads ahead like the other filters when its output runs dry: gs decodes `floor(2048 / row)
+ 1` rows (the rule that a row that fills the buffer exactly is followed by one more), pscat now
does the same (`Decoder::fill_to`). A `readstring` of 600 bytes or more makes gs decode a further
2048 bytes ahead; pscat does not (the position of the file after such a read differs; the data
read is the same).

### The last row of data that stops within a few bits

gs looks a black run code of more than 7 bits up in a table of 12 bits (13 when it starts with six
zeros) and does not decode one when fewer bits than that are left in the data. A row whose last
black code is that close to the end of the data is dropped, whatever the data is: gs's own encoder
and libtiff write such streams, and gs reads back one row fewer. pscat does the same, for a string
or a file (a raw source whose end it can see), and the cases pin it. When more bytes follow in the
file there is no loss.

### Deviations

Listed in `DEVIATIONS` in `tests/ccitt.rs`; all are damaged data:

- `Columns 0` is `dictfull` in gs, which no operator of the language raises; here it is a
  `rangecheck`.
- A 2D vertical code that lands left of the last change or of the row start: gs decodes it to a
  row of no particular meaning; pscat stops with `ioerror`.
- Mixed mode (`K` > 0) damaged so that an EOL and a tag bit cannot be told from data: the two
  decoders go different ways after the damage (the cases in `DEVIATIONS`).
- The uncompressed mode (`/Uncompressed true`, the 2D extension code) is not decoded: the code is
  `ioerror`. Streams that do not use it decode as usual.
- `DamagedRowsBeforeError` is read and not used. With it above 0 and EOLs in the data, gs takes a
  damaged row (as far as it was decoded, the rest white), reads on to the next EOL and goes on;
  pscat stops at the first damaged row with an `ioerror` (gs does the same with no EOLs and for
  Group 4).

### Limits

Every pull charges what it reads and what it makes (the decode budget: a step per KiB, the clock
and the memory cap every 64 KiB), the changing-element lines and the rows are asked of the memory
cap before the filter reads (`Columns` 54613333 is 440 MB), a row decodes at most `2 * Columns + 8`
codes, and a zero fill is read a byte at a time and charged. `tests/ccitt_limits.rs` runs a 16 MiB
string of zeros, a Group 4 image of 8000 rows of 10 million columns and the memory cap; each
charge was removed in turn to see its test fail.
