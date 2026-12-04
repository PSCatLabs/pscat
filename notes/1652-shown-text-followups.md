## Shown text: clip, angle, ink box, per-page text and a wasm export (issue #1652, 2026-12-03)

The five follow-ups #1563 left (`notes/1563-shown-text.md`, "Not done"). All additive; the
recording on/off byte identity and the limits checks of #1563 hold for each part.

### What shipped

- **`ShownText::angle`**: degrees counterclockwise as seen on the page, in (-180, 180], from the
  glyph frame the entry already carries (`atan2` through `fmath`, rounded to four decimals as `size`
  is, so a quarter turn is exactly 90 and no `-0` reaches a host). It is the direction of the
  font's x axis: a mirror in y alone does not change it. The axis-aligned `bbox` plus the angle
  tell a host the box is a rotated rectangle's; they do not give the rectangle's width and height
  (they can be solved from the two for most angles, not at 45), so "draw its box" is by the
  `ink` box for outline faces, or by the line box and a rotation about its centre.
- **`ShownText::ink: Option<[f64; 4]>`**: the tight bounds of the outlines the raster took for
  the string (`PsPath::tight_bounds`: the extremes of each cubic, not its control points). It is
  taken where every outline glyph already passes, `fill_path_direct` and the text branch of
  `paint_glyph` (outline faces, Type 1, colour emoji layers, CID), so no per-font case. It is
  `None` for a string of spaces and for a Type 3 font: a `BuildChar` paints with any operator, and
  no honest box exists without watching all of them (text a glyph procedure shows is not
  recorded for the same reason). The box is before the clip.
- **Clip**: a string no glyph of which reaches the visible page is not shown. A glyph is tested
  by the union of its line box and its ink box against the tight box of the clip mask's nonzero
  pixels (the page itself without a clip, so text wholly off the page is dropped too: the page
  edge is the outermost clip). The mask is scanned once per distinct clip (a `Weak` in the log
  recognises it; the bytes are charged as work), so a run of glyphs under one clip costs a box
  test each. The test is by bounding box, so a circular clip leaves its corners "visible": exact
  masks per glyph would be a scan of the glyph's box every glyph, and the box is what a
  screen reader wants. **A partly visible string is listed whole**, with all its characters and
  its whole box (the issue allows dropping or narrowing; narrowing a box to a clip the host cannot
  see would mislead, and cutting characters out of a word would too). A string of spaces on an
  unclipped page is listed (a space counts by its line box). A string with no visible glyph is a
  dead entry: the last one is popped when the next string starts unless an emitted page owns it,
  so a list scrolled far off the page holds one dead string, not all of them.
- **Per-page text** (`Interp::shown_text_pages`, parallel to `Interp::pages`): the log keeps
  every string until a clear; each emitted page (`showpage`, `copypage`) records the range of the
  log it owns (`Gfx::note_page_text`, a 16-byte push beside the pixmap clone that `showpage`
  already makes), so a page's text is kept without a copy and a `copypage`'d page that goes on
  drawing shares its first strings with the page it emitted. A clear (`erasepage`, the erase a
  `showpage` arms, a new page device, `redraw`, `clear_shown_text`) drops only what no emitted
  page owns, so `shown_text()` is as it was and a `/redraw` loop that never emits a page does not
  grow. A page emitted inside a `kshow` procedure seals the log: the next glyph starts a string of
  its own (`ShownTextLog::extends`, the one test `shown_text_reserve` and `shown_text_push` both
  use, so what is asked of the memory limit is what is spent). Two `showpage`s with nothing
  between give the same text twice, as the lazy erase gives the same picture twice; recording
  turned on part way pads the pages already emitted with empty lists.
- **One JSON builder** (`Interp::shown_text_json`): `pscat --text-json`, `pscat_shown_text`
  (C) and `ps_shown_text` (wasm) were going to be three writers. The shape is additive: the
  top-level `width`, `height` and `strings` are as before, now with `angle` and `ink` per string,
  and `pages: [{width, height, strings}]` is new (a page has its own size). The text is compact
  (the CLI file was indented before; JSON readers do not care). The memory limit is asked for the
  lists as they grow and for the document before either is built.
- **wasm**: `ps_set_text_recording(on)` (held across `ps_begin`, as the clock is),
  `ps_shown_text()` into a buffer of its own (`ps_text_ptr`/`ps_text_len`, not the vector
  buffer), `ps_clear_shown_text()`; `Pscat` and `Renderer` get `setTextRecording`, `shownText`
  and `clearShownText`, with typings, README and browser guide.

### Calls made after review (advisor round)

- **`shown_text_reserve` secures a table slot and the new entry's strings for a glyph that runs user
  code** (a procedural font: a Type 3 `BuildGlyph` can emit a page, `copypage`, between the look and the
  push, which seals the log: the push then starts an entry the look had counted as a continuation, and a
  full table would double unasked). Every other glyph that continues a string still asks for the string
  alone, as #1563 pinned (`a_glyph_that_continues_an_entry_asks_for_no_table_growth`). Pinned by
  `a_glyph_that_seals_the_log_does_not_double_the_table_unasked`.
- **A clear leaves the log sealed when an emitted page owns its last string** (`erasepage` after a
  `copypage` inside one `kshow`), or the next glyph would join the finished page's string.
- **Text wholly off the page is no longer listed**, though the issue only asked about the clip: the
  page edge is the outermost clip of a PostScript page, and a host that scrolls a long list under it
  would otherwise keep every row.
- **A non-rectangular clip is judged by its bounding box** (a test pins it, so it reads as deliberate).

### Codex review, round 1 (fixed)

- The clip scan is held against the step and time limits before it is made
  (`a_clip_scan_that_passes_the_step_cap_is_refused_before_the_glyph_paints`).
- The copies are made at the sizes `check_alloc` saw (`copy_list` counts first, the outer list
  is `with_capacity`), and the recording-off per-page lists are asked of the cap too
  (`the_empty_lists_of_a_recording_off_document_are_asked_of_the_cap`).

### Codex rounds 2 and 3 (fixed, no further round)

- `shown_text_json` asks for everything that exists at once as one sum before making any of it
  (`Gfx::shown_text_json_bytes`: every page's copy, the live copy, the document twice over for a
  `String`'s doubling, worst-cased), and counts the page in progress twice when it is a trailing
  page (it is in `pages` and again as `strings`). The estimate is deliberately dear (about 960 bytes
  a one-character string against some 250 real): a host that wants the text of a page under a tight
  cap reads `shown_text()` per page instead. `the_json_asks_for_its_parts_together`.

### Limits (first-pass checklist)

1. `check_alloc` before allocating: the entry grew two fields (the table doubles at the same
   points, only the byte thresholds moved; `tests/shown_text_memory_1563.rs` still passes
   unchanged); `shown_text_pages` asks as it counts, page by page, so it stops at the first page
   past the cap; the JSON asks for the document first. The page ledger's push is 16 bytes in
   `showpage`, which cannot fail (and clones a whole pixmap unchecked already).
2. Charged by size: the clip scan adds the mask's bytes (W x H) to the show's `work`, once per
   distinct clip (about 470 steps on a Letter page at 72 dpi, 612 x 792; a host with a per-frame
   step cap pays it for each new clip that shows text, and nothing for the glyphs after it); the ink pass over a glyph's segments is not charged again, since the rasteriser
   has just walked and charged the same path (by pixels as well as segments). A charge for it
   moved `text_is_charged_as_work_and_the_charge_is_proportional` by 44 steps with no change in
   what is kept.
3. No new long loop: the mask scan is one pass over W x H bytes, before the glyph's look at
   the limits; `shown_text_pages` is bounded by the copy it is allowed.
4. Final looks: unchanged (the show's own look after each glyph).
5. A refused glyph leaves the page as it was: the clip is measured in `prepare_shown`, before
   the paint, and nothing is recorded until after it.
6. `the_clip_scan_is_charged_once_per_clip` sets `max_steps` and reads `steps_used()`: 40 shows under
   40 fresh clips cost at least 40 scans more with recording on, 40 under one clip cost about one.
7. Mutation-checked (each makes a named test fail): the visibility test, the seal, the keep in a
   clear, the angle's sign, the visible-OR of a continuation, the scan charge, the `Weak` cache, the
   dead-string pop (`strings_off_the_page_do_not_fill_the_table`), the table slot of the reserve, the
   seal kept by a clear, and the curve extremes (a unit test in `gfx.rs`: the outline of an "O" has its
   control points on its extremes, so no text test can tell them apart).

### Known costs

- The log's entry grew by an ink box and a flag; the table doubles at the same lengths.
- Per-page text is kept for as long as recording is on and pages are emitted, as the page pixmaps
  are; a host that emits pages and wants none of their text turns recording off.

### Perceptual check

Nothing visible changes: no render differs (`recording_changes_no_output_byte...` extends the
on/off identity to a clipped, rotated, Type 3 and multi-page program, with SVG and PDF).

### Not done

- A Type 3 font's ink box (needs watching every painting operator in `BuildChar`).
- The exact (per-pixel) clip test for a non-rectangular clip, and a box narrowed to the clip.
- The rotated rectangle itself (origin plus two vectors) rather than angle plus the
  axis-aligned box.
