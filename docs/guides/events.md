# Events: local input for a tree of canvases

`lib/events.ps` gives the canvases of [`lib/canvas.ps`](canvas.md) input. An
**event** is a small dictionary: a press, a key, a message from the program.
A canvas says which events it wants with an **interest**, a template the
event must match. One `Events` object belongs to a surface. It keeps the
queue, finds who each event is for (by the shapes on the screen, by the
focus, or by name alone), offers it, and keeps a log that plays back exactly.

It is what turns a drawn control panel into one that can be worked: buttons
that are pressed, a knob that is dragged, a slider that takes the arrow
keys, a display that hears what the rest of the program tells it. It is
local and deterministic. There is no network, no window system and no
thread: an event is delivered when the surface ticks, in the order it was
posted, and the same events on the same tree give the same result every
time. Like the canvases it is pure Level 2 PostScript, and the same file runs
on Ghostscript and inside psanim.

![Six moments of a table radio being worked: off and ignoring a key, switched on, tuned by a key, tuned by dragging its knob, its volume raised with the keyboard, and showing a title](../../gallery/specimens/events_radio.png)

*[`examples/events_radio.ps`](../../examples/events_radio.ps): each control
is a canvas with interests, and a script of events works them. Nothing in the
file calls a handler.*

`lib/events.ps` is not in a release yet: it is in builds of `main` made after
0.8.0. On a build without it `(lib/events.ps) run` stops with an
`undefinedfilename` error.

Every example here runs under `pscat --headless --lint-strict`, and a block
followed by an `output` block prints exactly that text (a test checks both).
The design and the reasons are in
[`docs/design/live-events.md`](../design/live-events.md).

## A first press

```postscript
(lib/oop.ps) run
(lib/canvas.ps) run
(lib/events.ps) run

/screen << /w 400 /h 240 >> /new Surface send def
/lamp << /x 40 /y 40 /w 80 /h 80 /tag (lamp) /props << /lit false >>
         /draw { /lit /prop self send { 1 0.8 0.2 } { 0.4 0.4 0.4 } ifelse setrgbcolor 0 0 w h rectfill }
      >> /new Canvas send def
lamp /adopt screen send

/ev << /surface screen >> /new Events send def           % the surface's events

lamp /press << /Name /Down >> {                          % canvas, key, template, handler
  pop /lit /lit /prop self send not /setprop self send
  (the lamp is pressed) = true
} ev-on

<< /Name /Down /X 60 /Y 60 >> /post ev send              % on the lamp: queued
<< /Name /Down /X 300 /Y 200 >> /post ev send            % on bare screen: nobody wants it
(posted) =
/tick screen send                                        % input (delivered here), time, paint
/lit /prop lamp send =
showpage
```

```output
posted
the lamp is pressed
true
```

Four things happened. `/new Events` joined the surface: it registered itself
in the surface's `/input` phase, so every `/tick` or `/advance` delivers
what is waiting before time moves and before anything is painted. `ev-on`
gave the lamp an interest, under the key `/press`, in events whose `/Name`
is `/Down`. `/post` queued two events. The tick delivered them in order: the
first has a point, so `/pick` found the lamp under it and the lamp's handler
ran; the second landed on the surface itself, which has no interest, so
nothing ran.

A handler is a procedure `event -- taken?`. It runs **as a method of its
canvas**, like `/draw`: the fields are bare names, `self` is the canvas, and
`def` sets a field. It must leave one boolean: `true` means "this was mine",
and the event goes no further.

## What an event is

A dictionary with a `/Name`. The library reads four keys and leaves the rest
to you.

| Key | Meaning |
|---|---|
| `/Name` | a name, always. `/Down`, `/Up`, `/Move` and `/Key` are the usual ones; any name of your own is as good (`/Tune`, `/Doorbell`). |
| `/X` `/Y` | both or neither. A point in the surface's space, the one `/pick` on the surface reads. An event with a point is a **pointer event**. |
| `/Key` | what was typed: a name such as `/Left`, or a one-character string. An event with a `/Key` and no point is a **key event**. |
| anything else | `/Button`, `/Data`, whatever the sender likes. The library does not read it. |

An event with no point and no `/Key` is a **broadcast**: a message to
whoever wants it.

The handler gets a copy with more in it, so the event you posted is never
changed:

| Key in the handler's copy | Meaning |
|---|---|
| `/X` `/Y` | the point **in the handler's own canvas's space**, whatever turns and scales are above it |
| `/RootX` `/RootY` | the point as posted |
| `/Target` | the canvas the event is for: the one picked, or the one with the grab or the focus |
| `/Stage` | `/first` on the way down from the surface, `/after` on the way back up and for a broadcast |
| `/Tick` | the tick the event is input to |
| `/Events` | the `Events` delivering it, for a handler that posts, grabs or takes the focus |

## Interests

An interest is a canvas, a key and a template. The key is a name of yours
for the interest: giving the same key again replaces it, and `ev-off`
revokes it.

```postscript
(lib/oop.ps) run
(lib/canvas.ps) run
(lib/events.ps) run
/screen << /w 200 /h 100 /draw { 0.92 setgray 0 0 w h rectfill } >> /new Surface send def
/ev << /surface screen >> /new Events send def
/try { /deliver ev send pop } def                      % ( event -- ) deliver it now

screen /any    << >>                              { pop (any) = false } ev-on
screen /downs  << /Name /Down >>                  { pop (a press) = false } ev-on
screen /either << /Name [ /Down /Up ] >>          { pop (a press or a release) = false } ev-on
screen /left   << /Name /Down /Button 1 >>        { pop (the left button) = false } ev-on
screen /which  << /Name /Down /Button null >>     { pop (some button) = false } ev-on

<< /Name /Down /X 5 /Y 5 /Button 1 >> try
(--) =
<< /Name /Up /X 5 /Y 5 >> try
(--) =
screen /any ev-off
<< /Name /Wheel /X 5 /Y 5 >> try
screen ev-wants { /Key get = } forall
/paint screen send showpage
```

```output
any
a press
a press or a release
the left button
some button
--
any
a press or a release
--
downs
either
left
which
```

The template's rules:

- every key in the template must be in the event with an equal value;
- an **array** matches any one of its elements;
- **null** matches any value, and a missing key too: `/Button null` says "I
  know about `/Button` and take any", which reads better than leaving it out
  and does the same;
- an empty template matches every event.

A canvas's interests are offered in the order they were first made, and a
replaced interest keeps its turn. They stay with the canvas when it moves in
the tree. A canvas outside any tree is offered nothing, and gets its events
again when it is adopted.

There are two ways to say what runs:

- `canvas key template proc ev-on`: this procedure, for this interest.
- `canvas key template ev-want`: the canvas's own `/handle` message, which
  runs its `/handler` field or, in [a class of canvas](#a-class-of-canvas-that-listens),
  the class's `/handle` method. Use it when one procedure handles everything
  the canvas hears.

## Where a pointer event goes

`/pick` finds the top canvas at the point, and the event is for that canvas
and the canvases above it, in two passes:

1. **down**, from the surface to the canvas picked, through the interests
   marked `ev-first`;
2. **back up**, from the canvas picked to the surface, through the others.

The first handler to answer `true` ends it. Most interests are of the second
kind: the canvas under the pointer has the first say, then its parent, and
so on up. `ev-first` is for a parent that must hear an event before its
kids: a panel that is disabled, a window that comes forward when anything in
it is pressed, a watcher that records everything.

```postscript
(lib/oop.ps) run
(lib/canvas.ps) run
(lib/events.ps) run
/screen << /w 400 /h 300 /tag (screen) /draw { 0.92 setgray 0 0 w h rectfill } >> /new Surface send def
/panel  << /x 100 /y 50 /w 200 /h 200 /angle 90 /tag (panel)
           /draw { 0.75 setgray 0 0 w h rectfill } >> /new Canvas send def
/key    << /x 20 /y 30 /w 60 /h 40 /sx 2 /sy 2 /tag (key)
           /draw { 0.3 setgray 0 0 w h rectfill } >> /new Canvas send def
panel /adopt screen send  key /adopt panel send
/ev << /surface screen >> /new Events send def

/hear {                                  % ( event -- ) who heard it, at which stage, and where
  tag print ( ) print dup /Stage get 6 string cvs print ( ) print
  dup /X get round cvi 4 string cvs print ( ) print /Y get round cvi =
} def
screen /log   << /Name /Down >> { hear false } ev-on
panel  /log   << /Name /Down >> { hear false } ev-on
key    /log   << /Name /Down >> { hear false } ev-on
panel  /guard << /Name /Down >> { hear false } ev-on
panel  /guard ev-first

<< /Name /Down /X 40 /Y 110 >> /deliver ev send =
(--) =
panel /log << /Name /Down >> { hear true } ev-on          % now the panel takes it
<< /Name /Down /X 40 /Y 110 >> /deliver ev send =
/delivered ev send { 2 get dup null eq { pop (nobody) } { { tag } exch send } ifelse = } forall
/paint screen send showpage
```

```output
panel first 60 60
key after 20 15
panel after 60 60
screen after 40 110
false
--
panel first 60 60
key after 20 15
panel after 60 60
true
nobody
panel
```

The same press is at (40, 110) on the screen, at (60, 60) in the panel, which
is turned a quarter, and at (20, 15) in the key, which is drawn at twice its
size. Each handler reads the point in its own space, so a slider can turn
`/X` into a level and a dial `/X` `/Y` into an angle without knowing where
it has been put.

Three rules decide who is on the path:

- **What is painted there is what is pressed there.** A canvas that is
  hidden, or clipped away at that point, is not picked. The top one is, even
  if it has no interests; its parents are still asked.
- **`/pickable false` lets the pointer through.** A label, a highlight or a
  cursor drawn on top should not stop a press reaching what is under it. Set
  `/pickable false` and the pick goes on to the canvas below.
- **Nothing falls through to a sibling.** If the top canvas and its parents
  all answer `false`, the event is not taken; the canvas underneath that the
  top one covers is not asked. A pick finds one canvas, and its parents are
  the only others concerned. (This is the one place the library is stricter
  than the hand-written loop in the [canvas guide](canvas.md#taking-events),
  which only shows the mechanism.)

## Keys and the focus

A key event has no point, so the screen cannot say who it is for. One canvas
at a time has the **focus**, and a key event goes along the line from the
surface to that canvas, in the same two passes. With no focus, a key event
is a broadcast: every canvas that wants it hears it.

```postscript
(lib/oop.ps) run
(lib/canvas.ps) run
(lib/events.ps) run
/screen << /w 300 /h 100 /draw { 0.92 setgray 0 0 w h rectfill } >> /new Surface send def
/name << /x 10 /y 10 /w 120 /h 30 /tag (name) /props << /text () >> >> /new Canvas send def
/town << /x 150 /y 10 /w 120 /h 30 /tag (town) /props << /text () >> >> /new Canvas send def
name /adopt screen send  town /adopt screen send
/ev << /surface screen >> /new Events send def

/typing {                                % a field: a press takes the focus, a key adds a letter
  dup /Name get /Down eq {
    /Events get self exch /focus exch send
  } {
    /Key get /text /prop self send exch
    2 copy length exch length add string dup 0 4 index putinterval
    dup 3 index length 3 index putinterval 3 1 roll pop pop
    /text exch /setprop self send
  } ifelse
  true
} def
[ name town ] { /field << /Name [ /Down /Key ] >> { typing } ev-on } forall

[ [ 1 << /Name /Down /X 20 /Y 20 >> ]    [ 2 << /Name /Key /Key (A) >> ]  [ 3 << /Name /Key /Key (l) >> ]
  [ 4 << /Name /Down /X 200 /Y 20 >> ]   [ 5 << /Name /Key /Key (Y) >> ] ] /play ev send
5 { /advance screen send } repeat
/text /prop name send =  /text /prop town send =
{ tag } /focused ev send send =
/paint screen send showpage
```

```output
Al
Y
town
```

`canvas /focus ev send` gives the focus, `null /focus ev send` takes it
away, and `/focused ev send` says who has it. A canvas that leaves the tree
loses the focus, and so does one whose parent leaves.

This block also shows `/play`: scripted input, an array of `[ tick event ]`
entries, each queued at the start of its tick. It is how every example and
test here presses buttons.

## A grab, for a drag

A press on a knob starts a drag, and the pointer then wanders off the knob.
While a canvas holds the **grab**, every pointer event is for it, wherever
the point is; the two passes run along its line as usual, so a watcher above
it still hears them. The event's `/X` `/Y` are still in the canvas's own
space, and may now be outside its shape.

```postscript
(lib/oop.ps) run
(lib/canvas.ps) run
(lib/events.ps) run
/screen << /w 400 /h 200 /draw { 0.92 setgray 0 0 w h rectfill } >> /new Surface send def
/thumb << /x 50 /y 80 /w 40 /h 40 /tag (thumb) /draw { 0.3 setgray 0 0 w h rectfill } >> /new Canvas send def
thumb /adopt screen send
/ev << /surface screen >> /new Events send def

thumb /drag << /Name [ /Down /Move /Up ] >> {
  dup /Name get /Down eq {                         % remember where on the thumb it was taken
    /hold 1 index /X get /setprop self send
    dup /Events get self exch /grab exch send
  } if
  dup /Name get /Move eq {                         % move so that the same spot stays under the pointer
    dup /RootX get /hold /prop self send sub /x exch def
  } if
  dup /Name get /Up eq { dup /Events get /release exch send } if
  pop true
} ev-on

[ [ 1 << /Name /Down /X 60 /Y 100 >> ]  [ 2 << /Name /Move /X 200 /Y 190 >> ]
  [ 3 << /Name /Move /X 310 /Y 5 >> ]   [ 4 << /Name /Up /X 310 /Y 5 >> ]
  [ 5 << /Name /Move /X 20 /Y 20 >> ] ] /play ev send
5 { /advance screen send { x } thumb send cvi = } repeat
/grabbed ev send null eq =
/paint screen send showpage
```

```output
50
190
300
300
300
true
```

The moves at ticks 2 and 3 are nowhere near the thumb, and reach it because
it holds the grab. The move at tick 5 comes after the release and lands on
bare screen. A canvas that leaves the tree drops its grab. A handler that
uses `/X` to move its own canvas would chase itself, since moving the canvas
moves its space: use `/RootX` `/RootY` for that, as here.

## Broadcasts, and events of your own

An event with no point (and no `/Key`, or no focus) is offered to **every**
canvas with a matching interest, in paint order, hidden canvases too: a
hidden notice has to hear the doorbell that shows it. Every one of them hears
it; an answer of `true` is recorded but does not stop the rest.

This is how the parts of a program talk without holding on to each other. A
key on a radio does not reach into the tuner: it posts `/Tune`, and whatever
wants `/Tune` hears it.

```postscript
(lib/oop.ps) run
(lib/canvas.ps) run
(lib/events.ps) run
/screen << /w 300 /h 100 /draw { 0.92 setgray 0 0 w h rectfill } >> /new Surface send def
/key     << /x 10 /y 10 /w 60 /h 30 /tag (key) >> /new Canvas send def
/tuner   << /x 100 /y 10 /w 180 /h 30 /tag (tuner) >> /new Canvas send def
/display << /x 100 /y 50 /w 180 /h 30 /tag (display) /visible false >> /new Canvas send def
[ key tuner display ] { /adopt screen send } forall
/ev << /surface screen >> /new Events send def

key /press << /Name /Down >> {
  /Events get << /Name /Tune /Data 98.7 >> exch /post exch send
  (key: pressed, at tick ) print /ticks screen send = true
} ev-on
[ tuner display ] {
  /tune << /Name /Tune >> {
    tag print (: tuned to ) print dup /Data get 6 string cvs print ( at tick ) print /Tick get = false
  } ev-on
} forall

<< /Name /Down /X 20 /Y 20 >> /post ev send
/tick screen send
/pending ev send =
/tick screen send
showpage
```

```output
key: pressed, at tick 1
1
tuner: tuned to 98.7 at tick 2
display: tuned to 98.7 at tick 2
```

An event a handler posts waits for the **next** tick. A tick delivers what
was waiting when it began and nothing more, so a handler that posts to
itself cannot spin, and every tick's input is a fixed list. A handler does
not call `/deliver` (it is an error there): it posts.

## The queue and the tick

| Message | What it does |
|---|---|
| `event /post ev send` | queue it; delivered in the surface's next input phase, after those already waiting |
| `event /deliver ev send` | deliver it now and answer whether it was taken; for a host that has no queue of its own to drain, and for tests |
| `/drain ev send` | deliver everything waiting now and answer how many; for a program that never ticks |
| `/pending ev send` | how many are waiting |

Ticks count from 1, and `/ticks screen send` is the number of the last one
begun. An event's `/Tick` is the tick it is input to: for a queued event the
tick that delivers it, for `/deliver` and `/drain` between ticks the tick to
come.

The order within one tick is fixed: the events already waiting, in the order
posted, then the script's entries for that tick, in the order given. The
whole of the surface's tick is still input, then time, then paint: a
handler changes what the canvases are, the `/time` procedures move them, and
the paint shows the result.

At most `/limit` events may wait (256 unless you say otherwise at `/new`); a
post past that is an error, not a silent loss.

## A class of canvas that listens

A kind of control that appears many times is a class. Its instances ask for
their events when they are made (`/init`), and the class's `/handle` method
takes them.

```postscript
(lib/oop.ps) run
(lib/canvas.ps) run
(lib/events.ps) run

/Toggle Canvas << /lit false /label () >> classbegin
  /init { self /press << /Name /Down >> ev-want } def
  /content { lit { 1 0.8 0.2 } { 0.3 0.3 0.3 } ifelse setrgbcolor 0 0 w h rectfill } def
  /handle { pop /lit lit not def label print lit { ( on) } { ( off) } ifelse = true } def
classend def

/screen << /w 300 /h 80 >> /new Surface send def
/ev << /surface screen >> /new Events send def
/col 0 def
[ (lamp) (fan) (radio) ] {
  << /y 10 /w 80 /h 60 >> dup /label 4 -1 roll put dup /x col 100 mul 10 add put
  /new Toggle send /adopt screen send
  /col col 1 add def
} forall

[ [ 1 << /Name /Down /X 150 /Y 40 >> ] [ 2 << /Name /Down /X 250 /Y 40 >> ]
  [ 3 << /Name /Down /X 150 /Y 40 >> ] ] /play ev send
3 { /tick screen send } repeat
showpage
```

```output
fan on
radio on
fan off
```

`ev-want` in `/init` needs no `Events` to exist yet: interests are kept on
the canvas, and whichever `Events` its surface has reads them. That is also
why a canvas keeps its interests when it is moved to another parent or
another surface.

## When a handler fails

A handler is code like any other, and one that fails should cost one event,
not the screen.

```postscript
(lib/oop.ps) run
(lib/canvas.ps) run
(lib/events.ps) run
/screen << /w 200 /h 100 /draw { 0.92 setgray 0 0 w h rectfill } >> /new Surface send def
/a << /x 10 /y 10 /w 80 /h 80 /tag (a) >> /new Canvas send def
a /adopt screen send
/ev << /surface screen >> /new Events send def

a /broken << /Name /Down >> { pop gsave 4 dict begin 1 0 div } ev-on
a /sound  << /Name /Down >> { pop (the next interest still ran) = true } ev-on
a /vague  << /Name /Up >>   { pop } ev-on

<< /Name /Down /X 20 /Y 20 >> /deliver ev send =
<< /Name /Up /X 20 /Y 20 >> /deliver ev send =
/errors ev send { dup /Key get 8 string cvs print ( ) print /Error get = } forall
/tally ev send /Errors get =
/paint screen send showpage
```

```output
events: tick 1, /Down, interest /broken on Canvas a: undefinedresult in div
the next interest still ran
true
events: tick 1, /Up, interest /vague on Canvas a: the handler did not leave one true or false
false
broken undefinedresult
vague noanswer
2
```

When a handler raises an error, or leaves anything but one boolean:

- the operand stack is put back to what it was when the handler was called,
  the dictionaries it opened are closed, and its `gsave`s are undone;
- the failure is recorded: `/errors ev send` is an array of dictionaries
  with `/Canvas`, `/Key` (the interest), `/Event`, `/Tick`, `/Error` and
  `/Command` (the first 100 are kept; `/tally` counts them all);
- one line is printed, unless the `Events` was made with `/quiet true`;
- the handler counts as having answered `false`, and the delivery goes on to
  the next interest and the next event.

For a program that would rather stop, make the `Events` with `/strict
true`: it cleans up the same way, records the failure, and then raises the
handler's own error again. The events it had not yet delivered stay queued.

Not undone, because PostScript gives no way to: values the handler popped
from below its own event, a `save`, an open `begingroup`, a `grestoreall`.
An error in a `/shape` during the pick, or a canvas with a placement that
cannot be inverted, is contained and recorded the same way, with the canvas
`cv-failed` names.

## The log, and playing it back

Every event delivered is logged: `/delivered ev send` is an array of
`[ tick event taker ]`, the event as it was posted and the taker a canvas or
null. The log is also a script. Build the tree again, hand the log to
`/replay`, tick as many times, and the same events arrive at the same ticks
in the same order.

```postscript
(lib/oop.ps) run
(lib/canvas.ps) run
(lib/events.ps) run
/build {                                 % a counter whose press posts /Count, which adds one
  /screen << /w 200 /h 100 /draw { 0.92 setgray 0 0 w h rectfill } >> /new Surface send def
  /counter << /x 10 /y 10 /w 80 /h 80 /props << /n 0 >> >> /new Canvas send def
  counter /adopt screen send
  /ev << /surface screen >> /new Events send def
  counter /press << /Name /Down >> { /Events get << /Name /Count >> exch /post exch send true } ev-on
  counter /count << /Name /Count >> { pop /n /n /prop self send 1 add /setprop self send true } ev-on
} def

build
[ [ 2 << /Name /Down /X 20 /Y 20 >> ] [ 3 << /Name /Down /X 20 /Y 20 >> ] ] /play ev send
5 { /advance screen send } repeat
/n /prop counter send =
/saved /delivered ev send def
saved { dup 0 get 3 string cvs print ( ) print 1 get /Name get = } forall

build                                    % the same tree, new
saved /replay ev send
5 { /advance screen send } repeat
/n /prop counter send =
/tally ev send dup /Delivered get = /Dropped get =
/paint screen send showpage
```

```output
2
2 Down
3 Count
3 Down
4 Count
2
4
2
```

The log holds the `/Count` events that the presses caused. On the replay the
presses post them again, and those posts are **dropped**: for the ticks a
log covers, `/replay` delivers the log and nothing else, which is what makes
it exact. (`/play` drops nothing. It adds input; `/replay` substitutes it.)

What a replay needs to be the same run:

- the same tree and the same state at the start, and the same number of
  ticks;
- handlers that depend only on the event and on that state: not on the
  clock, and on `rand` only if you seed it;
- changes to the focus or the grab made from **outside** a handler, between
  ticks, made again in the same places. They are not events and are not in
  the log; changes a handler makes are replayed with the handler.

The log keeps `/keep` entries (2,000 unless you say otherwise); after that
`/tally`'s `/Lost` counts what was delivered and not logged. `/logging
false` at `/new` keeps none.

## In psanim

A surface with events is a stateful movie: `/advance` in `step`, `/paint`
in `scene`, as for [any canvas tree](canvas.md#in-psanim). A scripted clip
needs nothing more: `/play` the script before `animation`.

To let psanim's own pointer press the canvases, turn its click signal into
events in `step`. psanim counts clicks (`/click eventcount`) and remembers
when the last was (`/click sinceevent`); the pointer's place at that moment
is `signalat`:

```postscript partial
/Seen 0 def
/step {
  /click eventcount dup Seen gt {
    << /Name /Down                                         % where the pointer was at the click
       /X /mousex now /click sinceevent sub signalat
       /Y /mousey now /click sinceevent sub signalat >>
    dup /post ev send
    dup length dict copy dup /Name /Up put /post ev send   % and a release at the same place
  } if
  /Seen exch store
  /advance screen send
} def
/scene { /paint screen send } def
```

```sh
psanim check --read-root . examples/events_radio.ps
psanim sheet --read-root . examples/events_radio.ps -o sheet.png
psanim render --read-root . --signals clicks.csv examples/events_radio.ps -o radio.gif
```

with a signals file whose header is `time,mousex,mousey,click!`. The points
are in psanim's canvas units, which are the surface's when the movie's
`/Size` is the surface's size. The same notes apply as for canvases: no
field or message of `Events` is a psanim word, the library loads twice
safely (code before `animation` runs twice), and state should be numbers,
names and whole strings.

## Limits and cost

- **Steps.** Measured on a tree of 50 canvases, every one with interests
  (118 interests): a press costs about 13,600 interpreter steps, of which
  the pick is 10,000; a broadcast that all 50 hear costs about 41,000 (some
  600 an offer, on top of 12,000 to read the templates); a tick with nothing
  waiting costs about 1,200. Painting that tree costs about 35,000 before
  any drawing of its own, so a press is a fraction of a frame.
- **After a tree change** the next broadcast walks the tree again to find
  who has interests (about 40,000 steps on that tree). Pointer and key
  events do not.
- **Depth.** Delivery goes as deep as a pick does: a chain 1,000 canvases
  deep on pscat, about 400 on Ghostscript 10.07 (see the
  [canvas guide](canvas.md#limits-and-cost)).
- **A handler that never returns** is not stopped by the library. That is
  the host's step or time limit (`--max-steps`, `--timeout`).
- **One `Events` to a surface.** Making a second closes the first.
- **Not here:** entering and leaving (hover), double presses, gestures, key
  repeat, text input, per-handler step limits, and anything between
  machines. They can be built on events; the
  [design document](../design/live-events.md#9-deferred) says how each
  would go.

## The names

The procedures:

| Name | Stack | |
|---|---|---|
| `ev-on` | `canvas key template proc --` | an interest with its own handler |
| `ev-want` | `canvas key template --` | an interest answered by the canvas's `/handle` |
| `ev-off` | `canvas key --` | revoke it |
| `ev-first` | `canvas key --` | make it one that hears on the way down |
| `ev-wants` | `canvas -- array` | the canvas's interests, to read: `/Key` `/Match` `/First` `/Do` |

The class `Events`, made with `<< /surface s >> /new Events send`. Fields
to set at `/new`: `limit` (256), `keep` (2,000), `logging` (true), `strict`
(false), `quiet` (false).

| Message | Stack |
|---|---|
| `/post` | `event --` |
| `/deliver` | `event -- taken?` |
| `/drain` | `-- n` |
| `/pending` | `-- n` |
| `/play` | `script --` |
| `/replay` | `entries --` |
| `/delivered` | `-- entries` |
| `/errors` | `-- records` |
| `/tally` | `-- counts` (`/Delivered /Pending /Errors /Lost /Dropped`) |
| `/focus` `/focused` | `canvas|null --`, `-- canvas|null` |
| `/grab` `/release` `/grabbed` | `canvas --`, `--`, `-- canvas|null` |
| `/close` | `--` |

`/describe ev send` prints the same list with a line on each. The library
keeps two props, `/ev-interests` on a canvas and `/ev-events` on a surface.
Names starting `ev--` are its own and may change.

## Where next

- [`examples/live_frame.ps`](../../examples/live_frame.ps): a morning frame
  on all three libraries (canvases, events, a timeline), and
  [the page about it](https://pscatlabs.github.io/pscat/live-surfaces.html),
  with a film.
- [Canvases](canvas.md): the tree the events are delivered to, `/pick`, the
  surface and its tick.
- [Objects in PostScript](objects.md): classes, `send`, and why a handler's
  `def` sets a field.
- [`examples/events_radio.ps`](../../examples/events_radio.ps), the radio
  above: a class of key, a guard heard first, a grab, the focus, a broadcast,
  a watcher, and a replay.
- [`docs/design/live-events.md`](../design/live-events.md): the decisions
  and their reasons, what was taken from NeWS and what was not, and what a
  timeline (#1827) or a networked host would build on.
