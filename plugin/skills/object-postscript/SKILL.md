---
name: object-postscript
description: Write pscat PostScript with classes and messages using lib/oop.ps (classbegin, classend, send, self, super, traits, protocols, oop-sender, oop-bound, oop-advise, oop-trace), nested canvases that paint and hit-test themselves with lib/canvas.ps (Canvas, Surface, adopt, pick, tick), events for them with lib/events.ps (Events, ev-on, post, play, replay), and timers and eased tweens on a clock the host ticks with lib/timeline.ps (Timeline, play, later, every, cancel, advance). Use when several kinds of thing answer one request differently (shapes that draw themselves, widgets, invoice lines), when a thing keeps state between requests, when a screen is made of overlapping, turned or pressed parts (a clock, cards, a dashboard, a control panel that takes presses and keys), when a field must move over time or something must happen after a delay, or when a class must describe itself. Lists of plain records use functional-postscript; plain rendering uses the pscat skill.
---
<!-- Contributors: tests/skill_blocks.rs runs every postscript code fence under plugin/skills on a bare install and fails on any error. A fragment that cannot run alone is fenced as "postscript partial". -->

# Object-oriented PostScript

`lib/oop.ps` gives pscat NeWS-style classes: a class is a dictionary of
methods and field defaults, an object is a dictionary of field values, and
`send` runs a method with the object's fields as bare names. It is compiled
into builds of pscat's `main` made after 0.8.0 and is not in a release yet (on
a build without it `(lib/oop.ps) run` stops with `undefinedfilename`), so load
it with `(lib/oop.ps) run`. It also runs on Ghostscript. The full guide is
[objects.md](https://github.com/PSCatLabs/pscat/blob/main/docs/guides/objects.md);
the design is
[oop-postscript.md](https://github.com/PSCatLabs/pscat/blob/main/docs/design/oop-postscript.md).

## The calls

| Call | What it does |
|---|---|
| `/Name super fields classbegin ... classend def` | make a class; `Object` is the root; fields are a dictionary of defaults (or an array of names, default `null`) |
| `fields /new Class send` | make an object; `/init` runs after the fields are filled |
| `args /selector obj send` | run a method; arguments go below the selector |
| `{ ... } obj send` | run a block as a method of `obj` |
| `self`, `/m super send`, `/m self send` | inside a method: the receiver; the inherited `m`; a call of `m` (compiled to a bare call) |
| `/sel (effect) (summary) oop-doc` | in a class body: declare a message's stack effect |
| `[ traits ] oop-uses`, `[ protocols ] oop-implements` | in a class body: take in traits, claim protocols (checked at `classend`) |
| `/T fields oop-traitbegin ... oop-traitend def` | a trait: methods and the fields they need |
| `/P << /sel (effect) >> oop-protocol def`, `v P oop-conforms?` | a protocol, and the structural test for any value |
| `array /sel oop-sender fp-each` (or `fp-map`, `fp-fold`) | send to each object of a list; a selector name only |
| `/sel obj oop-bound`, `{ ... } obj oop-bound` | a procedure that keeps its receiver, for a callback run later |
| `/New Class /sel { counter aop-count } oop-advise def` | a decorated subclass; the decorator is `( method -- wrapper )` |
| `true oop-trace`, `true oop-checked` | print every send through `aop-trace`; hold sends to their declared effects |
| `[ /now /dt ] oop-reserve` | a host's prelude: no field, method or selector may take these names (refused when the class, trait or protocol is closed) |

Every object answers `/class /classname /superclasses /understands?
/instanceof? /describe /clone /with`; `/describe` prints the class, its
fields and its messages with their declared effects. `oop-object?` and
`oop-class?` test any value. `lib/functional.ps` and `lib/aspect.ps` are
needed only for `oop-sender`'s callbacks, `oop-advise` and `oop-trace`; load
them first.

## The pattern

Define the kinds, make the objects, send one message. Each shape answers
`/outline`; `/draw` is inherited.

```postscript
(lib/functional.ps) run
(lib/oop.ps) run

/Shape Object << /x 0 /y 0 /ink [0.2 0.3 0.6] >> classbegin
  /outline { } def
  /draw { gsave x y translate newpath outline ink aload pop setrgbcolor fill grestore } def
classend def
/Disc Shape << /r 40 >> classbegin
  /outline { 0 0 r 0 360 arc closepath } def
classend def
/Box Shape << /side 70 >> classbegin
  /outline { 0 0 moveto side 0 rlineto 0 side rlineto side neg 0 rlineto closepath } def
classend def

/scene [
  << /x 120 /y 300 /r 50 /ink [0.9 0.6 0.1] >> /new Disc send
  << /x 240 /y 270 >> /new Box send
  << /x 380 /y 300 /r 30 >> /new Disc send
] def
scene /draw oop-sender fp-each
scene { /classname exch send 20 string cvs = } fp-each     % Disc Box Disc
showpage
```

## Objects that move

An actor keeps its own state and answers `/step` (`dt --`, move on) and
`/draw` (paint as you are now); a cast is a list of them, and the frame loop
is two lines. It is the pattern for an animation or a live display.

```postscript
(lib/functional.ps) run
(lib/oop.ps) run

/Dot Object << /x 40 /y 300 /vx 90 /vy 0 >> classbegin
  /step { dup vx mul x add /x exch def  dup vy mul y add /y exch def
          -300 mul vy add /vy exch def  y 20 lt { /y 20 def /vy vy neg 0.8 mul def } if } def
  /draw { newpath x y 8 0 360 arc fill } def
classend def

/cast [ << /y 320 >> /new Dot send  << /x 90 /vx 50 /vy 120 >> /new Dot send ] def
/tick  { cast { 1 30 div exch /step exch send } fp-each } def
/paint { cast /draw oop-sender fp-each } def
0 1 5 { pop 8 { tick } repeat paint } for
showpage
```

Real ones to copy: `examples/oop_psanim/` in the repository has
[cast.ps](https://github.com/PSCatLabs/pscat/blob/main/examples/oop_psanim/cast.ps)
(four actors, four ways of keeping state) and
[desk.ps](https://github.com/PSCatLabs/pscat/blob/main/examples/oop_psanim/desk.ps)
(windows, events as dictionaries, a button). Each file plays its own loop on
pscat and is a clip in psanim. How the host treats state decides whether the
actors work:

- **Fresh each frame** (a pure movie, psanim's default; pscat's `/redraw`):
  every change is rolled back before the next frame, so objects can only
  describe the scene at time `t`. Nothing may accumulate.
- **Stateful, in order** (the program defines `step`): the host keeps what
  `step` changes and rolls back what `scene` changes. Send `/step` in `step`
  and `/draw` in `scene`.
- **Replayed from a seed** (a host with no memory between calls rebuilds the
  state from tick zero): keep `/step` deterministic, with a fixed `dt`, `rand`
  seeded by `srand`, no wall clock (`realtime`, `usertime`), and no change made
  in `/draw`.

## Canvases: nested parts that are painted and pressed

`lib/canvas.ps` (load it after `lib/oop.ps`) is for a screen whose parts
overlap, turn, clip each other or are pressed: a clock, cards, dials, a
dashboard. A canvas has a place in its parent (`x y angle sx sy`), a shape
(any path, the box `0 0 w h` by default), a drawing and kids; the tree
paints back to front with each canvas clipped to its shape, and `/pick`
finds the top canvas at a point by the same shapes. `/draw`, `/shape` and
`/handler` are fields holding procedures that run as methods of the canvas.
Like `lib/oop.ps` it is in builds of `main` made after 0.8.0 and not in a
release yet. The guide is
[canvas.md](https://github.com/PSCatLabs/pscat/blob/main/docs/guides/canvas.md).

```postscript
(lib/oop.ps) run
(lib/canvas.ps) run

/screen << /w 400 /h 240 /rate 30
           /draw { 0.1 0.12 0.22 setrgbcolor 0 0 w h rectfill } >> /new Surface send def
/dial << /x 120 /y 120 /w 160 /h 160 /tag (dial)
         /shape { 0 0 80 0 360 arc closepath }               % a disc about the origin
         /draw  { 0.95 0.92 0.85 setrgbcolor -80 -80 160 160 rectfill } >> /new Canvas send def
/hand << /w 6 /h 70 /clips false /tag (hand)
         /draw { 0.9 0.4 0.25 setrgbcolor -3 0 6 70 rectfill } >> /new Canvas send def
/chip << /x 300 /y 120 /w 120 /h 44 /angle 8 /tag (chip) /props << /lit false >>
         /shape { -60 -22 moveto 120 0 rlineto 0 44 rlineto -120 0 rlineto closepath }
         /draw  { /lit /prop self send { 0.96 0.68 0.37 } { 0.3 0.3 0.5 } ifelse setrgbcolor -60 -22 120 44 rectfill }
         /handler { pop /lit /lit /prop self send not /setprop self send true }
      >> /new Canvas send def
hand /adopt dial send   dial /adopt screen send   chip /adopt screen send

/time /sweep { pop { /angle angle 6 sub def } hand send } /on screen send   % runs every tick
/press {                                  % ( x y -- ) offer a press to the top canvas, then its parents
  /pick screen send dup null eq { pop } {
    /path get dup length 1 sub -1 0 { 1 index exch get << /Name /Down >> exch /handle exch send { exit } if } for pop
  } ifelse
} def

10 { /advance screen send } repeat        % input, then time: ten ticks, no painting
300 120 press                             % the chip takes it
/paint screen send                        % the tree, back to front
146 135 /pick screen send /canvas get { tag } exch send =   % a point on the turned hand
{ angle } hand send =   /lit /prop chip send =
showpage
```

```output
hand
-60
true
```

- **Tree:** `kid /adopt parent send`, `kid index /insert parent send`,
  `/detach`, `/tofront`, `/toback`; `/canvases` lists a tree in paint order,
  `/tree` prints it. A canvas cannot go inside itself.
- **Fields to set:** `visible`, `alpha` (below 1 fades the canvas and its
  kids as one picture), `clips false` (draw outside the shape), `pickable
  false`, `tag`, `xform` (a matrix).
- **Points:** `/toparent`, `/fromparent`, `/toroot`, `/fromroot`; `/pick`
  answers `<< /canvas /x /y /path >>` or null, `/pickall` every canvas at the
  point, top first.
- **Surface:** `phase key proc /on surface send` with `/input`, `/time` or
  `/paint` (each proc takes the surface) or `/tree` (`surface canvas what`).
  `/advance` runs input then time; `/paint` paints; `/tick` does both. In
  psanim: `/advance` in `step`, `/paint` in `scene`.
- **A class of canvas** overrides `/outline`, `/content` and `/handle`:
  `/Card Canvas << /title () >> classbegin /content { ... } def classend def`.
- **`def` in a `/draw` sets fields only:** `/draw { /r 5 def ... }` is
  `oop: undeclared field /r`. Keep values on the stack, or wrap the part
  that needs names (or calls a `lib/` procedure) in `{ ... } oop-scratch`.
- **A `/draw` cannot move the kids:** its matrix, clip and colour end with
  it. Place a kid with its own `x y angle sx sy`.
- **A failed drawing** leaves the graphics state as `/paint` found it and
  passes the error on; `cv-failed` is the canvas that failed.

## Events: presses, keys and messages for canvases

`lib/events.ps` (load it after `lib/canvas.ps`) delivers input to a tree of
canvases. An event is a dictionary with a `/Name`; a canvas says what it
wants with an interest (`canvas key template proc ev-on`); one `Events`
object per surface queues events and delivers them in the surface's input
phase, to the canvas under the point and its parents, to the canvas with the
focus, or to everyone who wants a name. It is in builds of `main` made after
0.8.0 and not in a release yet. The guide is
[events.md](https://github.com/PSCatLabs/pscat/blob/main/docs/guides/events.md).

```postscript
(lib/oop.ps) run
(lib/canvas.ps) run
(lib/events.ps) run

/screen << /w 400 /h 200 /draw { 0.1 0.12 0.22 setrgbcolor 0 0 w h rectfill } >> /new Surface send def
/button << /x 40 /y 70 /w 120 /h 60 /tag (button)
           /draw { 0.96 0.68 0.37 setrgbcolor 0 0 w h rectfill } >> /new Canvas send def
/meter  << /x 220 /y 70 /w 140 /h 60 /tag (meter) /props << /level 0 >>
           /draw { 0.3 0.3 0.5 setrgbcolor 0 0 w h rectfill
                   0.15 0.54 0.51 setrgbcolor 0 0 /level /prop self send 28 mul h rectfill } >> /new Canvas send def
button /adopt screen send   meter /adopt screen send
/ev << /surface screen >> /new Events send def

% a press on the button posts an event of the program's own; the meter wants it
button /press << /Name /Down >> { /Events get << /Name /More /Data 2 >> exch /post exch send true } ev-on
meter  /more  << /Name /More >> { /Data get /level /prop self send add /level exch /setprop self send true } ev-on

% scripted input: [ tick event ] entries. The same script always gives the same result.
[ [ 1 << /Name /Down /X 60 /Y 90 >> ]  [ 2 << /Name /Down /X 300 /Y 90 >> ]  [ 4 << /Name /Down /X 100 /Y 100 >> ] ]
/play ev send
6 { /advance screen send } repeat          % each tick delivers what is waiting, then time moves
/paint screen send
/level /prop meter send =
/delivered ev send { dup 0 get 2 string cvs print ( ) print dup 1 get /Name get 6 string cvs print ( ) print
                     2 get dup null eq { pop (-) } { { tag } exch send } ifelse = } forall
/errors ev send length =
showpage
```

```output
4
1 Down button
2 More meter
2 Down -
4 Down button
5 More meter
0
```

- **An event:** `/Name` always; `/X` `/Y` make it a pointer event (delivered
  by `/pick`); `/Key` with no point makes it a key event (delivered to the
  focus); anything else is a broadcast to every canvas that wants it.
- **A template:** every key must match; `null` matches anything, an array
  any one of its elements: `<< /Name [ /Down /Up ] /Button null >>`.
- **A handler** is `event -- bool`, run as a method of its canvas; `true`
  means taken. Its copy has `/X` `/Y` in the canvas's own space, `/RootX`
  `/RootY`, `/Target`, `/Tick` and `/Events`.
- **Order:** the canvas under the point first, then its parents;
  `canvas key ev-first` makes a parent's interest run before its kids.
  Nothing falls through to a sibling underneath: a decoration on top that
  should not stop a press is `/pickable false`.
- **Drag and keys:** in a handler, `dup /Events get self exch /grab exch
  send` sends every pointer event to this canvas until `/release`; `/focus`
  does the same for key events.
- **Post, do not call:** a handler that wants to tell another canvas
  something posts an event; it is delivered on the next tick. `/deliver`
  inside a handler is an error.
- **A handler that fails** costs one event: the stacks and graphics state
  are put back, a line is printed, `/errors ev send` has the record, and the
  rest are still delivered. `<< /surface s /strict true >>` raises instead.
- **Replay:** `/delivered ev send` is the log; `/replay` on a tree built the
  same way delivers the same events at the same ticks.
- `ev-want` (no procedure) sends the event to the canvas's `/handle`: use it
  in a class's `/init`, and override `/handle`.

## Timelines: timers and tweens on a clock you tick

`lib/timeline.ps` (load it after `lib/oop.ps`; it needs nothing else) moves
fields over time and runs procedures at given ticks. Time is a count of whole
ticks that only the host moves, so the same ticks give the same state on
pscat, on Ghostscript and in psanim. A tween's target is any dictionary or
object: a canvas, a widget, a plain record. The full guide is
[timeline.md](https://github.com/PSCatLabs/pscat/blob/main/docs/guides/timeline.md).

```postscript
(lib/oop.ps) run
(lib/timeline.ps) run
/clock << /rate 30 /strict true >> /new Timeline send def   % strict while you write: errors reach you

/Card Object << /y 0 /fade 0 /shown false >> classbegin
  /reveal {                               % a sequence: rise, wait, then fade in; /done is a method of the card
    [ << /of self /field /y /to 100 /ticks 12 /ease /back-out >>
      6
      << /of self /field /fade /to 1 /ticks 9 /done { /shown true def } >>
    ] /play clock send pop
  } def
  /draw { 1 fade sub setgray 40 y 120 60 rectfill } def
classend def
/card << >> /new Card send def
/reveal card send

/beats 0 def
10 { /beats beats 1 add def } /every clock send /pulse exch def   % every 10 ticks, until cancelled
15 { (half way) = } /later clock send pop                         % once, 15 ticks on

27 { /advance clock send } repeat         % the host: one tick each
{ y } card send =  { shown } card send =  beats =
card /busy? clock send =                  % nothing of the card's is left
pulse /cancel clock send                  % by id; also by owner (card /cancel) or group name
/draw card send showpage
```

```output
half way
100
true
2
false
```

- **A step** for `/play`: a tween `<< /of obj /field /x /to v /ticks n >>`
  (optional `/from /ease /delay /done /owner /group`; `/via proc` with `/from`
  in place of `/of` and `/field`), a procedure (a call), a whole number (a
  pause), an array (one after another), `<< /together [ ... ] >>` (side by
  side). `/to` is a number or an array of numbers. An unknown key is refused.
- **Timers:** `ticks proc /later`, `ticks proc /every`; both answer an id.
- **The clock:** `/advance` (one tick), `n /advanceby`, `tick /advanceto`,
  `/ticks`, `/seconds`, `seconds /ticksof`. From a host's own time:
  `t /ticksof clock send /advanceto clock send`.
- **Cancel** by id, group name or owner: `x /cancel`; `/cancelall`;
  `x /busy?`; `/pending`; `/endtick`. A cancelled tween stays where it is
  and runs no `/done`.
- **Order:** on one tick, by the tick each thing was due and then the order
  it was set. Nothing runs on the tick it is set, so a timer for 0 ticks runs
  on the next.
- **Callbacks** with an object as owner run as its method (fields bare,
  `def` sets them); a tween's owner is its target. With no owner they run as
  plain code. An error is held, counted (`/failures`, `/failed`) and the tick
  goes on, unless the timeline is `/strict true`.
- **Easing** is psanim's thirty-five names: `/linear /smooth /spring /hold`
  and `/quad /cubic /quart /quint /sine /expo /circ /back /elastic /bounce`
  with `-in`, `-out`, `-inout`. `x /cubic-out tl-ease` gives a value.
- **With a surface:** `screen /attach clock send`, and each tick of the
  surface is a tick of the clock, between its input and its paint.
- **In psanim:** `/step { /advance clock send } def` in a stateful movie; in
  a pure one never advance, and start `scene` with
  `globaltime 30 mul /pose clock send`. Call the timeline `MyClock`, not
  `clock`, there: `clock` is psanim's word.
- **A long step** (`100000 /advanceby`) runs only the last `/catchup` (240)
  ticks one by one; a repeating timer fires once for the gap.

## Mistakes to avoid

- A field is not a message: `/r obj send` is `oop: Disc does not understand
  /r`. Add a getter (`/radius { r } def`) or send a block (`{ r } obj send`).
- A name that is a PostScript operator (`get`, `max`, `count`, `begin`,
  `loop`) cannot be a field or a method (`oop: /get is an operator name,
  choose another`). Names starting `oop-`, `clone`, `with`, `class`, `new`,
  `init` and the other `Object` messages cannot be fields either.
- `def` in a method sets a declared field only: `/oops 3 def` for a name that
  is not a field is `oop: undeclared field /oops defined in a method of C`.
  Use `store` for a field inside a local dictionary. A library procedure
  that keeps working names with `def` (artkit, pagekit, fontkit, most of
  `lib/`) is called inside `{ ... } oop-scratch`, which gives it a dictionary
  of its own; a field `def` inside that body is lost, so wrap only the call.
  In advice, a `def` or a `store` of a name defined nowhere is the same
  error: keep the advice's own variables in a global you defined first.
- `oop-sender` takes only a selector name (`/draw`), never a block; for
  anything else write the callback `{ /amount exch send 2 mul }`.
  `oop-bound` takes a name or a block. `fp-map` wants one result per call and
  `fp-each` none, or `fp-callback-stack-effect`.
- A field or method named like a word the host defines (psanim's `now`, `dt`,
  `frame`, `width`, `height`, `span`, `backdrop`, `ground`, `note`) hides that
  word inside the object's methods (and the plain procedures they call), with
  no error: the library refuses operator names and field names an `Object`
  message uses, and a host's words only once the host names them:
  a host names its words with `[ /now /dt /ground ] oop-reserve` before any
  class is defined (psanim's prelude will); a class that takes one is then
  refused at `classend` (`oop: /ground is reserved by the host, choose
  another for a field or method`). Without that, pick specific names
  (`/sparkGround`, not `/ground`), and for global procedures too.
- A field that holds a procedure runs when named (as a `Button`'s `action`
  does): store it with `/action { ... }` in the fields and fetch it as data
  with `self /action get`. Inside a method a `def` is a field `def`, so a
  procedure run that way changes an existing global with `store`.
- Give fields specific names (`/tankLevel`, not `/n`): a method's fields are
  in scope for every procedure it calls, so a global procedure that reads a
  global `n` reads the field instead.
- A procedure a method builds and returns runs later with no receiver: wrap
  it with `oop-bound` or send to it.
- `restore` inside a method of an earlier `save` is an error; keep `save` and
  `restore` on the same side of a send.
- Composite defaults (an array, a dictionary) are shared by every instance,
  and `/clone` and `/with` are shallow; replace them in `/init`.
- `exit` in a method cannot leave the caller's loop (`invalidexit`).
- Checked mode and `oop-trace` skip a self send the compiler turned into a
  bare call; `oop-trace` needs `lib/aspect.ps` loaded first.
- Defining a class under `true setglobal` fails on Ghostscript.
- A send costs about 300 steps (a self send, 2): keep per-pixel inner loops
  in plain procedures.

Errors are `undefined` with the library's message as the offending command, so
the error line of an unhandled one is the message, and `$error /command get` reads it in a
handler.

Guide: [Objects in PostScript](https://github.com/PSCatLabs/pscat/blob/main/docs/guides/objects.md).
