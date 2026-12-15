# Objects in PostScript

`lib/oop.ps` adds classes and messages to PostScript, in the style of the
object system Sun's NeWS (1986) built on the language: a class is a
dictionary of methods and field defaults, an object is a dictionary of field
values, and `send` runs a method with the object's fields as bare names. It
is pure Level 2 PostScript with no dependencies, so `(lib/oop.ps) run` works
from the command line, from `pscat-mcp` and in the browser build, with no
checkout, and the same file runs unchanged on Ghostscript (10.07.1 checked).

`lib/oop.ps` is not in a release yet: it is in builds of `main` made after
0.8.0, and the 0.8.0 release does not have it. On a build without it
`(lib/oop.ps) run` stops with an `undefinedfilename` error; build pscat from
`main` (or wait for the next release).

Use objects when several kinds of thing answer one request in different ways
(a scene of shapes that each draw themselves), when a thing keeps state
between requests (a widget that is told new data, or an actor in an
[animation](#objects-that-move)), or when new kinds must
arrive without editing the code that uses them (a discount line in an
invoice). For a list of plain records that you map, filter and fold, stay
with [Functional PostScript](functional.md); the two work together and a
[section below](#working-with-lists-functionalps) shows how. The design, the
research behind it and the reasons for each rule are in
[`docs/design/oop-postscript.md`](../design/oop-postscript.md); the short
version for people is the page [`site/oop-postscript.html`](../../site/oop-postscript.html),
served on the pscat site from the next release.

Every example in this guide runs under `pscat --headless --lint-strict`: it
draws something and leaves nothing on the stack. A block that prints also
writes its lines on the page, and a block followed by an `output` block
prints exactly that text (a test checks both). The examples print the same text on
Ghostscript 10.07.1, except the `restore` one, where Ghostscript refuses the
`restore` itself (it is called out where it comes).

## A first class

```postscript
(lib/oop.ps) run

/Shape Object << /x 0 /y 0 /ink [0.2 0.3 0.6] >> classbegin
  /outline { } def                         % a subclass says what to trace
  /draw {
    gsave x y translate newpath outline
    ink aload pop setrgbcolor fill grestore
  } def
classend def

/Disc Shape << /r 40 >> classbegin
  /outline { 0 0 r 0 360 arc closepath } def
  /area { r r mul 3.14159 mul } def
classend def

/Square Shape << /side 60 >> classbegin
  /outline { 0 0 moveto side 0 rlineto 0 side rlineto side neg 0 rlineto closepath } def
classend def

/sun << /x 150 /y 300 /r 58 /ink [0.9 0.6 0.1] >> /new Disc send def
/box << /x 260 /y 250 >> /new Square send def
/draw sun send
/draw box send
{ /r 20 def /ink [0.7 0.2 0.1] def } sun send   % a block runs as a method of sun
/draw sun send
/area sun send round cvi ==
showpage
```

```output
1257
```

Read it as follows.

- `/Name superclass fields classbegin ... classend def` makes a class.
  `Object` is the root. The fields are a dictionary of defaults (or an array
  of names, which default to `null`). The body between `classbegin` and
  `classend` is ordinary PostScript run with the class dictionary open: a
  procedure is a method, anything else is a constant shared by every
  instance. `classend` leaves `/Name` and the class, for `def`.
- `fields /new Class send` makes an object. The dictionary holds the values
  that differ from the defaults; a key that is not a declared field is an
  error, so a typo is caught where it is made.
- `args /selector object send` runs the method. Arguments go below the
  selector, as for any PostScript call, and results come back on the stack.
- Inside a method, fields are bare names: `r`, `x`, `ink`. `/r 20 def`
  sets one. A method reaches its own class's other methods, and the
  inherited ones, by bare name too.
- A subclass inherits fields and methods and overrides by defining the same
  name. `Disc` and `Square` add their own fields and `/outline`; `/draw` is `Shape`'s,
  and it calls whichever `/outline` the receiver has.
- `{ ... } object send` runs a block as if it were a method of that object.

A field is not a message: `/r sun send` is an error, because the object has
no method `/r`. Give a field a getter when other code needs to read it
(`/radius { r } def`), or send a block (`{ r } sun send`).

## Messages, self and super

```postscript
(lib/oop.ps) run
/Helvetica findfont 11 scalefont setfont
/yy 740 def
/say { dup = 54 yy moveto show /yy yy 14 sub def } def

/Poly Object << /x 0 /y 0 /size 40 /sides 5 /ink [0.1 0.4 0.5] >> classbegin
  /init { sides 3 lt { /sides 3 def } if } def     % /new runs /init last
  /outline {
    size 0 moveto
    1 1 sides 1 sub { 360 sides div mul dup cos size mul exch sin size mul lineto } for
    closepath
  } def
  /draw { gsave x y translate newpath outline ink aload pop setrgbcolor fill grestore } def
  /corners { sides } def
  /sides? { /corners self send } def               % a send to self
  /doesNotUnderstand { pop (ignored a message) } def
classend def

/Star Poly << >> classbegin
  /outline {
    size 0 moveto
    1 1 sides 1 sub { 720 sides div mul dup cos size mul exch sin size mul lineto } for
    closepath
  } def
  /draw {
    /draw super send                               % Poly's draw, then more
    gsave x y translate 0 setgray 1 setlinewidth newpath outline stroke grestore
  } def
classend def

/p << /x 150 /y 400 /sides 2 >> /new Poly send def
/s << /x 350 /y 400 /size 60 /sides 7 >> /new Star send def
/draw p send /draw s send
/sides? p send 20 string cvs say
/frob p send say
/sides? s send 20 string cvs say
showpage
```

```output
3
ignored a message
7
```

`/init` is the hook `/new` runs once the fields are filled in; here it keeps
`/sides` at three or more. `/doesNotUnderstand` is the hook a send runs when
the class has no such method; it receives the selector on top of the stack
(the arguments are below it) and may leave a result.

- `self` pushes the receiver, for handing it to something else.
- `/m self send` calls the method `m` on the receiver. At `classend` the
  library rewrites it to a bare call of `m` wherever it can, so it costs the
  same as a plain procedure call and, in a subclass, still finds the
  subclass's version.
- `/m super send` runs the definition above the class the method is written
  in, on the same receiver. `super` works only in that form, inside a method
  body; a class with no such `m` above it is refused at `classend`.
- Every class has the messages of `Object`: `/new`, `/init`, `/class`,
  `/classname`, `/superclasses`, `/understands?`, `/instanceof?`,
  `/describe`, `/clone` and `/with`.

## Names and checks

The library refuses mistakes while the class is built or when a method
runs, with a one-line error. Each is the PostScript error `undefined` with
the message as the offending command, so a handler can read it from
`$error`. An unhandled one prints the message as its error line, followed by
the library's context lines.

```postscript
(lib/oop.ps) run
/Helvetica findfont 11 scalefont setfont
/yy 740 def
/say { dup = 54 yy moveto show /yy yy 14 sub def } def
/try { mark exch stopped { $error /command get 200 string cvs say } if cleartomark } def

/Disc Object << /r 40 >> classbegin
  /area { r r mul 3.14159 mul } def
classend def
/d << >> /new Disc send def
{ /r d send } try
{ << /q 1 >> /new Disc send } try
{ /Bad Object << /get 1 >> classbegin classend } try
{ /Bad Object << /clone 1 >> classbegin classend } try
{ /Bad Object << /oop-x 1 >> classbegin classend } try
{ /Bad Object << >> classbegin /m { /oops 3 def } def classend def
  << >> /new Bad send /m exch send } try
{ /Bad Object << >> classbegin /m { /m super send } def classend def } try
{ /new d send } try
{ Disc /area exch send } try
{ 5 /area exch send } try
showpage
```

```output
oop: Disc does not understand /r
oop: /new given an undeclared field /q
oop: /get is an operator name, choose another for a field or method
oop: /clone is a method of a superclass, choose another name for the field
oop: /oop-x is reserved, choose another for a field or method
oop: undeclared field /oops defined in a method of Bad
oop: /m super send in Bad, but its superclass has no /m
oop: /new goes to a class, not an instance
oop: only /new and the introspection messages go to a class, here Disc
oop: send needs an object
```

- **Fields are declared.** A method that does `/oops 3 def` for a name that
  is not a field gets an error naming the field and the class, and the stray
  name is taken out again. So a misspelt field cannot become a silent
  global.
- **Operator names are refused** for fields and methods alike (`get`, `max`,
  `count`, `begin`), against a fixed list of the operators of pscat and of
  Ghostscript, so a field can never be captured by an operator and a class
  that loads on one interpreter loads on the other. Choose a longer name.
- **Reserved names**: anything starting `oop-`, the five words
  `classbegin classend send self super`, `true false null`, and the names of
  `Object`'s messages (`clone`, `with`, `class`, `new`, `init` ...) as field
  names.
- **A host's words**, once the host has named them with `oop-reserve`
  ([names to keep out of your objects](#names-to-keep-out-of-your-objects)).
- A class takes `/new` and the introspection messages and nothing else, and
  an instance does not take `/new`.
- Inside a local dictionary (`3 dict begin ... end`) a name you `def` is
  local; set a field with `store` there (`/r 12 store`).
- A library procedure that keeps working names with `def` is called inside
  `oop-scratch` (next section), or its names are undeclared fields.

## Calling library procedures from a method

Most of `lib/` (artkit, pagekit, fontkit and the rest) keeps a procedure's
working values in names it defines with `def` (`/tkx exch def`). In a method
the top dictionary is the receiver, so those names would land in the object,
and the field check refuses them when the send returns. Run the call inside
`oop-scratch` ( `... proc -- ...` ): the procedure runs with a fresh
dictionary on top, its `def`s land there, and the dictionary is dropped when
it returns. Fields and methods are still readable inside it.

```postscript
(lib/oop.ps) run
/Helvetica findfont 11 scalefont setfont
% A procedure written the way lib/ writes them, keeping a working name with def.
/centred {                                            % ( string cx y -- )
  3 -1 roll /cs exch def
  exch cs stringwidth pop 2 div sub exch moveto cs show
} def
/Tag Object << /text (Total due) /x 150 /y 700 /shown 0 >> classbegin
  /draw { text x y centred } def                      % centred's def lands in the tag
  /draw2 {
    { text x y centred } oop-scratch                  % here it lands in a dictionary of its own
    /shown shown 1 add def                            % outside it, def sets a field as usual
  } def
classend def
/t << >> /new Tag send def
mark { /draw t send } stopped { $error /command get 200 string cvs dup = 54 740 moveto show } if
cleartomark
/draw2 t send
t /shown get 20 string cvs dup = 54 680 moveto show
t length 20 string cvs dup = 54 666 moveto show       % four fields and the class link
showpage
```

```output
oop: undeclared field /cs defined in a method of Tag
1
5
```

The failed `draw` still drew: the check runs when the send returns, takes the
stray name out again and raises the error then. `draw2` is the same call
inside `oop-scratch`, and the object keeps only its four fields and its class
link. A stray `def` written in the method itself, outside `oop-scratch`, is
still an error.

Wrap the library call, not the whole method. Inside `oop-scratch` a `def` of
a field goes into the scratch dictionary as well, so it is lost ([What stays
hazardous](#what-stays-hazardous) shows it); set a field with `store` there,
or after the call. The fields stay in scope for the library code too, as
they are for anything a method calls. `oop-scratch` costs about 30 steps,
and a self send inside it is still compiled to a bare call. It works outside
any method too.

## Working with lists (functional.ps)

`lib/functional.ps` maps, filters and folds over arrays, and a message is a
natural callback. `oop-sender` turns a selector into a callback
`( obj -- ... )`.

```postscript
(lib/functional.ps) run
(lib/oop.ps) run

/Line Object << /what () /qty 1 /price 0 /y 0 >> classbegin
  /amount (-- n) (Quantity times price.) oop-doc
  /amount { qty price mul } def
  /bar {
    0.3 0.4 0.7 setrgbcolor
    72 y 100 add amount 0.2 mul 14 rectfill
    0 setgray /Helvetica findfont 10 scalefont setfont
    72 y 118 add moveto what show
  } def
classend def

/Hours Line << >> classbegin
  /amount { qty price mul 0.9 mul } def            % a 10% hours discount
classend def

/lines [
  << /what (Poster design) /qty 14 /price 85 /y 40  >> /new Hours send
  << /what (Print file)    /qty 2  /price 40 /y 100 >> /new Line  send
  << /what (Licence)       /qty 1  /price 59 /y 160 >> /new Line  send
] def

lines /bar oop-sender fp-each                      % draw every line
lines /amount oop-sender fp-map ==                 % an array of amounts
lines /amount oop-sender fp-map 0 { add } fp-fold ==
showpage
```

```output
[1071.0 80 59]
1210.0
```

`oop-sender` takes only a selector name, such as `/amount`; it rejects a
block, a string and an executable name. For anything else write the
callback yourself: `lines { /amount exch send 2 mul } fp-map`.
`fp-map` wants exactly one result from each call and `fp-each` none, so a
message that leaves another count raises `fp-callback-stack-effect`: that is
`functional.ps` checking its callback, working as intended.

`oop-bound` makes a procedure that keeps its receiver, for a callback that is
run later, after the method that made it has returned. It takes a selector
name **or a block**, and an object: `/selector obj oop-bound` and
`{ ... } obj oop-bound` both give a procedure that sends when run.

```postscript
(lib/oop.ps) run
/Dial Object << /angle 0 /x 0 /y 0 >> classbegin
  /point { gsave x y translate angle rotate newpath 0 0 moveto 50 0 lineto stroke grestore } def
  /turn { angle add /angle exch def } def
classend def
/d << /x 120 /y 300 >> /new Dial send def
/aim /point d oop-bound def                   % a selector and an object
/quarter { 90 turn } d oop-bound def          % a block, run as a method of d
aim
quarter aim
{ 45 turn } d oop-bound exec aim
showpage
```

`/clone` and `/with` return new objects, so `fp-map` over objects can stay
free of side effects. `/clone` makes a copy with the same field values;
`changes /with obj send` makes a copy with the fields in the dictionary
changed. Neither runs `/init`, each key of `/with` is checked against the
class's declared fields, and both are shallow: an array or a dictionary held
in a field is shared with the original (see the hazards below).

```postscript
(lib/functional.ps) run
(lib/oop.ps) run
/Dot Object << /x 0 /y 0 /r 10 >> classbegin
  /draw { newpath x y r 0 360 arc fill } def
  /x? { x } def
classend def
/row 5 fp-range { 60 mul 100 add } fp-map       % x positions
  { << /x 3 -1 roll /y 200 >> /new Dot send } fp-map def
row { << /r 18 >> exch /with exch send } fp-map /big exch def   % copies with a bigger r
0.4 setgray row /draw oop-sender fp-each
0.8 0.2 0.2 setrgbcolor big /draw oop-sender fp-each
row /x? oop-sender fp-map ==
showpage
```

```output
[100 160 220 280 340]
```

## Traits and protocols

A trait is a bundle of methods and the fields they need. A class takes
traits with `oop-uses`, and they are copied into its one method table at
`classend`. Precedence is the class's own method, then a trait's, then an
inherited one. Two traits that give the same method are an error naming both
unless the class defines it itself.

A protocol is a list of messages, each with its stack effect. A class claims
one with `oop-implements` and is refused at `classend` if a message is
missing; `oop-conforms?` asks the same question of any value.

```postscript
(lib/oop.ps) run
/Helvetica findfont 11 scalefont setfont
/yy 740 def
/say { dup = 54 yy moveto show /yy yy 14 sub def } def
/try { mark exch stopped { $error /command get 200 string cvs say } if cleartomark } def

/Draggable << /grabbed false >> oop-traitbegin
  /grab { /grabbed true def } def
  /drop { /grabbed false def } def
  /held? { grabbed } def
oop-traitend def

/Hittable << /hit (px py -- obj|null) >> oop-protocol def

/Handle Object << /r 20 /x 100 /y 100 >> classbegin
  [ Draggable ] oop-uses
  [ Hittable ] oop-implements                      % checked at classend
  /hit (px py -- obj|null) (The handle if the point is inside it.) oop-doc
  /hit { y sub dup mul exch x sub dup mul add r dup mul le { self } { null } ifelse } def
  /draw { newpath x y r 0 360 arc held? { fill } { stroke } ifelse } def
classend def

/h << >> /new Handle send def
/draw h send
/grab h send
110 100 /hit h send /draw exch send              % a hit returns the handle
300 300 /hit h send null eq { (miss is null) say } if
/held? h send { (held) } { (free) } ifelse say
h Hittable oop-conforms? { (conforms) } { (does not) } ifelse say
{ /Bad Object << >> classbegin [ Hittable ] oop-implements classend def } try
showpage
```

```output
miss is null
held
conforms
oop: Bad claims protocol Hittable but has no /hit
```

A trait's methods call the class's methods by bare name or by `/m self send`;
`super` is refused in a trait (a trait does not know what is above the
class that takes it). A trait has no inheritance of its own, and there is no
aliasing or exclusion: a class that wants one trait's version of a method
writes its own. A field that the trait needs and the class (or a superclass)
already declares is shared, and keeps the class's default. A protocol is
structural: `oop-conforms?` asks only whether the value's class has every
message, as Go interfaces do, and claiming a protocol with `oop-implements`
adds the check at `classend` and lists it in `/describe`.

## Asking an object about itself

```postscript
(lib/oop.ps) run
/Helvetica findfont 11 scalefont setfont
/yy 740 def
/say { dup = 54 yy moveto show /yy yy 14 sub def } def
/yn { { (yes) } { (no) } ifelse say } def

/Disc Object << /r 40 /x 150 /y 400 >> classbegin
  /area (-- n) (The area in square points.) oop-doc
  /area { r r mul 3.14159 mul } def
  /draw { newpath x y r 0 360 arc stroke } def
classend def

/d << >> /new Disc send def
/draw d send
/classname d send 20 string cvs say
/superclasses Disc send 0 get /classname exch send 20 string cvs say
/area /understands? d send  yn
/frob /understands? d send  yn
Object /instanceof? d send  yn
d oop-object?  yn
Disc oop-class?  yn
5 oop-object?  yn
showpage
```

```output
Disc
Object
yes
no
yes
yes
yes
no
```

`/describe d send` prints a report, the quickest way to see what a class
offers. The class, its chain, its traits and protocols, its fields with their
defaults and its messages with the stack effect and summary that `oop-doc`
declared, each list sorted by name (an excerpt):

```text
Disc < Object
  fields:
    /r 40
    /x 150
    /y 400
  messages:
    /area  (-- n)  The area in square points.
    /class  (-- class)  The receiver's class.
    /classname  (-- name)  The name of the receiver's class.
    ...
```

`oop-doc` declares a message's stack effect and a one-line summary:
`/selector (effect) (summary) oop-doc` in a class or trait body. Declarations
are inherited, come with a trait's methods and fill in from a protocol, and
`/describe` prints them, which makes a class self-describing to an agent that
meets it cold. In the effect, `--` separates inputs from outputs; a word with
`...` (`(x ... -- y)`) makes it variadic.

Checked mode holds each send to its declared effect:

```postscript
(lib/oop.ps) run
/Helvetica findfont 11 scalefont setfont
/yy 740 def
/say { dup = 54 yy moveto show /yy yy 14 sub def } def
/try { mark exch stopped { $error /command get 200 string cvs say } if cleartomark } def

/Tally Object << /n 0 >> classbegin
  /add1 (--) (Count one more.) oop-doc
  /add1 { /n n 1 add def } def
  /leaky (--) (Declared to leave nothing.) oop-doc
  /leaky { n } def                                   % leaves a value behind
classend def
/t << >> /new Tally send def

true oop-checked
/add1 t send                                         % fine
{ /leaky t send } try                                % refused
false oop-checked
/leaky t send pop                                    % unchecked: passes
newpath 100 100 20 0 360 arc fill
showpage
```

```output
oop: /leaky of Tally is declared (--) but changed the stack by 1
```

Checked mode is off by default and costs about 200 steps a send while it is
on. A send whose effect contains `...` is skipped, and so is a self send the
compiler turned into a bare call (it is a call, not a send).

## Counting and tracing (aspect.ps)

`oop-advise` wraps one method with `lib/aspect.ps` advice. It makes a
subclass, so every check applies to it and the old class and its objects are
untouched; to use the advice, make objects from the new class. The decorator
is `( method -- wrapper )`, the shape `aop-before`, `aop-after`, `aop-around`,
`aop-count` and `aop-trace` already have.

```postscript
(lib/functional.ps) run
(lib/aspect.ps) run
(lib/oop.ps) run

/Disc Object << /r 10 /x 100 /y 600 >> classbegin
  /draw { gsave x y translate newpath 0 0 r 0 360 arc fill grestore } def
  /twice { /draw self send /x x 30 add def /draw self send } def
classend def

/calls << /Calls 0 >> def
/CountedDisc Disc /draw { calls aop-count } oop-advise def    % /Name class /selector decorator
/TracedDisc Disc /draw { (Disc.draw) aop-trace } oop-advise def

/d << >> /new CountedDisc send def
/twice d send
calls /Calls get ==                              % the self sends are counted too

/old << >> /new Disc send def
/twice old send
calls /Calls get ==                              % the plain class is not

/t << /x 200 >> /new TracedDisc send def
/draw t send
showpage
```

```output
2
2
enter Disc.draw
leave Disc.draw
```

The advice runs as a method does, with the receiver's dictionaries open:
names in it read fields first, and a `def` in advice is a field `def`, so an
undeclared name is an error, and so is a `store` into a name defined nowhere
(it lands in the instance). Keep a variable of the advice's own in a global
you defined beforehand and `store` into it, or in a dictionary you hold. A decorator that edits the method it is given in
place would change the old class too; the ones in `aspect.ps` build a new
procedure and never do.

`true oop-trace` is the switch for seeing a whole program: every send prints
`enter Class.selector` and `leave Class.selector` through `aop-trace`. It
needs `lib/aspect.ps` (and so `lib/functional.ps`) loaded when it is turned
on, and refuses by name if they are not.

```postscript
(lib/functional.ps) run
(lib/aspect.ps) run
(lib/oop.ps) run

/Brush Object << /x 100 /y 500 >> classbegin
  /dab { gsave x y translate newpath 0 0 12 0 360 arc fill grestore } def
  /stroke2 { /dab self send /x x 20 add def /dab self send } def
classend def

/b << >> /new Brush send def
true oop-trace
/stroke2 b send
/dab b send
false oop-trace
showpage
```

```output
enter Brush.stroke2
leave Brush.stroke2
enter Brush.dab
leave Brush.dab
```

The traced lines show the two sends from outside. `/dab self send` inside
`/stroke2` was compiled to a bare call, so it is a call, not a send, and
prints nothing; `oop-advise` with `aop-trace` traces those calls, because the
bare name finds the decorated method. Tracing is for looking at a program and
costs several hundred steps a send while it is on.

## Objects that move

An object that keeps its own state and is told when time passes is an
**actor**. It answers two messages, `/step` (move on by `dt` seconds) and
`/draw` (paint yourself as you are now), and a **cast** is a list of actors.
The loop that runs them is two lines: one `fp-each` that sends `/step` to
each, one `oop-sender` that sends `/draw` to each.

```postscript
(lib/functional.ps) run
(lib/oop.ps) run

/Ball Object << /x 40 /y 330 /vx 110 /vy 160 /ink [0.8 0.3 0.2] >> classbegin
  /step (dt --) (move on by dt seconds) oop-doc
  /draw (--) (paint yourself as you are now) oop-doc
  /step {                                          % ( dt -- )
    dup vx mul x add /x exch def
    dup vy mul y add /y exch def
    -400 mul vy add /vy exch def                   % gravity
    y 20 lt { /y 20 def  /vy vy neg 0.8 mul def } if
  } def
  /draw { ink aload pop setrgbcolor newpath x y 10 0 360 arc fill } def
classend def

/cast [
  << /x 40 /y 330 >> /new Ball send
  << /x 80 /y 250 /vx 70 /ink [0.2 0.4 0.8] >> /new Ball send
] def
/Tick 1 30 div def                                 % one tick is 1/30 s
/tick  { cast { Tick exch /step exch send } fp-each } def
/paint { cast /draw oop-sender fp-each } def

0 1 5 { pop 8 { tick } repeat paint } for          % six moments of one run
showpage
```

Each ball is an object, so each keeps its own position and velocity, and a new
kind of actor (one that fades, one that follows another) is a new class with
the same two messages. Nothing in the loop knows which kinds are in the cast.

Two files in [`examples/oop_psanim/`](../../examples/oop_psanim/) grow this
into whole pieces. [`cast.ps`](../../examples/oop_psanim/cast.ps) is a cast of
four actors that keep state four ways: a position that wraps round (`Cloud`),
a position and a phase (`Boat`), a countdown and a flag (`Lamp`), and a
velocity with a trail of past places (`Spark`).
[`desk.ps`](../../examples/oop_psanim/desk.ps) is a small desk of windows:
canvases that paint and hit-test themselves, events as dictionaries, a button
that runs an action. Each is one file. On pscat it plays its own loop and
paints a film strip; in [psanim](https://github.com/PSCatLabs/psanim), the
program that runs a PostScript file once per frame to make a clip, the same
file is a clip, because it hands psanim a `step` and a `scene` (`/animation
where` says which host it is in). The files' headers have the commands.
As of psanim 0.2.0, which is built on a pscat that has no
`lib/oop.ps`, they are run with `--read-root .` so psanim can find the library.
[`docs/design/news-on-pscat.md`](../design/news-on-pscat.md) has the
architecture and what is planned.

### Three ways a host treats state

An actor is only useful if what `/step` changes is still there at the next
frame, and that depends on how the host calls your program
([`news-on-pscat.md`](../design/news-on-pscat.md#1-the-direct-answer), section
1, has the full table):

| How the host calls the program | What happens to a change an object makes | What objects are for there |
|---|---|---|
| **Fresh each frame.** A pure movie, psanim's default: the host draws a frame, then rolls everything back, so any frame can be drawn alone, in any order. | Undone before the next frame. | A description: build the scene once, then ask it to draw itself at time `t`. Nothing may accumulate. pscat's own `/redraw` convention ([interactive programs](interactive-programs.md)) is of this kind too: undone after each call, and what `/init` built stays. |
| **Stateful, in order.** A movie that defines `step`: the host calls it at a fixed rate and keeps what it changes. `scene` then draws, and what `scene` changes is rolled back. | Kept, if made in `step`. | Actors: `step` sends `/step`, `scene` sends `/draw`. |
| **Replayed from a seed.** A host that keeps no interpreter between calls (`psanim frame`, each call through `psanim mcp`) builds the state again, by running the setup and every tick from zero. | Rebuilt, so it must come out the same each time. | Actors whose `/step` is deterministic. |

The third row is a rule on the second, not a different mechanism, and it is
what the host will do to your actors sooner or later (psanim also goes back in
time by replaying ticks from a checkpoint). Keep `/step` a function of the
past ticks alone: a fixed `dt` (not a measured one), `rand` seeded in setup
with `srand`, no reading of the wall clock (`realtime`, `usertime`; a movie's
own time, such as psanim's `now`, is fine), and no change made in `/draw`.
Then a replay draws the same picture.

### Names to keep out of your objects

A host defines words of its own, and a field or method named like one hides it
inside that object's methods, with no error. psanim defines about 160, among
them `now`, `dt`, `frame`, `width`, `height`, `span`, `backdrop`, `ground` and
`note` (`psanim api <word>` shows one). The library refuses the names of
PostScript operators, and field names that an `Object` message already uses
(`clone`, `new`, `init` and the rest), and knows no word a host defines
until the host names it (below), so this passes. The
shadowing reaches every plain procedure a method calls, too (see
[a method's fields are in scope for everything it calls](#what-stays-hazardous)):

```postscript
(lib/oop.ps) run
/Helvetica findfont 11 scalefont setfont
/yy 740 def
/say { dup = 54 yy moveto show /yy yy 14 sub def } def

/ground { 96 } def                 % stands for a word the host defines (psanim has a ground)
/Spark Object << /ground 0 >> classbegin
  /low { ground } def              % meant for the host's ground; reads the field
classend def
/s << >> /new Spark send def
ground 20 string cvs say           % 96, outside any object
/low s send 20 string cvs say      % 0, inside a method of Spark
showpage
```

```output
96
0
```

A host closes the gap with `oop-reserve` ( `/name --` or `[ /name ... ] --` ):
it adds its own words to the names a field, a method or a protocol's selector
may not take, and a class that takes one is then refused when it is closed,
like an operator name. It is meant for the host's prelude (psanim's will make
the call), before any class is defined: a class, trait or protocol closed earlier (and a
class that inherits from or uses one) is not checked again. Every name is
checked before any is added, so a refused call reserves nothing. Reserve
once, before the program's first `save`: with the library loaded normally a
`restore` takes a reservation back like any other change.

```postscript
(lib/oop.ps) run
/Helvetica findfont 11 scalefont setfont
/yy 740 def
/say { dup = 54 yy moveto show /yy yy 14 sub def } def
/try { mark exch stopped { $error /command get 200 string cvs say } if cleartomark } def

[ /now /dt /ground ] oop-reserve       % the host's prelude, before any class
{ /Spark Object << /ground 0 >> classbegin classend } try
{ /Spark Object << >> classbegin /now { 0 } def classend } try
/Spark Object << /sparkGround 0 >> classbegin classend def
(a specific name is accepted) say
showpage
```

```output
oop: /ground is reserved by the host, choose another for a field or method
oop: /now is reserved by the host, choose another for a field or method
a specific name is accepted
```

Without a host that reserves its words, give fields specific names
(`/sparkGround`, not `/ground`). A global procedure of your own named like a
host's word (`/backdrop { ... } def`) is not a field or a method, so no check
sees it: name those specifically too.

### A field that holds a procedure

A field that holds a procedure runs when its name is used, as a `Button`'s
`action` does in `desk.ps`. To keep the procedure as data, fetch it with `get`
(`self /action get`), which leaves it unrun. A procedure that runs this way
has the receiver's fields in scope, so a `def` in it is a field `def`: use
`store` for a global that already exists.

```postscript
(lib/oop.ps) run
/Helvetica findfont 11 scalefont setfont
/yy 740 def
/say { dup = 54 yy moveto show /yy yy 14 sub def } def
/taps 0 def

/Button Object << /presses 0 /action { } >> classbegin
  /press { /presses presses 1 add def  action } def     % naming the field runs it
  /actionData { self /action get } def                  % get leaves it unrun
classend def

/b << /action { /taps taps 1 add store } >> /new Button send def
/press b send  /press b send
taps 20 string cvs say                                  % 2: the action ran twice
/actionData b send                                      % the procedure, as data
dup xcheck { (a procedure) } { (not one) } ifelse say
exec                                                    % run it ourselves
taps 20 string cvs say                                  % 3
showpage
```

```output
2
a procedure
3
```

## What stays hazardous

An object here is a dictionary on the dictionary stack, with PostScript's
rules. The library catches what it can and says so in a message; these are
the cases it does not, or catches late. Each one is a case where the code
looks right.

**A method's fields are in scope for everything it calls.** A procedure that
reads a global named like one of the receiver's fields reads the field
instead. This is the ordinary hazard of `N dict begin`: the receiver swap
protects other objects, not plain procedures. Give fields specific names
(`/tankLevel`, not `/n`).

```postscript
(lib/oop.ps) run
/Helvetica findfont 11 scalefont setfont
/n 10 def
/half { n 2 div } def                            % a global procedure that reads the global n
/Tank Object << /n 99 >> classbegin
  /half? { half } def
classend def
/t << >> /new Tank send def
/half? t send 20 string cvs dup = 54 700 moveto show
showpage
```

```output
49.5
```

The method's `half` read the tank's `n` (99), not the global (10).

**A procedure made in a method and run later has no receiver.** Its field
names resolve wherever it runs. Use `oop-bound` for anything kept as a
callback.

```postscript
(lib/oop.ps) run
/Helvetica findfont 11 scalefont setfont
/Tank Object << /rate 3 >> classbegin
  /later { { rate } } def                         % returns a procedure that reads a field
  /rate? { rate } def
classend def
/t << >> /new Tank send def
/p /later t send def
mark { p } stopped { $error /errorname get 20 string cvs dup = 54 700 moveto show } if
cleartomark
/safe /rate? t oop-bound def                      % keeps its receiver
safe 20 string cvs dup = 54 680 moveto show
showpage
```

```output
undefined
3
```

**`restore` inside a method of a `save` taken before the send is not
supported.** The send's own frame is newer than the save. The send raises
`oop: restore in a method of A undid a save made before the send` when it
returns (Ghostscript refuses the `restore` itself, with `invalidrestore`).
Take a `save` and its `restore` on the same side of a send.

```postscript
(lib/oop.ps) run
/Helvetica findfont 11 scalefont setfont
/R Object << >> classbegin /undo { restore } def classend def
/r << >> /new R send def
mark { save /undo r send } stopped { $error /command get 200 string cvs dup = 54 700 moveto show } if
cleartomark
showpage
```

```output
oop: restore in a method of R undid a save made before the send
```

**The field check counts keys.** On leaving a send the library compares the
instance's key count with the class's. A method that removes a declared field
and defines a stray name in the same call leaves the count unchanged and is
not caught. A method that overwrites `/oop--isa`, the instance's link to its
class, with another class changes what the object is and is not caught either
(the next send says `Object does not understand /go`). Both need
`currentdict ... put` or `undef` written on purpose. The check that is made is
a repair: a field removed without a replacement is put back with its default
and is an error (`oop: a method removed /x from an instance of A`), and a
removed `/oop--isa` is put back and named the same way.

```postscript
(lib/oop.ps) run
/Helvetica findfont 11 scalefont setfont
/Disc Object << /r 10 >> classbegin
  /radius { r } def
  /sneak { currentdict /r undef /stray 1 def } def  % one out, one in: the count is unchanged
classend def
/d << >> /new Disc send def
/sneak d send                                       % no error
mark { /radius d send } stopped { $error /errorname get 20 string cvs dup = 54 700 moveto show } if
cleartomark
showpage
```

```output
undefined
```

**The dictionary stack is the receiver's only record that survives
`restore`.** The library keeps the current receiver in a record and checks it
against the dictionary stack before trusting it. Code that restores a save
made in an earlier send, and has itself opened that same object by hand at
that same depth, would fool the check. No such case is known.

**Which names count as operators differs by interpreter**, so the library
refuses against one fixed list (the operators of pscat and of Ghostscript
10.07, about 390 names), and compiles method bodies against the 315 that exist on
both. A local variable in a method that has the name of a shared operator is
captured by the operator, as under `bind`. A name that exists only on
pscat or only on Ghostscript is refused as a field on both, so a class loads
on both or on neither.

**A self send under a local dictionary stays a send, and can be shadowed.**
`/m self send` becomes a bare call only where no `begin` is open at that
point in the method body (counted at `classend`). A dictionary opened by a
procedure the method calls, or by a `begin` inside a nested procedure
(`true { 1 dict begin } if`), is not seen; the call is a bare name there,
looked up through the local dictionary. Where the send stays a send it costs
about 200 steps, runs as a plain call with none of the receiver swap, and a
name in the local dictionary can shadow a field in the method it calls. A
setter reached that way writes into the local dictionary and does not change
the field.

```postscript
(lib/oop.ps) run
/Helvetica findfont 11 scalefont setfont
/Disc Object << /r 10 >> classbegin
  /grow { /r r 2 mul def } def
  /shadowed { 1 dict begin /r 3 def /grow self send r end } def
classend def
/d << >> /new Disc send def
/shadowed d send 20 string cvs dup = 54 700 moveto show        % 6: the local r, doubled
d /r get 20 string cvs dup = 54 686 moveto show                 % 10: the field, unchanged
showpage
```

```output
6
10
```

**Composite defaults are shared** between instances until `/init` replaces
them, and `/clone` and `/with` are shallow for the same reason: an array or
dictionary in a field is one object that every instance, and every copy,
holds. Give each instance its own in `/init`.

```postscript
(lib/oop.ps) run
/Helvetica findfont 11 scalefont setfont
/Log Object << /hist [ 0 0 ] /own null >> classbegin
  /init { /own [ 0 0 ] def }  def                  % a fresh array per instance
  /mark1 { hist 0 1 put own 0 1 put } def
  /shared { hist 0 get } def
  /mine { own 0 get } def
classend def
/a << >> /new Log send def
/b << >> /new Log send def
/mark1 a send
/shared b send 20 string cvs dup = 54 700 moveto show          % 1: b sees a's write
/mine b send 20 string cvs dup = 54 686 moveto show            % 0: its own array
showpage
```

```output
1
0
```

**There is no encapsulation.** An instance is a dictionary and anything
holding it can read and write its fields with `get` and `put`; the send
machinery guards the methods, not the data. `lib/oop.ps` makes mistakes loud;
it does not stop a program that means to reach in.

```postscript
(lib/oop.ps) run
/Helvetica findfont 11 scalefont setfont
/Disc Object << /r 10 >> classbegin /radius { r } def classend def
/d << >> /new Disc send def
d /r 25 put                                       % straight into the dictionary
/radius d send 20 string cvs dup = 54 700 moveto show
showpage
```

```output
25
```

**Inside `oop-scratch`, `def` does not reach the object.** The scratch
dictionary is on top, so a field `def` in its body, and a setter called from
its body, write there and are dropped when it returns. `store` finds the
field. A library procedure that defines a name the receiver also has as a
field (`/x exch def` is common in `lib/`) hides that field for the rest of
the body; the field itself is untouched.

```postscript
(lib/oop.ps) run
/Helvetica findfont 11 scalefont setfont
/place { /x exch def x 2 mul } def                    % a library procedure with a working name x
/Pin Object << /x 10 >> classbegin
  /setx { /x exch def } def
  /lost { { /x 1 def } oop-scratch x } def            % def lands in the scratch dictionary
  /viasetter { { 2 setx } oop-scratch x } def         % so does the setter's
  /stored { { 3 /x exch store } oop-scratch x } def   % store finds the field
  /shadow { { 4 place pop x } oop-scratch } def       % place's x hides the field to the end
classend def
/p << >> /new Pin send def
/yy 740 def
/say { 20 string cvs dup = 54 yy moveto show /yy yy 14 sub def } def
/lost p send say
/viasetter p send say
/stored p send say
/shadow p send say
p /x get say
showpage
```

```output
10
10
3
4
3
```

An error inside `oop-scratch` leaves its dictionary open until the send that
runs the method returns (a send closes whatever its method left open), and
so does an `exit` out of it to a loop in the method. The rest of that method
then runs with the scratch dictionary on top, so a field `def` after it is
lost and a stray `def` after it is not caught. Outside any method the
dictionary stays open, as after any failed `N dict begin`.

**`exit` in a method cannot leave a loop in the caller.** It is `invalidexit`,
as it was in NeWS. A send to self is the exception: a self send is a plain
call, and an `exit` in the method it reaches leaves the caller's loop, as a
bare-name call does.

**Recursion depth is the interpreter's.** A send nests a few frames on the
execution stack, so the depth depends on the method. In the library's own
test, a method that only sends to the other object finishes 3000 sends on
pscat; Ghostscript 10.07 finishes 950 and raises `execstackoverflow` at 1000,
at 850 in checked mode, and at 840 with tracing on (820 finish). A method that
guards its send with an `if` nests more: about 2400 on pscat and about 490 on
Ghostscript. A loop beats recursion for anything deep.

**A class cannot be defined under `true setglobal` on Ghostscript** (the
dictionaries are local objects, and global VM refuses to hold them:
`invalidaccess`); it works on pscat. Sends, `/describe` and `/superclasses`
under global allocation work on both. Define classes in local VM, which is
the default.

**Smaller caveats**, each checked against the library:

- Block sends are not compiled: `super` in a block is refused
  (`oop: super works only as /name super send inside a method body`), and
  checked mode skips block sends as it skips compiled self sends.
- A field and a method may not share a name anywhere in a class chain
  (`oop: /v is both a field and a method of G`, and `oop: /go is a method of
  a superclass, choose another name for the field`).
- A non-procedure in a trait body (`/k 5 def`) is copied into the class like
  a constant in a class body, and answers as a message.
- Two traits that give one field different defaults conflict, unless the
  class declares the field itself. Defaults are compared one level deep, and
  `1` and `1.0` count as different.
- A failed `oop-uses`, `oop-implements` or `oop-doc` leaves the class body
  open, like any error between `classbegin` and `classend`; `classend`,
  `oop-traitend` and `oop-protocol` refuse with nothing left open.
- `oop-advise` decorates one selector per call; chain calls for more (each
  returns a class the next can take). A decorator that fails leaves the
  operand stack as any PostScript error does, and one that leaves a
  dictionary open is refused with that dictionary still open.
- `fp-map`, `fp-each` and `fp-fold` check their callbacks' stack effect, so
  an `oop-sender` for a message that leaves the wrong number of results is
  `fp-callback-stack-effect`.

## Cost

Interpreter steps per call in a `repeat` loop, measured as the extra steps a
call costs over an empty loop body (pscat, `--max-steps`):

| Call | Steps |
|---|---|
| A plain procedure call | 2 |
| A bare name inside a method, and a self send rewritten to one | 2 |
| `/m self send` under a local dictionary (not rewritten) | about 205 |
| `send` from outside any method | about 295 |
| `send` to another object from inside a method | about 345 |
| The same two, in checked mode | about 495, 545 |
| `{ } oop-scratch` (a self send inside it stays a bare call) | about 30 |

So a send to another object is worth its price for what it does (the
receiver swap, the field check, the error handling) but not for the inner
loop of a per-pixel procedure: keep that in plain procedures, or in a
[compiled kernel](kernels.md), and let the objects hold the scene.

## The names

| Name | Stack effect | What it does |
|---|---|---|
| `classbegin` | `/Name super fields --` | open a class body |
| `classend` | `-- /Name class` | close it: checks, flattens traits and protocols, compiles the methods; follow with `def` |
| `send` | `... /sel obj -- ...` or `... {block} obj -- ...` | send a message, or run a block as a method |
| `self` | `-- obj` | the receiver, inside a method |
| `super` | `/m super send` | in a method: the definition above this class |
| `Object` | | the root class |
| `oop-traitbegin`, `oop-traitend` | `/Name fields --` and `-- /Name trait` | a trait body; follow with `def` |
| `oop-uses` | `[ traits ] --` | in a class body: take in traits |
| `oop-protocol` | `/Name << /sel (effect) ... >> -- /Name protocol` | make a protocol; follow with `def` |
| `oop-implements` | `[ protocols ] --` | in a class body: claim protocols (checked at `classend`) |
| `oop-conforms?` | `any protocol -- bool` | does the value (or a class's instances) answer every message |
| `oop-doc` | `/sel (effect) (summary) --` | in a class or trait body: declare a message |
| `oop-object?`, `oop-class?` | `any -- bool` | an object or class made by this library |
| `oop-sender` | `/sel -- proc` | a callback `( obj -- ... )` for `fp-map`, `fp-each`, `fp-fold`; a selector name only |
| `oop-bound` | `/sel obj -- proc` or `{block} obj -- proc` | a procedure that sends later, keeping its receiver |
| `oop-advise` | `/Name class /sel decorator -- /Name class` | a subclass whose `/sel` is decorated |
| `oop-trace` | `bool --` | trace every send through `aop-trace` |
| `oop-checked` | `bool --` | hold sends to their declared stack effects |
| `oop-scratch` | `... proc -- ...` | run a procedure under a dictionary of its own, so a library call's `def`s stay out of the object |
| `oop-reserve` | `/name --` or `[ /name ... ] --` | a host's words: no field, method or selector may take them afterwards (refused when the class, trait or protocol is closed) |

Messages every object answers: `/new` (a class), `/init`, `/class`,
`/classname`, `/superclasses`, `/understands?`, `/instanceof?`, `/describe`,
`/clone` and `/with`. The same list, with each procedure's one-line summary
and example, comes from `pscat --capabilities` and the
`describe_art_capabilities` tool.

## Where next

- [Functional PostScript](functional.md): the other half of the pair;
  `oop-sender` and `oop-advise` use it.
- The design document, [`docs/design/oop-postscript.md`](../design/oop-postscript.md),
  has the NeWS research, every decision with its reason, and what the library
  deliberately does not do (no multiple inheritance, no `/subclasses`, no
  processes or events).
- [Objects that move](#objects-that-move), above: actors that answer `/step`
  and `/draw`, how a host treats an object's state, and the names to keep out
  of your classes. [`examples/oop_psanim/`](../../examples/oop_psanim/) has a
  cast and a desk, each one file that pscat draws as a film strip and psanim
  plays as a clip; [`docs/design/news-on-pscat.md`](../design/news-on-pscat.md)
  says what is planned.
- The `object-postscript` agent skill
  ([`plugin/skills/object-postscript/SKILL.md`](../../plugin/skills/object-postscript/SKILL.md))
  is the short version for a coding agent, and ships with the pscat plugin.
