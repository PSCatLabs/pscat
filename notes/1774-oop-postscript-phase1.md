## Object-oriented PostScript, phase 1: research and design (issue #1774, 2026-12-12)

Phase 1 of the epic: no library yet. What landed:

- `docs/design/oop-postscript.md`: what the NeWS object system did (1986
  paper, 1.1, 2.0, TNT, HyperLook) with each claim marked verified,
  secondary or inferred; the mapping to pscat; the hindsight review; the
  design for `lib/oop.ps`; the use-case catalogue; phases 2 and 3 revised.
- `site/oop-postscript.html`: the same research as a page for readers,
  linked from the Guides page. It goes live with the next release, when
  the site deploys.
- `examples/oop/oop_proto.ps`: a 220-line prototype (`classbegin`,
  `classend`, `send`, `self`, `super`, `/new`), its checks in
  `proto_check.ps` (17 of 17 on pscat and Ghostscript), and three sketches
  on it: `scene_graph.ps`, `frame_widgets.ps`, `invoice.ps`. They are specimens in
  the gallery manifest (group `objects`), rendered at site build.
- `docs/dev/DISPATCH.md` now lists the `model: fable` label.

Design calls, with the reasons in the design doc's section 6:

- Keep the NeWS surface and the fields-as-bare-names feel; pure
  PostScript; no engine change for phases 2 and 3.
- A flattened method table per class (two dictionaries per send at any
  depth); the sender's dictionaries swapped out on a nested send; every
  send unwinds under `stopped`.
- Declared fields only, checked after each send; no promotion; classes
  closed at `classend`; method bodies bound; a field or method may not take
  an operator's name.
- Single inheritance plus traits, not the issue's multiple inheritance.
- Advice makes a decorated subclass; protocols and `/describe` for
  self-description.

Findings about pscat worth knowing elsewhere:

- No `dictstackoverflow`: `MaxDictStack` is declared (500) in
  `src/ops/params.rs` and never enforced. An endless `begin` loop runs
  until a step, time or memory limit.
- `readonly` on a dictionary and reading an `executeonly` array are not
  refused (already recorded in `docs/dev/HANDOFF.md`, "Access control").
  They are what sealed classes, frozen instances and capability facets
  would need.
- A full `send` in the prototype costs 205 interpreter steps against 4 for
  a plain call (table in the design doc, section 8).

- A field set between `save` and `restore` reverts, and pscat has no
  second VM to put an object in, so an object cannot keep state across a
  `restore`. The prototype's own record of the current receiver was rolled
  back the same way (a `save` in a method, restored after it, broke the
  next send); it now detects a stale record.

How the research was done: three sub-agents read the primary documents on
Bitsavers, the NeWS 1.1 source archive (reference only, nothing copied, its
licence is unclear) and the post-1986 literature; the owner's ChatGPT
conversation was read in a browser. What could not be found is listed in
the design doc, section 1.

Deferred: everything in phases 2 and 3; the three engine conformance gaps
(proposed as issues, not filed here); the prototype's open questions
(design doc, section 11). The prototype is to be deleted when `lib/oop.ps`
can run the three sketches.
