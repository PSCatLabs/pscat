## Render embedded Type 42 fonts in native and Wasm builds (issue #1537, 2026-11-29)

Cairo EPS labels can use integer glyph indices into an embedded TrueType face.
The interpreter now draws those glyphs and the PDF writer retains their outlines
and metrics through a PostScript restore. Embedded faces belong to their
interpreter, so successive Wasm renders can reuse a host font name without
changing the host-installed face.
