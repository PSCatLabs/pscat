## UTF-8 shown in a Type 3 pixel face is now reported (issue #1556, 2026-12-01)

`/Phosphor findfont 12 scalefont setfont (café) show` drew `caf` and a blank cell
and said nothing: `[utf8-in-byte-font]` (#1412) skipped every Type 3 font, and
the pixel faces (`/Phosphor`, `/Pinpoint-*`, `/Diode7`, `/Diode5`) are Type 3
with ASCII only. From psanim #145.

- **Which warning.** The existing `[utf8-in-byte-font]` finding, not a per-
  character "no glyph" note. The "no glyph" note (#1425) belongs to a
  Unicode-mode show, always on, and says the character was missing from the font
  "or its fallback faces"; a byte-mode font has no fallback, and UTF-8 in one is
  the mistake `[utf8-in-byte-font]` already names, on the channel hosts read
  (`utf8_text_findings`, which psanim's `check` uses). So `--lint` and
  `set_utf8_text_check(true)` get it; a run with neither says nothing, as for an
  outline face. Nothing new is printed by default.
- **When a Type 3 font is reported.** Well-formed UTF-8 with a non-ASCII
  character, `/FontType 3`, no `/UnicodeBuildChar true`, an `Encoding` that is a
  256-entry array, and every non-ASCII byte of the string mapped to `.notdef`.
  That is a font with no glyph at those bytes, whatever its name. A font that
  names a glyph at any of them, one with no `Encoding` array (StandardEncoding
  would apply and the program is in charge) or with a short one, a `kshow`, a
  Latin-1 string and invalid UTF-8 are silent. A font in the pixel faces' style
  needs no special case: their `Encoding` is `.notdef` outside ASCII.
- **Which faces.** Every Type 3 face in `lib/fonts/` has the same `Encoding`
  shape (ASCII named, the rest `.notdef`): the six pixel faces and the display
  faces (circuitry, confetti, constellation, lapidary, marquee, neon, stitchwork)
  are all reported. `lib/handscript.ps` is too, for UTF-8 outside its glyphs.
  `lib/typewriter.ps` (`StandardEncoding`, which names glyphs at high bytes),
  `lib/hangul.ps` (`/UnicodeBuildChar true`) and `lib/warp.ps` (a 256-array of
  nulls) are silent. Their `BuildChar`s were read: each draws through its
  `Encoding`, so no report is false.
- **Known gap.** The check does not run `BuildChar`. A Type 3 font that leaves its
  `Encoding` at `.notdef` and reads the code itself would be reported although it
  draws something; none is known, and `/PSCatUnicode false` in the font (as for an
  outline face) or `%lint: allow utf8-in-byte-font` silences it. A font that maps the leading byte but not the continuation byte is left alone.
- **Message and API.** The Type 3 message says the font has no glyph at the bytes
  and points at a Unicode-mode face, not at `/PSCatUnicode` (which does not help a
  Type 3 font). `Utf8TextFinding` (`#[non_exhaustive]`) gains `no_glyph: bool`.
- **No output change.** The check only reads; `tests/host_utf8_type3_1556.rs`
  compares the page and the step count with the check on and off.
