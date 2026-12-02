## Filters read ahead to their end marker; procedure planes in gs's order (#1576, 2026-12-01)

`fop_logo.eps` (GIMP's PostScript plug-in) draws an image with `colorimage`, `multi true`, three data
procedures, each `currentfile /ASCII85Decode filter /RunLengthDecode filter rstr readstring pop`. pscat ran
the image data after the sixth line as code.

## Root cause

Not `colorimage`: it calls each procedure and keeps whatever it returns. The filter chain: pscat's filters
decoded only as far as the bytes asked for. A row is 100 bytes, which come before the run-length EOD (128)
and, for a row whose last ASCII85 group is partial, before the `~>` that ends the group. `readstring` stopped
at the 100th byte, so the rest of the line stayed in `currentfile`; the next procedure's filter began in the
middle of it (a lone `0x80`, an empty row), and a few rows later the file was out of step and the data ran as
code.

gs's filters have a 2048-byte output buffer and a decoder runs until the buffer is full or its data ends, so
they read their source on to the end marker. Measured with gs 10.07.1 (`currentfile fileposition`, and the
first name the program meets after a short read):

- ASCIIHex, ASCII85, and ASCII85 over RunLength: data that ends within the buffer is read to its marker,
  whatever `readstring` asked for; `closefile` before the `>` also leaves the file after it.
- 2048 decoded bytes are read, the 2049th is left (ASCIIHex, 3000 bytes of data: the program resumes at byte
  2048). Data that ends exactly at the buffer's end has its marker taken too.

## Fix

`PsFile::ensure_output` (`src/file.rs`) fills `READ_AHEAD` (2048) decoded bytes when its output runs dry, and
takes the end marker if the data ends right at the buffer (`Decoder::take_marker`). An error met past some
decoded bytes is held until those bytes are read; a limit still stops at once. eexec is excluded: it has no
end marker in its data (a program ends it with `closefile`, and the zeros and `cleartomark` after it are the
program's). The first version of the change read ahead in eexec too and broke `imagemagick_logo`.

## Multi-procedure `colorimage`, call order

The ticket asked whether pscat calls the procedures as gs does. For equal strings it did (red, green, blue per
row). For unequal ones it did not: it asked the plane holding the fewest bytes. gs gives each plane a row
buffer: a string fills the buffer from where the last one stopped, a row is drawn when every plane's buffer
is full, and a plane whose string is used up (and whose buffer is not full) is asked for another, one plane at
a time, going round from the plane after the one asked last. `ImageCtx::fill_proc_planes` (`src/image.rs`) does
that for planes that are all procedures, and an empty string from any plane ends the image, as in gs.
Checked against gs on 278 random 3- and 4-source images with strings of 1 to many rows: the call order agrees in
all but two, both a plane one sample wide (`w = 1`), where gs calls a plane whose string has exactly one
row left in it before the next row. Not chased.

## Past one buffer, and what is not matched

Beyond 2048 bytes gs's A85 and RunLength stop at other tokens than pscat's (`p_a85_3000`: gs `syntaxerror`,
pscat `undefined`: the two stop a few characters apart inside the data; not chased), ASCIIHex
agrees at 3000 and 6000 bytes. Data a program leaves unread past one buffer is a program that was not
written for gs either; only "the data ends within the buffer" is pinned. gs's call order for a plane one
sample wide (`w = 1`) is not matched (above). `SubFileDecode` is not implemented in pscat (the next gap of
`matplotlib_usetex_rotation`), so the `EODCount` form of "stop at the row" cannot be written at all.
