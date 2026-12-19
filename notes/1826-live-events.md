## events: lib/events.ps, local events and interests for canvases (issue #1826, 2026-12-16)

Phase 1.2 of the live-surfaces line (`docs/design/news-on-pscat.md`, section
8; epic #1813). A library on `lib/canvas.ps`: an event is a dictionary, a
canvas says what it wants with an interest (a template), and one `Events`
object per `Surface` queues events, delivers them in the surface's input
phase (by hit test, by focus, or to everyone who wants a name), contains
handler errors, and keeps a log that replays exactly. Pure Level 2
PostScript; no engine change, and no change to `lib/canvas.ps`. The design
and every rule's reason are in `docs/design/live-events.md`, the user's page
is `docs/guides/events.md`. This fragment keeps what was decided on the way
and what was measured.

### Decisions

- **Six public names.** The class `Events`, and `ev-on`, `ev-want`,
  `ev-off`, `ev-first`, `ev-wants`, which take a canvas because a closed
  class cannot be given methods. Everything else is a message to an
  `Events`; the private half is global `ev--` procedures, so `/describe`
  lists only the interface. A test pins the names a load adds.
- **Interests are kept on the canvas** (prop `/ev-interests`), keyed, and
  replaced in place. A class subscribes in `/init` before any surface
  exists, and code that psanim runs twice subscribes once.
- **Path delivery, heard first or after, and no fall-through.** A pointer
  event goes to the picked canvas and its ancestors: `ev-first` interests on
  the way down (NeWS 2.0's pre-child list), the rest on the way up. A
  declined event is not offered to the sibling underneath; `/pickable false`
  is the way to let the pointer through. This differs from the loop sketched
  in `tests/data/canvas_checks.ps` section 8, and design section 3 rule 5
  gives the three reasons.
- **Focus and grab retarget the same walk.** No second delivery mechanism;
  a watcher on the surface still hears a dragged pointer. The first draft
  delivered a grabbed event to the grabber alone, which would have left the
  radio's watcher deaf during the drag.
- **The handler's stage is `/first` or `/after`**, not "down" and "up",
  which are a press and a release (the first draft's `/Phase /down` read as
  a press in every handler that looked at it).
- **A tick delivers what was queued before it began.** Handler posts wait a
  tick; `/deliver` in a handler is an error.
- **Loud by default.** A failed handler prints one line unless `/quiet`,
  is recorded in `/errors`, counts as false, and the delivery goes on;
  `/strict true` raises it again after the cleanup. The advisor's review of
  the plan asked for the default to be loud: a silent dead button is the
  worst outcome for an agent writing its first handler.
- **Replay drops other posts for the ticks a log covers.** The log holds
  the events handlers posted; replaying both the cause and the effect would
  double them. `/play` is the additive form. Design section 5 weighs the
  alternatives.
- **The whole of one event's delivery is contained**, not only the
  handlers: a `/shape` that fails in the pick is recorded against the canvas
  `cv-failed` names.
- **State in one dictionary.** Each `Events` keeps everything in `st`, and
  nothing of the library's is on the operand stack while a handler runs.
- **A third miter marker, 7919.25**, finds the handler's graphics-state
  level; the canvas library's two are 7919.0625 and 7919.125.

### What went wrong on the way

- **The load cost 1.66 million steps.** `lib/oop.ps` compiles a method by
  copying its body and every nested procedure, and the methods held
  `//ev--drain` and the like, each a nested procedure holding the rest of
  the delivery code. The methods now fetch five procedures from the
  dictionary `ev--do`; the load is 104,054 steps, and a ceiling with a
  negative control guards it. Worth knowing for any library on `lib/oop.ps`.
- **A handler that takes a value from below its own** left the count of
  what it had left, a negative number, on the stack. The answer check now
  drops by that count only when it is positive.
- **Corpus expectations that were wrong, not the library:** `/adopt` of a
  canvas already a kid is a reorder, not a detach (the focus is kept);
  `0 0 transform` depends on the device, so the "matrix is put back" check
  compares before and after; an immediate `/deliver` at a tick comes before
  that tick's queued events in the log.
- **psanim words.** `script` and `dial` are psanim words and `clear` and
  `log` are operators, so the messages are `/play`, `/delivered`, `/tally`
  and the example's globals start `Rd`.

### Tests

`tests/events.rs`, 14 tests, class `postscript`:

- `tests/data/events_checks.ps`, 135 checks in ten sections, printed
  identically by pscat, pscat with packed procedures, Ghostscript 10.07.1
  and Ghostscript packed: templates; a pointer event's two passes with local
  coordinates under turned and scaled parents, overlap, hidden and
  unpickable canvases; broadcasts; keys and the focus; the grab; the queue
  and the tick; subscribing, revoking, detaching and reordering during a
  delivery; handlers that fail in each way, and cleanup; the log, `/play`
  and `/replay`; `/handle`, a class that subscribes in `/init`, and one
  `Events` to a surface.
- A failed handler leaves no `gsave`, no dictionary and no group open, read
  from the engine's own counters, including a handler that fails inside a
  paint it started and one that fails during the surface's paint; the
  caller's matrix survives (a pixel is checked).
- A strict `Events` reports the handler's own error at the command line.
- A second load keeps the class and earlier objects; the load adds six
  names and `ev--` names only; no `cv--`, `cv.` or `oop--` name is used; the
  messages have their documented stack effects under `oop-checked`.
- With all of psanim's words reserved, the library, the corpus and the
  radio load, and the radio defines none of them.
- The radio plays its script the same way every time (states at six
  moments, the same pixels for the same tick, and ticking on from a painted
  frame), and replayed from its own log it has the same state, the same log
  and the same pixels at three moments, with a negative control (half the
  log is another radio).
- Step ceilings (below), with negative controls.
- From Codex's review: a replay also drops what an earlier `/play` holds
  for the ticks its log covers, and an `Events` closed by a handler offers
  the event in hand to nobody else. Both were real, and each has a check.

Two `%%SelfTest` blocks in the library cover the refusals. The guide's nine
blocks and the skill's recipe run under the strict lint and print their
`output` fences (`tests/skill_blocks.rs`).

### Measurements

Steps on pscat by `--max-steps` bisection, on the 50-canvas tree of
`tests/canvas.rs` (a surface, 7 panels, 6 slightly turned kids each) with
118 interests whose handlers do nothing:

| What | Steps | Ceiling in the test |
|---|---|---|
| a press, taken by the kid found last | 13,624 | 17,000 |
| the same, declined by the kid, its panel and the surface | 15,621 | 19,500 |
| a pointer event nobody has an interest in | 13,445 | 16,800 |
| a press that misses every kid | 8,602 | |
| `/pick` alone, last kid found | 9,995 | |
| a broadcast all 50 canvases hear | 41,772 | 51,500 |
| a broadcast nobody wants | 11,972 | 15,000 |
| a broadcast after a `/tofront` | 82,430 (the `/tofront` is 2,494) | |
| `/post`, then `/advance` | 14,473 | 18,000 |
| `/advance`, nothing waiting | 1,225 | 1,550 |
| `ev-on`, replacing an interest | 1,255 | |
| `/new Events` | 5,432 | |
| load `lib/events.ps` after oop and canvas | 104,054 | 135,000 |
| load it again | 255 | |

A press that is taken costs less than the pick alone plus the offers
because the pick is the same pick: delivery adds about 3,600 steps to it.
Depth, a chain of canvases each the kid of the last: a press is delivered
through 1,000 on pscat; Ghostscript 10.07.1 delivers at 406 and fails at
413, the same as `/pick` alone, and paints at 487, failing at 495; the
figures are the same with a `/draw` on every canvas. So the canvas
library's recorded depths ("picks through 400, paints 480", in its header,
guide, design page and note) were remeasured for this issue and stand.

No wall-clock figure is recorded for pscat itself; the step counts are the
guard. Ghostscript was not timed.

### psanim hand run

psanim 0.2.0 at a9e8c746 (pscat 0.8.0 engine), the build made for #1825;
`--read-root .` at this checkout because 0.8.0 has none of the three
libraries. Not in CI: pscat's CI does not build psanim. Timings are from one
laptop and are noisy.

| Command | Result |
|---|---|
| a probe clip, before the library was written | dictionaries with name and integer keys, `dict copy` into a larger dictionary, the miter marker under `stopped`, and `$error /newerror` behave as on pscat main |
| a probe clip with a `--signals` file | `/mousex now /click sinceevent sub signalat` in `step` gives the pointer's place at the click exactly (a click at 0.42 s seen in step 6 at 120, 60) |
| `psanim check --read-root . examples/events_radio.ps` | `ok: no problems found`; 960x600, 6 s at 30 fps, 180 frames, stateful; mean 3.0 ms a frame at preview size; one "abrupt change" note at frame 155, which is the press of the first key |
| `psanim sheet --read-root . examples/events_radio.ps` | 12 frames: off, the ignored key, power, the key, the drag, the slider with its focus ring, the first key, the title |
| `psanim frame --at 5.97 --signals clicks.csv` | a click at 5.66 s on the fourth key (782, 272), posted through `signalat` as a press and a release: the set is on 103.5 "Hearth FM" with that key lit, and the foot line reads `tick 176  /Up at 782, 272: for the key 4` |
| `psanim check` with the same `--signals` file | `ok: no problems found` |
| the guide's `step` recipe, as printed, in a two-second clip of one lamp, with a click at 1.0 s on the lamp | `psanim check`: ok; the frame at 0.5 s has the lamp dark, the frame at 1.9 s has it lit and one `/Up` counted |
| `psanim render --read-root . --signals clicks.csv examples/events_radio.ps` | a 180-frame GIF, 3.4 s on one thread |
| `psanim bench --read-root . examples/events_radio.ps` | load 68.5 ms; frame median 9.6 ms at 960x600 |

The signals file was `time,mousex,mousey,click!` with the pointer at
(782, 272) at 5.66 s and a 1 in `click!` there.

Gaps: psanim reports clicks, not presses and releases, so a live drag of the
knob cannot be done with its pointer yet (the scripted one runs); it has no
key signal that says which key; and it needs `--read-root` until its pin
moves to a pscat that carries the libraries.

### The specimen

(Since #1828 the clip is 7 s, 210 frames, at rest from tick 194, and
`/RdClean` leaves the foot line out; the figures above are as measured
then.)

`examples/events_radio.ps`: a table radio at dusk, 960 by 600, 14 canvases
on a surface (case, grille, faceplate, a lit tuning scale with a needle, a
display, four keys of a class `RdKey`, a round power button, a volume
slider, a knob, and a pointer that is `/pickable false`). A script of 23
events works it: a key pressed while the set is off (kept by the faceplate's
`ev-first` guard), the power button, a key (which posts `/Tune`), a drag of
the knob under a grab, a press on the slider (which takes the focus) and
three arrow keys, another key, and a `/Title` broadcast. A watcher on the
surface hears everything first and takes nothing, for the pointer and the
line at the foot. Rendered to `gallery/specimens/events_radio.png` (six
captioned moments, the default page) and
`gallery/specimens/events_radio_frame.png` (tick 152 alone, `/RadioAt 152
def`). `/RdReplay true def` runs it from its own log instead. Under psanim
it is a six-second clip whose pointer can press the keys. It has no entry
in `gallery/manifest.json`: the showcases and the gallery are #1828's.

### Deferred

Design section 9 has the table: hover (enter and leave), double and long
presses and gestures, key repeat and text input, focus order, a step limit
per handler (an engine question), timers (#1827), events between surfaces,
modal capture of keys, a wire form for the log, fall-through to a sibling.
None is a defect; each has a note on how it would be built on what is here.

For #1828 (the showcases), from the perceptual review (PASS, round 1): the POWER and VOLUME labels are low in contrast; the foot line does not show moves, so mid-drag it still names the press; the needle hides a station's marker when tuned to it. And from looking at the radio: the knob's index mark
and the scale's station marks are small at strip size; the foot line could
name the taker as well as the target; a clip with a live drag needs psanim
to report presses and releases.
