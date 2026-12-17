## canvas: lib/canvas.ps, nested canvases that paint and hit-test themselves (issue #1825, 2026-12-16)

Phase 1.1 of the live-surfaces line (`docs/design/news-on-pscat.md`, section
8; epic #1813, dispatch plan of 2026-12-16). A library of `lib/oop.ps`
objects: `Canvas`, a shaped, placed, nested drawing area that paints its
subtree back to front and answers what is at a point by the same shapes, and
`Surface`, a root canvas whose tick runs input, time and paint in order. Pure
Level 2 PostScript; no engine change. The design and every rule's reason are
in `docs/design/live-canvas.md`, the user's page is `docs/guides/canvas.md`.
This fragment keeps what was decided on the way and what was measured.

### The name

`lib/canvas.ps`, private prefix `cv-`, classes `Canvas` and `Surface`.
"Canvas" is NeWS's word for this thing and the one `desk.ps` used. The
roadmap's working name `deskkit` names one use of it, and the issue's
provisional `canvaskit.ps` is the name of a well-known product (Skia's
CanvasKit, a browser graphics library), which a search for help would find
first; the newer libraries here (`oop.ps`, `functional.ps`, `aspect.ps`,
`qr.ps`) are plain words without `kit`. Checked before
choosing: no file under `lib/`, no catalog procedure and no psanim word is
`canvas`, `Canvas`, `Surface` or starts `cv-`. (`lib/surfacekit.ps` is the
paper-texture library; its words start `sf`. `/Surface` appears in drykit as
an option key, a literal name, which a class called `Surface` does not
touch.) Suggested siblings: `lib/events.ps` (#1826), `lib/timeline.ps`
(#1827). Provisional until the owner settles the family's name before 0.9.0.

### Decisions

- **Three public names.** `Canvas`, `Surface`, `cv-failed`. The helpers are
  global `cv--` procedures run from the methods (some as block sends) and are
  not methods, because `/describe` lists every method and the first draft
  showed 15 helpers there. A test pins the names a load adds to `userdict`.
- **`/draw`, `/shape`, `/handler` are fields holding procedures**, run as
  methods of the canvas. Most canvases then need no class. `/content`,
  `/outline` and `/handle` are the messages that run them, and what a
  subclass overrides.
- **Pick under its own matrix.** pscat's `infill` answers for the device
  pixel holding the point. Under an identity matrix `/pick` disagreed with
  the painted picture at 27 of 9,439 sampled points, all on shape edges.
  Working at `[16 0 0 16 0 0]` makes it good to 1/16 unit and independent of
  the caller's CTM, which a pick in psanim's `step` needs anyway. Ghostscript
  tests the exact point; all 127 corpus checks print the same on both.
- **The unwind is a marker, not a count, and every canvas has one.** A
  miter limit of 7919.0625 is set in a level just before the `gsave` that
  opens the next (the call's, and each canvas's); the way back is `grestore`
  until it shows. It unwinds `gsave`s a drawing left open, on an error and
  when a canvas simply ends. The first version had one marker for the whole
  call and a plain `grestore` per canvas; Codex's first round showed that a
  drawing `{ gsave }` that does not fail then hands its place and clip to
  the next sibling (two kids at x 50 and x 10: the second painted at 60).
  The per-canvas level costs about 110 steps a canvas (paint went from
  26,150 to 30,577 for 50) and was kept: a misplaced sibling is wrong
  output, and the cost is a fifth of a send-heavy walk that is not the
  bottleneck.
- **A drawing's graphics state ends with the drawing.** Codex's second
  round: a parent's `/draw { 40 0 translate }` moved its kids on the page
  (the kid at x 10 painted at 50) while `/pick` and `/toroot` kept it at
  10. The content now runs in a level of its own with a second sentinel
  (7919.125), closed before the kids are painted, and the matrix is put
  back after a shape builds its path, in the paint and in `/hits?`. Paint
  for 50 canvases went from 30,577 to 34,827 steps. The kids inherit the
  shape's clip and nothing else from their parent's drawing, which a
  program that relied on a colour or a matrix set by the parent's drawing
  would notice; no example did (the desk port is still pixel-identical). Capped at 2,000 because `grestore` at a `save` level or a
  group's own level restores without popping (true in main and in 0.8.0). A
  dash-offset marker was tried first; pscat drops the offset of an empty dash.
  The unwind never calls `endgroup`: a faded canvas closes its own group
  under `stopped`.
- **The canvases being painted are a list, innermost last** (`/ats`, `/an`
  in the state). A single "current canvas" slot named the wrong one when a
  drawing painted a second tree (a mirror, a thumbnail) and then failed
  itself: the slot still held the last canvas of the inner tree. Found in
  review, before the PR; a test paints and picks a second tree from a
  drawing, with the caller at `3 setmiterlimit`, and checks which canvas
  each failure names. It costs about 29 steps a canvas.
- **`/detaching` before the cut**, `/adopted` and `/reordered` after: a
  listener cleaning up needs the canvas's parent and root.
- **Phases are ordered arrays of key and procedure.** A key registered again
  keeps its turn, so a library that registers itself can be loaded twice.
- **Load guard on a private name.** The state dictionary is made once
  (`/cv--state where`), and the classes are built only when it holds none.
  `build.rs`'s catalog scanner accepts only `/name ONEOBJECT def` at depth 0,
  so the public names are published as `/Canvas Canvas def` after the guard.
- **`desk.ps` stays as it is**, the design note's one-file exhibit with its
  own pinned frames. `examples/canvas_desk.ps` is the desk on the library:
  the tree, pick and tick come from it, the event queue stays in the
  program (events are #1826's). The frames at ticks 0, 30, 70, 84, 97 and
  140 and the 1110 by 1074 strip are byte-identical PNGs, and a test holds
  that. Three renames were forced by `lib/oop.ps`'s operator check and
  psanim's words: `/round` to `/turnall`, `/status` to `/bar`, `/step` to
  `/move`.

### What the tests hold (`tests/canvas.rs`, `tests/data/canvas_checks.ps`)

- 127 checks in eight sections (tree, conversions, pick, paint order,
  errors, subclasses and handlers, surface phases and notifications, and
  the seam: desk-style delivery built only on the public messages). Run on
  pscat, on pscat with `true setpacking`, and on Ghostscript when it is
  installed, where the output must be the same text.
- What is painted at a point is what is hit there: 12 canvases (turned,
  scaled, skewed by `xform`, a clipping disc with a kid, an unclipped one
  with a kid outside it, a hidden one, an unpickable one with a pickable
  kid), one flat colour each, over 6,000 points
  whose 3 by 3 neighbourhood is one colour, with five negative controls.
- A faded canvas fades as one picture; a failed paint leaves no `gsave` and
  no group open; an uncaught error is reported as itself.
- A second load keeps the classes and earlier canvases; the load adds only
  its own names; with all of psanim's words reserved, the library and both
  examples still load, and neither example defines a psanim word.
- The specimen plays its script the same way every time: the states after
  each press and the doorbell, the same pixels for the same tick, and the
  same pixels whether ticked on from a painted frame or run fresh.
- Step ceilings (below). `docs/guides/canvas.md` and the skill's recipe run
  under the strict lint and print their `output` fences
  (`tests/skill_blocks.rs`). Three `%%SelfTest` blocks in the library cover
  the refusals and the conversions.

### Measurements

Steps on pscat by `--max-steps` bisection; 50 canvases (a surface, 7 panels,
6 kids each), no drawing:

| What | Steps | Ceiling in the test |
|---|---|---|
| `/paint` | 34,827 | 42,000 |
| `/pick`, first kid found | 2,355 | |
| `/pick`, last kid found | 9,994 | 12,500 |
| `/pick`, a miss | 5,796 | 7,200 |
| `/pickall` | 10,205 | 12,700 |
| `/canvases` | 19,153 | |
| `/advance`, nothing registered | 317 | 450 |
| `/new Canvas` | about 800 | |
| load `lib/oop.ps` | 192,531 | |
| load `lib/canvas.ps` after it | about 302,800 | |
| load it again | 234 | |

Depth, a chain of canvases each the kid of the last: Ghostscript 10.07.1
picks at 400 and fails at 420, paints at 480 and fails at 500
(`execstackoverflow`). pscat paints and picks at 1,000 and fails at 3,000.
Building a chain that deep is slow because every `/adopt` checks for a
cycle by walking up: quadratic in depth, and of no account at real depths.

No wall-clock figure is recorded for pscat itself; the step counts are the
guard. Ghostscript was not timed.

### psanim hand run

psanim 0.2.0 at a9e8c746 (pscat 0.8.0 engine), built from a copy of the
read-only clone; `--read-root .` at this checkout because 0.8.0 has neither
`lib/oop.ps` nor `lib/canvas.ps`. Not in CI: pscat's CI does not build
psanim. Timings are from one laptop and are noisy.

| Command | Result |
|---|---|
| `psanim check --read-root . examples/canvas_desk.ps` | `ok: no problems found`; mean 1.9 ms a frame at preview size; two "abrupt change" notes at frames 20 and 70, which are the two presses |
| `psanim frame` at 0.5, 2.8 and 4.5 s, and at 4.6 s with a `--signals` click file | the same pictures as `examples/oop_psanim/desk.ps` gives |
| `psanim bench`, the port against `desk.ps` | load 18.8 ms against 12.8 ms; frame median 1.63 ms against 1.68 ms |
| `psanim check --read-root . examples/canvas_frame.ps` | `ok: no problems found`; 960x600, 6 s at 30 fps, 180 frames, stateful; mean 4.1 ms a frame at preview size |
| `psanim sheet --read-root . examples/canvas_frame.ps` | 12 frames, the script's three presses and the doorbell visible in order |
| `psanim render --read-root . examples/canvas_frame.ps` | a 180-frame GIF, 5.8 s on one thread |
| `psanim bench --read-root . examples/canvas_frame.ps` | load 18.8 ms; frame median 17.1 ms at 960x600 |

Before the library was written, a probe clip checked on that engine the
three things it leans on: the miter marker across `gsave`, `begingroup`
twenty deep inside a `scene` (not counted against the 16-layer limit), and
`setmatrix` with `itransform infill` in `step` and in `scene`.

A second probe clip ran `where`, inside a `scene` and before the library was
loaded, on every field and message of `Canvas` and `Surface`, the library's
globals and the examples' fields: no name was already defined by psanim. This
checks the live vocabulary, not the copied list.

`psanim check` caught one real fault in the specimen: a 6-unit label on the
record ("type too small to read"), which was removed. The first draft also
used psanim's words as globals and fields (`frame`, `ink`, `inset`, `turns`);
the reserved-word test found the fields, and the globals were renamed with an
`Fr` prefix.

Gaps: psanim needs `--read-root` until its pin moves to a pscat that carries
the libraries; `tests/data/psanim_words.txt` is a copy of psanim's word list
and must be refreshed when the pin moves.

### The specimen

`examples/canvas_frame.ps`, 960 by 600, rendered to
`gallery/specimens/canvas_frame.png` (the start) and
`gallery/specimens/canvas_frame_later.png` (tick 128: lamp lit, the weather
card forward, the doorbell notice up). 21 canvases: a disc clock whose dial
has a half-disc window clipping a wheel that the hour turns, three hands
that are turned canvases, a date box, three tilted overlapping cards (one
holding a spinning record), three switches, and a glow, a notice and a
pointer that are in the tree but hidden. A script of three presses and a
doorbell is delivered in the surface's input phase; clockwork and easing run
in its time phase. On pscat it paints one moment (`/FrameAt n def` before
running it picks another); under psanim it is a six-second clip. It has no
entry in `gallery/manifest.json`: the showcases and the gallery are #1828's.

### Deferred

Events, timers, widgets and layout, a tree described as data, retained
canvases and damage, bounds and culling, blend modes: the table in
`docs/design/live-canvas.md`, section 9, says why and where each would go.
`docs/design/oop-postscript.md`, section 11, listed eight open questions
that phase 2 had already answered; it now gives each answer in place.
