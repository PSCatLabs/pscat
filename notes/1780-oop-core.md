## Object-oriented PostScript, phase 2a: lib/oop.ps core (issue #1780, 2026-12-12)

The phase 1 prototype (`examples/oop/oop_proto.ps`, left in place until
#1788) turned into `lib/oop.ps`, following `docs/design/oop-postscript.md`.
What landed:

- `lib/oop.ps`: `classbegin`, `classend`, `send`, `self`, `super`, the root
  class `Object` (`/new`, `/init`, `/class`, `/classname`, `/understands?`,
  `/instanceof?` and a plain `/describe`), `oop-object?`, `oop-class?` and
  `oop-bound`. Tag-catalogued, three `%%SelfTest` blocks, listed in
  `selftest/libraries.txt`. No `@requires`.
- `tests/oop.rs` with `tests/data/oop_checks.ps`: 65 checks. Every check of
  `examples/oop/proto_check.ps`, the repros from #1776's review (R2, R3,
  R4, restin2, forged receivers, killisa) and the rules below. The corpus
  runs on pscat, under `true setpacking`, and on Ghostscript 10.07.1, which
  must print the same lines (it does, byte for byte, in both modes). Also:
  the operator list covers every pscat operator, loading defines only the
  library's names, and send costs stay under ceilings (through the CLI's
  step limit).

### Decisions (design doc section 11)

1. **Errors** stay generated names: `undefined` with the message as the
   offending command (`oop: C does not understand /frob`). One line,
   readable unhandled, and a test can match the whole text.
2. **Operator names** are refused for fields and methods alike, against a
   fixed list in the library: the systemdict operators of pscat and of
   Ghostscript 10.07 (gs's dot names left out), 388 names. Compiled method
   bodies bind (by the library's own walk, not `bind`) only the 315 of them
   that are operators on both interpreters (`pdfmark` is a procedure in gs), so a field can never be captured by an
   operator, pscat and gs refuse the same classes, and they run them the
   same: a local named `max` in a method reads as the local on both (binding
   pscat-only operators made it `max` the operator on pscat only; found in
   review). A local named like a shared operator (`count`) is captured on
   both, as under `bind`. A test fails when pscat gains an operator the
   list lacks.
3. **Spellings for traits and protocols**: left to #1781.
4. **Block sends are not compiled.** `super` in a block is refused by name
   (`super` is a procedure that raises `oop: super works only as /name super
   send inside a method body`).
5. **An undeclared name when the method errors**: removed, and the method's
   own error travels on, as in the prototype.
6. **The current-receiver record** stays in the library's state dictionary,
   checked against the dictionary stack before it is trusted (the
   prototype's identity test). What changed: each send's frame now carries
   its own entry depth, receiver, class, the sender's record and the save
   level (`vmstatus`), so the way out never reads the record. On the way out
   the send compares: if the record no longer names this receiver at this
   depth, or the save level fell below the level at entry, a `restore` in
   the method undid a save made before the send, and the send raises
   `oop: restore in a method of A undid a save made before the send`.
   Ghostscript refuses the `restore` itself with `invalidrestore` (the
   send's frame arrays are on the stacks); the check corpus accepts either.
   When the class itself was made after the save, the restore takes it
   away, so the exit skips the key check and says `oop: restore in a
   method undid a save made before the send`.
   The VM has been restored by the time pscat reports it. A search of the
   dictionary stack (NeWS 1.1's way) was not needed: the frame makes the
   exit safe, and the record test is cheap when no local dictionary is open.
7. **Reserved names** shrink to the vocabulary: the library's keys in
   classes and instances are `oop--` names (an instance carries one,
   `/oop--isa`), so any name starting `oop-` is reserved, plus
   `classbegin classend send self super` and `true false null`.
8. **Packed arrays**: compiled into ordinary arrays, checked under
   `true setpacking` on both interpreters.

Also decided:

- **The field check stays a key count**, one comparison per send. A walk
  of the fields would catch a method that removes one field and adds one
  stray name in the same call, at O(fields) per send; that needs a
  deliberate `currentdict ... undef` and is documented instead. On a
  mismatch the repair path does walk: stray names are removed, removed
  fields are put back with their defaults, a removed `/oop--isa` is put
  back, and the error names the key (`oop: a method removed /x from an
  instance of A`). A class that loses one of its own keys says so (`oop: a
  method removed /oop--own from class K2`).
- **A forged class** is caught: a class is a dictionary whose `/oop--class`
  is itself, so `<< /oop--class 1 >>` or an `/oop--isa` pointing at one
  gets `oop: send needs an object`, before the sender's context is touched.
- **Self sends are compiled** to bare names at `classend` where the
  selector is in the class's table and no `begin` is open at that point in
  the body (counted; a dictionary opened by a procedure the method calls is
  not seen, the same caveat NeWS 2.0 gave). A field and a method may not
  share a name anywhere in the chain, which keeps the bare name honest.
  `/m super send` to a method no superclass has is refused at `classend`.
- **`/new` sent to an instance** is refused by name.

### Send cost

Measured with `--max-steps` (the smallest limit that lets 1000 and 3000
calls in a `repeat` finish; the difference over 2000), pscat 0.7.1 at
`05b9c40e`:

| Call | Steps |
|---|---|
| Empty loop body | 1 |
| Plain procedure call | 2 |
| Bare name inside a method | 2 |
| `/m self send`, compiled | 2 |
| `/m self send` under a local dictionary (not compiled) | 190 |
| `send` from outside any method | 267 |
| `send` to another object from inside a method | 317 |

The prototype (`examples/oop/oop_proto.ps`), measured the same way on the
same binary: 156 for `/m self send`, 238 from outside, 287 to another
object. (Phase 1's own table said 4 for a plain call and 240 from outside,
on an older build.) So a full send costs about 30 steps more than the
prototype's: the receiver check that refuses forged classes, the save-level
read, and a frame that carries everything the exit needs. A self send went
from 156 to 2. `tests/oop.rs` holds ceilings of 350 and 400 and checks that a
compiled self send costs what a bare call does.

### Deep sends

Each send to another object nests a few execution-stack frames. With the
library, Ghostscript 10.07.1 finishes 900 mutually recursive sends between
two objects and raises `execstackoverflow` at 1000; pscat finishes 3000. The check corpus runs 300 and keeps the
dictionary stack at two above the base throughout. The limit is stated in
the library's header.

### Catalogue

`Object` is catalogued as a Dial (a name bound to a value), the nearest of
the catalogue's kinds for a class; it is built inside `{ ... } exec` because
build.rs reads only `/name value def` at the top level, and a tagged
`/Object Object def` follows for the catalogue.

No other library defines or uses `self`, `send`, `super`, `Object`,
`classbegin` or `classend` (checked by grep over `lib/` and `lib/styles/`).

### A pscat VM detail found on the way

pscat's `restore` undoes stores into arrays made after the save (it
journals every store), where Ghostscript discards such arrays instead. The
first version of `send` built its frame with `11 array astore`; a `restore`
inside the method then emptied the frame while it ran, and the send never
returned through its exit. Built with `[ ... ]` the frame is never
journaled. Not a pscat bug for conforming programs (they cannot touch such
an array after the restore); noted here for anyone writing similar code.

### Found in review (PR #1795), and what was done

- A send at top level under `true setglobal` failed on Ghostscript
  (`invalidaccess`: the frame array cannot hold local objects in global VM)
  after it had changed the record, leaving the receiver open. The frame, the
  record check's dictionary-stack copy and the whole way out of a send
  (whose repair path makes dictionaries) now run in local VM; the method
  still runs under the caller's mode, and the way out puts it back on every
  exit. Checked at top level and inside a method, with a field typo under
  global mode (round 2 of the review).
- A refused selector (`5 a send`) left the class as an extra operand. Fixed
  and checked.
- A message longer than about 1000 characters (a very long selector) became
  Ghostscript's `limitcheck` in `cvn`; messages are now cut to 200
  characters.
- Known and documented, not changed:
  - a `begin` inside a nested procedure (`true { 1 dict begin } if`) is
    not seen by the self-send rewrite, the same caveat as a dictionary opened
    by a called procedure;
  - a self send left a send under a local dictionary also writes into that
    dictionary, so a setter called that way does not change the field (the
    shadowing of 7.2, for writes);
  - a method that overwrites `/oop--isa` with another class is not caught by
    the key count.

### Left for later phases

Traits, protocols, declared stack effects and the full `/describe` (#1781);
`oop-sender`, `oop-advise`, send tracing, `clone` (#1782); the guide and
skill (#1783). `oop-bound` is here only because the prototype's checks use
it; #1782 owns its final form.
