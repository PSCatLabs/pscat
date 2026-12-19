# Timelines: timers and tweens on a clock the host ticks

`lib/timeline.ps` gives a PostScript program a **timeline**: a clock that
moves only when the host says so, one whole tick at a time, and a list of
things to do at given ticks. A thing is a timer (run this in 30 ticks, run
this every 30 ticks) or a tween (take this field of this object to this
value over 12 ticks, with this easing). Things go one after another or side
by side, belong to an owner or a group, and can be cancelled.

Nothing in it reads a real clock, starts a thread or schedules anything. The
host ticks, the timeline does what is due, and the same ticks give the same
state every time: on pscat, on Ghostscript, and in psanim. It is pure Level 2
PostScript on [`lib/oop.ps`](objects.md) and needs nothing else: the thing a
tween moves can be a plain dictionary, an object, or a
[canvas](canvas.md).

![Six moments of a station departures board: the board at rest with its top row boarding; that row sliding out to the left and fading; the rows below moving up one after another; the new top row cream and saying Boarding, Now, with a new row in at the bottom; the second row Delayed at 11 minutes with a notice at the foot; and, a minute on, every waiting number one less](../../gallery/specimens/timeline_board_strip.png)

*[`examples/timeline_board.ps`](../../examples/timeline_board.ps): six
moments of one run, at ticks 0, 76, 84, 108, 132 and 176. A row leaves (a
slide and a fade together, then it is taken out of the tree), the others move
up one after another, the next comes in, a number flips, a light blinks, a
bar fills. All of it is timers and tweens on one timeline that the board's
surface ticks.*

![The same board as a short film: a row leaves, the rows move up, a new one arrives and the top one starts boarding, a number flips as its row turns Delayed and a notice slides in, a minute goes by, and a second row leaves](../../gallery/specimens/timeline_board.gif)

*The same file played by psanim, one tick a step; its first frame is
[`timeline_board.png`](../../gallery/specimens/timeline_board.png)
(`psanim render --read-root . examples/timeline_board.ps -o board.gif`).*

`lib/timeline.ps` is not in a release yet: it is in builds of `main` made
after 0.8.0. On a build without it `(lib/timeline.ps) run` stops with an
`undefinedfilename` error.

Every example here runs under `pscat --headless --lint-strict`, and a block
followed by an `output` block prints exactly that text (a test checks both).
The design and the reasons are in
[`docs/design/timeline.md`](../design/timeline.md).

## A first timeline

```postscript
(lib/oop.ps) run
(lib/timeline.ps) run

/clock << /rate 30 >> /new Timeline send def       % 30 ticks make a second
/dot << /x 20 /size 6 >> def                       % any dictionary, or an object

<< /of dot /field /x /to 220 /ticks 4 /ease /cubic-out >> /play clock send pop
3 { (three ticks have gone) = } /later clock send pop

5 {
  /advance clock send                              % the host: one tick
  /ticks clock send 2 string cvs print ( ) print dot /x get round cvi =
  newpath dot /x get 60 dot /size get 0 360 arc fill
} repeat
showpage
```

```output
1 136
2 195
three ticks have gone
3 217
4 220
5 220
```

`/play` and `/later` change nothing but the list: `dot`'s `x` is still 20
after them. Each `/advance` is one tick. A tween of 4 ticks played at tick 0
sets its field on ticks 1, 2 and 3 and lands on `/to` exactly at tick 4.

## The clock

Time is a count of whole ticks. `/rate` (ticks a second, 30 unless you say)
only converts between ticks and seconds; nothing waits.

| Message | Stack | What it does |
|---|---|---|
| `/advance` | `--` | one tick |
| `/advanceby` | `n --` | `n` ticks, a whole number |
| `/advanceto` | `tick --` | go on to that tick; nothing if the clock is there or past it |
| `/ticks` | `-- n` | the tick the clock is at |
| `/seconds` | `-- s` | the same in seconds, `ticks / rate` |
| `/ticksof` | `seconds -- n` | seconds as the nearest whole number of ticks |

```postscript
(lib/oop.ps) run
(lib/timeline.ps) run
/clock << /rate 30 >> /new Timeline send def
/advance clock send                              % one tick
14 /advanceby clock send                         % fourteen more
/ticks clock send =  /seconds clock send =
2 /ticksof clock send =                          % two seconds are 60 ticks
1.25 /ticksof clock send /advanceto clock send   % on to the tick nearest 1.25 s
/ticks clock send =
20 /advanceto clock send  /ticks clock send =    % already past it: nothing happens
0 0 /ticks clock send 4 mul 8 rectfill showpage  % a bar as long as the clock has run
```

```output
15
0.5
60
38
38
```

Which one a host uses depends on what it knows:

- **It calls you once a tick** (psanim's `step`, a surface's tick, your own
  loop): `/advance`.
- **It tells you its time** (seconds since it started): `/ticksof`, then
  `/advanceto`. The clock goes to the nearest tick and never runs back.
  This cannot drift, because the host's time is turned into a tick each
  time and nothing is added up.
- **It tells you only how long since last time** (a `dt`): keep its ticks
  yourself as a whole number if `dt` is a fixed step, or add the `dt`s into
  a time of your own and use `/advanceto`. Do not round each `dt` to ticks
  and add those: the rounding adds up.

## Tweens

A tween is a dictionary with `/to`. It moves one value from where it is to
`/to` over `/ticks` ticks.

| Key | What it is |
|---|---|
| `/of` `/field` | the dictionary or object, and the name in it that is moved; the name must be there already |
| `/to` | where it ends: a number, or an array of numbers (a colour, a point) |
| `/ticks` | how long, a whole number of ticks; 0 lands at once, on the tween's first tick |
| `/from` | where it starts; without it, whatever the field holds on the tween's first tick |
| `/ease` | a curve by name, `/linear` unless you say (the list is below) |
| `/delay` | ticks to wait first |
| `/done` | a procedure run once, on the tick the tween lands |
| `/via` | in place of `/of` and `/field`: a procedure that is given the value on every tick; needs `/from` |
| `/owner` `/group` | what it belongs to, for cancelling (below) |

Any other key is refused by name, so a `/duration` or an `/easing` is an
error when the tween is played, not a tween that never moves.

```postscript
(lib/oop.ps) run
(lib/timeline.ps) run
/clock << >> /new Timeline send def
/lamp << /level 0 /tint [ 0.2 0.2 0.4 ] /angle 45 >> def

<< /of lamp /field /level /to 1 /ticks 4 >> /play clock send pop                    % from where it is
<< /of lamp /field /angle /from 0 /to 90 /ticks 4 /delay 2 >> /play clock send pop  % from 0, after 2 ticks
<< /of lamp /field /tint /to [ 1 0.8 0.4 ] /ticks 2 >> /play clock send pop         % number by number
<< /via { 100 mul round cvi (dimmer at ) print = } /from 0 /to 1 /ticks 2 >> /play clock send pop

2 /advanceby clock send
lamp /level get =  lamp /angle get =  lamp /tint get ==
4 /advanceby clock send
lamp /level get =  lamp /angle get =
0.5 /back-out tl-ease 1000 mul round cvi =   tl-easings length =
lamp /tint get aload pop setrgbcolor  20 20 100 lamp /angle get rectfill  showpage
```

```output
dimmer at 50
dimmer at 100
0.5
0.0
[1 0.8 0.4]
1
90
1088
35
```

A tween with a `/delay` leaves its field alone until its first tick: `angle`
was 45 until tick 2, when the tween put it on its `/from`. An array is never
written into: each tick gives the field a new one.

**Two tweens of one field at once** both write it, and the one played later
writes last. For a change of mind (a new press while the old motion is
still running), cancel the old one first; the new one starts from where the
field is.

### Easing

The curves are psanim's: the same thirty-five names and the same
arithmetic, so a tween here moves as a `tween` does there. `/linear`,
`/smooth`, `/smoother`, `/spring`, `/hold`, and `/quad` `/cubic` `/quart`
`/quint` `/sine` `/expo` `/circ` `/back` `/elastic` `/bounce`, each with
`-in`, `-out` and `-inout` (`/cubic-out`, `/back-inout`). `-out` starts
fast and settles, which suits most things that arrive; `/back-out`
overshoots a little first; `/hold` stays at the start and jumps at the end.

`x /name tl-ease` gives a curve's value for an `x` from 0 to 1 (held to that
range), for drawing with one directly. `tl-easings` is the list of names.

## Timers

| Message | Stack | What it does |
|---|---|---|
| `/later` | `ticks proc -- id` | run `proc` once, that many ticks on |
| `/every` | `ticks proc -- id` | run it every that many ticks, first after one period, until cancelled |

```postscript
(lib/oop.ps) run
(lib/timeline.ps) run
/clock << >> /new Timeline send def
2 { (b, set first, due at 2) = } /later clock send pop
1 { (a, due at 1) = } /later clock send pop
2 { (c, set after b, due at 2) = } /later clock send pop
2 { (tock) = } /every clock send /tock exch def
0 { (no ticks on is the next tick) = } /later clock send pop
4 { /advance clock send (   tick ) print /ticks clock send = } repeat
tock /cancel clock send
4 /advanceby clock send  /pending clock send =
0 0 /ticks clock send 10 mul 8 rectfill showpage
```

```output
no ticks on is the next tick
a, due at 1
   tick 1
b, set first, due at 2
c, set after b, due at 2
tock
   tick 2
   tick 3
tock
   tick 4
0
```

**The order on one tick** is fixed: by the tick each thing was due at, and
for things due at the same tick, in the order they were set. A repeating
timer keeps the place it was first set in. A tween counts as due from its
first tick, so by the time a timer runs, every tween that started on an
earlier tick has made this tick's move.

**Nothing runs on the tick it is set.** A timer set for 0 ticks on, or a
tween played from inside a callback, is first looked at on the next tick. So
a callback that sets itself again runs once a tick, never in a loop inside
one.

## Sequences and groups

`/play` takes a **step** and lays the whole of it out on the clock at once:

| A step | What it is |
|---|---|
| a dictionary with `/to` | a tween |
| a procedure, or a dictionary with `/call` | a call; it takes no ticks. `/every n` makes it repeat |
| a whole number | a pause of that many ticks |
| an array, or a dictionary with `/chain` | a sequence: each step starts when the one before it ends |
| a dictionary with `/together` | a group: its steps start together, and it ends with the longest |

A dictionary step may carry `/delay` (ticks before it starts), `/owner` and
`/group` (its steps inside take them too, unless they name their own), and,
all but a call, `/done`. `/play` answers one id for everything it laid out.

```postscript
(lib/oop.ps) run
(lib/timeline.ps) run
/clock << >> /new Timeline send def
/card << /y 0 /fade 0 /size 1 >> def

/whole [
  << /of card /field /y /to 100 /ticks 3 /ease /quad-out >>   % rise
  2                                                           % wait two ticks
  { (risen) = }                                               % a call takes no time
  << /together [                                              % two things at once
       << /of card /field /fade /to 1 /ticks 4 >>
       << /of card /field /size /to 2 /ticks 2 >>
     ] /done { (shown) = } >>
] /play clock send def

/endtick clock send =                     % 3 + 2 + 0 + 4
whole /busy? clock send =
9 { /advance clock send } repeat
card /y get =  card /fade get =  card /size get =
whole /busy? clock send =
20 card /y get 60 card /size get mul 20 rectfill showpage
```

```output
9
true
risen
shown
100
1
2
false
```

A step that is wrong anywhere (a misspelt key, half a tick, a field that is
not there) refuses the whole `/play`: nothing of it is left in the list.

## Cancelling, and asking what is left

| Message | Stack | What it does |
|---|---|---|
| `/cancel` | `x --` | drop what is waiting for `x`: an id, a group name, or an owner |
| `/cancelall` | `--` | drop everything |
| `/busy?` | `x -- bool` | whether anything is still waiting for an id, a group or an owner |
| `/pending` | `-- n` | how many things are waiting; each tween and each call is one |
| `/endtick` | `-- tick` | the tick by which everything waiting is over (repeating timers apart) |

An **owner** is a dictionary or an object. A tween's owner is its target
unless it or a step around it names another, so `thing /cancel clock send`
stops everything that is moving `thing`. A **group** is a name you choose.

What is cancelled never runs again, from the next thing due on, even on the
same tick. A field stays where the tween left it, and its `/done` is not
run. Cancelling what is not there does nothing.

## Where a callback runs

A callback is a timer's procedure, a call in a sequence, a `/done` or a
`/via`. It gets nothing on the stack (a `/via` gets the value) and should
leave nothing; anything it leaves is dropped.

- **With an owner that is an object** of `lib/oop.ps`, it runs as a method
  of that object: the fields are bare names, `self` is the object, and `def`
  of a field sets it. A tween's `/done` runs this way on the tween's target
  without your asking.
- **With no owner, or a plain dictionary as owner**, it runs as plain code
  would at the place the tick was sent from: none of the timeline's own
  names are in its way, and `def` defines where your program's `def` would.

```postscript
(lib/oop.ps) run
(lib/timeline.ps) run
/clock << >> /new Timeline send def

/Light Object << /level 0 /lit false /flash 0 >> classbegin
  /fadein   { << /of self /field /level /to 1 /ticks 10 /done { /lit true def } >> /play clock send pop } def
  /blinking { << /call { /flash 1 flash sub def } /every 2 /owner self /group /blink >> /play clock send pop } def
classend def
/a << >> /new Light send def   /b << >> /new Light send def
/fadein a send   /fadein b send   /blinking b send

/beats 0 def
1 { /beats beats 1 add def } /every clock send pop      % no owner: plain code, as if written here

5 /advanceby clock send
a /cancel clock send                     % everything a owns stops where it is
5 /advanceby clock send
{ level } a send =  { lit } a send =     % half way, and no /done for a cancelled tween
{ lit } b send =  { flash } b send =  beats =
/blink /busy? clock send =  /blink /cancel clock send  /pending clock send =
20 20 { level } a send 100 mul 10 rectfill showpage
```

```output
0.5
false
true
1
10
true
1
```

## When a callback fails

An error in a callback is held there. The tick goes on: the callbacks after
it still run, a repeating timer keeps its period, a tween still lands. The
operand stack is cut back to where a good callback leaves it and any
dictionary the callback left open is closed. The failure is counted and the
last one kept:

| Message | Stack | What it gives |
|---|---|---|
| `/failures` | `-- n` | how many callbacks have failed |
| `/failed` | `-- record\|null` | the last: `/tick`, `/id` (the play it came from), `/what` (`/call`, `/done`, `/via` or `/tween`), `/error` and `/command` |

That is right for a display that must keep going and wrong for a program
you are still writing, where a held error looks like an animation that
quietly does less. **While you write, make the timeline with `/strict
true`**: the error is then passed on to whoever sent the tick, once the
thing that failed is settled (a repeating timer is set again first). The
rest of that tick's work runs with the next tick, so the clock is good and
you can go on.

```postscript
(lib/oop.ps) run
(lib/timeline.ps) run
/clock << >> /new Timeline send def
1 { (first) = } /later clock send pop
1 { 1 0 div } /later clock send /bad exch def
1 { (third still runs) = } /later clock send pop
/advance clock send
/failures clock send =
/failed clock send dup /error get =  dup /id get bad eq =  /tick get =

/careful << /strict true >> /new Timeline send def
1 { nosuchword } /later careful send pop
{ /advance careful send } stopped =  $error /command get =
/ticks careful send =
0 0 /failures clock send 20 mul 8 rectfill showpage
```

```output
first
third still runs
1
undefinedresult
true
1
true
nosuchword
1
```

What cannot be put back: operands a callback popped that were not its own,
and a `save` it restored.

## A long step

A host that sleeps and wakes may hand over a great many ticks at once. The
clock always goes all the way, so it never falls behind the host, but the
work is bounded by `/catchup` (240 ticks unless you say): above that, the
clock passes over the excess first, without looking, and runs only the last
`/catchup` ticks one by one.

On the first tick it looks at, everything that was due in the part passed
over runs, in the order it was due:

- a timer set for a tick in there runs, once, late;
- a repeating timer runs **once** for the whole gap, not once a period, and
  its next turn is one period after that;
- a tween is put where it would be by now, and one that ended in there
  lands and runs its `/done`. A tween is in the order by its first tick, so
  its `/done` can run before a timer that was due while it was in flight.

`/skipped` is the count of ticks passed over, for a host that wants to know.

```postscript
(lib/oop.ps) run
(lib/timeline.ps) run
/clock << /catchup 5 >> /new Timeline send def
/beats 0 def   /dot << /x 0 >> def
1 { /beats beats 1 add def } /every clock send pop
<< /of dot /field /x /to 100 /ticks 50 >> /play clock send pop
30 /advanceby clock send
/ticks clock send =  /skipped clock send =  beats =  dot /x get =
newpath dot /x get 20 add 30 8 0 360 arc fill showpage
```

```output
30
25
5
60.0
```

A replay that needs every tick (rebuilding a state from tick zero) makes its
timeline with a `/catchup` as large as the replay.

## On a surface

A [`Surface`](canvas.md#a-surface-and-its-tick) runs input, then time, then
paint. `surface /attach clock send` puts the timeline in the time part: each
tick of the surface is then one tick of the timeline, after the surface's
input and before its paint. A canvas is an object, so its `/done` and owned
calls are methods of it. (`surface /release clock send` takes it out again.)

```postscript
(lib/oop.ps) run
(lib/canvas.ps) run
(lib/timeline.ps) run
/screen << /w 300 /h 120 /rate 30
           /draw { 0.1 0.12 0.2 setrgbcolor 0 0 w h rectfill } >> /new Surface send def
/ball << /x 20 /y 60 /w 20 /h 20 /clips false
         /draw { 1 0.7 0.3 setrgbcolor newpath 0 0 10 0 360 arc fill } >> /new Canvas send def
ball /adopt screen send

/clock << /rate 30 >> /new Timeline send def
screen /attach clock send                 % the surface's time part now ticks the clock
<< /of ball /field /x /to 280 /ticks 20 /ease /bounce-out
   /done { /alpha 0.5 def } >> /play clock send pop

10 { /advance screen send } repeat   /paint screen send
{ x round cvi } ball send =
10 { /tick screen send } repeat
{ x } ball send =  { alpha } ball send =  /ticks clock send =
showpage
```

```output
219
280
0.5
20
```

Give the timeline the surface's `/rate`, so that `/ticksof` and `/seconds`
mean the same on both. Several timelines may be attached to one surface;
they tick in the order they were attached.

## As a function of the tick

Some hosts keep nothing between frames: a pure psanim `scene` is run from
the same starting state for every frame, in any order. There a timeline is
used the other way round. Lay the tweens out once, never advance, and ask
for the picture at a tick:

`t /pose` puts every tweened field where the tweens laid out have it at tick
`t`, which may be a real number. It runs no timer and no `/done`, and
changes neither the clock nor the list. The same `t` gives the same fields,
whatever was posed before.

```postscript
(lib/oop.ps) run
(lib/timeline.ps) run
/plan << >> /new Timeline send def
/dot << /x 0 /r 4 >> def
[ << /of dot /field /x /to 200 /ticks 10 /ease /smooth >>
  << /of dot /field /r /to 12 /ticks 5 >> ] /play plan send pop

12 /pose plan send   dot /x get =  dot /r get =
5 /pose plan send    dot /x get =
12 /pose plan send   dot /x get =  dot /r get =     % the same again
2.5 /pose plan send  dot /x get =                   % between two ticks
/ticks plan send =
newpath dot /x get 20 add 60 dot /r get 0 360 arc fill
showpage
```

```output
200
7.2
100.0
200
7.2
31.25
0
```

A timeline is either advanced or posed. `/pose` on one that has been
advanced is refused: finished tweens have left its list, so it no longer
knows the whole plan.

## In psanim

psanim's build runs pscat 0.8.0, which does not carry `lib/timeline.ps` or
`lib/oop.ps` yet, so give it the repository as a read root.

**A stateful movie** (the program defines `step`): one `step` is one tick.
Set `/StepRate` to the timeline's rate.

```postscript partial
(lib/oop.ps) run
(lib/timeline.ps) run
/MvClock << /rate 30 >> /new Timeline send def
% ... objects, and what plays on MvClock ...
<< /Size [960 600] /Duration 8 /FPS 30 /StepRate 30 >> animation
/step  { /advance MvClock send } def      % with a surface: /advance on the surface it is attached to
/scene { MvDraw } def
```

**A pure movie** (no `step`): pose at the movie's time, then draw.

```postscript partial
/scene { globaltime 30 mul /pose MvClock send  MvDraw } def
```

```sh
psanim check --read-root . examples/timeline_board.ps
psanim render --read-root . examples/timeline_board.ps -o board.gif
```

Three things to keep in mind there:

- **psanim's words.** `now`, `dt`, `frame`, `after`, `ease`, `tween`,
  `wait`, `then`, `sequence`, `cascade` and `step` are psanim's. This
  library takes none of them: its messages are `/later`, `/every`, `/play`,
  and `/ease` and `/group` appear only as keys of a step's dictionary. A
  callback with no owner runs with none of the timeline's names in scope,
  so psanim's words are psanim's in it. Give your own top-level names a
  prefix (`MvClock`, not `clock`, which is psanim's too).
- **Loading twice is safe.** Code before `animation` runs twice in psanim.
  A second `(lib/timeline.ps) run` keeps the class. What your program plays
  before `animation` is played on a timeline it has just made, twice over,
  which comes to the same.
- **The same curves.** `tl-ease` and psanim's `ease` agree to the last
  digits for all thirty-five names, so a tween here and a `tween` there can
  share a screen.

## Limits and cost

- **Room.** `/capacity` (4096 unless you say) things may be waiting at once.
  A `/play` that would pass it is refused whole. It is there to stop a
  callback that plays without end, not to be tuned.
- **The clock** is a PostScript integer: 2,147,483,647 ticks, more than two
  years at 30 a second.
- **Moving the clock from its own callback** (`/advance`, `/advanceby`,
  `/advanceto`, `/pose`) is refused. A callback may play, set timers and
  cancel on its own timeline, and advance another.
- **No loops or reverses yet.** A repeating timer that plays a sequence
  each time does both.
- **`/clone`** copies a timeline with the records in its list shared: clone
  one only while nothing is waiting.
- **Steps.** Interpreter steps on pscat (`--max-steps`):

| What | Steps |
|---|---|
| Loading `lib/timeline.ps` after `lib/oop.ps` (once) | about 505,000 |
| Loading it again | about 500 |
| `/new Timeline` | about 900 |
| `/advance`, nothing waiting | about 350 (the send) |
| each tween in flight, a tick | about 155 (a number), 225 (a colour) |
| each thing waiting that is not due yet, a tick | none |
| each callback | about 600 with a repeat, a send to run it included |
| `/play` of one tween | about 1,500 to 2,000 |
| `/pose`, each tween | about 250 |

A tween costs about a quarter of painting the canvas it moves (about 700 steps).

## The names

Loading the library defines one class and two procedures; everything else is
a message.

| Name | What it is |
|---|---|
| `Timeline` | the class: `<< /rate 30 >> /new Timeline send` |
| `tl-ease` | `x /name -- y`: an easing curve's value |
| `tl-easings` | `-- array`: the thirty-five names |

Fields to set when a timeline is made: `/rate` (30), `/catchup` (240),
`/capacity` (4096), `/strict` (false).

| Message | Stack |
|---|---|
| `/advance` | `--` |
| `/advanceby` | `n --` |
| `/advanceto` | `tick --` |
| `/ticks` | `-- n` |
| `/seconds` | `-- s` |
| `/ticksof` | `seconds -- n` |
| `/play` | `step -- id` |
| `/later` `/every` | `ticks proc -- id` |
| `/cancel` | `x --` |
| `/cancelall` | `--` |
| `/busy?` | `x -- bool` |
| `/pending` | `-- n` |
| `/endtick` | `-- tick` |
| `/pose` | `t --` |
| `/failed` | `-- record\|null` |
| `/failures` `/skipped` | `-- n` |
| `/attach` `/release` | `surface --` |

`/describe` on a timeline lists these with a line each. It also lists the
timeline's working fields (`queue`, `tickn` and the rest); leave those to
the messages. Names starting `tl--` are the library's own and may change.

## Where next

- [`examples/live_frame.ps`](../../examples/live_frame.ps): a morning frame
  on all three libraries (canvases, events, a timeline), and
  [the page about it](https://pscatlabs.github.io/pscat/live-surfaces.html),
  with a film.
- [Objects in PostScript](objects.md): classes, `send` and blocks, which a
  timeline and its owners are built on.
- [Canvases](canvas.md): the surface whose tick a timeline is attached to,
  and the things most tweens move.
- [`examples/timeline_board.ps`](../../examples/timeline_board.ps), the
  departures board above: one file that pscat paints as a still or a strip
  and psanim plays as a clip.
- [`docs/design/timeline.md`](../design/timeline.md): the decisions and the
  reasons.
