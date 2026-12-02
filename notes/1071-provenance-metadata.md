## Provenance metadata in PNG, SVG and PDF (issue #1071, 2026-12-02)

A file found in the wild can now be traced to pscat, with no visible mark.

**What is written.** By default, `pscat X.Y.Z` (the crate version, `-rc.N` included):
a PNG `tEXt` chunk `Software`, an SVG `<!-- Generator: ... -->` comment plus a
`<metadata>` element, and a PDF `/Producer`. No timestamp and no user or host name, so
the same program at the same version is still byte-identical, and the pixels are
untouched (only the new chunk differs). `--meta KEY=VALUE` (repeatable) adds entries
(PNG `iTXt`, UTF-8; SVG `<pscat:entry>` children of `<metadata>`; PDF Info entries);
`--no-meta` writes none, the default included.

**Where it lives.** `src/metadata.rs`: `pscat::Metadata` (`default()`, `none()`, `set`,
`set_pair`, validation) and the three encoders. `png::encode_with`/`save_with` take it;
`png::encode`/`save` (used by pscat-mcp, a `doc(hidden)` API) keep their signatures and
write the default. `Page::to_png_with`, `Interp::set_metadata`/`metadata`,
`chalk::render_with_metadata`. The SVG and PDF output apply it when the document is read
out, so `set_metadata` may come before or after `enable_svg`/`enable_pdf` and the run.

**Decisions.**
- A host key that is where a format keeps the default (`Software` in PNG/SVG, `Producer`
  in PDF) replaces it there; a key set twice keeps the last value (a PDF Info dictionary
  cannot repeat a key).
- In a PDF, `--meta` wins over a `/DOCINFO` mark and a DSC `%%Title:`/`%%For:` for the
  same key; `--no-meta` drops only pscat's own `/Producer`, never the document's.
- Keys are 1 to 79 printable ASCII characters (the PNG keyword rule, the strictest),
  values at most 64 KiB without control characters other than tab, newline and CR
  (XML cannot carry them), at most 256 entries. User text is never an element name and
  never goes in the SVG comment.
- `Page` does not carry the interpreter's metadata (a page is also built from raw
  pixels): `to_png()` is the default, `to_png_with(interp.metadata())` the host's.
- The MCP tools get the default only; a per-call argument is for pscat-mcp to add.

**Tests and tools.** `tests/metadata.rs`; the pdf and pdfmark tests expect
`/Producer (pscat <version>)` built from `CARGO_PKG_VERSION`.
`scripts/identity_check.sh` now compares PNGs with their text chunks removed, so a
version bump (or this change) does not read as a difference; every other chunk, the
pixels included, must still match byte for byte.

**Deferred.** `pscat-mcp` per-call `metadata`; the browser build (`ps_svg`/`ps_pdf`)
writes the default and has no `--meta`.
