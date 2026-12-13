## Object-oriented PostScript, phase 3e: retire the phase 1 prototype (issue #1788, 2026-12-13)

`examples/oop/` (the prototype `oop_proto.ps`, its checks `proto_check.ps` and
the three sketches) is deleted. Everything it showed now runs on `lib/oop.ps`:
the scene graph as `gallery/still_water.ps` (#1784), the frame as
`examples/oop_frame_widgets.ps` (#1785), the invoice as `examples/oop_invoice.ps`
(#1786) and the font functors as `examples/oop_fontkit.ps` (#1787). The prototype
is in git history at `dea2c67f` (PR #1776); `docs/design/oop-postscript.md`
links to it there.

### The gallery group

The "Objects" group of `gallery/manifest.json` (was "Objects (design study)")
now has four specimens, all committed 2x renders:

| id | source | render |
|---|---|---|
| `oop_frame_morning` | `examples/oop_frame_widgets.ps` | `gallery/specimens/oop_frame_morning.png` |
| `oop_frame_evening` | the same file, page 2 | `gallery/specimens/oop_frame_evening.png` |
| `oop_invoice` | `examples/oop_invoice.ps` | `gallery/specimens/oop_invoice.png` |
| `oop_fontkit` | `examples/oop_fontkit.ps` | `gallery/specimens/oop_fontkit.png` |

Decisions and what to know:

- **Committed renders, not build-time ones.** The old specimens had `source` and
  `page` and `build_site.sh` drew them at 1x. A build-time render of
  `oop_frame_widgets.ps` would write two files (`<id>-001.png`, `-002.png`), none
  named `<id>.png`, and the other programs read `lib/` and data files by relative
  path. So every specimen carries a `render`. The frame follows the
  `font_catalog1` / `font_catalog2` pattern: two ids, one source.
- **Why `gallery/specimens/`.** `gallery.py check` fails a tracked
  `gallery/renders/*.png` that no piece uses, so specimen renders cannot live
  there.
- **2x.** `pscat --page WxH --dpi 144 --png out.png file.ps`, the page from the
  file's `%%BoundingBox`. It is pixel-identical to the gallery's `2 2 scale`
  recipe: re-rendering Still Water this way matched `gallery/renders/still_water.png`
  exactly.
- **No scene-graph specimen.** Still Water is already a piece with its own page; a
  second card would show one picture twice. The group blurb names it and the
  research page shows it.
- **`playground` stays false:** all four read `lib/` or data files.
- **Site page** (`site/oop-postscript.html`): research content kept; the status,
  the performance paragraph (the library's numbers from `notes/1780-oop-core.md`
  and the 133 checks of `tests/oop.rs`, not the prototype's), the figures and the
  "What comes next" list are rewritten, and a fourth figure shows the font
  functors.

### References fixed

`tests/oop.rs` and `tests/data/oop_checks.ps` (comments only), `docs/dev/README.md`,
`docs/design/oop-postscript.md` (sections 8 to 10 keep the history, with links
pinned to `dea2c67f`), `docs/dev/review-log/pending/1774-oop-postscript-sketches.md`
and `site/oop-postscript.html`. Older `notes/` are history and still name the
deleted paths.

### Things CI checks that the local gate does not

- `scripts/check_licences.py all` (CI job `licences`, and the light gate) fails a
  tracked binary asset with no `licenses/assets.json` entry. The new
  `gallery/specimens/*.png` go in the same CC0 block as `gallery/renders/**`.
- The committed specimen renders are frozen: nothing re-renders them, so a later
  change to `lib/oop.ps`, `lib/pagekit.ps` or the three programs needs a re-render
  (`pscat --page WxH --dpi 144 --png out.png file.ps`; the frame writes
  `out-001.png` and `out-002.png`).
