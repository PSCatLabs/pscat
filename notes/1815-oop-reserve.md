## oop: oop-reserve, so a host can protect its own words (issue #1815, 2026-12-14)

Phase 0.2 of the NeWS-on-pscat roadmap (`docs/design/news-on-pscat.md`,
section 8; parent epic #1813). `lib/oop.ps` already refused a field or method
named like an operator, one of its own `oop-` keys or its vocabulary (#1780),
but knew nothing of a host's words. Inside a method the instance sits above
the host's dictionaries, so a field called `width` hides psanim's `width` for
that object's methods, silently (section 1, gap 2). The sketches in
`examples/oop_psanim/` walked into three of them (`backdrop`, `ground`, `note`).

### Decision: one word, `oop-reserve`

`oop-reserve` ( `/name --` or `[ /name ... ] --` ) adds names to a dictionary
of the host's words, `oop--hostwords`, which `oop--plain` (the name check
every own field, method and protocol selector goes through) reads after the
operator list. A class that takes one is refused when it is closed:

    oop: /backdrop is reserved by the host, choose another for a field or method

- A separate dictionary, not `oop--reserved`, so the message says where the
  name comes from ("by the host"); the library's own vocabulary keeps its
  message. The check holds the dictionary itself (`//oop--hostwords`), and
  `oop-reserve` puts into it, so the five call sites see later additions.
- The argument is a name, or a literal array of names (packed accepted, as
  `oop--fieldsdict` does). Every element is checked before any is added, so a
  refused call (`[ /a 5 ] oop-reserve`) reserves nothing.
- A reservation is an ordinary `put`: with the library in local VM (loaded
  normally) a `restore` of a save made before it takes it back. A host
  reserves once, in its prelude, before the program's first save. Loaded
  under `true setglobal`, the dictionary is global and Ghostscript keeps a
  reservation across a `restore` while pscat drops it (pscat has one VM,
  `docs/dev/HANDOFF.md`, #1146): a known pscat difference, not this word's.

### What it does not do (documented in the library header)

- **No recheck of what exists.** A class, trait or protocol closed before
  the call is not checked again, and a subclass's inherited fields are not
  checked, nor what a class takes from a trait closed earlier (they never
  pass through `oop--plain`; only a class's or trait's own names do). The host calls it before any class is defined; a recheck would need
  a list of every class, which the library does not keep. Pinned by a check
  (a class closed before the reservation, and a subclass of it, still work).
- **An override is a new own name.** After `/tick oop-reserve`, a subclass
  of a class closed earlier that overrides `/tick` (or `oop-advise` on
  `/tick`, which defines it in a subclass) is refused; a subclass that does
  not define it closes. Reserve before the classes exist and this never
  comes up.
- **Top-level procedures are not covered.** `cast.ps`'s `backdrop` is a
  global procedure, not a field or method, so no class check can see it;
  renaming it is the example's business (stage 2 of this issue).
- **psanim's word list is not here.** psanim's prelude makes the call
  (roadmap 0.3, psanim repo); this library knows no host by name.

### Cost

`send` is not touched: the extra test runs only at `classend`,
`oop-traitend` and `oop-protocol`, once per own name. pscat `ci` build at
`2fdbdd99` plus this change, steps per call in a `repeat` loop (the difference
between 1000 and 3000 calls over 2000, as in #1803):

| Call | `origin/main` | this change | this change, 9 words reserved |
|---|---|---|---|
| `send` from outside any method | 293 | 293 | 293 |
| `send` to another object from a method | 343 | 343 | 343 |

Loading the library costs 103 steps more (the new definitions), and the
`oop-reserve` call with nine names 121 more, once.

### Tests

- `tests/data/oop_checks.ps`, 11 more checks (144), placed last since a
  reservation lasts for the rest of the program. The same lines print on
  pscat and on Ghostscript 10.07.1, each plain and under `true setpacking`
  (one md5 for all four). Covered: a reserved field (dictionary and array
  forms), a method, a trait's field and method, a protocol selector, the
  single-name, array and packed-array forms, the refusal of a bad argument
  and that it reserves nothing, classes closed earlier still working, a
  reservation under global allocation, one undone by `restore`, and the
  operator message still coming first.
- A `%%SelfTest` block, `oop-reserve`, in `lib/oop.ps`.
- Mutations, by hand: with the `oop--hostwords` test in `oop--plain` taken
  out, 7 checks fail; with the elements added as they are checked (no
  check-first), the "reserves none of them" check fails.

### The sketches' three names, and the docs

After #1814 (the guide's section on objects that move) and #1816 merged, the
three psanim words the sketches reused were renamed: `cast.ps`'s global
procedure `backdrop` to `castBackdrop` and its `Spark` field `ground` to
`sparkGround`, and `desk.ps`'s `Desk` field `note` to `deskNote` (the quotes
of the `/paint` line in `docs/design/news-on-pscat.md` and
`site/news-on-pscat.html` follow). Frames are unchanged: the strips of both
files and ten single frames (cast ticks 0, 1, 45, 120, 300; desk ticks 0, 36,
80, 140, 300) render to the same PNG md5 before and after, and the 2x renders
(`--dpi 144`) of the renamed files have the same pixels as the committed
`gallery/specimens/oop_cast.png` and `oop_desk.png`. `tests/oop_psanim.rs` has a new
test that loads both sketches with nine psanim words reserved (they run
clean) and puts each old field name back (refused at `classend`).

`docs/guides/objects.md` ("Names to keep out of your objects") replaces its
"until `oop-reserve` lands" sentence with the call and a sample whose output
is checked; "Names and checks" and the table of names list it; the
`object-postscript` skill says the same in its mistakes list and table.

### DEVIATIONS

| Asked | Shipped | Why |
|---|---|---|
| "a class that defines `/backdrop` as a field then fails at classend" | It does; a trait fails at `oop-traitend` and a protocol at `oop-protocol`, which run the same name check | One check for every place a name is declared. |
| The issue's form `[names] --`, or one name | Both, plus a packed array | Matches how the library accepts field lists. |
| Rename the three shadowing words | Renamed; `backdrop` is a global procedure, which `oop-reserve` cannot see, so the new test covers the two fields only | A global name is outside what a class check can reach; the guide says so. |
