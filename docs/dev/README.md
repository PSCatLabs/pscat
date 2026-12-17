# Contributor docs

Notes for people working on pscat itself, and for the coding agents that work
on it with them. For conventions start with [`AGENTS.md`](../../AGENTS.md) and
[`SDLC.md`](../../SDLC.md); both are at the repo root.

## Read in this order

1. [`HANDOFF.md`](HANDOFF.md) orients you in the code: where things live, the
   gotchas that have cost time before, and what is still open.
2. [`ARCHITECTURE.md`](ARCHITECTURE.md) explains the design: the object model,
   the execution model and the deliberate deferrals.
3. The topic docs below, as the work needs them.

## Topic docs

| Doc | What it covers |
|---|---|
| [`VM.md`](VM.md) | How `save` and `restore` work, and the rules for mutating arrays and dictionaries. |
| [`FONTS.md`](FONTS.md) | The font machinery: Type 3 programs, Type 1 parsing and the runtime catalog. |
| [`SLIM_BUILD.md`](SLIM_BUILD.md) | The smaller `slim` build the npm package and the playground ship: what it leaves out, and how to add to the list. |
| [`RELEASING.md`](RELEASING.md) | Interpreter releases: `scripts/release.sh`, the tag-driven pipeline, safe resume, the owner's one-time setup, the release checklist, hotfixes and yanking. |
| [`ANNOUNCING.md`](ANNOUNCING.md) | E-mailing a release announcement to the PSCat-announcements Google Group: `/announce-release`, SMTP setup, the sent log. |
| [`RELEASING-FONTS.md`](RELEASING-FONTS.md) | The font-pack release train: pack formats, cutting a `fonts-*` release, pinning a pscat release to it. |
| [`CAPABILITIES.md`](CAPABILITIES.md) | The machine-readable art catalog that `pscat --capabilities` prints. |
| [`OPERATOR_COSTS.md`](OPERATOR_COSTS.md) | Charging an operator's work against the limits, and classifying a new operator for the cost conformance test. |
| [`PS_LIBRARY_COUPLING.md`](PS_LIBRARY_COUPLING.md) | What a PostScript-only change must touch, and how that list was shortened. |
| [`LIB_PERFORMANCE.md`](LIB_PERFORMANCE.md) | Keeping `lib/` fast: `bind`, where library time goes, measuring a library change and proving it renders the same. |
| [`SELFTEST.md`](SELFTEST.md) | Checking a PostScript-only change without writing Rust. |
| [`GS_CHECK_INVENTORY.md`](GS_CHECK_INVENTORY.md) | Every Ghostscript cross-check test, and what each one asserts. |
| [`DOCS_PLAN.md`](DOCS_PLAN.md) | How the documentation is organized, and why. |
| [`TASTE.md`](TASTE.md) | The owner's taste in renders: what the perceptual reviewer checks a visible change against. |
| [`site/llms.txt`](../../site/llms.txt) | The file AI assistants read to find pscat (llmstxt.org format), published at `/llms.txt`. Add each new `docs/guides/*.md` guide to it: `scripts/check_site_links.py` fails the site build when a guide is missing or a link is dead. |
| [`DISPATCH.md`](DISPATCH.md) | Running many issues with agents: waves, the concurrency cap, file lanes, the dispatcher scripts, the first-pass limits checklist, the issue-filing rule. |
| [`dispatch-prompt-template.md`](dispatch-prompt-template.md) | The standard prompt a dispatcher sends an issue agent (PRs target `main`), so a dispatch is a short message. |
| [`CI.md`](CI.md) | The CI lanes (issue #1691): which jobs a pull request runs for the paths it changes, the macOS path list, the interpreter/PostScript test classes in `tests/test_classes.txt`, and the `ci-ok` required check. |
| [`lint-checks.md`](lint-checks.md) | The three source lints CI runs (`scripts/check_alloc_sites.py`, `check_test_vacuity.py`, `check_notes_numbers.py`): what each flags, what counts as a memory-cap preflight, how to update the allocation baseline and why that needs a reason in the PR. |
| [`review-log/`](review-log/README.md) | Visible changes merged after a perceptual review, for the owner's read before each release. |
| [`../STABILITY.md`](../STABILITY.md) | Which surfaces are stable, experimental or internal, pre-1.0 semver and the deprecation rule. |
| [`../../SECURITY.md`](../../SECURITY.md) | The threat model: what untrusted PostScript and the MCP server can do today, and the limits that do not exist yet. Update it with any change to file, process or MCP behaviour. |

## Library design records (`design/`)

Why each art library is built the way it is, with the evidence images and
prototypes behind the decisions. Each one is a record of a design, not a
usage guide; for how to use a library, see the [guides](../guides/README.md).

| Doc | Library |
|---|---|
| [`design/DRYMEDIA.md`](design/DRYMEDIA.md) | `lib/drykit.ps` and the chalk, crayon and charcoal libraries on it (references and prototypes in [`design/drymedia/`](design/drymedia/)). |
| [`design/PAINT_LOADING.md`](design/PAINT_LOADING.md) | Double-loaded brushes and highlight colours in `lib/paintkit.ps`. |
| [`design/CANVAS_SURFACE.md`](design/CANVAS_SURFACE.md) | The shared canvas surface under the paint and dry-media libraries. |
| [`design/WATERCOLOR.md`](design/WATERCOLOR.md) | The watercolor rendering spike (prototypes in [`design/watercolor_prototypes/`](design/watercolor_prototypes/)). |
| [`design/TYPEWRITER.md`](design/TYPEWRITER.md) | `lib/typewriter.ps` (references and tools in [`design/typewriter/`](design/typewriter/)). |
| [`design/QR_CODE.md`](design/QR_CODE.md) | Native QR library feature plan, current scope, independent verification and business-card integration. |
| [`../design/oop-postscript.md`](../design/oop-postscript.md) | Object-oriented PostScript in the style of NeWS: the research, the hindsight review and the design for `lib/oop.ps` (the phase 1 prototype is retired; the showcases are `gallery/still_water.ps` and the `examples/oop_*.ps` programs; readable version at `site/oop-postscript.html`). |
| [`../design/news-on-pscat.md`](../design/news-on-pscat.md) | NeWS on pscat: whether `lib/oop.ps` objects animate and run in psanim (they do), each NeWS idea mapped to what pscat and psanim have, the layered architecture for a display an agent sends programs to, and a roadmap of proposed issues (sketches in `examples/oop_psanim/`; readable version at `site/news-on-pscat.html`). |
| [`../design/timeline.md`](../design/timeline.md) | Live surfaces, phase 1.3: `lib/timeline.ps`, timers and tweens on a clock the host ticks. Each rule and its reason, catch-up after a long step, where a callback runs, contained errors, the pure form for psanim, limits, and what is deferred. |
| [`../design/live-canvas.md`](../design/live-canvas.md) | Live surfaces, phase 1.1: `lib/canvas.ps`, nested canvases that paint and hit-test themselves. What was reused, each rule and its reason, error recovery, the interface events (#1826) and timelines (#1827) build on, psanim, limits, and what is deferred. |
| [`../design/live-events.md`](../design/live-events.md) | Live surfaces, phase 1.2: `lib/events.ps`, events, interests and delivery for canvases. Each rule and its reason (path delivery with interests heard first, no fall-through to siblings), handler failure, the log and exact replay, what was and was not taken from NeWS, psanim, cost, and what is deferred. |

For the QR checkpoint's independent review, use the
[review handoff](design/QR_CODE_REVIEW.md), [API contracts](design/QR_CODE_API.md)
and [verification guide](design/QR_CODE_TESTING.md).

## Where new docs go

- A library **design doc**: `docs/dev/design/`, with its images beside it.
- A **user guide**: [`docs/guides/`](../guides/README.md). When a doc or skill
  helps someone choose pscat over another tool, link
  [When to use pscat](../guides/when-to-use-pscat.md) rather than restating it.
- A one-off writeup, such as the record of a decision: [`docs/archive/`](../archive/README.md).
- **Per-issue notes**: [`notes/`](../../notes/README.md), one file per issue.

History is in [`docs/archive/`](../archive/README.md): the original spec
(`INIT.md`), the staged roadmap, and the notes written before `notes/` existed
(`NOTES.md`, frozen).

## Previewing the website

The project site is at
**[pscatlabs.github.io/pscat](https://pscatlabs.github.io/pscat/)**:
architecture and extending guides, the full art/font/example gallery, a
dedicated [font gallery](https://pscatlabs.github.io/pscat/fonts.html)
(every Type 3 face and every catalog family, one card each), and a live
playground running the wasm interpreter, all in the browser, no install.

It is published from this repo by `.github/workflows/pages.yml` (GitHub Pages,
"GitHub Actions" source) when a release is tagged (`vX.Y.Z`; release
candidates do not deploy), so the site matches the released version while
`main` runs ahead (#1547). "Run workflow" deploys a chosen branch or tag by
hand, for a site-only fix between releases. The sources are in `site/`.
To preview locally:

```sh
./scripts/build_site.sh                  # assembles _site/
python3 -m http.server -d _site          # open http://localhost:8000
```

`build_site.sh` also renders the font gallery cards
(`scripts/build_font_gallery.sh`) and the example and gallery stills fresh
each time, so the site never drifts from what the interpreter actually does.

The gallery pages are generated: `gallery/manifest.json` lists every piece and
specimen, and `scripts/gallery.py` writes `gallery.html` and one page per piece
from it (there is no hand-written gallery page). Add a piece by adding a
manifest entry; see [`gallery/README.md`](../../gallery/README.md).
