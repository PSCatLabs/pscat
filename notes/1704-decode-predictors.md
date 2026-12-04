## `LZWDecode` and `FlateDecode` undo their `Predictor` (#1704, 2026-12-03)

`source << /Predictor n ... >> /FlateDecode filter` (and `/LZWDecode`) used to accept the dictionary and ignore it,
so PNG-predicted data (the normal form of images and xref streams from PDF tools, `ps2write` and `pdftops`) came out
as the predicted bytes, each row with its tag byte, and the image was garbage with no error. Now `Predictor` 2 (TIFF
horizontal differencing, gs's `PixelDifferenceDecode`) and 10 to 15 (PNG, gs's `PNGPredictorDecode`) are undone
after the decompressor, as in gs: a second filter reads the first (`src/decode_predict.rs`, `Decoder::Predict` in
`src/file.rs`, `lzw_flate_decode` in `src/ops/file.rs`). Every case was run through Ghostscript 10.07.1 and is pinned
in `tests/data/predictor_decode_cases.txt` (2024 cases, `scripts/gen_predictor_decode_cases.py`, run by
`tests/predictor_decode.rs`). gs's sources (`base/spdiff.c`, `base/spngp.c`, `psi/zfdecode.c`, tag
`ghostpdl-10.07.1`) were read for the structure; the pinned outputs are what decides.

**Parameters, in gs's order.** `LZWDecode` first checks its own keys: `EarlyChange` (0 or 1), `InitialCodeLength`
(2 to 11), `FirstBitLowOrder`, `BlockData`, `LowBitFirst` (booleans), `UnitSize` (3 to 8). They are checked only:
the decoder is still gs's default, EarlyChange 1 with 8-bit codes, high bit first (a follow-up). Then `Predictor`
(0 to 15, an integral real taken; 0 and 1 are none, 3 to 9 a `rangecheck`), then `Colors` (1 to 60 for 2, 1 to 256 for
the PNG ones), `BitsPerComponent` (1, 2, 4, 8 or 16), `Columns` (1 or more; an integral real for 2, an integer only
for PNG, where a real is a `typecheck`). A predictor-2 row over 2^31 - 1 bits is a `rangecheck` (gs's). A PNG row over
7 x 2^32 bits is gs's `dictfull`, which no PLRM operator raises: `rangecheck` here, as `CCITTFaxDecode` and the
#1685 encoder do. A dictionary without a predictor is accepted as before.

**PNG.** Each row starts with its tag byte, and the tag decides (0 None, 1 Sub, 2 Up, 3 Average, 4 Paeth): the
dictionary's 10 to 15 only says "PNG", so rows can change predictor row by row. A tag of 5 or more is an `ioerror`,
after the bytes of the rows before it, and every read after it is one too (gs's stream keeps its error). A partial
last row comes out as far as it goes. The row above is kept for Up, Average and Paeth; it grows as the first row is written, each step asked of the memory cap
(`tests/predictor_decode_limits.rs`), so a huge `Columns` costs only what the data fills. gs allocates the whole row
when the filter is made and says `ok` to `/Columns 3000000000`; so does pscat.

**Predictor 2.** A port of gs's decode cases, quirks included, because they decide the bytes at the edges: every
row starts from a previous pixel of zero; the bits past a row's last pixel come through from the encoded byte (the
`end_mask`); at the end of the data a partial pixel is decoded, at 8 bits a component one leftover byte at a time,
and at 16 bits it is dropped. Sums are kept as gs keeps them (unmasked, the low bits reaching the output), so the
16-bit cases that carry past 16 bits are pinned too.

**Where pscat differs from gs, on purpose.** When a row is not a whole number of pixel-sized byte groups (4 bits and
5 colours is a 3-byte row of 2-byte pixels; 2 bits and 9 colours; 1 bit and 17), gs decodes the row's tail only when
the data ends: with more than one buffer of data it stops and never returns (5000 bytes of such data hang gs 10.07.1,
measured). pscat decodes a row's tail as soon as all of the row is in, as gs does at the end, so the output is gs's
wherever gs finishes. The generator leaves the cases gs cannot finish out.

**Limits.** The predictor's state is asked of the memory cap when the filter is made, the PNG row as it grows, and
what the predictor decodes is charged a step per KiB like any filter's output (on top of the decompressor's own).
The predictor's held-back input is less than a pixel between pulls.

**Round trips.** #1685's predictor encoders landed while this was in review: `predicted_lzw_decodes_back`
(`tests/encode_filters.rs`) now also decodes every `LZWEncode` predictor case (5 component sizes, 8 colour counts,
3 widths, the 6 predictors, written in pieces) with `LZWDecode` and the same `Predictor`, and gets the data back.
`tests/predictor_decode.rs` adds textbook PNG/TIFF filtering through Flate.

**Not done.** `LZWDecode`'s `EarlyChange 0`, `InitialCodeLength`/`UnitSize` and low-bit-first codes are still not honoured.
