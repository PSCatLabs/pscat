# Live surfaces: events, interests and delivery

Status: phase 1.2 (#1826) is built, `lib/events.ps`, on the canvas library
of phase 1.1 ([`live-canvas.md`](live-canvas.md)). This page records what the
events library is, why each rule is the way it is, what it took from NeWS
and what it did not, its limits, and what is deliberately left out. The page
for a user is [`docs/guides/events.md`](../guides/events.md).

The owner's direction (2026-12-16) set the goal: local input that picture
frames, mirrors, avatars, dashboards and a model's own drawings can reuse,
in pure PostScript, with no network protocol, no window manager, no
distributed scheduling, no host session and no engine change.

## Contents

1. [What the library is](#1-what-the-library-is)
2. [What was reused](#2-what-was-reused)
3. [The rules, and the reason for each](#3-the-rules-and-the-reason-for-each)
4. [A handler that fails](#4-a-handler-that-fails)
5. [The log and the replay](#5-the-log-and-the-replay)
6. [The seam: what it uses, and what builds on it](#6-the-seam-what-it-uses-and-what-builds-on-it)
7. [psanim](#7-psanim)
8. [Limits and cost](#8-limits-and-cost)
9. [Deferred](#9-deferred)
10. [Names](#10-names)

## 1. What the library is

Three things, each as small as it could be made.

- **An event** is a dictionary with a `/Name`. Four keys are read: `/Name`,
  `/X` and `/Y` (a point, both or neither), and `/Key`. Everything else is
  the sender's.
- **An interest** is `( canvas key template )`, with an optional procedure.
  The template is a dictionary the event must match; null matches anything.
  Interests are made and revoked explicitly (`ev-on`, `ev-want`, `ev-off`)
  and are kept on the canvas.
- **An `Events`** is an object that belongs to one `Surface`. It holds the
  queue, the focus, the grab, the log and the record of errors, and it
  delivers: in the surface's `/input` phase, or at once when asked.

There is no event class, no interest class and no process. An event's kind
is decided by its shape (a point: pointer; a `/Key` and no point: key;
neither: broadcast), not by a list of known names, so a program's own events
are first-class from the start.

## 2. What was reused

| From | What |
|---|---|
| `lib/canvas.ps` | `/pick` for the target and its path with the local point; `/lineage` for the line to a focused or grabbing canvas; `/toparent` and `/fromroot` for the point in each canvas's space; `/canvases` for broadcast order; `/handle` and the `handler` field; `/prop` and `/setprop` for the interests; the surface's `/input` and `/tree` phases; `/ticks`; `cv-failed` |
| `lib/oop.ps` | a handler runs as a block sent to its canvas, so the fields are bare names and the dictionary stack is cleaned on any exit; `oop-doc` for `/describe` |
| `lib/canvas.ps`'s recovery | the miter-limit sentinel that finds a graphics-state level again after an error, with a third value (7919.25) so that a handler's level is not taken for a canvas's |
| `examples/desk.ps`, `examples/canvas_desk.ps` | the vocabulary (`/Name`, `/X`, `/Y`, `/Data`; `/wants`) and the shape of a tick; the queue those files wrote by hand is what `Events` is |
| NeWS | events as dictionaries, interests as template events, the pre-child and post-child interest lists of NeWS 2.0, events sent between programs with no mark of where they came from ([`news-on-pscat.md`](news-on-pscat.md), section 2, item 4) |

What was not taken from NeWS: lightweight processes and `awaitevent` (the
interpreter has one thread of control, so a handler is a procedure that
returns); time-stamped events delivered by a scheduler (`/Tick` is a whole
number and the tick is the scheduler; timers are #1827); interests on a
canvas of another process, redistribution and exclusivity flags; damage
events (every paint is whole).

## 3. The rules, and the reason for each

1. **Interests live on the canvas** (the prop `/ev-interests`), not in the
   `Events`. A class can subscribe in `/init`, before any surface exists; a
   canvas keeps its interests when it is moved; and a canvas that is dropped
   takes them with it, so there is no table of subscriptions to leak. The
   cost is that a broadcast has to find who has interests: the `Events`
   keeps that list and rebuilds it when the tree or any interest changes (a
   version number in the library's record, and the surface's `/tree` phase).
2. **An interest has a key**, like a phase procedure on a `Surface`. A key
   given again replaces the interest in its place in the order, so code that
   runs twice (psanim runs everything before `animation` twice) subscribes
   once, and a revocation names what it revokes without holding on to it.
3. **A template matches by equality, with null as the wildcard**, and an
   array as "any of these". A null also matches a key the event does not
   have: "anything" includes nothing, and it makes `/Button null` a way to
   document a key without requiring it. An array is tested for membership
   and never compared as a value, because `eq` on arrays is identity in
   PostScript and would match nothing useful.
4. **A pointer event goes along one path: the canvas `/pick` finds and the
   canvases above it.** Down through the `ev-first` interests, then back up
   through the rest, until a handler answers true. These are NeWS 2.0's
   pre-child and post-child lists. One mechanism gives bubbling (the
   default), a parent that intercepts (a disabled panel, a window that comes
   forward on any press inside it) and a watcher that takes nothing.
5. **Nothing falls through to a sibling underneath.** This departs from the
   delivery that `live-canvas.md` section 6 and `tests/data/canvas_checks.ps`
   section 8 sketched from `desk.ps` (a declined press goes on to the canvas
   beneath, by `/pickall`). Three reasons. A user who presses a card does not
   mean the card under it, and a card that merely has no interest in a press
   should still stop it; with fall-through, every opaque canvas needs a
   handler that says "mine" to stop presses leaking through. The path is a
   property of the tree, so who can hear an event is known without running
   any handler, which is what makes a description of the screen for an agent
   possible later. And the case fall-through was for, a decoration on top
   that should not stop a press, already has an exact answer in the canvas
   library: `/pickable false`. `/pickall` stays, for a program that wants
   the other rule and writes the loop.
6. **Local coordinates in the handler's copy.** `/X` `/Y` are converted for
   each canvas on the path (from the pick's local point, a parent at a time
   with `/toparent`, and only as far up as some interest matches), and the
   posted point is kept as `/RootX` `/RootY`. A handler should not have to
   know where its canvas was put. The event as posted is never changed: the
   handler gets a copy, and the log keeps the original.
7. **The focus and the grab are retargeting, not a second mechanism.** A
   key event goes along the line to the focused canvas, a pointer event
   during a grab along the line to the grabbing canvas, in the same two
   passes. So a watcher on the surface hears a dragged pointer, and a dialog
   can take a key before the field in it. With no focus a key event is a
   broadcast, so a program with no notion of focus still gets its keys.
   A handler takes the focus or the grab itself (`/Events` is in its copy):
   the library does not guess that a press means focus.
8. **A broadcast reaches every match, in paint order, hidden included, and
   true does not stop it.** It is a message, not a thing one canvas consumes,
   and a hidden canvas (a notice waiting for a doorbell) must hear it. The
   answer is still recorded: the log's taker is the first canvas that
   answered true.
9. **One tick delivers what was queued before it began.** A handler's own
   posts wait for the next tick, and `/deliver` or a tick from inside a
   handler is an error. So the input to a tick is a fixed list, a handler
   that posts to itself cannot spin, and delivery is never re-entered.
10. **The interests offered are those in force when an event's delivery
    begins, less any revoked since.** The lists are snapshots (an array is
    replaced, never written into, as the canvas library's `kids`), so a
    handler may subscribe, revoke or re-key freely. A new interest first
    hears the next event; a revoked one hears nothing more, at once.
11. **A canvas that leaves the tree during a delivery is not offered that
    event again**, and a focus or grab on it, or on anything under it, is
    dropped (the surface's `/tree` phase says `/detaching` before the cut).
    A reorder (`/tofront`) is not a removal and changes nothing in flight.
12. **`/Tick` is the tick an event is input to.** For a queued event, the
    tick that delivers it. For `/deliver` and `/drain` it is the current tick
    if the surface is inside a tick whose input has not been delivered, and
    otherwise the next. Ticks count from 1, as the surface counts them.
13. **One `Events` to a surface**, found again as the surface's prop
    `/ev-events`. A second closes the first, so two queues never deliver to
    one tree in an undefined order.
14. **Everything an `Events` keeps is in one dictionary** (`st`), and while
    a handler runs nothing of the library's is on the operand stack. A
    handler that pops a value too many cannot take a piece of the delivery.

## 4. A handler that fails

The handler runs under `stopped`, in a graphics-state level of its own.
Afterwards, whether it failed or not:

- the dictionary stack is cut back to its depth before the call;
- the graphics state is restored to the handler's level, found by the
  sentinel miter limit however many `gsave`s were left open, then that level
  is closed;
- on a failure, or an answer that is not exactly one boolean, the operand
  stack is cut back to its depth before the call.

The failure is put on record (`/errors`: canvas, interest key, event, tick,
error name, offending command), one line is printed unless `/quiet`, the
answer is taken as false, and the delivery goes on. The default is loud on
purpose: an agent that writes a handler with a typo should see it in the
output of the first run, not find a dead button. `/strict true` raises the
handler's error again after the cleanup, and puts the undelivered events
back at the front of the queue.

An error outside any handler, during the pick or a conversion (a `/shape`
that fails, a placement that cannot be inverted), is contained the same way
and recorded against the canvas `cv-failed` names.

Not undone, and stated in the library's header: operands the handler took
from below its event, a `save` it left open, a `begingroup`, a
`grestoreall`. PostScript has no way to put those back from outside.

The library does not limit how long a handler runs. That is the host's step
or time limit; a per-handler budget would need an engine word and is in
section 9.

## 5. The log and the replay

`/delivered` is `[ tick event taker ]` for every event delivered, in order,
with the event as it was posted. `/replay` takes that array (or one written
by hand in the same form) on a tree built the same way.

The difficulty is the events handlers post. A press on a key posts `/Tune`;
the log holds both; on the replay the press runs the key's handler again,
which posts `/Tune` again. Three designs were weighed:

- log only what came from outside, and let handlers regenerate the rest.
  Then the log has to know the origin of each post, and `/deliver` from a
  host is indistinguishable from one a handler's helper made;
- mark each event with its origin. That is a key the library adds to the
  user's event, which rule 6 rules out;
- **log everything and, for the ticks a log covers, deliver the log and
  drop every other post.** This is what was built. It needs no knowledge of
  origins, and it replays exactly even when a handler's posts depend on
  something that has changed.

`/tally`'s `/Dropped` counts what was dropped, so a replay that diverged can
be seen: if the same handlers ran, the dropped count is the number of
handler-posted events in the log.

`/play` is the other thing: additive scripted input, for demos, tests and an
agent pressing its own buttons. It drops nothing.

What a replay assumes is in the guide: the same starting state, the same
number of ticks, handlers that are functions of the event and the state, and
focus or grab changes made outside handlers repeated by the caller (they are
not events). Pointer events are replayed by point, not by taker, so the pick
is made again: the taker in the log is a record to compare against, not an
instruction.

## 6. The seam: what it uses, and what builds on it

`lib/events.ps` uses only the messages in `live-canvas.md` section 6. A test
(`tests/events.rs`) fails if a `cv--` name, a `cv.` name or an `oop--` name
appears in its code, and no line of `lib/canvas.ps` changed for it. The seam
held with one thing learned: a library on `lib/oop.ps` should not write
`//name` for a large private procedure inside a method. `classend` compiles
a method by copying its body and every procedure nested in it, and a `//`
reference is a nested procedure, so each method carried a full copy of the
delivery code and the load took 1.66 million steps. The methods now reach
the private half through one dictionary, and the load takes 104,000.

What later work builds on:

| Need | What the events library gives |
|---|---|
| A timer (#1827) | post an event with no point at the tick wanted; a canvas hears it by name. No special timer event, as in NeWS |
| A widget set (roadmap 1.4) | a class subscribes in `/init` with `ev-want` and overrides `/handle`; grab for a drag, focus for keys |
| A host that feeds input (psanim today; a session later) | `/post` with a dictionary; the host needs to hand over nothing but data |
| An agent testing its own drawing | `/play` a script, tick, read `/delivered`, `/errors` and `/tally`; all data |
| A description of who hears what (roadmap 1.5) | `ev-wants` on each of `/canvases`: the key, the template and whether it is heard first |
| A session that is recorded and played back | `/delivered` and `/replay` |

Events arrive from one place, `/post` (or `/deliver`), and carry no mark of
their source. That is the NeWS property quoted in `news-on-pscat.md`: a
handler cannot tell an event a host posted from one another canvas posted,
which is what lets a script, a test and a person drive the same program.

## 7. psanim

The library was checked on psanim 0.2.0 (a build at a9e8c746, which runs
the pscat 0.8.0 engine) with `--read-root` at this repository:

- no field or message of `Events` is a psanim word, and
  `tests/events.rs` closes the class with all of them reserved;
- a second load keeps the class and the record (`ev--state`), and an
  interest made again under its key is replaced, so the double run of the
  code before `animation` leaves one of everything;
- state is dictionaries, arrays, numbers and names. The log grows by
  replacing its array, never by writing into a shared string;
- psanim's pointer becomes events with
  `/mousex now /click sinceevent sub signalat` in `step`, which gives the
  pointer's place at the moment of the click however long ago the step
  boundary was (the guide has the recipe, and `examples/events_radio.ps`
  uses it).

psanim hears clicks, not presses and releases, and has no key signal that
carries which key; both are for psanim to add, not for this library to
work around.

## 8. Limits and cost

Steps on pscat by `--max-steps` bisection, on the 50-canvas tree of
`tests/canvas.rs` (a surface, 7 panels, 6 slightly turned kids each), with
118 interests, none of whose handlers does anything:

| What | Steps | Ceiling in the test |
|---|---|---|
| a press, taken by the kid found last | 13,600 | 17,000 |
| the same, declined by the kid, its panel and the surface | 15,600 | 19,500 |
| a pointer event nobody has an interest in | 13,450 | 16,800 |
| a press that misses every kid | 8,600 | |
| (`/pick` alone at that point) | 10,000 | |
| a broadcast all 50 canvases hear | 41,800 | 51,500 |
| a broadcast nobody wants | 12,000 | 15,000 |
| the first broadcast after a tree change | about 38,000 more | |
| post, then a tick that delivers it | 14,500 | 18,000 |
| a tick with nothing waiting | 1,230 | 1,550 |
| `ev-on` | 1,260 | |
| `/new Events` | 5,400 | |
| load `lib/events.ps` after the other two | 104,300 | 135,000 |
| load it again | 254 | |

An offer (copy the event, convert the point, set up and take down the
handler's level, the send) is about 600 steps. A pointer event is dominated
by the pick, and what delivery adds is small because only the canvases on
the path are read. A broadcast reads every interest of every canvas that
has any, about 100 steps a template.

Other limits: 256 events may wait (`/limit`); 2,000 log entries are kept
(`/keep`) and 100 error records; delivery nests as deep as the tree, and the
depth the canvas library can pick is the one that binds (`live-canvas.md`,
section 8): measured for this library on a chain of canvases each the kid
of the last, a press is delivered through 1,000 on pscat, and through 406
on Ghostscript 10.07.1, which fails at 413 exactly where `/pick` alone
does.

## 9. Deferred

| Not built | Why | How it would go |
|---|---|---|
| Enter and leave (hover) | needs a pick on every move and a remembered "last under"; no demo needed it | a `/first` interest on the surface for `/Move` that compares `/Target` with the last and posts `/Enter` and `/Leave` |
| Double press, long press, gestures | they are timing over several events | a recogniser canvas with a `/first` interest, on timelines (#1827) |
| Key repeat, text input, an input method | a host matter; psanim has no key signal with contents | events named `/Key` already carry any `/Key` value |
| Focus order (tab to the next) | needs a notion of which canvases take focus | a prop, and a walk of `/canvases` |
| A step or time limit per handler | needs an engine word to bound a procedure; the host's limit covers the whole run | an engine question, to be justified by a use |
| Timers | phase 1.3 | #1827 posts an event at a tick |
| Events between surfaces or machines | out of scope by direction | a host posts on each surface |
| Capture of all events by a modal canvas | the grab and a `/first` interest cover the demos | a grab that also takes key events |
| A wire form for the log | the log is PostScript data; nothing reads it from outside yet | print it with `==` |
| Fall-through to a sibling | rule 5 | `/pickall` and a loop, in the program |

## 10. Names

The file is `lib/events.ps` and its prefix is `ev-`, the sibling the canvas
design named. Five procedures (`ev-on`, `ev-want`, `ev-off`, `ev-first`,
`ev-wants`) take a canvas, because a closed class cannot be given methods;
everything else is a message to `Events`. Event keys are capitalised
(`/Name`, `/X`, `/Stage`), as in `desk.ps`, so they do not read as fields.
`/Stage` is `/first` or `/after` and not "down" and "up", which are already
the names of a press and a release. The log message is `/delivered` and the
counts are `/tally`, because `log` and `count` are operators and a method
may not take an operator's name.
