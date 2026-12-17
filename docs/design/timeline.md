# Timelines: a clock the host ticks, and what is due on it

Status: phase 1.3 of the live-surfaces line (#1827) is built,
`lib/timeline.ps`. This page records what the library is, why each rule is
the way it is, what it reuses, its limits, and what is deliberately left
out. The page for a user is [`docs/guides/timeline.md`](../guides/timeline.md).

The line of work comes from [`news-on-pscat.md`](news-on-pscat.md) (section
8, phase 1), the object system in [`oop-postscript.md`](oop-postscript.md)
and the canvas library in [`live-canvas.md`](live-canvas.md), whose section 6
is the seam this library uses. The owner's direction (2026-12-16) set the
bounds: an explicit time API that the host drives, deterministic with whole
ticks, bounded when the host falls behind, with stable ordering and
contained callback errors; no threads, no wall clock, no process scheduler.

## Contents

1. [What a timeline is](#1-what-a-timeline-is)
2. [What was reused](#2-what-was-reused)
3. [The rules, and the reason for each](#3-the-rules-and-the-reason-for-each)
4. [A long step](#4-a-long-step)
5. [Where a callback runs](#5-where-a-callback-runs)
6. [Errors in a callback](#6-errors-in-a-callback)
7. [The pure form](#7-the-pure-form)
8. [psanim](#8-psanim)
9. [Limits and cost](#9-limits-and-cost)
10. [Deferred, and why](#10-deferred-and-why)
11. [Names](#11-names)

## 1. What a timeline is

A `Timeline` is one `lib/oop.ps` object: a count of ticks and a list of
entries, each due at a tick. An entry is a **call** (a procedure, once or
every so many ticks) or a **tween** (a target, a field, a start and an end
value, a length and an easing). `/play` turns a description (a tween, a
call, a pause, a sequence, a group, nested as you like) into entries with
absolute ticks at the moment it is called. `/advance` moves the clock one
tick and does what is due.

It needs `lib/oop.ps` and nothing else. A tween's target is any dictionary,
which every `lib/oop.ps` object is, so the library moves a canvas's `x` and
a plain record's `/level` by the same code and never loads `lib/canvas.ps`.

## 2. What was reused

| From | What |
|---|---|
| psanim `crates/psanim/src/ease.rs` (at a9e8c746) | the thirty-five easing names and their arithmetic, ported line for line; the constants (`1.70158`, `2.5949095`, `7.5625`, `2.75`, the spring's 6.5 and 11) are psanim's |
| psanim's vocabulary | the ideas of a tween record, a sequence and a parallel group; none of its words (section 8) |
| `lib/oop.ps` | the class, `send`, and the block send that runs a callback as a method of its owner |
| `lib/canvas.ps` | `Surface`'s `/on` and `/off` with the `/time` phase, used only by `/attach` and `/release`, by message, so the canvas library need not be loaded |
| `lib/canvas.ps`'s containment | the shape of running user code under `stopped` and cutting the stacks back |

Nothing in the engine changed, and no change is proposed.

## 3. The rules, and the reason for each

**Time is a whole number of ticks.** A real-valued clock adds rounding to
every step, and two hosts that step it differently drift apart. Ticks are
counted, so two hosts that tick the same number of times are in the same
state. `/rate` only converts; `/ticksof` rounds seconds to the nearest tick
once, at the edge.

**The host moves the clock; nothing else does.** `/advance`, `/advanceby`,
`/advanceto`. `/advanceto` exists because a host that knows its own time
should turn that into a tick each frame, not add up rounded steps, and
because a clock that can be asked to go back would have to undo callbacks:
it does nothing when the tick is not ahead.

**A play is laid out when it is played.** A sequence becomes entries with
absolute ticks at `/play`, not a little program that is stepped. So the end
of a play is known at once (`/endtick`), a play is refused whole when any
part of it is wrong, the pure form (section 7) is the same data read another
way, and there is no interpreter of sequences to keep in step with the
clock. The price: a step's length cannot depend on what happens while it
plays. A program that needs that plays the next part from a `/done`.

**A tween of n ticks played at T lands at T+n exactly.** The last tick sets
the field to `/to` itself, not to `from + (to - from) * 1`, so a tween ends
on the value asked for whatever the arithmetic did on the way, and a chain
of tweens does not walk off.

**`/from` is read on the tween's first tick unless given.** Read at `/play`,
the second tween of a sequence would start from where the field was before
the first one moved it.

**Order on a tick: by due tick, then by the order set.** Each entry has a
tick it is due at and a serial number. One tick runs everything due, sorted
by those two. A tween is due from its first tick, and a repeating timer
keeps the serial it was first given, so its place among its neighbours never
changes. The order is therefore a property of the program's text, not of a
dictionary's iteration (which differs between pscat and Ghostscript).

**Nothing runs on the tick it is set.** A tick works from the list as it
stood when the tick began; an entry added during the tick is first looked at
on the next. Without this a callback that sets a timer for "0 ticks on"
loops inside one tick, and the order within a tick would depend on when
during it something was added.

**Cancelling takes effect at the next entry.** `/cancel` marks entries
dead; the running tick checks the mark before each one. So a callback that
cancels what is due later in the same tick stops it, and cancelling the
entry that is running lets it finish this call and no more. A cancelled
tween leaves its field where it is and runs no `/done`: a caller who cancels
does not want the old motion's completion logic.

**An unknown key is an error.** A step's dictionary is checked against the
keys its kind takes. A misspelt `/duration` would otherwise be a tween with
no length that jumps to its end.

**Two tweens of one field both write.** The library does not look for
competing tweens and drop the older one. Finding them costs a search at
every `/play`, and "the same field" has no good definition for a `/via`.
The rule is stated, and cancelling by owner makes the common case one line.

**Owners and groups, not handles alone.** An id names one play. Most
cancelling is "everything moving this thing" or "everything of this kind",
so each entry carries an owner (a dictionary, compared by identity; a
tween's target unless said) and an optional group name.

## 4. A long step

A host may hand over ten thousand ticks after a sleep. Three things could
be done: run them all (unbounded work, and a repeating timer fires hundreds
of times for a moment that has passed), refuse (the clock falls behind the
host for good), or bound the work. The library bounds it: `/catchup` ticks
(240) are run one by one, and when asked for more, the clock first passes
over the excess without looking.

What is passed over is not lost, it is late: on the first tick looked at,
everything due in the gap runs in its usual order. What that means for each
kind is the documented coalescing:

| Kind | In the gap | After it |
|---|---|---|
| a one-shot call | runs once, late | gone |
| a repeating call | runs once for the whole gap | next due one period after the tick it ran on |
| a tween still in flight | set once, where it should be by now | goes on as usual |
| a tween that ended | lands on `/to`, runs `/done` | gone |

A repeating timer therefore loses its phase across a gap: it does not try
to stay on multiples of its period. Staying on them means either firing
for each missed turn or computing which were missed, and neither is what a
blinking light or a refreshing dial wants after a pause. `/skipped` counts
the ticks passed over.

One order is worth knowing: a tween is in the order by its first tick, so
across a gap its `/done` runs in the tween's turn, which may be before a
one-shot that was due while the tween was in flight. On ticks run one by
one the two would have run on different ticks, the timer first.

The excess is passed over first, not last, so that the ticks run one by one
are the newest: the state the next paint shows has had real ticks behind
it.

## 5. Where a callback runs

A callback is called from deep inside a method of the timeline, and what it
can see had to be decided. The choices were:

1. **Inside the timeline's method**, as written. The timeline's fields and
   messages (`rate`, `queue`, `cancel`, `play`) would be bare names in the
   callback and would hide the program's own. A callback saying
   `/rate 2 def` would set the timeline's rate.
2. **With an owner object, as a method of that owner.** This is what a
   widget's code wants: `{ /lit true def }` on a tween of a light sets the
   light's field.
3. **With no owner, as plain code.** What a timer set at the top level
   wants.

The library does 2 when the owner is a `lib/oop.ps` object and 3 otherwise.
Both are block sends, which already take the sender's dictionaries off the
stack, so the timeline's own names are out of the way. For 3 the block is
sent to a blank object and the dictionary that was on top when the outermost
send to the timeline was made is put on top again, so a bare `def` in the
callback defines where the program's own `def` would, and psanim's words and
the host's are found as usual.

A tween's `/done` runs on the tween's target by default because the target
is the default owner. The same rule gives a canvas's callbacks the canvas.

## 6. Errors in a callback

Each callback runs under `stopped`. On an error the operand stack is cut
back to its depth before the call, the dictionary stack to its depth, and a
record is kept: the tick, the play's id, what kind of callback it was, the
error name and the command. `/failures` counts them. The entry is then
settled as if the callback had returned: a repeating timer is set again, a
tween still lands. The clock is never left half-advanced.

By default the tick goes on and the error is only recorded. A frame or a
dashboard should not stop because one light's blink procedure is wrong.
That default hides mistakes while a program is being written (it hid one in
this library's own specimen for a while), so `/strict true` passes the error
on to the sender of the tick, after the entry is settled. The rest of that
tick's entries then run with the next tick, in order, so a strict timeline
that is advanced again loses nothing.

What containment cannot put back: operands the callback popped that were
below its own, and a `save` it restored.

`/advance`, `/advanceby`, `/advanceto` and `/pose` from a callback of the
same timeline are refused, because a tick inside a tick has no meaning for
the order. Playing, setting timers and cancelling from a callback are the
normal case.

## 7. The pure form

A pure psanim `scene` is run from the same starting state for every frame,
in any order, on any number of threads. State kept between frames does not
exist there, so a timeline cannot be advanced.

Because a play is laid out with absolute ticks, the list is a description
of where every tweened field is at any tick. `t /pose` reads it that way:
for each tween, in order, it sets the field to its value at `t` (its `/from`
before the tween starts is left alone unless given, and `/to` after it
ends). `t` may be real, since nothing is counted. No call and no `/done`
runs: a callback is an event in time, and a pure function of `t` has no
events. Tweens with no `/from` are posed in order, so a chain on one field
starts each part where the one before ended.

`/pose` is refused on a timeline that has been advanced. Advancing removes
finished entries, so the list is no longer the whole plan, and a pose from
it would be quietly wrong for early ticks.

## 8. psanim

Probed on psanim 0.2.0 (a9e8c746, the pscat 0.8.0 engine) with
`--read-root` at this checkout; hand runs, recorded in
[`notes/1827-timeline.md`](../../notes/1827-timeline.md), because pscat's CI
does not build psanim.

- **Words.** The library defines `Timeline`, `tl-ease`, `tl-easings` and
  `tl--` names. No field, message or global is a psanim word: a test
  reserves all 414 of `tests/data/psanim_words.txt` with `oop-reserve`, then
  loads the library and the specimen. That is why the messages are `/later`
  and `/every` (psanim has `after`), `/play` (psanim has `sequence`,
  `then`, `tween`, `wait`), `/advance` (psanim has `step`) and `/ticks`
  (psanim has `now` and `frame`). `/ease` and `/group` are only keys in a
  step's dictionary, which reserve nothing.
- **Loading twice** (code before `animation` runs twice): the class is
  built once, guarded by the library's state dictionary. A second load costs
  about 500 steps.
- **Stateful.** `/advance` in `step`, with `/StepRate` equal to `/rate`.
  The specimen passes `psanim check` and renders as a clip.
- **Pure.** `globaltime rate mul /pose` at the top of `scene`. A probe
  renders the same frame byte for byte before and after another frame.
- **Easing.** A probe frame compares `tl-ease` with psanim's `ease` for the
  35 names at 101 points each: the worst difference is 6.7e-16. A Rust test
  in this repository holds the library to a port of `ease.rs` at 241 points
  a curve, to 1e-9.
- **The gap.** Until psanim's pin moves to a pscat that carries the
  library, it needs `--read-root`. Nothing else differs.

## 9. Limits and cost

| Limit | Value | Why |
|---|---|---|
| Entries waiting | `/capacity`, 4096 | stops a callback that plays without end; a `/play` over it is refused whole |
| Ticks run one by one in an advance | `/catchup`, 240 | section 4 |
| The clock | 2,147,483,647 ticks | a PostScript integer; over two years at 30 a second |
| Nesting of steps | the execution stack | a play is planned by recursion; 100 levels were tried |

Steps on pscat (`--max-steps` bisection): loading 505,289 after
`lib/oop.ps`'s 192,531, loading again 508, a new timeline 882, an idle
`/advance` 350. A tick with 1, 10, 50, 200 and 1,000 cubic-out tweens in
flight: 505, 1,895, 8,073, 31,240 and 154,800, about 155 a tween (linear
129; a three-number colour 224). 200 tweens not yet due: 360, the same as
idle, because the list is sorted and the tick stops at the first entry not
due. 200 timers every tick: 123,300, about 615 each, nearly all of it the
block send and the containment. `/pose` of 200 tweens: 49,338. An idle
`/advanceby` of 240: 6,325.

A test holds a tick to ceilings a quarter to three tenths above these, and holds
an advance of a million ticks to the cost of 240. They guard against a
regression and are not a target. The list is replaced, not edited, when it
changes (a tick works from a snapshot), which costs a copy at each `/play`;
with hundreds of entries that is far less than the paint of what they move.

## 10. Deferred, and why

| Not built | Why | What does it today |
|---|---|---|
| Looping and there-and-back tweens | each is a repeating timer that plays; the options (count, yoyo, delay between) are many and no showcase needed them | `/every` with a `/play` in it |
| `/finish`: jump a play to its end | needs a rule for the `/done`s and calls on the way | `/cancel`, then set the fields |
| Dropping an older tween of the same field | section 3 | `/cancel` by owner first |
| Easing by a procedure | a name keeps a play data that can be printed and compared; psanim's curves are the shared vocabulary | `/via` with any arithmetic |
| Pausing and time scaling | a host that does not tick has paused; half speed is ticking every other frame | the host |
| Relative `/by` tweens, and tweens of strings or names | no user yet | `/via` |
| Rewinding an advanced timeline | callbacks cannot be undone | lay out again and `/pose` or replay |
| Events that start animations | phase 1.2, `lib/events.ps` (#1826) | a handler calls `/play` |
| A timeline as a canvas method (`/animate`) | classes are closed at `classend`; and the library must not need canvases | `<< /of canvas ... >> /play` |

## 11. Names

The file is `lib/timeline.ps`, the class `Timeline`, the public prefix
`tl-` and the private prefix `tl--`, as `live-canvas.md` section 10
suggested and the owner confirmed on 2026-12-16 for the family
(`canvas.ps`, `events.ps`, `timeline.ps`). No file under `lib/`, no catalog
procedure and no psanim word used `Timeline` or `tl-` before.
