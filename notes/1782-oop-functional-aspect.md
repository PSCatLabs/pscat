## Object-oriented PostScript, phase 2c: lib/oop.ps with functional.ps and aspect.ps (issue #1782, 2026-12-13)

The third slice of phase 2 (`docs/design/oop-postscript.md` change 9 and
section 7.7), built on 2a (#1780, `notes/1780-oop-core.md`) and 2b (#1781,
`notes/1781-oop-traits-protocols.md`). Everything is in `lib/oop.ps`; no
engine change, and `lib/functional.ps` and `lib/aspect.ps` are not touched.

What landed:

- **`oop-sender`** `( /selector -- proc )`: the callback `( obj -- ... )` for
  `fp-map`, `fp-each` and `fp-fold`'s map step. A quotation (`fp-compose` and
  `fp--quote` accept it).
- **`oop-bound`** `( /selector obj -- proc )`, in its final form: the same
  quotation as 2a built, now checked when it is made (the receiver must be an
  object, the selector a literal name or a block) and built in local VM.
- **`oop-advise`** `( /Name class /selector decorator -- /Name class )`: a
  decorated subclass. The decorator is `( method -- wrapper )`, as for
  `aop-wrap-def`, so `aop-before`, `aop-after`, `aop-around`, `aop-count` and
  `aop-trace` fit it unchanged.
- **`oop-trace`** `( bool -- )`: a switch that sends every non-compiled send
  through `aop-trace`.
- **`/clone`** `( -- copy )` and **`/with`** `( changes -- copy )`, messages of
  `Object`, declared with `oop-doc`.
- Check corpus 92 to 117 checks (still byte-identical on pscat, packed
  procedures and Ghostscript 10.07.1); a trace program of its own
  (`tests/data/oop_trace.ps`) whose printed lines both interpreters must match;
  a selftest block of the new guards.

### Decisions

1. **Advice makes a real subclass, built by `classbegin`, `def` and
   `classend`.** Every check and the compile step apply to it, it inherits the
   class's fields, traits, protocols and declared stack effects, and the old
   class is untouched (the check compares the table's own procedure with `eq`
   and its length). The wrapper goes through `oop--compile` once more, with the
   target inside it; that is harmless (a copy, with the operators already bound)
   and it means advice may use `/m self send` (compiled) and `/m super send`
   (which then reaches the original). The class given is not changed, so objects
   that exist keep their behaviour; to advise, make objects from the new class.
   The second compile counts `begin` and `end` when they are already operators
   (a compiled body holds them so), so a `/m self send` that the first compile
   left a send, because a local dictionary was open, is still left one (found in
   review: it had become a bare call that a local `/m` shadowed, for every
   decorator that keeps the method as a nested procedure).
2. **Self sends reach the wrapper.** A compiled self send is a bare name, and a
   bare name is looked up in the receiver's table, which in the decorated class
   holds the wrapper. So `oop-advise` with `aop-count` counts the calls a
   sibling method makes, which a send-level switch cannot (see decision 5).
3. **The decorator runs with no library dictionary open, and outside any guard.**
   `oop--guard` keeps its depths in one slot of `oop--state`, and the
   `classend` inside `oop-advise` would overwrite it; the decorator is user code
   and may run another guarded call. So the decorator runs in a `[ ... ]` that
   is checked for exactly one procedure afterwards, and a decorator that fails
   leaves the operand stack as it left it, as any PostScript error does. Nothing
   is open at that point, so the dictionary stack is clean either way. The
   checks after the decorator (name, class, selector, "has no method", result)
   come before anything is built.
4. **Advice runs as a method does**, with the receiver's dictionaries open:
   names in advice read fields first, and `def` in advice is a field `def`
   (an undeclared name is an error), so a variable of the advice's own is set
   with `store`, as the checks do.
5. **Tracing is one switch in the send, chosen once.** `/send` runs
   `oop--state /entry`, which `oop--mode` sets from the two switches: the plain
   send, the checked send, or the traced send around either. A send pays one
   lookup in every mode (it used to pay a test and an `ifelse`: the cost fell by
   4 steps). The traced send builds the quotation `[ sel obj <send> exec ]` and a
   label `Class.selector` in local VM (a block's label is `Class.{block}`), runs
   `aop-trace` on them, and restores the caller's allocation mode before the
   method runs. A receiver that is not an object, or a selector that is neither
   a name nor a block, gets the plain send, so its error is unchanged and nothing
   is printed; an executable name is made literal inside the wrapper, so it is a
   selector as in a plain send.
6. **`aspect.ps` is an optional link.** `lib/oop.ps` has no `@requires`
   (it loads alone, and four tests load nothing else). `true oop-trace` looks up
   `aop-trace` when it is turned on, keeps the procedure in the state, and
   refuses by name if it is missing. A send never looks it up, so a receiver's
   field named `aop-trace` cannot capture it.
7. **`/with` checks each key against the class's declared fields**, not against
   the copy: the copy holds `/oop--isa`, so a test on the copy would let
   `<< /oop--isa Other >> /with` forge the class link. It runs no `/init` (a copy
   is not a construction) and is a shallow copy, as `/new`'s defaults are:
   composite values are shared with the original.
8. **`/clone` and `/with` are built in local VM**, like a send's frame: the copy
   holds the (local) class, which a global dictionary cannot hold on
   Ghostscript. The same for the quotations `oop-sender` and `oop-bound` build,
   which hold the library's own `send`.
9. **`oop-sender` takes `exch` from systemdict at load** (`oop--ops` gained a
   third entry), as `send`'s own frame does with `stopped` and `exec`.
10. **Names.** `clone` and `with` are now Object messages, so a field of that name
   in any class is refused (`oop: /with is a method of a superclass, choose
   another name for the field`) and a method of that name overrides them. The
   repo's classes (`examples/oop`, the prototype, the gallery) use neither.

### Send cost

Same method as 2a and 2b (smallest `--max-steps` for 1000 and 3000 calls in a
`repeat`, the difference over 2000), on this branch's `target/ci/pscat`, with
main's `lib/oop.ps` (2b) measured the same way on the same binary:

| Call | main (2b) | this branch |
|---|---|---|
| Plain procedure call, bare name, compiled self send | 2 | 2 |
| `/m self send` under a local dictionary | 208 | 204 |
| `send` from outside any method | 297 | 293 |
| `send` to another object from a method | 347 | 343 |

The ceilings in `tests/oop.rs` (350 outside, 400 to another object) hold. A
traced send also builds a label, a quotation and `aop-trace`'s wrapper, so it
costs several hundred steps more; the switch is for looking at a program, off by
default.

### Deep sends

Ghostscript 10.07.1, mutual recursion between two objects (the corpus's `ping`):
plain sends finish 900 and overflow at 1000, as in 2b; with tracing on, 820
finish and 840 overflow (each traced send nests the wrapper's frames too).
pscat's own limit is far above (3000 finished in 2a).

### Deviations and known gaps

| What | Why |
|---|---|
| A self send the compiler turned into a bare call is not traced and not checked | It is a call, not a send. `oop-advise` with `aop-trace` traces those calls, because the bare name finds the decorated method. |
| `oop-advise` decorates one selector per call | Chain calls for more: each returns a class the next can take. A selector array would be a spelling to add when someone needs it. |
| A decorator that fails leaves the operand stack as it left it (a `[` mark included, as the decorator runs inside one) | User code in a library call; the dictionary stack is clean. Errors after the decorator (a refused class, say) leave nothing behind. |
| Advice on a class made under `true setglobal` | Defining a class under global allocation already fails on Ghostscript (2a, 2b), so it is not tested here. |
| A decorator that changes the method it is given in place changes the old class too | It receives the table's own procedure, not a copy. aspect.ps's advice builds new procedures and never edits its target. |
| A decorator that leaves a dictionary open is refused, and that dictionary stays open; one that closes more than it opens gets the same message; one that changes the allocation mode is not checked | The dictionary depth is compared around the decorator and the error is raised; cleaning up after a decorator's own `begin` is the decorator's business, as for any code. Round 2 review, minor. |
| The argument checks of `oop-sender`, `oop-bound` and `oop-advise` consume or leave their operands unevenly | Review nitpick; the 2a and 2b guards that open a body clean up, these open nothing. |
| `/clone` is shallow | Composite field values are shared, as `/new`'s defaults are. `/with` with a fresh array is the way to give a copy its own. |
| No `oop-trace` label for the receiver, only the class | `Class.selector` is what `aop-trace` prints for a procedure of your own; an instance has no name. |
| A traced send of a message to a class prints the class's name | `Disc.new` for `/new Disc send`. |
| The `fp-callback` stack-effect check applies to a sender | `fp-map` wants exactly one result and `fp-each` none, so a message that leaves another count raises `fp-callback-stack-effect`; that is `functional.ps` working as designed. |

### Review

Round 2 (a second blank-context agent, limited to the fix) found no blocking
defect: all four corpus runs (pscat, pscat packed, gs, gs packed) print 121 of
121, and sends under `begin`/`end` inside `if`, `ifelse`, `repeat`, `forall` and
`for`, stacked advice and `super` give the same answer advised or not. Its
minor notes are in the table above, and one existing 2a caveat: a `begin` in one
branch of an `if` with its `end` outside it is not counted (the depth count does
not cross procedure boundaries), advised or not.

Round 1 (a blank-context agent, same family; the diff has no cross-family
path): one blocking defect, the recompile above, fixed with a corpus check
that runs the same method under four decorators (it fails without the fix);
`oop-trace` now refuses an `aop-trace` that is not a procedure; a decorator that
leaves a dictionary open is refused. The rest are in the table above.

### Left for later phases

The guide and the `object-postscript` skill (#1783), which should document the
spellings above; the prototype in `examples/oop/` is unchanged (#1788 retires
it).
