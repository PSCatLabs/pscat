---
name: object-postscript
description: Write pscat PostScript with classes and messages using lib/oop.ps (classbegin, classend, send, self, super, traits, protocols, oop-sender, oop-bound, oop-advise, oop-trace). Use when several kinds of thing answer one request differently (shapes that draw themselves, widgets, invoice lines), when a thing keeps state between requests, or when a class must describe itself. Lists of plain records use functional-postscript; plain rendering uses the pscat skill.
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
