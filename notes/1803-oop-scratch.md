## oop: library procedures called from a method (issue #1803, 2026-12-13)

Found in #1786 (PR #1799): artkit, pagekit, fontkit and most of `lib/` keep a
procedure's working values in names defined with `def` (`/tkx exch def`,
`/pgzw exch def`). In a method the top dictionary is the receiver, so those
names land in the instance and the field check (#1780) refuses the send when
it returns: `oop: undeclared field /pgzw defined in a method of Label`. Any
method that draws with a library hit it. `examples/oop_invoice.ps` worked
around it with its own `/scratch { 24 dict begin exec end } def`.

### Decision: a library word, `oop-scratch`

`oop-scratch` ( `... proc -- ...` ) runs the procedure with a fresh
dictionary on top and drops the dictionary when the procedure returns. The
procedure's `def`s land there, and the receiver's fields and methods are
still readable below it. It is the invoice's helper with these changes:

- it refuses an argument that is not a procedure (packed or not):
  `oop: oop-scratch takes a procedure`;
- the dictionary is made in local VM whatever the allocation mode, so a
  library can `def` a local value in it under `true setglobal` (Ghostscript
  refuses a local value in a global dictionary with `invalidaccess`);
- it is bound, so a later redefinition of `begin`, `exec` or `end` does not
  change it.

The issue's other option, a fresh dictionary above the instance on every
send, was rejected:

1. A direct stray `def` would land in that dictionary too, so the
   undeclared-field check could no longer catch `/oops 3 def`: the second
   acceptance item.
2. `def` of a declared field is the documented setter (`/r r 2 mul def`, a
   block `{ /r 30 def } d send`), and it would write into the dictionary
   instead. Copying declared fields back from it when the send returns does
   not help: `lib/` defines `/x`, `/y`, `/r` and `/i` as working names in
   three to six files each, so a library call would silently overwrite a
   receiver's `x` or `r`. Shapes with `x` and `y` fields are the guide's first
   example.
3. A compiled self send is a bare call with no frame to hang a dictionary
   on, and a `dict` per send costs steps under the 350 and 400 ceilings.

`oop-scratch` copies nothing back for the same reason as 2: a library's `x`
stays in the scratch dictionary and the receiver's `x` is untouched.

### What it leaves hazardous (documented, pinned in the checks)

- A field `def` inside the body is lost, and so is the write of a setter
  called from inside it (a self send there is compiled to a bare call, and
  its `def` reaches the scratch dictionary). `store` finds the field. The
  guide says to wrap the library call, not the whole method.
- A library name equal to a field hides the field for the rest of the body
  (the invoice's second rule).
- An error inside the body, or an `exit` out of it to a loop in the method,
  leaves the dictionary open until the send that runs the method returns
  (the send closes whatever its method left open); the rest of the method
  runs with it on top, so a field `def` there is lost and a stray `def` is
  not caught. No `stopped`: it would
  cost more and turn such an `exit` into `invalidexit`. Outside any method
  the dictionary stays open, as after any failed `N dict begin`.

An error at the end of the body when a scratch key is a declared field was
considered (it would catch the lost field `def`), and not taken: a library
call defining `/x` under a receiver with an `x` field is the ordinary case,
and it would refuse it.

### The two frictions of #1787 (`notes/1787-oop-font-functors.md`)

- **Fields visible to code a method runs** (friction 2, a wrapper's inner
  paint seeing the wrapper's fields): not changed. `oop-scratch` adds a
  dictionary on top and leaves the receiver's below it, so library code
  still reads a field named like a global it uses. Hiding the receiver
  would also hide the fields from the body, which is where the invoice reads
  them; that would be another word with other rules, not this one.
- **A local dictionary turns a self send into a full send** (friction 3):
  not met here. The `begin` is inside `oop-scratch`, so the compiler sees no
  local dictionary in the method and still rewrites `/m self send` in the
  body to a bare call, 2 steps (tested). That bare call is also why a setter
  reached from the body writes into the scratch dictionary.

### Cost

pscat `ci` build at `bdc4e54d` plus this change, steps per call in a
`repeat` loop (the difference between 1000 and 3000 calls over 2000):

| Call | Steps |
|---|---|
| `send` from outside any method | 293 (unchanged) |
| `send` to another object from a method | 343 (unchanged) |
| `{ } oop-scratch` | 31 |
| `/m self send` inside an `oop-scratch` body | 2 |

`send` itself is not touched. `tests/oop.rs` holds a 50-step ceiling for
`oop-scratch` and checks that the self send inside it costs what a bare call
does.

### Tests

- `tests/data/oop_checks.ps`, 12 more checks (133), the same lines on pscat,
  on Ghostscript 10.07.1 and on both under `true setpacking`. A stand-in
  procedure that keeps working names with `def` (one named like a field) is
  refused called bare, with its field `def` sticking, and works under
  `oop-scratch` with the object untouched. Also pinned: a field `def` inside
  is lost and `store` works; a setter called inside is lost; a stray `def`
  in the method outside `oop-scratch` is still caught and one inside is
  dropped; an error inside leaves nothing open once the send returns;
  nesting, `self` inside it, a send to another object from inside it;
  `exit` out of it; use outside any method; global allocation; the refusal.
- `tests/oop.rs`: a method calling artkit's `showctr` and pagekit's
  `pgzfitmax` is refused bare and works through `oop-scratch` (pscat only,
  the libraries are pscat's); the cost assertions above. A `%%SelfTest`
  guard in `lib/oop.ps`.
- Mutations, by hand: with `false setglobal` taken out of `oop-scratch` the
  corpus fails on Ghostscript (`invalidaccess` in `def`; pscat accepts a
  local value in a global dictionary, so only the Ghostscript run guards
  this); with the `pgzfitmax` call taken out of the artkit and pagekit test
  its shrink assertion fails.
- `examples/oop_invoice.ps` drops its `scratch` helper and calls
  `oop-scratch` in its six methods: the page renders byte-identical to
  `origin/main`'s (same PNG md5), and `tests/oop_invoice.rs` passes unchanged.

### DEVIATIONS

| Asked | Shipped | Why |
|---|---|---|
| A method calling a library procedure works "without a hand-written wrapper, or with one documented library word" | One documented library word, `oop-scratch` | The automatic form breaks the field check and field `def`s (above). |
| The guide's hazards section updated | A new section, "Calling library procedures from a method", plus a hazards entry for what `def` does inside `oop-scratch` | The word needed a place of its own before its hazards. |
