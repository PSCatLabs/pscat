# Live surfaces: canvases, and what events and timelines build on

Status: phase 1.1 (#1825) is built, `lib/canvas.ps`. Phase 1.2 (events,
#1826) is built on the interface in section 6, `lib/events.ps`
([`live-events.md`](live-events.md)); phase 1.3 (timelines, #1827) is
written against the same section. This page records what the canvas library is, why each rule is
the way it is, what it reuses, its limits, and what is deliberately left
out. The page for a user is [`docs/guides/canvas.md`](../guides/canvas.md).

The line of work comes from
[`news-on-pscat.md`](news-on-pscat.md) (section 8, phase 1) and the object
system in [`oop-postscript.md`](oop-postscript.md). The owner's direction
(2026-12-16) set the goal: reusable parts for picture frames, magic mirrors,
avatars, widgets and dashboards, in pure PostScript on `lib/oop.ps`, with no
engine change that is not justified by a general use and a measurement.

## Contents

1. [What a canvas is](#1-what-a-canvas-is)
2. [What was reused](#2-what-was-reused)
3. [The interface is small on purpose](#3-the-interface-is-small-on-purpose)
4. [The rules, and the reason for each](#4-the-rules-and-the-reason-for-each)
5. [Errors in the middle of a paint](#5-errors-in-the-middle-of-a-paint)
6. [The seam for events and timelines](#6-the-seam-for-events-and-timelines)
7. [psanim](#7-psanim)
8. [Limits and cost](#8-limits-and-cost)
9. [Deferred, and why](#9-deferred-and-why)
10. [Names](#10-names)

## 1. What a canvas is

A canvas is a `lib/oop.ps` object with a place in its parent (`x`, `y`,
`angle`, `sx`, `sy`, and an optional matrix `xform`), a shape (any path),
a drawing, and an ordered list of kids. It is not a window and not an image:
nothing is kept between paints. A paint walks the tree back to front; each
canvas sets its place, clips to its shape, draws, and paints its kids. A
pick walks the same tree front to back with the same places and shapes.

That is NeWS's canvas (a shaped, nested, transformed drawing area that takes
input by its shape) without NeWS's retained pixels, damage and processes.
The `Surface` is the root: a canvas with a tick.

## 2. What was reused

| From | What | How it is used |
|---|---|---|
| `examples/oop_psanim/desk.ps` | `Canvas`: a box, `/outline`, kids, `/adopt`, lift and drop, clip, `/hit` | The starting design. The library keeps its vocabulary (`/adopt`, `kids`, `/outline`) and adds transforms, shapes under transforms, pick with a path, reparenting, hooks, the tick and error recovery. |
| `gallery/still_water.ps` | A scene graph that hit-tests by `infill` on each node's own path | The hit test is the shape itself, not a box, and is done in the node's own space. |
| `examples/oop_frame_widgets.ps` | Widgets as classes fed data, a theme passed down | The specimen's `Card` and `Switch` classes follow it; layout and themes are left to a later ticket (section 9). |
| `oop-scratch` | A dictionary of its own for a library call's `def`s | `/draw`, `/shape` and `/handler` run as methods, so a `def` of an undeclared name in one is refused by `lib/oop.ps` in the usual way; a drawing that calls a library procedure wraps it in `oop-scratch` as any method does. |
| `oop-bound`, `oop-sender` | Procedures that send later | Phase procedures and handlers are ordinary procedures, so both work as they are. |
| `oop-reserve` | A host's words refused at `classend` | The tests load psanim's whole word list through it and then load the library and the examples: no field, method or selector collides. |
| `oop-doc`, `/describe` | Self-description | Every public message has a stack effect and a one-line summary; `/describe` on a canvas lists exactly the public interface. |

**`desk.ps` was not edited.** It is the exhibit of
[`news-on-pscat.md`](news-on-pscat.md), section 7 (one file, no library
beyond `lib/oop.ps`, the whole mechanism visible), and its test pins its
frames. The port is a second file, `examples/canvas_desk.ps`: the same desk
on the library, with the canvas tree, pick and the tick taken from it and
only the desk's own event queue left in the program. A test renders both and
compares the frames at six ticks: they are the same pixels, byte for byte.
Under psanim the port's frame time is the same as the original's (1.63 ms
against 1.68 ms median at 1110 by 358).

## 3. The interface is small on purpose

Loading the library defines three names: `Canvas`, `Surface` and
`cv-failed`. Everything else is a message, and a test holds the list of
names the load adds to `userdict` to exactly those (plus the private state
dictionary and the private procedures, all spelt `cv--`).

The private half is not in the class. Helpers such as the paint walk and the
unwind are global `cv--` procedures that the public methods run, some of
them as block sends. The reason is `/describe`: a class's methods are all
listed, and `lib/oop.ps` has no private methods, so 15 helper methods in the
class would have doubled what an agent reads to learn the interface.

A canvas needs no subclass. `/draw`, `/shape` and `/handler` are fields that
hold procedures, run as methods of the canvas, so the common case is one
`<< ... >> /new Canvas send`. A subclass overrides `/content`, `/outline`
and `/handle` instead, which is what those three fields are run by.

## 4. The rules, and the reason for each

1. **Placement order is fixed: translate, rotate, scale, then `xform`.**
   One order, stated, so a matrix can be computed without painting
   (`/placement`, `/rootmatrix`) and conversions never read the CTM.
2. **The shape does three jobs** (clips the drawing, clips the kids, is the
   hit area) and `/clips false` turns off the first two. A hand that
   overhangs its box and a group that only holds kids both need that, and
   two switches (clip self, clip kids) had no use in any sketch.
3. **Pick follows paint.** Kids before the parent, top kid first; outside a
   clipping canvas's shape none of its kids is reached; hidden means not
   hit. A test paints a 12-canvas scene with a colour per canvas and checks
   at over 6,000 points that the canvas whose colour is at the point is the
   canvas `/pick` gives.
4. **Pick does not read the CTM.** It works under a base matrix of its own,
   `[16 0 0 16 0 0]`, and carries one device point down the tree; each
   canvas tests `itransform infill` in its own space. Two reasons. First, a
   pick in psanim's `step` runs under whatever matrix the host left, and
   must give what a pick in `scene` gives. Second, pscat's `infill` answers
   for the device pixel that holds the point, so under an identity matrix
   the answer was a unit off at shape edges (27 of 9,439 samples); at 16
   device units to the unit it is good to a sixteenth of a unit, and
   Ghostscript, which tests the exact point, agrees on every check.
5. **`/pick` gives a path.** The hit is `<< /canvas /x /y /path >>`, the
   path being the canvases from the receiver to the one hit. Delivery to
   ancestors (bubbling) is a loop over it. `/pickall` gives every canvas at
   the point, top first, which is the order for an event that a canvas
   declines and the one beneath should get; a path cannot express that for
   siblings.
6. **`kids` is replaced, never written into.** An array read before a
   change is a snapshot, so a loop over the kids may reorder or remove
   them. NeWS programs copied the list for this; here it is the rule.
7. **One parent, and no cycles.** `/adopt` and `/insert` detach the kid from
   its old parent first, and refuse a canvas that is the receiver or above
   it, before changing anything.
8. **`visible false` hides the subtree from paint and pick but not from
   `/canvases`.** A walk for "everything that exists" (an announcement, a
   description) must see what is hidden.
9. **Opacity is a group, and only below 1.** `alpha < 1` wraps the canvas
   in pscat's `begingroup` so the subtree fades as one picture. At 1 no
   group is opened, so an opaque tree costs nothing for the feature and runs
   on Ghostscript, where the group does not exist (a faded canvas paints
   solid there). `alpha 0` paints nothing and is still hit: a hot zone.
10. **Ticks are whole numbers.** `/advance` adds 1 to a counter, before
    the phase procedures run, so a tick in which one fails is still
    counted; `/seconds` is that over `/rate`. No `dt` is summed, so pscat, Ghostscript and
    psanim are in the same state after the same number of ticks.
11. **Phases are ordered lists with keys.** `/on` takes a phase, a key and a
    procedure. A key registered again replaces its procedure in place, so a
    second load of a library that registers itself does not run it twice and
    does not change the order.
12. **A drawing's graphics state ends with the drawing.** The content runs
    in a level of its own, closed before the kids are painted, and a shape
    that moves the matrix has it put back. Otherwise a `/draw` that does
    `40 0 translate` would move the kids on the page while `/pick`,
    `/toroot` and `/rootmatrix`, which never run the drawing, leave them
    where the fields put them (Codex's second round). The kids inherit
    the clip of the shape and nothing else.
13. **`/detaching` is told before the cut.** A listener that must clean up
    (drop a focus, cancel a timer) needs the canvas while it still has a
    parent and a root.

## 5. Errors in the middle of a paint

A drawing can fail many canvases deep, with a `gsave` and a clip per level,
perhaps a group, and `gsave`s of its own. `lib/oop.ps` already restores the
dictionary stack on any exit from a send. The canvas library restores the
graphics side:

- Before the `gsave` that opens a level (the call's own, and each
  canvas's), the library sets a marker in the level it is leaving: a miter
  limit of 7919.0625. The new level gets the real limit back at once, so a
  drawing sees its caller's. The way back to a level is `grestore` until
  the marker shows, then the real limit again. This unwinds any number of
  `gsave`s a drawing left open, which a counted unwind cannot, and it is
  done when each canvas ends as well as on an error: a drawing that
  forgets a `grestore` and does not fail would otherwise leave its place
  and clip to the sibling painted next (the first Codex round found
  exactly that with one marker for the whole call). The open canvases and
  the limit each was opened under are a list in the library's state. The
  loop is capped at 2,000, because a
  `grestore` at a `save`'s level or at a group's own level restores the
  state without popping, and would otherwise spin.
- A faded canvas runs its body under `stopped` and always reaches its
  `endgroup`, after closing the canvases still open inside the group while
  their levels are still there. The unwind itself never calls `endgroup` blindly: it cannot
  know whose group is open.
- The canvases being painted are kept as a list, innermost last, so that
  a drawing which paints another tree (a mirror, a thumbnail) and then
  fails itself is the one named, not the last canvas of the tree it
  painted. `cv-failed` gives the innermost one at the failure. The error is passed on with `stop`, with `$error` untouched, so
  an uncaught error is reported as itself (a test checks the report names
  the original error and command).

The marker is a miter limit because it survives `gsave`, costs one operator,
and no drawing uses that value. A dash offset was tried first and rejected:
pscat drops the offset of an empty dash pattern.

Not undone: a `save` or `begingroup` the failing code opened itself, and the
operand stack, which is as `stopped` leaves it. A test runs a failing draw
two levels down inside two faded canvases and checks that the interpreter's
`gsave` depth and open group count are back where they began.

## 6. The seam for events and timelines

Classes are closed at `classend`, so the later libraries cannot add to
`Canvas`. They build on these, and nothing else:

| Need | What the canvas library gives |
|---|---|
| What is under a point | `/pick` (`px py -- hit\|null`), `/pickall` (`px py -- hits`); a hit is `<< /canvas /x /y /path >>` |
| Conversions | `/toparent`, `/fromparent`, `/toroot`, `/fromroot` on points; `/placement`, `/rootmatrix` as matrices, and `matrix invertmatrix` of either for the way back (a check holds it equal to `/fromroot`) |
| Walk order | `/canvases` (paint order, hidden included), `/lineage` (root down to the canvas), `/root`, the `kids` and `parent` fields |
| A handler on each canvas | `/handle` (`event -- bool`), which runs the `handler` field; a subclass overrides it |
| State on a canvas it does not own | `/setprop`, `/prop` (interests, a focus flag) |
| Removal and reparenting | `/tree` procedures on the surface: `( surface canvas what -- )` with `/adopted`, `/detaching`, `/reordered`; a `Canvas` subclass can override `/notify` instead |
| The tick | `/on` and `/off` with `/input`, `/time`, `/paint`; `/advance`, `/paint`, `/tick`; `/ticks`, `/seconds`, `rate` |

So an events library keeps its queue in an object of its own, registers
`/input /events` on the surface to deliver it, finds targets with `/pick`
and `/pickall`, offers each event with `/handle`, keeps interests with
`/setprop`, and listens on `/tree` to drop a focus that is being detached. A
timeline library needs only `lib/oop.ps`; where there is a surface, its
clock registers under `/time` and reads `/ticks`.

**The proof.** Section 8 of `tests/data/canvas_checks.ps` rebuilds
`desk.ps`'s delivery (a press to the top canvas that wants it, falling
through to the one beneath when declined, and a broadcast to every canvas
with an interest) using only the messages above, and
`examples/canvas_desk.ps` is the whole desk done that way. Neither reaches
into a `cv--` name.

`lib/events.ps` (#1826) was then built on this section without a change to
`lib/canvas.ps`. It delivers a pointer event along the pick's path and does
not fall through to the canvas beneath; the reasons are in
[`live-events.md`](live-events.md), section 3, rule 5.

What the seam does not give, on purpose: a way to add a method to every
canvas. An events library that wants `/press` on a canvas provides a
subclass or a procedure that takes the canvas.

## 7. psanim

psanim 0.2.0 (read at a9e8c746) builds on the pscat 0.8.0 engine. The
library uses nothing newer: it was probed there before it was written
(`begingroup` twenty deep inside a scene, the miter marker, `setmatrix` and
`itransform infill` in `step` and in `scene`).

- **Words.** No field, method, selector or global of the library is a
  psanim word. `tests/data/psanim_words.txt` holds psanim's words (414,
  taken from its `api.rs` plus `scene`, `step`, `overlay`, `setup`), and a
  test reserves them all with `oop-reserve` and then loads the library and
  both examples, and checks neither example defines one in `userdict`. The
  list is a copy and will age; refresh it when psanim's pin moves.
- **Loading twice.** Code before `animation` runs twice (psanim#79). The
  classes are built once, guarded by the library's private state dictionary,
  so a canvas made before the second load is still an instance of the same
  `Canvas`. A second load costs about 230 steps.
- **State** is in fields and props (dictionaries and arrays), which psanim
  keeps between `step`s; nothing is written into a string.
- **Groups and layers.** `begingroup` works inside a scene and is not
  counted against psanim's 16 nested layers. psanim's `blurlayer` and
  `glowlayer` cannot go inside a faded canvas.
- **Hand run.** `psanim check --read-root .` passes on both examples ("ok:
  no problems found"), `psanim sheet` and `psanim render` produce the clip,
  and a `--signals` click file drives the desk port as it drives `desk.ps`.
  The numbers are in [`notes/1825-live-canvas.md`](../../notes/1825-live-canvas.md).
  It is a hand run because pscat's CI does not build psanim.
- **The gap.** Until psanim moves its pin to a pscat with these libraries,
  it needs `--read-root` at a pscat checkout. Nothing else differs.

## 8. Limits and cost

| Limit | Where it comes from | Measured |
|---|---|---|
| Nesting depth, Ghostscript | each level is a send inside a send; its execution stack | picks through 400, paints 480, then `execstackoverflow` |
| Nesting depth, pscat | the same, a larger execution stack | 1,000 painted and picked; `execstackoverflow` before 3,000 |
| Dictionary stack | `lib/oop.ps` opens the receiver for the length of a send, so depth costs one entry a level | inside the depths above |
| `gsave` and clip nesting | one `gsave` and one `clip` a level | inside the depths above |
| psanim layers | 16 nested `layer`s | canvases use none; `begingroup` is not counted |
| The unwind | 2,000 `grestore`s at most for one canvas: a drawing that leaves more than that open is not fully unwound | far more than a drawing leaves |

Steps on pscat (`--max-steps` bisection, 50 canvases, 7 panels of 6 kids,
no drawing): paint 34,827; pick, the last kid found, 9,994; pick, a miss,
5,796; pickall 10,205; `/canvases` 19,153; `/advance` 317. Loading costs
about 303,000 steps after `lib/oop.ps`'s 192,500. A test holds each to a
ceiling a fifth to two fifths above the measurement. These are a guard against a
regression, not a target: a 20-canvas screen at 960 by 600 spends its time
in the rasteriser, not in the tree.

Performance was not tuned further, and no engine change is proposed. The
cost of a paint is one send, one clip and one guarded level a canvas and two guarded
levels, the canvas's and its drawing's (about 700 steps, of which the send
is about 300 and the levels about 200). If a later showcase measures the tree as the
bottleneck, the first step is in the library (skip a subtree whose bounds
miss the clip), and `send` in the engine stays where
[`news-on-pscat.md`](news-on-pscat.md) item 4.4 left it: only on a measured
need.

## 9. Deferred, and why

| Not built | Why | Where it would go |
|---|---|---|
| Events: queue, interests, focus, replay log | built since, as `lib/events.ps` | [`live-events.md`](live-events.md) |
| Timers, easing, sequences | phase 1.3 | #1827 |
| Widgets, layout, themes | need events first | roadmap 1.4 |
| A tree that describes itself as data | needs interests to be worth reading | roadmap 1.5; `/tree` prints a text outline today |
| Retained canvases (a cached picture per canvas), damage | measure first; psanim has `cachedlayer`, pscat has forms | roadmap 2.5 |
| Bounds, and culling by them | no user yet; a shape is any path, so bounds mean a `pathbbox` per canvas per paint | with 2.5 |
| Blend modes per canvas | `begingroup` can carry one; no sketch needed it | when a showcase asks |
| A `/hits?` cache or spatial index | 50 canvases pick in 8,000 steps | not planned |
| Private methods in `lib/oop.ps` | would let the helpers live in the class | an `oop-postscript` question, not this library's |
| Porting `desk.ps` in place | it is the design note's exhibit; the port is `examples/canvas_desk.ps` | done as a second file |

## 10. Names

The file is `lib/canvas.ps` and its private prefix is `cv-`. "Canvas" is
NeWS's word for exactly this thing and the word `desk.ps` already used; the
working name in the roadmap, `deskkit`, describes one use (a desk of
windows) of a library meant for frames, mirrors and dashboards as well. No
file under `lib/` and no procedure in the catalog used `canvas` or `cv-`
before. The suggested siblings are `lib/events.ps` (#1826) and
`lib/timeline.ps` (#1827), each with a short prefix of its own.

The name is provisional: the owner settles the family's name before the
0.9.0 tag. Renaming the file is a small change; the class names `Canvas` and
`Surface` are the ones programs will write, and are the ones to be sure of.
