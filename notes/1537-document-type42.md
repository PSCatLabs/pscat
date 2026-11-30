## Render embedded Type 42 fonts in native and Wasm builds (issue #1537, 2026-11-29)

Cairo EPS labels can use integer glyph indices into an embedded TrueType face.
The interpreter now draws those glyphs and the PDF writer retains their outlines
and metrics through a PostScript restore. Embedded faces belong to their
interpreter, so successive Wasm renders can reuse a host font name without
changing the host-installed face.

Maintainer follow-ups on the PR: a `definefont` refused after the face is
parsed (a null key, say) now keeps neither the face nor an `/FID` in the
dict; the parse ends with a budget look on every return, so a copy that runs
out the clock is `limitexceeded (time)`, not `invalidfont`; the PDF subset is
named after the dict's `/FontName` when it has one; `tests/type42_limits.rs`
covers the memory cap, the 16 MiB limit, ttcf and out-of-range glyph indices;
and the npm workflow runs `scripts/test_type42.mjs`.
