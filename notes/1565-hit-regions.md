## Hit regions: name a path while painting, ask which names hold a point (issue #1565, 2026-12-01)

psanim's widget design note (`docs/widgets.md`, "What PSCat would add for a NeWS-style
widget without psanim", item 4) asks for hit regions: a program names the shapes a person
can point at while it paints, and the host asks which named shape a click landed on. The
layer rule puts the query in PSCat (it is geometry of one paint, as useful to a static form
as to a movie); turning a hit into an event (`sinceevent`, a DOM event) stays in psanim.
Nothing here knows time, scenes or events.

**API** (all additive; `pscat::host` is Experimental like the whole crate API):

- Operators `key hitregion -` and `key eohitregion -` (`src/ops/hitregion.rs`), `key` a name
  or a string. Cataloged as pscat extensions (`src/capabilities.rs`).
- `Interp::hit_regions_at(&self, x: f64, y: f64) -> Result<Vec<String>, PsError>`, device
  pixels (x from the left, y down from the top), names topmost first, each once.
- `Interp::hit_region_count(&self) -> usize`, `Interp::clear_hit_regions(&mut self)`.
- CLI: `--hit X,Y`, repeatable, after the run and any `--call`; prints `X,Y:` and the names.
- Example: `examples/buttons.ps` (a dialog with a card, two buttons and an even-odd ring).

### Calls made, with the reason

- **The shape is `key hitregion`, the path left in place,** not psanim's sketch `/name { path
  } hitregion`. Painting already builds the path, so tagging it where it stands costs one word
  (`/ok hitregion fill`) and needs no second construction of the shape; a procedure form is
  `gsave proc /ok hitregion grestore` in user code. Not dot-named: it is a public extension
  like `begingroup`, not a gs-style internal. psanim can still register its own `hitregion`
  (`register_operator` replaces the `systemdict` entry of that name) if it wants another form.
- **Two operators for the fill rule** (`hitregion`, `eohitregion`), as `fill`/`eofill` and
  `infill`/`ineofill` do, not a flag operand.
- **A region is the path's fill, in device space, without the clip.** The query answers per
  region what `infill` answers for its path (`Gfx::path_inks`, the code `infill` uses, moved
  out of `hit_fill_work` so both share it): whether `fill` would paint the device pixel the
  point is in. A test runs both over a 90 x 60 grid crossing the shapes' edges under a
  rotated, scaled CTM on a 1.5x page and requires the same answer at every pixel. A stroke is
  tagged by its outline (`strokepath`). Intersecting with the clip is a possible follow-up.
- **Topmost first, each name once at its topmost place.** The first name is the shape a
  person sees under the pointer; a name tagged in several pieces is one answer.
- **The table is page state** (`Gfx::hit_regions`), not graphics state and not VM: `grestore`
  and `restore` keep it, as they keep the pixels. It is cleared where the page is erased:
  `erase()` (after its guard, so an `erasepage` under `nulldevice` or in a `PaintProc`, which
  does not reach the page, does not clear it), `consume_pending_erase` (the lazy erase
  `showpage` arms: the finished page's regions live exactly as long as its picture, so a
  program that ends with `showpage` can still be asked, as `pscat --hit` does), a page-device
  change, and unconditionally at the start of every `/redraw` job (`redraw_job`), which is the
  per-call reset the #1564 note planned. `swap_canvas` does not clear it: psanim swaps a canvas
  for a layer within one frame. A host that draws without erasing (psanim's `/Persist true`)
  calls `clear_hit_regions`.
- **A tag starts the new page** after a `showpage` (it consumes the pending erase, without
  marking the page painted), so the next paint does not wipe the region it just made.
- **Not recorded:** an empty path (no shape), painting off (`nulldevice`, a Type 3 glyph run
  for `stringwidth`), and inside a pattern's `PaintProc` (its device space is a tile's).
- **Names are text:** a name's text, or a string's bytes read as UTF-8 with invalid bytes
  replaced (`Object::text`, as `pop_name` does).

### Limits (the first-pass checklist, `docs/dev/DISPATCH.md`)

1. `check_alloc` before the copy: the path's segments (one more for slack), the key's bytes,
   and the table's new buffer if the push would grow it.
2. Charged by size: a step per 64 segments (a segment is about an object's size; `charge_slots`
   charges copies of objects so) plus a step per KiB of key.
3. No loop inside the operator; the copy is one `clone`.
4. A last look (`poll_limits(0)`) after the copy and before the push, and on the early return
   that records nothing; errors return before any work.
5. The key comes off through `pop` (the ledger), so every refusal puts it back; the pending
   erase is consumed only after every check, so a refused tag after `showpage` leaves the
   finished page's pixels and regions (tested under the memory cap).
6. `the_tag_is_charged_for_the_path_it_copies` sets `max_steps` and asserts `steps_used()`.
7. Mutation-checked: removing the step charge fails it; removing `check_alloc` fails the
   memory test (a single 11 MB request seen by the watching allocator); removing each clear
   fails its reset test.
8. The memory test copies a path, not an interned name.

The query runs no PostScript: the step and time limits do not apply (the regions were charged
when tagged), the memory cap does (`near` asks it before each copy), with a probe that keeps
only the memory limit. Its cost is a box test per region plus `infill`'s cost for each region
whose box meets the pixel.

### How #1562 (the C interface) exposes it

One more call on the handle, nothing new in the core: `ps_hit_regions(handle, x, y, out,
out_len)` writes the names topmost first as NUL-separated UTF-8 into the caller's buffer and
returns the byte length (or the length it needs, so a caller can retry with a bigger buffer),
with a negative error code for `MemoryExceeded`; `ps_clear_hit_regions(handle)` for a host
that does not erase. The wasm ABI's global interpreter gets the same pair.

### Not done (proposed follow-ups)

- The clip as part of a region (a button inside a scrolled, clipped panel).
- A PostScript-side query (`x y hitregionsat`): a program has `infill` for its own paths.
- Regions attached to emitted `Page`s (a multi-page form asked page by page).
- A wasm export, with #1562.
