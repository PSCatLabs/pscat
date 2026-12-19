# Canvases: nested surfaces that paint and hit-test themselves

`lib/canvas.ps` gives a PostScript program a tree of **canvases**. A canvas
is an object with a place in its parent (a position, a turn, a scale, or any
matrix), a shape (any path), a drawing, and kids. The tree paints itself back
to front with each canvas clipped to its shape, and it answers "what is at
this point?" by the same shapes under the same transforms, so what a press
hits is what the eye sees there. A root canvas with a tick, the `Surface`,
runs input, then time, then paint, in that order, every time.

It is what a clock face, a card, a dial, a gauge or a whole picture-frame
screen is made of when the parts overlap, turn, clip each other and have to
be pressed. It is pure Level 2 PostScript on [`lib/oop.ps`](objects.md): no
windows, no off-screen images, no engine support, and the same file runs on
Ghostscript and inside psanim.

![A picture frame screen at dusk: a round clock whose dial has a half-round window showing a moon, three tilted overlapping cards for weather, an agenda and music, and three switches](../../gallery/specimens/canvas_frame.png)

*[`examples/canvas_frame.ps`](../../examples/canvas_frame.ps): every part is
a canvas. The clock is a disc; the window in its dial clips a wheel that the
hour turns; each hand is a turned canvas; the cards overlap and a press brings
one forward; a notice, a glow and a pointer are in the tree but hidden.*

`lib/canvas.ps` is not in a release yet: it is in builds of `main` made after
0.8.0. On a build without it `(lib/canvas.ps) run` stops with an
`undefinedfilename` error.

Every example here runs under `pscat --headless --lint-strict`, and a block
followed by an `output` block prints exactly that text (a test checks both).
The design and the reasons are in
[`docs/design/live-canvas.md`](../design/live-canvas.md).

## A first tree

```postscript
(lib/oop.ps) run
(lib/canvas.ps) run

/face << /x 60 /y 60 /w 160 /h 160
         /shape { 80 80 80 0 360 arc closepath }                % any path: here a disc
         /draw  { 0.96 0.93 0.86 setrgbcolor 0 0 w h rectfill } % clipped to the shape
      >> /new Canvas send def
/hand << /x 80 /y 80 /w 8 /h 70 /angle -60 /clips false
         /draw { 0.1 0.14 0.24 setrgbcolor -4 0 8 70 rectfill } >> /new Canvas send def
hand /adopt face send                    % the hand is now a kid of the face

/paint face send                         % the face, then the hand over it
/tree face send                          % one line a canvas
showpage
```

```output
Canvas at 60 60 size 160 160
  Canvas at 80 80 size 8 70 angle -60 unclipped
```

A canvas made with `/new Canvas` needs no class of its own. Three of its
fields hold procedures, and each runs **as a method of its canvas**: the
fields are bare names in it (`w`, `h`, `angle`), `self` is the canvas, and
`def` of a field sets it.

| Field | Default | What it is |
|---|---|---|
| `x` `y` | 0 0 | where this canvas's origin sits, in its parent's space |
| `angle` | 0 | degrees, counter-clockwise, about that origin |
| `sx` `sy` | 1 1 | scale, about that origin |
| `xform` | null | a matrix applied first, for a skew or anything else |
| `w` `h` | 100 100 | the size of the default shape, the box `0 0 w h` |
| `shape` | null | a procedure that adds the shape to the current path |
| `draw` | null | a procedure that draws the canvas's own picture, under its kids |
| `handler` | null | a procedure `event -- bool` that answers [`/handle`](#taking-events) |
| `visible` | true | false: not painted and not hit, nor anything under it |
| `alpha` | 1 | below 1 the canvas and its kids fade as one picture |
| `clips` | true | false: the drawing and the kids may reach outside the shape |
| `pickable` | true | false: never the answer to a pick; its kids still are |
| `tag` | null | a name or string of your own, shown by `/tree` |
| `props` | null | values kept by `/setprop` |
| `kids` `parent` | `[ ]` null | the tree: read them, change them with the messages below |

Read a field with a block, `{ kids } face send`, and set one the same way,
`{ /angle 30 def } hand send`. A field name that does not exist is refused by
name, at `/new` and in a block.

What a `/draw` does to the matrix, the clip, the colour or any other part
of the graphics state ends with it, as if it were wrapped in `gsave` and
`grestore`: the kids are placed by the canvas's fields and nothing else, so
they are painted where `/pick` and `/toroot` say they are. To move the kids,
set `x`, `y`, `angle`, `sx`, `sy` or `xform`.

Because a `/draw` runs as a method, `def` in it sets fields only:
`/draw { /r 5 def ... }` stops with `oop: undeclared field /r defined in a
method of Canvas`. Keep working values on the stack, or wrap the part that
needs names in `{ ... } oop-scratch`, which gives it a dictionary of its own
(a library procedure that uses `def` inside, as most of `lib/` does, needs
the same wrapper). Do not give a field a new value inside `oop-scratch`: it
is lost with the dictionary.

## Places and coordinates

A canvas's shape and drawing are in its own space. Its place in the parent
is: move to `x y`, turn by `angle`, scale by `sx sy`, then `xform`. To turn a
canvas about its middle, put `x y` at the middle and draw the shape around
`0 0`. Points convert in both directions, at one level or all the way:

```postscript
(lib/oop.ps) run
(lib/canvas.ps) run
/Helvetica findfont 11 scalefont setfont
/say { 72 exch moveto show } def                       % ( string y -- )
/pair { exch round cvi 8 string cvs print ( ) print round cvi = } def

/card << /x 200 /y 100 /angle 90 >> /new Canvas send def
/chip << /x 10 /y 0 /sx 2 /sy 2 >> /new Canvas send def
chip /adopt card send

5 5 /toparent chip send pair                           % one level up
5 5 /toroot chip send pair                             % all the way up
190 120 /fromroot chip send pair                       % and back down
/rootmatrix chip send 5 5 3 -1 roll transform pair     % the same map, as a matrix
(a chip in a turned card) 700 say showpage
```

```output
20 10
190 120
5 5
190 120
```

`/placement` is the matrix from a canvas to its parent and `/rootmatrix` the
one from a canvas to the space the root sits in; both are new matrices each
time, and the way back is the inverse: `/rootmatrix c send matrix
invertmatrix` is the map `/fromroot` applies. None of these reads the current matrix. A canvas scaled to 0, or with
an `xform` that flattens, has no way back, and `/fromparent` and `/fromroot`
say so by name.

## Shape, clip and fade

The shape does three jobs: it clips the canvas's drawing, it clips the kids,
and it is what a press is tested against. `/clips false` keeps only the last:
use it for a hand that reaches out of its own box, or for a group that is
just a place to hang kids.

`/alpha` below 1 fades the canvas and everything under it as one picture
(pscat's [`begingroup`](painting.md)), so two overlapping kids are no darker
where they overlap. Ghostscript has no such group and paints the canvas
solid. `/alpha 0` paints nothing and can still be pressed: a hot zone.

```postscript
(lib/oop.ps) run
(lib/canvas.ps) run
/ink { 0.15 0.2 0.45 setrgbcolor 0 0 w h rectfill } def
/group << /x 80 /y 500 /w 260 /h 140 /alpha 0.4
          /shape { 0 0 moveto 260 0 lineto 200 140 lineto 60 140 lineto closepath } >> /new Canvas send def
<< /x 30 /y 20 /w 120 /h 90 /draw //ink >> /new Canvas send /adopt group send
<< /x 110 /y 40 /w 120 /h 90 /draw //ink >> /new Canvas send /adopt group send
/paint group send
showpage
```

## Order and ownership

A canvas has at most one parent. The last kid is on top.

| Message | Stack | What it does |
|---|---|---|
| `/adopt` | `kid --` | take a canvas as the top kid; it leaves its old parent first |
| `/insert` | `kid index --` | take it as kid number `index` (0 is the back); moves it if it is already a kid; an index out of range is clamped |
| `/detach` | `--` | leave the parent; the canvas keeps its own kids |
| `/tofront` `/toback` | `--` | move above or below every sibling |
| `/root` | `-- canvas` | the top of this canvas's tree |
| `/lineage` | `-- array` | the canvases from the root down to this one |
| `/canvases` | `-- array` | this canvas and all under it, in paint order, hidden ones too |

A canvas cannot be put inside itself or inside a canvas under it; the attempt
is an error and changes nothing. The `kids` array is replaced on every
change and never written into, so an array you read earlier is a snapshot
and is safe to loop over while the loop changes the tree.

```postscript
(lib/oop.ps) run
(lib/canvas.ps) run
/Helvetica findfont 11 scalefont setfont 72 700 moveto (three cards) show
/names { { { tag } exch send print ( ) print } forall (\n) print } def
/desk << /w 400 /h 300 /tag (desk) >> /new Canvas send def
[ (a) (b) (c) ] { << /tag 3 -1 roll >> /new Canvas send /adopt desk send } forall
{ kids } desk send names
{ kids } desk send 0 get /tofront exch send
{ kids } desk send names
/canvases desk send names
{ desk /adopt { kids } desk send 0 get send } stopped { $error /command get = } if
showpage
```

```output
a b c 
b c a 
desk b c a 
canvas: a canvas cannot go inside itself or inside a canvas under it
```

## What is at a point

`/pick` takes a point and gives the top canvas there, or null. The point is
in the space the receiver sits in: for a root at `0 0`, the root's own
coordinates. The answer is a dictionary:

| Key | Value |
|---|---|
| `/canvas` | the canvas hit |
| `/x` `/y` | the point, in that canvas's own space |
| `/path` | the canvases from the receiver down to the one hit |

`/pickall` gives every canvas at the point, the top one first, each as a
dictionary of the same kind. That is the order an event falls through: a
canvas that does not want it leaves it to the next.

The rules follow the painting. A kid is asked before its parent and the top
kid first. A point outside a clipping canvas's shape reaches none of its
kids. A hidden canvas is not hit, nor is one scaled to nothing. The test is
the shape (PostScript's `infill`), not the box, and it is good to a sixteenth
of a unit whatever the page's resolution. `/pick` does not read the current
matrix, so it gives the same answer in a `step` procedure, in a `scene` and
in a test.

```postscript
(lib/oop.ps) run
(lib/canvas.ps) run
/who { dup null eq { pop (nothing) } { /canvas get { tag } exch send } ifelse = } def
/root << /w 400 /h 300 /tag (root) >> /new Canvas send def
/dial << /x 100 /y 100 /w 100 /h 100 /tag (dial)
         /shape { 50 50 50 0 360 arc closepath }
         /draw { 0.9 setgray 0 0 w h rectfill } >> /new Canvas send def
/knob << /x 50 /y 50 /w 40 /h 10 /angle 45 /tag (knob)
         /draw { 0.2 setgray 0 0 w h rectfill } >> /new Canvas send def
knob /adopt dial send  dial /adopt root send
/paint root send
150 150 /pick root send who              % the middle of the dial: the knob starts there
130 150 /pick root send who              % beside the knob
104 104 /pick root send who              % the corner of the dial's box is not the disc
500 150 /pick root send who
165 165 /pick root send dup /x get round cvi = /path get length =
showpage
```

```output
knob
dial
root
nothing
21
3
```

To change the test for a class of canvas, override `/hits?`
(`lx ly -- bool`, a point of the canvas's own space).

## Taking events

This library does not define events. [`lib/events.ps`](events.md) does:
a queue, interests, delivery by hit test and focus, and a log that replays.
This section is what that delivery is built from, for a program that wants
its own. `/handle` offers one event to one canvas and
says whether it was taken: it runs the canvas's `/handler` procedure with the
event, or answers false. `/setprop` and `/prop` keep a value on a canvas for
a program that cannot add a field, such as the names of the events it wants.

A press that goes to the top canvas and then up to its parents, until one
takes it:

```postscript
(lib/oop.ps) run
(lib/canvas.ps) run
/press {                                 % ( x y root -- ) offer /Down along the path, from the top
  /pick exch send dup null eq { pop } {
    /path get dup length 1 sub -1 0 {
      1 index exch get << /Name /Down >> exch /handle exch send { exit } if
    } for pop
  } ifelse
} def
/panel << /w 300 /h 200 /tag (panel)
          /draw { 0.92 setgray 0 0 w h rectfill }
          /handler { pop (the panel took it) = true } >> /new Canvas send def
/light << /x 40 /y 40 /w 60 /h 60 /tag (light)
          /props << /lit false >>
          /draw { /lit /prop self send { 1 0.8 0.2 } { 0.4 0.4 0.4 } ifelse setrgbcolor 0 0 w h rectfill }
          /handler { pop /lit /lit /prop self send not /setprop self send (the light flipped) = true }
       >> /new Canvas send def
/label << /x 140 /y 40 /w 100 /h 60 /tag (label) >> /new Canvas send def     % no handler
light /adopt panel send  label /adopt panel send
60 60 panel press
160 60 panel press                       % the label takes nothing, so its parent is asked
/paint panel send
showpage
```

```output
the light flipped
the panel took it
```

## A surface and its tick

A `Surface` is a canvas for the root of a tree, with a tick. One tick has
three parts, always in this order:

1. **input**: the procedures registered under `/input` run (an event queue
   is delivered here);
2. **time**: the procedures under `/time` run (timers, easing, anything that
   moves);
3. **paint**: the tree is painted, then the procedures under `/paint` run
   (a pointer, a status line).

`/advance` does the first two and counts the tick. `/paint` does the third.
`/tick` does all three. The split is what a host needs that calls a `step`
and a `scene` separately, as psanim does. Ticks are whole numbers
(`/ticks`); `/seconds` is the ticks divided by the surface's `/rate`, so two
hosts that tick the same number of times are in the same state. A tick is
counted before its procedures run: if one fails, the tick still counts, the
procedures after it in that tick do not run, and the error goes to the
caller.

| Message | Stack | What it does |
|---|---|---|
| `/on` | `phase key proc --` | register `proc` under `/input`, `/time`, `/paint` or `/tree`; registering a key again replaces its procedure and keeps its turn |
| `/off` | `phase key --` | take it out |
| `/advance` | `--` | count a tick; run input, then time |
| `/paint` | `--` | paint the tree; run the paint procedures |
| `/tick` | `--` | `/advance`, then `/paint` |
| `/ticks` `/seconds` | `-- n` | the ticks advanced; the same as seconds at `/rate` ticks a second |

A procedure under `/input`, `/time` or `/paint` is called with the surface.
One under `/tree` is called with the surface, a canvas and what happened to
it, whenever the tree under the surface changes: `/adopted` (after it
joined), `/detaching` (before it leaves, so it still has its parent) or
`/reordered`. Procedures in a phase run in the order they were first
registered.

```postscript
(lib/oop.ps) run
(lib/canvas.ps) run
/screen << /w 300 /h 120 /rate 10
           /draw { 0.1 0.12 0.2 setrgbcolor 0 0 w h rectfill } >> /new Surface send def
/ball << /x 20 /y 60 /w 20 /h 20 /clips false
         /draw { 1 0.7 0.3 setrgbcolor newpath 0 0 10 0 360 arc fill } >> /new Canvas send def
ball /adopt screen send
/time /roll { pop { /x x 12 add def } ball send } /on screen send
/input /knock { /ticks exch send 3 eq { (knock at tick 3) = } if } /on screen send
5 { /advance screen send } repeat        % five ticks of state, no painting
/paint screen send
/ticks screen send =  /seconds screen send =  { x } ball send =
showpage
```

```output
knock at tick 3
5
0.5
80
```

## A class of canvas

When several canvases share a shape or a behaviour, make a class. A subclass
overrides `/outline` (the shape), `/content` (the drawing) or `/handle` (the
events), and adds fields; everything else is inherited.

```postscript
(lib/oop.ps) run
(lib/canvas.ps) run
/Pill Canvas << /lit false /word () >> classbegin
  /outline {                             % a box with round ends, about the canvas's origin
    newpath h 2 div w -2 div add 0 h 2 div 90 270 arc
    w 2 div h 2 div sub 0 h 2 div 270 90 arc closepath
  } def
  /content {
    lit { 0.96 0.68 0.37 } { 0.22 0.22 0.38 } ifelse setrgbcolor newpath outline fill
    lit { 0.1 } { 0.8 } ifelse setgray /Helvetica-Bold findfont 13 scalefont setfont
    word stringwidth pop -2 div -4 moveto word show
  } def
  /handle { pop /lit lit not def true } def
classend def
/row << /w 400 /h 80 >> /new Canvas send def
[ (Lamp) (Heat) (Lock) ] 0 1 2 {
  2 copy get exch 120 mul 70 add               % word x
  << /y 40 /w 100 /h 36 >> dup /x 4 -1 roll put dup /word 4 -1 roll put /new Pill send /adopt row send
} for pop
<< /Name /Down >> 190 40 /pick row send /canvas get /handle exch send pop     % press the middle one
/paint row send
{ kids } row send { { lit } exch send = } forall
showpage
```

```output
false
true
false
```

`/describe` on any canvas lists its fields and every message with its stack
effect, and `/tree` prints the tree under a canvas with each one's class,
tag, place and switches.

## When a drawing fails

A `/draw`, a `/shape` or a method can fail in the middle of a paint, many
canvases deep, with clips, groups and `gsave`s open. `/paint`, `/pick` and
`/pickall` then:

- put back the graphics state they were called with, and the graphics-state
  stack too, even when the failing code left `gsave`s of its own open (a
  drawing that forgets a `grestore` without failing is put right the same
  way when its canvas ends, so the canvases after it are not moved);
- close the transparency groups the library opened;
- leave the dictionary stack as it was (`lib/oop.ps` does this for every
  send);
- pass the error on unchanged, so an uncaught one is reported as itself;
- remember the canvas they stopped in: `cv-failed` gives it, or null after
  a call that did not fail.

So a display that must keep running can hide the part that broke and paint
again:

```postscript
(lib/oop.ps) run
(lib/canvas.ps) run
/wall << /w 300 /h 100 /draw { 0.93 setgray 0 0 w h rectfill } >> /new Canvas send def
<< /x 10 /y 10 /w 80 /h 80 /tag (good) /draw { 0.2 0.5 0.45 setrgbcolor 0 0 w h rectfill } >>
  /new Canvas send /adopt wall send
<< /x 110 /y 10 /w 80 /h 80 /tag (broken) /draw { gsave 2 2 scale 1 0 div } >>
  /new Canvas send /adopt wall send
{ /paint wall send } stopped {
  pop pop                                % what the failed drawing left on the stack
  $error /errorname get =
  cv-failed { tag print ( is hidden\n) print /visible false def } exch send
  /paint wall send
} if
showpage
```

```output
undefinedresult
broken is hidden
```

What the library cannot undo: a `save` or a `begingroup` that the failing
code opened itself and did not close, and whatever the failing code left on
the operand stack (as with any `stopped`). The way back out of one canvas pops at
most 2,000 `gsave` levels, far more than a drawing leaves open.

A `/draw` may paint or pick another tree (a mirror, a thumbnail): the same
rules hold, and `cv-failed` is the innermost canvas that was being painted.

## In psanim

A tree keeps its state in objects, so in psanim it is a stateful movie: put
`/advance` in `step` and `/paint` in `scene`. psanim's build runs pscat
0.8.0, which does not carry `lib/canvas.ps` or `lib/oop.ps` yet, so give it
the repository as a read root.

```postscript partial
(lib/oop.ps) run
(lib/canvas.ps) run
% ... build the tree under /screen, a Surface, and register its phases ...
<< /Size [960 600] /Duration 6 /FPS 30 /StepRate 30 >> animation
/step  { /advance screen send } def
/scene { /paint screen send } def
```

```sh
psanim check --read-root . examples/canvas_frame.ps
psanim sheet --read-root . examples/canvas_frame.ps -o sheet.png
```

Four things to keep in mind there:

- **psanim's words.** Inside a method a field hides any word of the same
  name, so a field called `ink`, `width`, `value` or `frame` breaks psanim's
  own word in that object. No field or message of `Canvas` or `Surface` is a
  psanim word. For your own classes, the [objects guide](objects.md#names-to-keep-out-of-your-objects)
  has the list and `oop-reserve`, which turns a clash into an error at
  `classend`. Give your top-level names a prefix too (`FrClock`, not `clock`).
- **Loading twice is safe.** Code before `animation` runs twice in psanim.
  A second `(lib/canvas.ps) run` keeps the classes, so canvases made before
  it are still canvases.
- **State lives in fields and props**, which are dictionaries and arrays.
  Keep numbers and names there, not strings you write into.
- **Groups.** `/alpha` uses pscat's `begingroup`, which works in a psanim
  scene. psanim's own `blurlayer` and `glowlayer` cannot go inside a faded
  canvas, and psanim's own layers nest at most 16 deep; canvases do not use
  them.

[`examples/canvas_frame.ps`](../../examples/canvas_frame.ps) and
[`examples/canvas_desk.ps`](../../examples/canvas_desk.ps) are each one file
that pscat paints as a still and psanim plays as a clip.

## Limits and cost

- **Depth.** Each level of nesting is one send inside another and one
  `gsave`. pscat paints and picks a chain 1,000 canvases deep (its own
  execution stack ends before 3,000); Ghostscript 10.07 picks through 400
  and paints 480, then stops with `execstackoverflow`. A screen is rarely ten deep.
- **One pick at a time.** Do not call `/pick` from inside a `/shape` or a
  `/hits?` that a pick is running. A pick or a paint from a `/draw` is fine.
- **Nothing is cached.** Every paint runs every visible canvas's drawing.
  There is no off-screen copy of a canvas and no damage tracking.
- **No encapsulation**, as with any `lib/oop.ps` object: a program can write
  `kids` or `parent` directly and break the tree. Use the messages.
- **Steps.** Interpreter steps on pscat (`--max-steps`), for a surface of 50
  canvases that draw nothing, 7 panels of 6 kids:

| What | Steps |
|---|---|
| Loading `lib/canvas.ps` after `lib/oop.ps` (once) | about 303,000 |
| Loading it again | about 230 |
| `/new Canvas` | about 800 |
| `/paint`, 50 canvases | about 34,800 (700 a canvas) |
| `/pick`, the kid found last | about 10,000 |
| `/pick`, a point that misses every kid | about 5,800 |
| `/pickall` at a kid | about 10,200 |
| `/advance` with nothing registered | about 320 |

A canvas costs a send and a clip to paint. Use canvases for the parts of a
screen that overlap, move or are pressed, and plain procedures for what is
inside one.

## The names

Loading the library defines two classes and one procedure; everything else
is a message.

| Name | What it is |
|---|---|
| `Canvas` | the class: `<< fields >> /new Canvas send` |
| `Surface` | a root canvas with a tick; a subclass of `Canvas` |
| `cv-failed` | `-- canvas\|null`: where the last paint or pick failed |

Messages of every canvas, beside those of every object (`/describe`,
`/clone`, `/instanceof?` and the rest):

| Message | Stack |
|---|---|
| `/paint` | `--` |
| `/pick` | `px py -- hit\|null` |
| `/pickall` | `px py -- hits` |
| `/hits?` | `lx ly -- bool` |
| `/outline` `/content` | `--` (override in a subclass) |
| `/handle` | `event -- bool` (override in a subclass) |
| `/adopt` | `kid --` |
| `/insert` | `kid index --` |
| `/detach` `/tofront` `/toback` | `--` |
| `/root` | `-- canvas` |
| `/lineage` `/canvases` | `-- array` |
| `/placement` `/rootmatrix` | `-- matrix` |
| `/toparent` `/toroot` | `lx ly -- x y` |
| `/fromparent` `/fromroot` | `x y -- lx ly` |
| `/prop` | `key -- value\|null` |
| `/setprop` | `key value --` |
| `/notify` | `canvas what --` (does nothing; a `Surface` runs its `/tree` procedures) |
| `/tree` | `--` (prints) |

and of a `Surface`: `/on`, `/off`, `/advance`, `/tick`, `/ticks`, `/seconds`.

Names starting `cv--` are the library's own and may change.

## Where next

- [`examples/live_frame.ps`](../../examples/live_frame.ps): a morning frame
  on all three libraries (canvases, events, a timeline), and
  [the page about it](https://pscatlabs.github.io/pscat/live-surfaces.html),
  with a film.
- [Objects in PostScript](objects.md): classes, `send`, blocks and
  `oop-scratch`, which every canvas is built on.
- [`examples/canvas_frame.ps`](../../examples/canvas_frame.ps), the picture
  frame above, and [`examples/canvas_desk.ps`](../../examples/canvas_desk.ps),
  a small desk of windows with an event queue written in the program.
- [`docs/design/live-canvas.md`](../design/live-canvas.md): the decisions,
  what was reused, and what events and timelines (#1827) build on.
- [Events](events.md): `lib/events.ps`, input for a tree of canvases.
