## DCTDecode: YCCK and the colour transform, as Ghostscript 10.07.1 does it (#1728, 2026-12-04)

`DCTDecode` raised `ioerror` on a 4-component JPEG whose Adobe APP14 marker says YCCK, which is what
`DCTEncode` writes for `/Colors 4 /ColorTransform 1` (#1685) and what Photoshop-style CMYK JPEGs
often are. It now decodes them to CMYK samples as libjpeg does, and takes the `ColorTransform`
parameter as gs does.

### What gs does (read from `base/sdctd.c`, `base/sdcparam.c` at `ghostpdl-10.07.1`, and measured)

- **The Adobe marker's transform byte, when the JPEG has one, decides; the `ColorTransform`
  parameter does not override it.** (The ticket said the parameter overrides the marker; gs's
  `s_DCTD_process` does the reverse: `if (jddp->dinfo.saw_Adobe_marker) ss->ColorTransform =
  jddp->dinfo.Adobe_transform;`, measured the same on 7 JPEGs x parameter 0, 1, 2.) Any nonzero
  byte is "on": YCCK for 4 components (libjpeg writes 2 for YCCK, so a marker of 1 or 3 reads as
  YCCK too), YCbCr for 3. The last Adobe marker wins, as libjpeg's reader leaves it. A marker is
  one with "Adobe" and at least 12 data bytes.
- **With no Adobe marker the parameter is the default**: unset (-1) is on for 3 components and off
  for 4 (CMYK as it is), 0 is off and 1 or 2 on. gs ignores the component ids and any JFIF marker:
  a 3-component JPEG with the ids `R`, `G`, `B` (what libjpeg writes for an RGB JPEG with no
  marker) decodes as YCbCr unless told 0.
- **Nothing is inverted.** libjpeg's `ycck_cmyk_convert` makes C, M, Y = 255 minus the RGB of the
  YCbCr and passes K through; gs hands that on, so an Adobe CMYK JPEG (stored inverted) comes out
  inverted, and PostScript files that carry one say `/Decode [1 0 1 0 1 0 1 0]`. pscat does the
  same: a round trip of `DCTEncode` output returns the samples written.
- The parameter is an integer from -1 to 2 (`rangecheck` outside; a real, boolean or string is a
  `typecheck`, measured), read before the source is looked at.

### What pscat does

`src/jpeg_color.rs`. zune-jpeg reads the marker itself, has no YCCK to CMYK conversion, and takes
3-component JPEGs with the ids `RGB` as RGB, so pscat reads the marker segments up to the first
scan (`scan_headers`), decides as gs does (`transform_on`), and makes zune return the raw
components: a 4-component JPEG always (the Adobe byte is rewritten to 0 in the decoder's own
buffer), a 3-component one as YCbCr or RGB by rewriting or adding an APP14 marker (16 bytes after
the SOI; the buffer's growth is asked of the memory cap first), and one with the ids `RGB` raw.
The conversion that zune lacks is then done on the samples with libjpeg's own integer
arithmetic: `ycck_to_cmyk`, and `ycc_to_rgb` for the ids case. `want` (the samples zune is asked
for) is now the component count's, because zune calls a 3-component JPEG with a transform byte of
0 "CMYK" until it has counted the components, which made such a JPEG an `ioerror` as well.

### Parity

`tests/data/ycck_cases.txt` pins gs's decode of 11 JPEGs (YCCK with marker 2 and 1, CMYK with and
without a marker, YCCK with no marker, chroma-subsampled YCCK, YCbCr with marker 1 and 3, RGB with
marker 0, the ids `RGB`, YCbCr with no marker) with the parameter unset, 0 and 1 (33 cases;
`scripts/gen_ycck_cases.py`). pscat's samples are within 3 of gs's (mean under 0.5, in practice
1 and a mean of 0.01): the difference is zune-jpeg's IDCT and chroma upsampling, which every JPEG
pscat decodes has against libjpeg, not the colour conversion. The conversion is exact: gs's decode
of a JPEG with the transform byte set to 0 (libjpeg's unconverted samples), run through pscat's
`ycck_to_cmyk` / `ycc_to_rgb`, is gs's decode with it on, byte for byte (unit test in
`src/jpeg_color.rs`). Bit-exact decoding of every JPEG would need libjpeg's IDCT and upsampling
ported (the encoder side is, `src/encode/dct.rs`); not done here.

### Limits

The conversion is a second pass over the decoded samples, charged to the decode budget (a step a
KiB, the clock every 64 KiB) as the pass runs, in 64 KiB chunks. It allocates nothing (in place).
`DCTDecode` stays in the wasm `slim` build (only the encoders are pruned).

### Known differences left

- A 3-component JPEG with the ids `R`, `G`, `B` and a transform of 0 is fine; with a transform on
  it is converted after zune returns it (above). A JPEG zune cannot parse at all stays an `ioerror`
  where libjpeg might recover.
- 2-component JPEGs and other component counts are untouched.
