## Shown text: the strings a page drew, with device boxes, for a raster render (issue #1563, 2026-12-02)

psanim's widget design note (`docs/widgets.md`, "What PSCat would add for a NeWS-style
widget without psanim", item 5) asks for what a screen reader and a test need: the text a
widget drew. Text runs (`src/textrun.rs`) already carry what `show` drew, but only the SVG and
PDF writers read them, and only for the faces they can write as text. A PNG render had no
accessor. The layer rule puts it in PSCat: a host with no timeline needs it as much as a movie
does. Nothing here knows time, scenes or events.

**API** (all additive; `pscat::host` is Experimental like the whole crate API):

- `Interp::set_text_recording(bool)`, off by default.
- `Interp::shown_text(&self) -> Result<Vec<ShownText>, PsError>`, `shown_text_count`,
  `clear_shown_text`. `ShownText { text, font, size, bbox }`, `#[non_exhaustive]`.
- CLI: `--text-json FILE`, after the run and any `--call`: `{width, height, strings: [{text,
  font, size, box}]}`.
- Docs: `docs/guides/interactive-programs.md` "Shown text", the library and getting-started
  guides, the `pscat::host` module docs.

### Calls made, with the reason

- **The recorder is in the show engine, at `ShowCtx::finish_glyph`, not in the text-run hook.**
  The issue says to reuse the text-run recording. The text-run hook (`paint_resolved_glyph_limited`
  into `paint_glyph`) sees outline faces only: a Type 3 glyph yields to its `BuildChar`, a Type 1
  dict never reaches it, and several `unicode.rs` call sites pass no character. A hook there would
  silently drop the pixel faces and Type 1 text. `finish_glyph` is the one place every glyph of
  every font kind passes, once, with the pen before its advance. What is reused is the character
  mapping (`encodings::name_to_char`, the Symbol/Dingbats tables, now `symbolic_char` without the
  PDF gate), the font-name cut the lint uses (`font_name_up_to`), and the face metrics. `TextRun`
  itself is not used: it carries paint and clip state for the vector writers, which a reader of
  strings does not want, and it groups by baseline, which would join two shows on one line.
- **Opt-in, as an `Option` log in `Gfx`.** `None` costs a test per glyph (`shown_text_wanted`,
  twice per glyph: once in `step` for the memory look, once in `finish_glyph`). The PNG, SVG and
  PDF bytes are identical on and off (`recording_changes_no_output_byte`, and the whole-corpus
  run below).
- **An entry is one run of one show:** the same show serial (the `ShowCtx` takes one at its
  first recorded glyph, so a nested show inside a `BuildChar` cannot be mistaken for its
  parent), the same font (the registry id; for a Type 1 or Type 3 dict the dict's address, since
  a `selectfont` makes a new dict each time) and the same glyph-to-device matrix. A `kshow` that
  switches the font is two entries; two shows side by side in one font are two entries, which a
  button row needs.
- **The box is the line box**: each glyph's advance by the face's ascent and descent (hhea;
  `FontBBox` heights for a Type 1 or 3 dict, else -0.25 to 0.95 em), through the font matrix and
  the CTM, in device pixels with y down on the scaled page, unioned over the glyphs. A space has
  a box (a click in the gap lands in the string). Ink can leave it (a tall accent, an italic
  overhang): the line box is what a hit target or a reader wants, and the whole-face
  `FontBBox` is up to 3 em tall for the CJK faces. Rotated text gets the axis-aligned box of its
  rotated glyph boxes. The note for a follow-up: an `angle` and the exact ink box.
- **`text` is what was shown, not only what has a glyph.** A character the font lacks is part
  of the string; so are an emoji ligature's absorbed scalars and the ignorable ones (no width).
  Byte-mode characters come from the `Encoding` glyph name through `name_to_char`; Symbol and
  Dingbats by their own table; a name that says nothing (an icon face's `/g12`) is the code as
  Latin-1; `.notdef` is U+FFFD (the lint's case: UTF-8 shown in a byte face).
- **Page state, cleared like the hit regions**: `erase()` after its guard,
  `consume_pending_erase`, a page-device change, and `redraw_job`. `swap_canvas` leaves it. A
  glyph that paints nothing while a `showpage` erase is pending is not recorded (it would land on
  the page that is about to be erased, and recording must not do the erase itself, which would
  change the output); the first inked glyph starts the page, and the push comes after the paint
  that does the erase.
- **A Type 3 face has no em that survives `scalefont`** (`lib/fonts/diode5.ps` has `FontMatrix
  [0.2 0 0 0.2 0 0]`, five LED rows to the em; the others 0.001, and `scalefont` composes the scale
  into the dict's own matrix), so for a Type 1 or Type 3 font `size` is the height of its
  `FontBBox` and the box uses the same heights; a `FontBBox` of all zeros falls back to -0.25..0.95
  of a 1000-unit em. Outline faces (builtin, catalog, Type 42) have the exact em.
- **Text a Type 3 glyph procedure shows is not recorded** (`Gfx::glyph_procs_open`, kept by the
  `ShowCtx` where it makes and unmakes its pending glyph): it is part of that glyph, and recording it
  would split the outer string into one entry per glyph (the nested show's entry lands between the
  outer glyphs).
- **Not recorded:** painting off (`nulldevice`, a Type 3 glyph run for `stringwidth`), inside a
  pattern's `PaintProc` (a tile's device space), `charpath` and `stringwidth`. **The clip is not
  applied** (as for a hit region): text clipped away is listed. A possible follow-up.
- **`--text-json` of a multi-page run is the last page's text.** Per-page text (as emitted
  `Page`s) is a follow-up, as it was for hit regions.
- **The file is written like `--svg` and `--png`**: a path the user gave, directly, an error
  reported if it cannot be written. JSON strings go through `serde_json`.

### Limits (the first-pass checklist, `docs/dev/DISPATCH.md`)

1. `check_alloc` before the allocation: `prepare_shown` finds the glyph's character, font and
   orientation before it paints, and `shown_text_reserve` asks for exactly what its record needs: a
   glyph that continues the last entry asks for the string's new buffer only if the character
   (its UTF-8 length) does not fit in the room the string has; one that starts an entry asks for
   its strings, and for the table's new buffer only when the table is full. (Codex round 1 found
   the first version asked for table growth on every glyph and ignored multibyte reallocations;
   both are tests now.) The look is followed by the reservation itself (`Vec::reserve`,
   `String::reserve`), so a Type 3 glyph procedure that runs in between cannot spend the room the
   look found (Codex round 2); the push after the paint never allocates the table or the string.
   The font of an entry is told by the registry face and a hash of the dict's `FontName` (a copy under
   another name is another font; re-selecting the same name is not; only the 129 bytes an entry keeps
   of the name are hashed, so a 4 MB `FontName` costs a glyph nothing extra: Codex's confirmation
   round caught the whole-name hash, `a_huge_font_name_does_not_make_a_glyph_dearer`), for a font
   with no face the dict's address. `record_shown`, after the paint, cannot fail. `shown_text()` asks for its copy before cloning.
2. Charged by size: the bytes a record adds go to the show's `work` (a step per KiB), through
   a carry in the log (`ShownTextLog::uncharged`), because a show takes whole KiB only and a page of
   one-glyph shows would round each entry to nothing.
3. No new loop that can run long: one push per glyph, inside the show's own per-glyph step (which
   polls the limits). The accessor's scan and copy are bounded by what was charged when recorded.
4. A final look: the show's own look after each glyph; the accessor makes one check before any
   work and no PostScript runs.
5. A refused glyph leaves the page as it was: the memory look is before the paint, and the push
   after it cannot fail. The accessor refuses before it copies.
6. `text_is_charged_as_work_and_the_charge_is_proportional` sets `max_steps` and reads
   `steps_used()` (5000 entries cost at least 400 steps more, at most 2000; one 3000-glyph string
   costs about nothing more).
7. Mutation-checked: no `shown_text_reserve` call fails both memory tests; no `check_alloc` in the
   accessor fails the read test; dropping `self.work +=` fails the charge test; dropping the
   glyph-procedure counter fails the nested-show test; dropping each clear in `erase()`,
   `consume_pending_erase` and the page-device change fails `the_text_belongs_to_the_page`. The
   clear in `redraw_job` is not caught by any test: today `erase()` has already cleared the page by
   then (the job starts with `initgraphics`, which ends a null device), so it is kept only in step
   with the hit regions' identical clear, for a path that erases differently later.
8. The heap tests use 32 768 strings (not interned names), the table's exact doubling boundary: `tests/shown_text_memory_1563.rs`.
9. No review finding yet; each repro goes in a test in the same commit as its fix.

### How #1562 (the C interface) exposes it

One more call on the handle, nothing new in the core: `ps_set_text_recording(handle, on)`, and
`ps_shown_text(handle, out, out_len)`, which writes the list in the CLI's JSON (so the ABI has one
format, escaped by the same code) into the caller's buffer and returns the byte length, or the
length it needs so a caller can retry with a bigger buffer, or a negative code for
`MemoryExceeded`; `ps_clear_shown_text(handle)` for a host that does not erase. #1562 is not
merged, so this is the shape only.

### Perceptual check (the issue's)

Three `show` strings at known positions, rendered to PNG, with the returned boxes drawn over the
image: `docs/dev/review-log/pending/1563-shown-text/`. The machine form is
`three_strings_come_back_with_boxes_that_cover_their_ink`: every inked pixel of a page with
three strings (one rotated) on a 1.5x page lies in some box, and every box has ink.

### Not done (proposed follow-ups)

- The clip as part of what is shown, and an `angle` and ink box per entry.
- Per-page text for a multi-page run, with the emitted `Page`s.
- A word-level split of a string, for a reader that wants words.
- The C ABI calls, with #1562; a wasm export.
- psanim: `/Persist` hosts call `clear_shown_text`.
