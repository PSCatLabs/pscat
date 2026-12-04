## XMP packet in PNG and SVG (issue #1708, 2026-12-03)

Extends #1071's provenance metadata (`notes/1071-provenance-metadata.md`). Research and the
measurements are in the #1619 note (`notes/1619-provenance-options.md` on
`research/provenance-parity-2026-12`): an XMP packet survives Apple ImageIO's PNG to JPEG
conversion where the `tEXt Software` chunk does not. It will not survive a screenshot, Pillow or
most uploads.

**What is written.** With the default entry on, a PNG gets one more `iTXt` chunk (keyword
`XML:com.adobe.xmp`, after the `tEXt`), and an SVG gets an `<x:xmpmeta>` element as the first child
of `<metadata>`. It holds `xmp:CreatorTool` = `pscat X.Y.Z` and
`Iptc4xmpExt:DigitalSourceType` = `http://cv.iptc.org/newscodes/digitalsourcetype/algorithmicMedia`.
The PNG's packet has Adobe's `<?xpacket?>` wrapper; the SVG's does not. No timestamp, no UUID: the
bytes depend only on the version. About 550 bytes a file.

**Switches (all through the existing `Metadata`).**
- `--no-meta` (and `Metadata::without_software`) drop the packet with the `tEXt` chunk: it is part
  of the default entry.
- `--meta XML:com.adobe.xmp=...` replaces the generated packet (PNG: the host's `iTXt` stands
  alone; SVG: the host's value is the usual `<pscat:entry>`, not parsed as XMP).
- `--meta DigitalSourceType=URI` sets the type in the packet (the entry is also written as an
  ordinary entry, as any `--meta` is); `--meta Software=...` sets the tool name there, as it does
  for the `tEXt` chunk. The pscat-mcp policy question (should a model-written program say
  `compositeWithTrainedAlgorithmicMedia`) is its to answer with this key, not the engine's.

**Not done.** PDF: an XMP packet there is a `/Metadata` stream referenced from the catalog, not
a field of the Info dictionary `Metadata` maps to, so it does not fit this change cleanly.
`identity_check.sh` already drops text chunks, so it is unaffected.

**Byte-size caps in tests.** A blank PNG grows by about 550 bytes (a blank 20 x 20 page is
704 bytes now, 148 with only the `Software` chunk, 116 with no text chunk). The fixed caps in `tests/` were checked: `tests/mcp.rs`'s
`--max-image-bytes 1000` (the job-tools test, #1710) still holds a blank 20 x 20 page, and
its other caps (200 and 2000) are for pages that must exceed them, which only grew. No other test
caps a PNG or SVG by size; the SVG size test in `tests/patterns.rs` compares two files that
both carry the packet. pscat-mcp's own tests may have such caps: a PNG from `png::encode` grows
by the same amount.
