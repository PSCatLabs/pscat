## DOS EPS binary header (issue #1572, 2026-11-30)

A DOS EPS file (Photoshop, Illustrator, many Windows programs) starts `C5 D0 D3 C6` and a 30-byte header
that gives the offset and length (little-endian u32s at bytes 4 and 8) of the PostScript section, and of
a WMF and a TIFF preview. pscat ran the header as PostScript (`undefined`). It now runs only the
PostScript section, as Ghostscript does. `src/dos_eps.rs` owns the rule.

**Where it applies.**
- `Interp::begin_source`, so `run_source`, `run_str`, a stepped host (the window, the Wasm `install`) and
  every subcommand that runs a program. This is the one funnel; nothing else needs the check.
- The CLI's `read_source` (a file, or `-` for stdin) and the `--interactive` prelude cut the section
  first, so the `%%BoundingBox` page choice, `--lint` and the `--pdf` title read the section and not the
  preview, and a bad header exits 1 with `pscat: <file>: DOS EPS header ...`. The CLI cuts in `read_source` and
  `begin_source` checks the magic again, so on the CLI a section that itself starts with the magic (a nested
  DOS EPS file, never a real one) is cut twice and everywhere else once; both cuts are bounds-checked, so it
  is a difference, not a hazard.
- The `run` operator, in `src/ops/file.rs`. Ghostscript strips the header for `run` and not for `file`
  (`(f.eps) (r) file read` gives 197, the magic's first byte); so do we. The cut is in place, charged as
  a scan (a step per KiB).
- The comment scanners that take raw bytes (`bbox::page_box`, `bbox::is_epsf`, `pdf::scan_document_info`,
  `lint::scan_declared_pages`, `lint::scan_lint_allows`, `syntax::check_syntax`) read the section too.
  `check_syntax` offsets and lines are within the section. MCP tools feed the CLI through stdin, as a
  JSON string that cannot hold the binary header, so they need nothing.

**Untrusted header.** The offset and length are checked against the length of the data before anything is
sliced; the sum is done in `u64`; nothing is allocated from a header field (the section is cut out of a
buffer already read, `drain` in place). A file shorter than 30 bytes, an empty section, an offset inside
the header, and a section that ends past the end of the file are each a `DosEpsError` with the numbers in
the message. The library reports it as `PsError::Syntax` from the first `step_n`: `begin_source` cannot
return an error, so it queues a scanner (`Lexer::failing`) that raises it at its first token, through the
normal error path. No panic on any input (`tests/dos_eps.rs`, `src/dos_eps.rs` tests).

**Deliberate difference from Ghostscript.** gs is lenient: a length of 0 or one past the end runs to the end
of the file, and a truncated header draws nothing without saying why. The issue asked for a clear error,
so pscat refuses. One corpus file is such a file: `pillow_timeout.eps` says 810347 bytes at 32820 in a
549784-byte file; gs draws no page for it either, so its row stays `noref`. The WMF and TIFF previews and
the header's checksum are not read.

**Corpus sweep.** Not one of the seven files lands on `pass`: each meets the next gap in its own file.
Pass rate before and after is 22 of 42 (52%), 27 of 49 (55%) with round 2. The rows moved:
- `xmlgraphics_tiff_preview.eps`: `error` to `differs`. Page, shapes and edges match gs; the colour is the
  CMYK conversion (#1276): `0.0118 0.9608 0.9137 0 k` is (252,10,22) in pscat and (235,45,46) in gs.
- `pillow_1`, `pillow_1_boundingbox_after_imagedata`, `pillow_1_second_imagedata`,
  `pillow_binary_preview_map`: `undefined settransfer` (#1267, transfer functions).
- `pillow_illu10_preview`, `pillow_illuCS6_preview`: `typecheck setpacking`, the `version` cause their
  `no_preview` twins already had.
- `pillow_timeout`: the lying header above; the sweep harness now treats a pscat refusal with no PostScript
  error line as `noref` when gs has no page either, as it does for a PostScript error.

See `notes/1280-corpus-sweep.md` for the table.
