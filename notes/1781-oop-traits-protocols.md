## Object-oriented PostScript, phase 2b: traits, protocols and /describe (issue #1781, 2026-12-12)

The second slice of phase 2 (`docs/design/oop-postscript.md` sections 6,
changes 8, 10 and 11, and 7.5 to 7.6), built on 2a (#1780,
`notes/1780-oop-core.md`). Everything is in `lib/oop.ps`; no engine change.

What landed:

- **Traits.** `/Name fields oop-traitbegin ... oop-traitend def` (a body like
  a class body, without `super`) and `[ T1 T2 ] oop-uses` in a class body.
  Flattened into the class's one method table at `classend`.
- **Protocols.** `/Name << /selector (effect) ... >> oop-protocol def`,
  `[ P ] oop-implements` in a class body, checked at `classend`, and
  `oop-conforms?` for any value.
- **Declared stack effects and summaries.** `/selector (effect) (summary)
  oop-doc` in a class or trait body. Object's messages are declared.
- **`/describe`** prints the class and its chain, its traits and protocols,
  its fields with their defaults and its messages with their effects and
  summaries.
- **`/superclasses`**, the one NeWS 2.0 introspection name 7.5 lists that 2a
  lacked. It is a class message too.
- **Checked mode**, `true oop-checked` (design section 10, phase 2.2).
- Five `%%SelfTest` blocks (two new); `tests/data/oop_checks.ps` goes from 65
  to 92 checks, still byte-identical on Ghostscript 10.07.1, plain and under
  `true setpacking`. A test in `tests/oop.rs` checks that `/describe` prints
  the text the corpus compares.

### Decisions

1. **Spellings** (design section 11, question 3, left open by 2a): the
   design's 7.6 sketch, kept: `oop-traitbegin`, `oop-traitend`, `oop-uses`,
   `oop-protocol`, `oop-implements`, plus `oop-doc`, `oop-conforms?` and
   `oop-checked`. `oop-traitbegin` takes the name like `classbegin`, and
   `oop-traitend` and `oop-protocol` leave `/Name value` like `classend`, so
   every definition ends in `def` the same way. All carry the `oop-` prefix
   (design 7.9: only the NeWS five are bare).
2. **Precedence in a class**: the class's own method, then a trait's, then
   an inherited one (Schärli et al.: class methods override trait methods,
   which override superclass methods). Two traits that give one method are
   an error at `classend` naming both traits, unless the class defines it.
   There is no aliasing or exclusion: a class that wants one trait's version
   writes its own.
3. **Trait fields** are "the fields its methods need". A field the class or a
   superclass already declares is shared and keeps that declaration's
   default, so a trait can say it needs `/x` without fighting `Shape`'s `/x`.
   Two traits that give one field different defaults are a conflict unless
   the class declares the field. Defaults are compared by `oop--same`: `eq`
   for simple values, and for arrays and dictionaries the same type, length
   and `eq` entries one level deep (plain `eq` is identity for composites,
   and `[ ] [ ] eq` is true on Ghostscript and false on pscat; found in
   review). A trait's method may not
   share a name with any field of the class, the same rule as for the
   class's own methods.
4. **A trait is compiled twice.** At `oop-traitend`, to refuse `super` with
   the trait's name (`oop: super in a method of trait T; a trait cannot use
   super`). Then again in each class that uses it, against that class's
   table, so `/m self send` in a trait method becomes a bare call wherever
   the class understands `m`.
5. **A protocol is structural.** `oop-conforms?` asks only whether the
   value's class table has every selector, as Go and PEP 544 do; claiming a
   protocol with `oop-implements` adds the check at `classend` and lists it
   in `/describe`. A subclass keeps its superclass's protocols. For a class,
   `oop-conforms?` answers for its instances, the same reading as
   `/understands?` sent to a class (2a): a class itself answers only the
   class messages.
6. **Effects are parsed once, when declared.** Words are split on white space
   (not with `token`, so `[x y]` or `%` inside an effect cannot confuse it);
   the one `--` separates inputs from outputs; a word containing `...` makes
   the effect variadic, and checked mode skips it. Declarations are inherited,
   come with a trait's methods, and fill in from a protocol where nothing
   else declares the selector. A class's own declaration (or an inherited
   one, or an earlier protocol's) must agree with a claimed protocol's in-
   and out-counts; a variadic effect on either side agrees with anything.
   When two protocols disagree the error names both. An
   overriding method with no `oop-doc` keeps the inherited declaration: an
   override keeps the contract.
7. **`/superclasses`** returns the direct superclass in an array (empty for
   Object). NeWS 2.0's guide lists it among the class methods (G20
   pp.113-116); with multiple inheritance it was the array given to
   `classbegin`. The design keeps single inheritance, so the array has one
   class. The exact NeWS return shape was not re-checked in the scan.
8. **Determinism.** Every report built from a walk is sorted by name first
   (`oop--sorted`; since review, the class's own fields and methods too), because `forall` over a dictionary runs in a different
   order on pscat and Ghostscript: which conflict, which missing message,
   and the lists in `/describe`. With several missing protocol messages the
   first by name is named. The order of `oop-uses` decides which trait
   conflict is found first.
9. **`/describe` prints values with the library's own formatter**
   (`oop--show`): numbers, booleans, strings in parentheses, names, `null`,
   an array one level deep, `{...}` for a procedure, `class C` / `instance of
   C` for objects, and `-type-` for anything else. `cvs` of the reals tried
   (0.5, 3.14159, 2.5e-3) matched on both interpreters. `oop--describe`
   returns the text, so the check corpus compares it with `eq`. It and
   `/superclasses` build in local VM, so both work under `true setglobal`
   on Ghostscript too (found in review: a dictionary or object default left
   its value behind in the first `oop--show`, and global allocation made
   Ghostscript refuse the local class).
10. **Checked mode** is a switch in `send`: the 2a send is now `oop--send`,
    and `/send` picks it or `oop--checked`. A checked send whose message
    declares a fixed effect records the operand-stack depth with the inputs
    on it and, when the send returns, raises `oop: /m of C is declared (x --
    y z) but changed the stack by 2`. The frame is built in local VM (2a's
    lesson for global allocation) with `[ ]`, not `astore`. A send that
    fails is not checked; its own error travels on. A self send compiled to a
    bare name is a plain call and is not checked.

### Send cost

Same method as 2a (the smallest `--max-steps` for 1000 and 3000 calls, the
difference over 2000), on this branch's `target/ci/pscat`, with main's
`lib/oop.ps` measured the same way on the same binary for comparison:

| Call | main (2a) | this branch |
|---|---|---|
| Plain procedure call | 2 | 2 |
| Bare name, and a compiled self send | 2 | 2 |
| `/m self send` under a local dictionary | 200 | 208 |
| `send` from outside any method | 289 | 297 |
| `send` to another object from a method | 339 | 347 |
| The same two, checked mode on | | 494, 544 |

The switch costs 8 steps a send. (2a's notes give 267 and 317 for the same
calls; the binary has moved since, and main's library measures 289 and 339
on it.) The ceilings in `tests/oop.rs` (350, 400) still hold.

Deep sends are unchanged: Ghostscript 10.07.1 finishes 950 mutually recursive
sends between two objects and raises `execstackoverflow` at 1000, for main's
library and this one; pscat finishes 3000. With checked mode on, each send
nests one more procedure: Ghostscript finishes 800 and overflows at 850.

### Deviations and known gaps

| What | Why |
|---|---|
| No `/subclasses`, `/descendantof?` | NeWS 2.0 had them; design 7.5 does not list them. `/subclasses` needs a class to change after `classend` (closed classes, change 6). `/instanceof?` covers the common question. |
| No trait that uses traits, no aliasing or exclusion | First version, as the design says. A class resolves a conflict by defining the method. |
| No `super` in a trait | Design change 8. A trait method calls the class's methods by bare name. |
| A trait's constants count as methods | A non-procedure in a trait body is copied into the table like one in a class body. |
| A failed `oop-doc`, `oop-uses` or `oop-implements` leaves the class body open | Like any other error in a class body: the body is open until `classend`, which is not reached. `classend`, `oop-traitend` and `oop-protocol` refuse with nothing left open. |
| Checked mode does not check a block send or a self send compiled to a bare name | A block declares no effect; a bare call is not a send. |
| Defining a class, trait or protocol under `true setglobal` fails on Ghostscript (`invalidaccess`) and works on pscat | Already so for a plain class on main (2a); sends, `/describe` and `/superclasses` under global allocation work on both. |
| Trait defaults are compared one level deep | A nested empty composite (`<< /dash [ ] >>` from two traits) still compares inner values with `eq`, which pscat and Ghostscript answer differently for `[ ]`. Review round 2 nitpick; declare the field in the class to settle it. |
| Simple defaults of different types (`1` and `1.0`) count as different | `oop--same` checks the type first. Review round 2 nitpick; declare the field in the class. |
| A variadic protocol effect listed first is kept | A later fixed effect is then not compared with another fixed one, and checked mode skips the selector. Review round 2 nitpick. |
| A clash with a declaration that came from a trait or an inherited protocol names the class | It says `/m in C is declared`; the source is not recorded for those. |
| A real field default prints with `cvs` | Same text on both interpreters for the values tried; not proven for every real. |

### Left for later phases

`oop-sender`, `oop-advise`, send tracing, `clone` and copy-with-changes
(#1782), and the guide and skill (#1783), which should document the spellings
above. The prototype in `examples/oop/` is unchanged (#1788 retires it).
