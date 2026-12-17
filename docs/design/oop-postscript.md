# Object-oriented PostScript: research and design

Phase 1 of epic #1774. Written 2026-12-12. The readable version of this
research, with pictures, is the site page
[`site/oop-postscript.html`](../../site/oop-postscript.html) (served as
`oop-postscript.html` on the pscat site from the next release).

**What this decides.** pscat gets an object system in the style of NeWS: the
same words (`classbegin`, `classend`, `send`, `self`, `super`), the same
feel inside a method (fields are bare names), written in pure PostScript as
`lib/oop.ps`. It is not a copy of the 1986 design. Eleven changes come from
what the field learned since; section 6 lists them with their costs. No
engine change is needed for phases 2 and 3.

The phase 1 prototype, [`oop_proto.ps`](https://github.com/PSCatLabs/pscat/blob/dea2c67fc9694e7591a2e7d230a4519839775fe7/examples/oop/oop_proto.ps), with three
use-case sketches and a check file beside it, ran unchanged on pscat and on
Ghostscript 10.07.1. It is retired (#1788): `lib/oop.ps` replaced it, the
showcases in section 9 run on the library, and the files stay readable in
git history at the commit the links here name.

## Contents

1. [Sources, and how far each was checked](#1-sources-and-how-far-each-was-checked)
2. [What the NeWS object system did](#2-what-the-news-object-system-did)
3. [What depended on the NeWS interpreter](#3-what-depended-on-the-news-interpreter)
4. [The mapping to pscat](#4-the-mapping-to-pscat)
5. [Engine support](#5-engine-support)
6. [Hindsight review](#6-hindsight-review)
7. [The design](#7-the-design)
8. [What the prototype showed](#8-what-the-prototype-showed)
9. [Use cases](#9-use-cases)
10. [Phases 2 and 3, revised](#10-phases-2-and-3-revised)
11. [Questions phase 2 settled](#11-questions-phase-2-settled)
12. [References](#12-references)

## 1. Sources, and how far each was checked

Every claim about NeWS below carries a source key and one of three marks:

- **V** (verified): the source text was read during this research and says
  this. The reading was done by research sub-agents on 2026-12-12; the
  headline claims from the source archive were then spot-checked by hand.
  Scanned manuals were read through their OCR text, so page numbers are the
  printed ones and short quotes may carry OCR noise.
- **S** (secondary): a later recollection or a summary, not a primary document.
- **I** (inferred): a conclusion of this research, not a statement in a source.

| Key | Source |
|---|---|
| D86 | Owen Densmore, "Object Oriented Programming in NeWS", USENIX Monterey Graphics Workshop, November 1986. Read in full, including the source listing in its Appendix A. [bitsavers](https://bitsavers.org/pdf/sun/NeWS/Densmore_-_Object-Oriented_Programming_in_NeWS_Monterey86.pdf) |
| M11 | NeWS 1.1 Manual, Sun, 15 January 1988, chapter 6 "Classes", pp. 63-70. [bitsavers](https://bitsavers.org/pdf/sun/NeWS/NeWS_1.1_Manual_198801.pdf) |
| R11 | NeWS 1.1 Release Notes, January 1988. [bitsavers](https://bitsavers.org/pdf/sun/NeWS/NeWS_1.1_Release_Notes_198801.pdf) |
| G20 | NeWS 2.0 Programmer's Guide, 800-2379-10, 25 August 1989, chapter 4 "Classes", pp. 71-116. Read in full. [bitsavers](https://bitsavers.org/pdf/sun/NeWS/800-2379-10_NeWS_2.0_Programmers_Guide_Aug89.pdf) |
| XR | X11/NeWS Release 1.0 Notes, 800-3160-10, August 1989. [bitsavers](https://bitsavers.org/pdf/sun/NeWS/800-3160-10_X11_NeWS_1.0_Release_Notes_198908.pdf) |
| TNT | The NeWS Toolkit Reference Manual (TNT 2.0), 800-5543-10, March 1991. [bitsavers](https://bitsavers.org/pdf/sun/NeWS/800-5543-10_The_NeWS_Toolkit_Reference_Manual_Mar1991.pdf) |
| BK | Gosling, Rosenthal, Arden, *The NeWS Book*, Springer, 1989. [bitsavers](https://bitsavers.org/pdf/sun/NeWS/The_NeWS_Book_1989.pdf) |
| DSHR | David Rosenthal, "History of Window Systems", 4 March 2021. [blog.dshr.org](https://blog.dshr.org/2021/03/history-of-window-systems.html) |
| SRC | The NeWS 1.1 source archive, [github.com/DVRC/NeWS_1.1](https://github.com/DVRC/NeWS_1.1): `lib/NeWS/class.ps` (338 lines, SCCS 9.6 88/01/19) and the server's `moremisc.c`. Read for reference only; see the note below. |
| DH | Don Hopkins: his NeWS archive at [donhopkins.com](https://www.donhopkins.com/home/archive/NeWS/), "The Shape of PSIBER Space" (1989) and his HyperLook article (both read through the Wayback Machine, since Medium refused the fetch), "The X-Windows Disaster" in *The UNIX-HATERS Handbook* (1994), and a [Hacker News comment](https://news.ycombinator.com/item?id=18314265) of 27 October 2018 ("NeWS was architecturally similar to what is now called AJAX"). |
| CHAT | The owner's ChatGPT conversation linked from #1774, read in a browser on 2026-12-12. Secondary throughout. |

**The source archive and its licence.** SRC has no licence file. Its README
calls it abandonware kept for archival; the files carry Sun copyright lines
and no grant. So it was read to learn how the mechanism worked and nothing
was copied: the prototype was written from this document, not from
`class.ps`. One caveat on what it is evidence of: the `lib/NeWS/` files come
from Don Hopkins's archive and its README says some were customised, so
"this is Sun's 1.1 as shipped" is inferred from the SCCS line (I).

**Not found or not opened.** The NeWS Technical Overview (1986/87); Densmore
and Rosenthal's 1987 toolkit paper; the X11/NeWS and TNT versions of
`class.ps` (so the default multiple-inheritance order is unverified); the
TNT 1.0 and 3.0 manuals; HyperLook's own manuals. The NeWS 2.1 guide was
searched in OCR text, not read end to end.

## 2. What the NeWS object system did

### 2.1 The idea (1986)

PostScript already had the two parts of an object system: dictionaries that
hold named values, and a dictionary stack that names are looked up through.
Densmore's observation was that a class can be a dictionary, an instance can
be a dictionary, and method lookup can be the ordinary name lookup, if the
right dictionaries are on the stack. "PostScript could implement classes
with no modifications!" (D86, V). The 1986 implementation is "entirely in
PostScript" (D86, V; BK p.121 repeats it, V). The paper calls it "our
initial attempt at introducing a Smalltalk style class mechanism to
PostScript" (D86, V). Classes were added "just before our beta release"
(D86, V).

### 2.2 Defining a class

```postscript
/Circle Shape                       % name, superclass
dictbegin /r 10 def dictend         % instance variables with initial values
classbegin
  /area { r dup mul 3.14159 mul } def
classend def
```

- `classname superclass instancevariables classbegin` opens an empty class
  dictionary on the dictionary stack. The instance variables are an array
  of names (initialised to null) or a dictionary (initialised to its
  values). Everything defined up to `classend` is a class variable or a
  method. (D86; M11 p.65, V)
- `classend` closes it, "turns it into a true class dictionary", compiles
  the methods, and leaves the name and the class for `def`. (D86; M11 p.66, V)
- An instance holds a copy of the instance variables of its class and of
  every superclass. Class variables and methods live only in class
  dictionaries. (D86; G20 p.72, V)

### 2.3 Sending a message

`<args> /method object send <results>`. The method is usually a name, "but
it can be a arbitrary procedure" (D86; M11 p.66, V): `{ ... } object send`
runs a block as if it were a method of the object.

What `send` does to the dictionary stack changed between versions:

| Version | What is pushed | The sender's dictionaries | Source |
|---|---|---|---|
| 1986 (PostScript) | The class chain root first, then the instance on top: N+1 dictionaries for a chain of N classes. | Left in place underneath. Nothing is removed. | D86 Appendix A, V |
| 1.1 (C primitive) | The same N+1 dictionaries. | If a send is already running, its dictionaries are popped first and put back afterwards. With no enclosing send, the receiver's go on top of the caller's stack. | SRC `moremisc.c`, V |
| 2.0 | The "inheritance array", root-most at the bottom, the object on top. | "Any existing send context is temporarily removed from the dictionary stack"; a local dictionary on top is removed too, and both come back afterwards. | G20 pp.80-81, V |

In 1.1 `send` is a C primitive. `class.ps` also contains a PostScript
`send`, but it is defined with `?def` (define only if `systemdict` lacks the
name), so it never takes effect (SRC, V). The primitive records where the
receiver's dictionaries begin and pops back to that mark when the method
ends, which also repairs a method that left a `begin` open. `stop` unwinds
every send frame on its way to the nearest `stopped`, and a send frame ends
an `exit` search, so `exit` never crosses a send (SRC, V). The dead
PostScript fallback has none of that protection (SRC, V).

The reason 2.0 gives for removing the sender's local dictionary: methods
assume `/variable value def` lands in the instance, so nothing else may be
on top (G20 p.91, V).

### 2.4 self and super

- `self` returns the receiver. In 1986 and 1.1 it is one line of
  PostScript: find the topmost dictionary on the stack that has the
  parent-link key (D86 Appendix A; SRC, V). In 2.0 it is an operator
  (G20 p.87, V).
- `super` is not an operator in 1986 or 1.1. It is a word the **method
  compiler** recognises. At `classend`, every method body is walked and
  rewritten (D86 Appendix A; SRC, V):
  - `/m self send` becomes the bare name `m`: an ordinary lookup through
    the dictionary stack, with no send at all.
  - `/m super send` becomes a call that starts looking for `m` at the
    parent of the class the method is written in, and runs what it finds
    without touching the dictionary stack. The source comment calls this a
    hack (SRC, V).
- So in 1986 and 1.1 `super` is static: it means "above the class this
  method was defined in". In 2.0, with multiple inheritance, it became
  dynamic: "the class that follows the method's class in the inheritance
  array that is currently on the dictionary stack" (G20 p.88, V).
- A procedure sent directly was not compiled, so `self` and `super` did not
  work in it; `{...} /doit obj send` compiled it first (D86; M11 p.69, V).
  In 2.0 the compiler does not rewrite self sends inside a local
  dictionary, which it tracks by counting `begin` and `end`: "The method
  compiler can be fooled" (G20 p.92, V).

### 2.5 Making instances

- 1986 and 1.1: `Object` has `/new` and `/doit` (and an obsolete `/set`).
  There is no `/newinit` anywhere in the 1.1 tree (SRC, V). A subclass
  overrides `/new` with the cliché `/new super send begin ... currentdict
  end` (D86; M11 p.68, V).
- 2.0: "A class should not need to define its own /new method". `/new`
  sends `/newobject` to the class, which builds the instance, then
  `/newinit` to the instance; an overriding `/newinit` sends `/newinit` to
  super first (G20 pp.97-98, V). TNT spells it `/NewInit` (TNT p.36, V).

### 2.6 Class variables, instance variables and promotion

- `def` inside a method stores into the top dictionary, normally the
  instance. `store` updates the name wherever it is first found, which for
  a class variable is the shared class dictionary (D86; G20 pp.84, 104, V).
- So a class variable becomes a per-instance variable the first time a
  method `def`s it. 2.0 named this **promotion**: `promote` is "just a
  formal way to use def instead of store", with `unpromote` and `promoted?`
  beside it (G20 pp.103-104, V). The 1.1 clients already relied on it:
  demos send a block that `def`s `PaintClient` into one window to override
  the class default (SRC demos, V).
- The manual's own warning: "you should always use store to define values
  of class variables", under the heading "Avoiding an Accidental
  Promotion" (G20 p.104, V).
- 2.0 also has per-instance methods: `/installmethod` sent to an instance
  "creates an 'instance method'" (G20 p.93, V).

### 2.7 Multiple inheritance

- None in 1986 or 1.1: one parent link, and the chain array is built by
  appending (SRC, V).
- "The class system now supports multiple inheritance" in X11/NeWS, August
  1989 (XR §2.5, V). `classbegin` takes one superclass or an array.
- The order of a class's "inheritance array" must satisfy three rules
  (G20 p.109, V): classes on one branch appear leaf to root; the order
  given to `classbegin` is kept; the order in every superclass's own array
  is kept. These are the constraints that C3 linearisation later made
  precise (I; Barrett et al. 1996).
- The default order is not specified: "the classend operator uses an
  algorithm to construct a default order" (G20 p.108, V), and the guide
  shows two valid orders for one example without saying which is produced.
  The source that would settle it was not found.
- `super` then depends on the receiver: the same method sees a different
  `super` when it runs for a subclass with a different array
  (G20 pp.112-113, V).
- TNT used mixin classes "to implement multiple inheritance" (TNT p.xxiv, V).

### 2.8 Introspection

- 1986 and 1.1: none beyond reading the class's own keys (`ClassName`,
  `SubClasses`, the parent links) and a debugging print (D86; SRC, V).
- 2.0: operators `isobject?`, `isclass?`, `isinstance?`; methods
  `/superclasses`, `/subclasses`, `/class`, `/classname`, `/instanceof?`,
  `/descendantof?`, `/understands?` (G20 pp.113-116, V).
- There is no `doesNotUnderstand`: a failed lookup "returns an error"
  (G20 p.81, V). `/SubClassResponsibility` raises a deliberate error
  (G20 p.102, V).

### 2.9 What its users said hurt

Nobody in the sources calls the object system a mistake. Alan Kay, quoted
by Rosenthal, says of Densmore's paper that it is "so good" he does not
"want to sully it with any criticisms", and in the same passage that
"Postscript was not well set up to be a general programming language"
(DSHR, V). The documented hazards:

- Accidental promotion through `def` (G20 p.104, V).
- Method names colliding with operator names once procedures were bound
  automatically: 1.1 renamed `/show` to `/popup`, `/fork` to `/activate`
  and `/print` to `/printstring`, and shipped a checker for the clash
  (R11 pp.14-15, V).
- Local dictionaries defeat the self-send rewrite, and `super` is unusable
  in uncompiled procedures (G20 pp.90-92, V).
- Deferred procedures run in the wrong scope: Hopkins, 1987, "What scope
  are you going to be in" (DH `object.comments.txt`, V). 2.0 added
  `buildsend` to make a self-contained callback (G20 p.223, V).
- A misspelt key on a canvas or event silently created a new one
  (XR §2.16, V).
- Composite initial values are shared or slow: `/newobject` copies them, so
  the guide says to build them in `/newinit` (G20 p.99, V).
- Circular references had to be broken by hand under reference counting
  (G20 pp.104, 150, V).
- Cost: "the context swapping in this nested send is inefficient"
  (G20 p.87, V). No measurement of send cost appears in any source read.

On why NeWS lost to X, Rosenthal names the unfamiliar "object-oriented,
massively multi-threaded NeWS environment with its strange 'reverse-polish'
syntax", pixel control, porting difficulty and distrust of interpreters
(DSHR, V). On security: "The attack surface of an 'operating system' such
as NeWS is much greater" than a fixed-function server (DSHR, V).

### 2.10 A short history

| When | What | Source |
|---|---|---|
| 1984-85 | Gosling's SunDew at Sun; paper at the Alvey workshop, April 1985 | BK §2.1; DSHR, V |
| Nov 1986 | Densmore's paper; classes added just before the beta | D86, V |
| Jan 1988 | NeWS 1.1 manual and release notes | M11, R11, V |
| Aug 1989 | X11/NeWS 1.0 (the NeWS 2.0 language): multiple inheritance, `/newinit`, introspection | XR, G20, V |
| 1989-91 | TNT, The NeWS Toolkit; TNT 2.0 manual March 1991 | TNT, V |
| 1989-92 | GoodNeWS, then HyperNeWS, then HyperLook (Arthur van Hoff, Turing Institute; Hopkins joined in 1992) | DH, V as Hopkins's recollection |
| about 1992-93 | Sun drops NeWS; "Sun canceled NeWS right after we released HyperLook and SimCity" | DH, S |

Credit: Densmore "single-handedly invented object-oriented, interactive
programming in the PostScript language" (BK preface, V); Rosenthal says
"Owen Densmore (with my help)" (DSHR, V).

HyperLook's object model, as Hopkins describes it: "similar to SmallTalk,
using the PostScript dictionary stack", with per-object scripts editable
at run time, clonable prototype objects kept in "warehouse" stacks, and
message delegation from object to card to background to stack (DH, V).

## 3. What depended on the NeWS interpreter

| Mechanism | Portable PostScript? | Note |
|---|---|---|
| Classes and instances as dictionaries | Yes | Level 2 dictionaries grow on their own; NeWS needed its own growable dictionaries (SRC; G20 p.225, V). |
| `classbegin` / `classend`, the method compiler | Yes | A walk over procedure arrays. |
| `send`, 1986 form (stack on top of the sender) | Yes | D86 Appendix A is the proof. |
| `send` that swaps the sender's context and survives `stop` and `exit` | NeWS did it in C | The 1.1 primitive keeps send frames on the execution stack (SRC, V). Section 7 does the same in PostScript with `stopped`. |
| `self` | Yes | |
| `super` (static) | Yes | A rewrite at `classend`. |
| `undef` | Level 2 has it | An extension in NeWS 1.1 (SRC, V). |
| Automatic binding (`setautobind`) | No, and not wanted | pscat binds library procedures explicitly. |
| Canvases, events and processes as objects (`/newmagic`) | No | "Magic dictionaries" are interpreter objects (G20 pp.99-100, V). Later epics. |
| Soft references, `/obsolete`, `/destroy` | No | They exist because NeWS counted references (G20 pp.149-150, V). pscat's VM does not need them for documents. |
| `fork` copying send frames to the child | No | Processes are a later epic. |

Nothing the object system itself needs is outside Level 2 PostScript.

## 4. The mapping to pscat

Probed on 2026-12-12 with `target/ci/pscat` (0.7.1+62c5810) and
Ghostscript 10.07.1.

| Question from the issue | Finding |
|---|---|
| Dictionary-stack depth | pscat has **no** `dictstackoverflow`: 600 nested `begin`s succeed, and an endless `begin` loop runs until `--max-steps` or memory stops it. `MaxDictStack` is declared as 500 in `src/ops/params.rs` but nothing enforces it. Ghostscript stops at about 507. The design must bound its own depth and may not rely on the limit. |
| `bind` and early binding | `bind` replaces operator names only. A method named like an operator is then unreachable by bare name from a bound body, and a field named like an operator silently reads as the operator. NeWS 1.1 hit this (section 2.9). Unbound, the opposite happens: the prototype's first version let a method named `scale` capture the `scale` operator inside another method. |
| `//name` immediates | Work. `//super` cannot implement `super`: a class defined inside a procedure would resolve it when the outer procedure is scanned. The rewrite at `classend` works in both cases. The library's own helpers are reached as `//helper exec`, the repo rule since #1225. |
| `save` / `restore`, local and global VM | Probed, same result on both interpreters: a field set between `save` and `restore` reverts, as any dictionary entry does. So an object cannot keep state across a `restore`: a frame loop that wraps each frame in `save` / `restore` must apply its data inside the frame or keep the objects outside the bracket. Global VM does not help in pscat, which has a global-mode flag and no second VM (`docs/dev/VM.md`, "currentglobal / setglobal"): a dictionary made under `true setglobal` is still rolled back (Ghostscript keeps it, but refuses to store a local value in it). One real bug came out of this probe: the library's record of the current receiver is itself rolled back, so a `save` inside a method restored after the method returned left a stale receiver and the next send to that object failed. The prototype now detects a stale record (section 11, question 6). |
| Read-only dictionaries | **Not enforced.** `readonly` on a dictionary is accepted and `put` and `def` still succeed (`docs/dev/HANDOFF.md`, "Access control": dictionaries have no attribute). Ghostscript refuses. So a class cannot be sealed, and an instance cannot be frozen, by `readonly` today. |
| `executeonly` procedures | **Not enforced for reading.** `get`, `aload` and `forall` on an `executeonly` array return its elements (same HANDOFF section: reading is never refused for arrays). Ghostscript refuses. So a procedure cannot hide the object it closes over. |
| `stopped` and the dictionary stack | `stopped` does not restore the dictionary stack, in pscat or in Ghostscript (it is not supposed to). A `send` that pushes dictionaries must unwind them itself. |
| `lib/aspect.ps` advice | Advice wraps a captured procedure and never edits a binding (`aop-wrap-def` is the one opt-in). A method is a procedure in a class table, so advice applies to it. Where the wrapper goes is a design choice: section 7.7. |
| `lib/functional.ps` | Its combinators never run a callback under a library dictionary (`docs/functional-postscript/DESIGN-DECISIONS.md`). `send` does the opposite on purpose. The two meet cleanly because a `send` inside an `fp-map` callback opens and closes its own context: `examples/oop_invoice.ps` totals an invoice with `fp-map` and `fp-fold` over line objects. |

One fact follows from this table and should not be softened: **the design
gives no encapsulation.** An instance is a dictionary; anything holding it
can read and write every field, and any procedure a method calls can reach
the receiver through `currentdict`. Declared fields and closed classes are
checks that catch mistakes, not walls that stop an adversary. Capability
security needs the engine (section 5) and is a later epic.

## 5. Engine support

**For phases 2 and 3: none.** The prototype is pure Level 2 PostScript and
runs the same on Ghostscript.

Three gaps were found on the way. All are general PostScript conformance,
not object-system logic, so the owner rule (no domain logic in the engine)
does not exclude them. None blocks phase 2. They are proposed as separate
child issues for the dispatcher to weigh:

| Gap | PLRM behaviour | What it would unlock |
|---|---|---|
| `readonly` / `noaccess` on a dictionary is not enforced | `put`, `def`, `undef` raise `invalidaccess` | Classes that are closed by the interpreter and not only by convention; frozen value objects. |
| `executeonly` / `noaccess` arrays can be read | `get`, `aload`, `forall`, `==` raise `invalidaccess` | A facet: a procedure that forwards chosen messages to an object it does not reveal. This is the object-capability pattern (Miller 2006) and the smallest step toward running an agent's objects with less than full authority. |
| No `dictstackoverflow` | Raised at `MaxDictStack` | A runaway `begin`, including a bug in a class library, fails with a named error and not by exhausting a budget. |

**`send` as an operator.** NeWS moved `send` into C; 2.0 says "Some class
operators are implemented in C for performance reasons" (G20 p.222, V). In
pscat a full `send` costs about 240 interpreter steps against 4 for a plain
call (section 8). That is fine for documents and widgets and wrong for a
per-pixel loop. The recommendation is to ship in PostScript, measure the
phase 3 showcases, and only then decide. An engine `send` would be a
performance change to a general mechanism, and its semantics would be
fixed by `lib/oop.ps` and its tests.

## 6. Hindsight review

Densmore's design is the starting point. Each row is something learned
after 1986, what it suggests changing, what the change costs, and whether
this design adopts it. The lesson sources are in section 12.

### Adopted

| # | Lesson | Change | Cost | Why it is worth it |
|---|---|---|---|---|
| 1 | Traits flatten: a class built from parts should mean what it would with the methods written in it (Schärli et al. 2003). | Each class keeps **one flattened table** of every method it understands, built at `classend`. A send opens two dictionaries (table, instance) for any depth of class chain. NeWS opened N+1 and lookups slowed "in proportion to the size of the dictionary stack" (G20, V). | A class is fixed when it is defined; changing a superclass later does not reach existing subclasses. A table per class costs memory. | Constant depth with no dictionary-stack limit to lean on; self calls by bare name still work; closed classes are also what change 6 wants. |
| 2 | Dynamic scope "is unsuitable for constructing procedural abstractions" (Steele and Sussman 1978). In PostScript it became an exploit: "name resolution happens on execution ... someone can change the dictstack" (Ormandy, CVE-2019-6116). | A nested send **swaps** the sender's dictionaries out and back, as NeWS 1.1's C primitive and 2.0 did. One object's fields never shadow names in another object's methods. | About 35 steps more per nested send; an array allocated per send. | Without it, object A's field `x` changes the meaning of `x` in every method A calls on B. That bug is silent. |
| 3 | Guardrails that fail early help most (Yang et al. 2024: removing an edit-time linter cost SWE-agent 3 points). NeWS's own manual warns of accidental promotion. | **Fields are declared, and that is all there are.** Every instance holds every field from the start. A method that `def`s an undeclared name gets an error naming the field and the class, and the name is removed again. There is no promotion and there are no class variables that turn into instance variables. | No per-instance method overrides by `def` (declare a field that holds a procedure instead). Shared read-only constants are still possible in the class body; shared mutable state needs a dictionary held in a field. Every instance carries every field. | A misspelt field is the commonest mistake in this style, for people and for models, and NeWS let it pass silently. The check is one `length` comparison per send. |
| 4 | NeWS 1.1 renamed methods that clashed with operators (R11, V). | Method bodies are **bound at `classend`**, and a field or method **may not take an operator's name**. | Natural names are refused: while the sketches and tests for this document were written, the check stopped `/where`, `/mark`, `/scale` and `/quit`. The set of operator names differs between interpreters and grows with each release, so a new operator can break an existing class; the library should test against a fixed list it ships, not against whatever `systemdict` holds. | The alternative is a field that reads as an operator, or a method that captures one, with no error. A refusal at definition time, naming the word, is the cheap place to find out. |
| 5 | NeWS 2.0 itself replaced the `/new super send begin ... currentdict end` cliché with `/newinit` (G20, V). Metaclass confusion ("`new` on an instance: Yukko", SRC comment, V). | `<< field values >> /new Class send` builds the instance from the declared defaults plus the given values, then sends `/init`. `/new` is a class message; classes answer a small fixed set and there are no metaclasses. An undeclared field in the values is an error. | Constructors take a dictionary, not positional operands. | Keyword construction reads well and is hard to get wrong on a stack machine. Composite defaults are shared, as in NeWS; `/init` is where a fresh array or dictionary is made. |
| 6 | "Don't modify objects you don't own" (SmooshGate; the Prototype and MooTools breakages in Wirfs-Brock and Eich 2020). Objective-C categories: on a clash the behaviour "is undefined". | **Classes are closed at `classend`.** No categories, no `installmethod`, no later edits. Change is by subclass, trait or decorated subclass (change 9). | No patching of a class in a running system, which NeWS and HyperLook used for live editing. | A class an agent reads is the class that runs. Live editing belongs to the later interactive epics and can be designed there with the security model. |
| 7 | Smalltalk's `doesNotUnderstand:` and Objective-C forwarding give a failed lookup a second chance and make proxies possible. NeWS just raised an error. | An unknown message raises a named error with the class and the selector: `oop: Circle does not understand /frob`. A class that defines `/doesNotUnderstand` receives the selector instead. | A lookup on the failure path only. | The error says what to fix. The hook is how a proxy, a recorder or a later remote object is written. |
| 8 | Mixins need a total order and that order is fragile (Bracha and Cook 1990; Schärli et al. 2003: linearisation "often leads to unexpected behaviour"). C3 fixed the order's consistency, not its fragility. | **Single inheritance plus traits.** A trait is a named set of methods (and the fields they need) that a class lists; they are flattened into its table. Two traits that define the same method are an error unless the class defines it too. | No diamond inheritance; no `super` inside a trait method in the first version. This drops the issue's "multiple inheritance with a documented linearisation". | NeWS 2.0's multiple inheritance made `super` depend on the receiver (G20 pp.112-113, V) and left the default order unspecified. Traits give the reuse TNT's mixins were used for, with conflicts reported at definition. |
| 9 | CLOS method combination and its descendant, aspect-oriented programming (Kiczales et al. 1997). The repo already has `lib/aspect.ps`. | Advice makes a **decorated subclass**: `Circle /draw { (draw) aop-trace } oop-advise` returns a new class whose `/draw` is the decorator applied to the inherited one. Nothing is edited in place, the same rule `aspect.ps` follows. A separate switch traces every send. | To advise objects that already exist, make them from the decorated class. | It reuses the before, after, around, count and trace advice unchanged, and keeps classes closed. |
| 10 | Program to an interface (Gamma et al. 1994); structural protocols in Go, Clojure, Python's PEP 544. | A **protocol** is a named list of selectors with their stack effects. `classend` checks every protocol a class claims and names what is missing. `/understands?` and a `conformsto` test work on any object. | A few lines per class that claims one. | The scene graph only needs "answers `/draw` and `/hit`". Saying so, and checking it when the class is made, replaces a typecheck deep inside a render. |
| 11 | Tool descriptions should read like "a great docstring" and errors should be "specific and actionable" (Anthropic 2024, 2025). | **Objects describe themselves.** `/describe` prints the class, its chain, its fields with defaults and each message with its stack effect and one-line summary, taken from declarations in the class body. The same declarations let a checked mode verify the operand-stack effect of a send, as `fp-map` does for its callback. | Summaries are written by hand; the checked mode costs a `count` per send. | An agent handed an object can ask it what it does. A wrong stack effect is the other commonest mistake in PostScript. |

Also adopted from NeWS without change: the block send (`{...} obj send`),
static `super` by a rewrite at `classend`, and a bound-callback constructor
(`/selector obj oop-bound`, NeWS 2.0's `buildsend`), because a procedure
made in a method and run later has lost its receiver (section 8).

### Considered and not adopted

| Idea | Why not, for now |
|---|---|
| Multiple inheritance with C3 | See change 8. If a use case needs shared state from two parents, revisit with C3, which is the rule NeWS 2.0's constraints describe. |
| Promotion, `promote` / `unpromote`, instance methods | Change 3 replaces them. |
| Prototypes and delegation as the model (Self, JavaScript, HyperLook's warehouses) | JavaScript itself added `class` syntax that desugars to prototypes (Wirfs-Brock and Eich 2020). A `clone` message and a copy-with-changes message give the useful part (stamp out a configured object) without a second lookup rule. |
| Private fields | Cannot be enforced: an instance is a dictionary. A convention would promise something the system cannot keep. |
| Freezing an instance | Needs dictionary `readonly` in the engine (section 5). Until then it would be advisory, so it waits. Copy-with-changes covers the value-object style. |
| Facets and capability attenuation | Needs `executeonly` in the engine. Part of the later security work, where it should be designed with isolation, not bolted on here. |
| Asynchronous sends, mailboxes, actors (Hewitt 1973; Armstrong 2003) | Belongs with the process epic. This design keeps one door open for it: selectors with declared stack effects (change 11) are what a queued message needs in order to capture its arguments. |
| A lexical-scope object model with explicit `self` and no dictionary stack (Lua, Python) | It would remove the scope hazards completely. It would also stop being PostScript: every field access becomes `self /r get`, and the NeWS idiom the owner asked for is gone. Changes 2, 3 and 4 remove the hazards that bit in practice. One remains and is documented in 7.8. |
| A garbage-collection protocol (`/destroy`, `/obsolete`, soft references) | NeWS needed it for reference counting in a long-lived server. Documents do not. Revisit with the interactive epics. |

### What the hindsight does not change

The core is kept because it has aged well: a class is a dictionary, a
method is a procedure, a message is a name, and inside a method the
receiver's fields are simply in scope. It is the reason NeWS code reads
like PostScript and not like a second language embedded in it.

## 7. The design

Names below are the phase 2 proposal. The prototype implements 7.1 to 7.4
and part of 7.5.

### 7.1 Defining and using a class

```postscript
(lib/oop.ps) run

/Shape Object << /x 0 /y 0 /ink [0 0 0] >> classbegin   % name, superclass, fields
  /outline { } def
  /draw { gsave x y translate newpath outline ink aload pop setrgbcolor fill grestore } def
classend def

/Disc Shape << /r 10 >> classbegin
  /outline { 0 0 r 0 360 arc closepath } def
classend def

/sun << /x 150 /y 300 /r 58 >> /new Disc send def
/draw sun send                       % a message
{ /r 70 def } sun send               % a block, run as a method of sun
```

- Fields are a dictionary of defaults, or an array of names (defaults null).
- The class body is ordinary PostScript run with the class dictionary
  open. A procedure defined there is a method; anything else is a shared
  constant, read by bare name.
- `classend` leaves the name and the class, for `def`.

### 7.2 What a send does

1. Check the receiver is an object, before anything is changed. A class
   takes `/new` and the four introspection messages and nothing else, and
   a subclass's override of one of those is checked on leaving like any
   method, so nothing sent to a class can `def` into it. Find the method in the
   receiver's class table. Not there: the `/doesNotUnderstand` hook, or
   the error.
2. If the receiver is already the current receiver, just run the method:
   a send to self is a plain call, and steps 3 to 6 do not apply to it.
   Otherwise:
3. Take the sender's dictionaries (everything above the mark where the
   current send began) off the dictionary stack and keep them.
4. `begin` the class table, then the instance.
5. Run the method under `stopped`.
6. Pop back to the mark, whatever the method left open. Take any
   undeclared name out of the instance (an error if the method returned
   normally). Put the sender's dictionaries back. If the
   method stopped, `stop` again, so the error travels on with its
   original `$error`.

Consequences, all checked in the prototype on both interpreters:

- The dictionary stack never grows by more than two for any depth of
  nesting, because the sender's context is swapped out, not stacked on.
- A user-level `stopped` around a send finds the dictionary stack and the
  current receiver exactly as they were.
- `exit` inside a method cannot leave a loop in the caller; it is
  `invalidexit`. NeWS's primitive had the same rule.

A send to self gets none of the three: a local dictionary the method has
open stays open and can shadow a field in the method it calls, the frame
is the caller's, and `exit` in the called method leaves the caller's
loop. That is what a bare-name call does too, and what NeWS's rewrite of
self sends amounted to. [`proto_check.ps`](https://github.com/PSCatLabs/pscat/blob/dea2c67fc9694e7591a2e7d230a4519839775fe7/examples/oop/proto_check.ps) recorded the shadowing as a check;
`tests/data/oop_checks.ps` keeps it.

### 7.3 Inside a method

- Fields are bare names. `/r 12 def` sets a field. Inside a local
  dictionary use `store`, as in any PostScript.
- A bare name that is a method calls it on the receiver, with no send:
  the table is on the dictionary stack. `/m self send` does the same and
  costs more; phase 2 rewrites it to the bare name at `classend`, as NeWS
  did, except inside a local dictionary.
- `/m super send` runs the definition above the class the method is
  written in, in the receiver's context. Using `super` in a class with no
  superclass is an error at `classend`.
- `self` is the receiver.

### 7.4 Errors

Errors are `undefined` with the message as the offending command, so an
unhandled one prints as one line and a handler can read it from `$error`:

```text
oop: Circle does not understand /frob
oop: undeclared field /y defined in a method of A
oop: /new given an undeclared field /q
oop: /where is an operator name, choose another for a field or method
oop: super used in a class with no superclass
oop: /isa is reserved, choose another for a field or method
oop: send needs an object
oop: only /new and the introspection messages go to a class, here A
oop: a method removed a declared field from an instance of A
oop: undeclared field /zz defined in a method of class K
```

Phase 2 should settle whether these stay as generated names or become
fixed guard names with the detail printed, as `lib/functional.ps` does
(section 11).

### 7.5 Introspection

Messages every object answers, following NeWS 2.0's names where it had
one: `/class`, `/classname`, `/superclasses`, `/understands?`,
`/instanceof?`, `/describe`. Procedures for code that is handed an unknown
value: `oop-object?`, `oop-class?`.

### 7.6 Traits and protocols

```postscript
/Hittable << /hit (px py -- obj|null) >> oop-protocol def

/Draggable << /grabbed false >> oop-traitbegin
  /grab { /grabbed true def } def
  /drop { /grabbed false def } def
oop-traitend def

/Handle Disc << >> classbegin
  [ Draggable ] oop-uses
  [ Hittable ] oop-implements          % checked at classend
  /hit { ... } def
classend def
```

The spellings are open (section 11); the rules are in changes 8 and 10.

### 7.7 Working with functional.ps and aspect.ps

```postscript
shapes /draw oop-sender fp-each                    % send /draw to each
lines /amount oop-sender fp-map 0 { add } fp-fold  % total an invoice
/TracedDisc Disc /draw { (Disc.draw) aop-trace } oop-advise def
/redraw /draw sun oop-bound def                    % a callback that keeps its receiver
```

- `oop-sender` turns a selector into a callback `( obj -- ... )`.
- `oop-bound` turns a selector and an object into a procedure.
- `oop-advise` is change 9. It is not in the prototype; the check file does
  the same thing by hand (section 8).
- `clone` and a copy-with-changes message return new objects, so `fp-map`
  over objects can stay free of side effects.

### 7.8 What stays hazardous

- **A method's fields are in scope for everything it calls.** A library
  procedure that reads a late-bound global named like one of the
  receiver's fields will read the field. This is the ordinary PostScript
  hazard of `N dict begin`; the repo hit it in #1225 and moved library
  helpers to `//name exec`. The receiver swap protects other objects, not
  plain procedures. The guide should say: give fields specific names.
- **A procedure made in a method and run later has no receiver.** Its
  field names resolve wherever it runs. Use `oop-bound`.
- **`restore` inside a method of a `save` taken before the send is not
  supported.** The send's own frame and saved dictionaries are newer than
  the save. Found in review, probed: Ghostscript raises `invalidrestore`;
  pscat raises `dictstackunderflow` when the send returns, or nothing at
  all when the `restore` is in a nested send to another object. Take the `save` and the
  `restore` on the same side of a send.
- **The dictionary stack is the receiver's only record that survives
  `restore`.** The prototype's stale-record test (section 11, question 6)
  looks for the receiver at its recorded depth. Code that restores a save
  made in an earlier send and has itself opened that same object by hand
  at that same depth would fool it. No such case is known.
- **The field check counts keys.** It is one `length` comparison per
  send. A method that removes a declared field and defines a stray name
  in the same call leaves the count unchanged and is not caught; a method
  that removes `/isa` from its own instance breaks the send that is
  leaving. Both need `currentdict ... undef` written on purpose. Phase 2
  can refuse them only with a per-send walk of the fields, or with
  read-only dictionaries in the engine (section 5).
- **Which names count as operators differs by interpreter.** The refusal
  asks `systemdict`, and the two disagree at the edges: Ghostscript's has
  `start`, `prompt`, `echo`, `arccos`, `arcsin`; pscat's has `setalpha`,
  `begingroup`. A class that loads on one can be refused on the other.
  Phase 2 should refuse against a fixed list (the PLRM operator index
  plus pscat's extensions) so the answer is the same everywhere.
- **Recursion depth is the interpreter's.** A send nests a few frames on
  the execution stack. Mutual recursion between two objects reached depth
  3000 on pscat; Ghostscript raised `execstackoverflow` between 800 and
  1200.
- **No encapsulation** (section 4).
- **Composite defaults are shared** between instances until `/init`
  replaces them.

### 7.9 Naming

The five NeWS words stay bare: `classbegin`, `classend`, `send`, `self`,
`super`. They are the vocabulary, they are what the NeWS manuals and any
model trained on them use, and none is a PostScript operator. Everything
else the library adds is prefixed `oop-`, like `fp-` and `aop-`.

## 8. What the prototype showed

[`oop_proto.ps`](https://github.com/PSCatLabs/pscat/blob/dea2c67fc9694e7591a2e7d230a4519839775fe7/examples/oop/oop_proto.ps), about 270
lines (retired in #1788; the link is to the commit that added it). The checks were [`proto_check.ps`](https://github.com/PSCatLabs/pscat/blob/dea2c67fc9694e7591a2e7d230a4519839775fe7/examples/oop/proto_check.ps):
30 of 30 pass on pscat and on Ghostscript 10.07.1, with identical output.
The rows below are those checks, except the last two. Thirteen of the checks,
and the fixes behind them, came from the review of this work (the PR's
review record lists them).

| Check | Result |
|---|---|
| `super` through a three-class chain where the middle class omits the method, and a `super` call that lands two classes up | Correct: each method appends its mark to what `super` returned, and the checks compare the whole string. The rewrite fixes the starting class at `classend`, so a flattened table loses nothing. |
| A method that errors with a local dictionary open, caught by a user `stopped` | `countdictstack` back to 3, no current receiver, `$error` names the original command. |
| `exit` in a method, called inside a caller's loop | `invalidexit`; stack and receiver restored. |
| A method that `def`s an undeclared name | Error naming the field and the class; the field is removed; the object stays usable. |
| `/new` given a value for an undeclared field, or for `/isa`; an unknown message; a field named `scale`; a field named `isa`; `super` in a class with no superclass | Each is refused with its own message (7.4). A refused class leaves no dictionary open and no operand behind (checked without the helper that tidies after a failure). |
| A message other than `/new` and the introspection four, or a block, sent to a class; a subclass that overrides `/describe` to `def` a name | Refused, the second on leaving the send; the class dictionary is unchanged. |
| A send to a dictionary that is not an object, or whose `/isa` is not a class, caught inside a method | Refused before the sender's context is touched: the method still sees its own fields and its local dictionary. |
| A method that removes a declared field | An error naming the class. The test compares key counts, so a method that removes one field and adds one stray name in the same call gets past it (7.8). |
| A send to self from a method holding a local dictionary that shadows a field | The local value is read (the documented exception in 7.2). |
| An object whose method sends to a second object while holding a local dictionary that shadows a field name | The second object sees its own field. |
| A procedure returned from a method and run later | It reads the global of the same name, not the field. `oop-bound` works. |
| A class that defines `/doesNotUnderstand` | Receives the selector of an unknown message. |
| A field set between `save` and `restore`; a `save` inside a method restored after it | The field reverts; later sends still work. A separate probe restored with three other dictionaries open and sent again: correct on both. |
| An inherited method wrapped with `aop-count` in a subclass | The new class counts its calls; the old class is unchanged. This is change 9 done by hand; `oop-advise` itself is not written yet. |
| Before binding was added: a method named `scale` | A sibling method's `2 2 scale` ran the method, not the operator. Not in the check file, since the prototype now refuses the name. This is what led to change 4. |
| The three sketches in section 9 | Render without error on both interpreters; the frame sketch was compared by eye. |

**Cost of a send**, in interpreter steps per call, measured by finding the
smallest `--max-steps` that lets 1000 and 3000 iterations finish:

| Call | Steps |
|---|---|
| Empty loop body | 1 |
| Plain procedure call | 4 |
| `d begin proc end` | 7 |
| Self call by bare name inside a method | 4 |
| `/m self send` inside a method | 158 |
| `send` from outside any method | 240 |
| `send` to another object from inside a method | 289 |

So a full send is about sixty plain calls. In wall time that was
about 2.8 microseconds on the development machine (best of three over
200 000 sends; indicative only), or some 350 000 sends a second. The
scene-graph sketch makes 36 184 sends (counted) in 15.2 million steps and
renders in about half a second. Roughly two fifths of a self send is the
stale-record test and the receiver check, which review added; the parts
were not measured separately. The obvious savings for phase 2: rewrite
self sends to bare names, and cache the class table lookup.

## 9. Use cases

Where objects earn their keep over procedures and dictionaries: when
several kinds of thing answer the same request differently, when a thing
keeps state between requests, and when new kinds must be added without
editing the code that uses them.

| # | Use case | What objects add | Showcase |
|---|---|---|---|
| 1 | **A scene graph that draws and hit-tests itself.** Shapes, groups, transforms; "what is at this point?" | One `/outline` method per shape gives both drawing and hit testing; a group is a shape. New shapes need no change to the renderer. The base of anything interactive. | **Pick; shipped.** `gallery/still_water.ps` (the phase 1 sketch, [`scene_graph.ps`](https://github.com/PSCatLabs/pscat/blob/dea2c67fc9694e7591a2e7d230a4519839775fe7/examples/oop/scene_graph.ps), is retired) |
| 2 | **Widgets that update from data** for a picture frame or magic mirror. An agent writes the classes once; afterwards new data arrives as a dictionary and no model is called. | State between refreshes; one `/refresh` and `/paint` protocol; themes passed down a tree. This is the NeWS idea in miniature: send the program once, then send data. | **Pick; shipped.** `examples/oop_frame_widgets.ps` (sketch: [`frame_widgets.ps`](https://github.com/PSCatLabs/pscat/blob/dea2c67fc9694e7591a2e7d230a4519839775fe7/examples/oop/frame_widgets.ps), retired) |
| 3 | **Document components**: letterhead, invoice lines, totals, a chart block. | Subclass and override one part (a discount line, a branded letterhead) and inherit the layout. Works with `fp-map` and `fp-fold` for totals. Natural partner to `lib/pagekit.ps`. | **Pick; shipped.** `examples/oop_invoice.ps` (sketch: [`invoice.ps`](https://github.com/PSCatLabs/pscat/blob/dea2c67fc9694e7591a2e7d230a4519839775fe7/examples/oop/invoice.ps), retired) |
| 4 | **Font functors (#1773) as classes.** | A functor's parameters, geometry stages and paint are fields and methods; a new functor subclasses one. Depends on #1773 landing. | Phase 3, shipped: `examples/oop_fontkit.ps` |
| 5 | **psanim actors with behaviour.** | An actor holds its state and answers `/step` and `/draw`; a cast is a list. The per-frame loop is `fp-each`. | Sketched (#1811): `examples/oop_psanim/cast.ps`, which runs on pscat and as a psanim clip; see [`news-on-pscat.md`](news-on-pscat.md) |
| 6 | **A HyperLook-style card stack.** Cards, backgrounds, buttons with scripts; clone a prototype from a "warehouse". | Delegation from button to card to stack through `/doesNotUnderstand`; `clone`. Needs events to be more than a picture. | Catalogue; wait for events |
| 7 | **Chart components.** Axes, series, legends as objects over `lib/dataviz.ps`. | A new series type is a subclass. | Catalogue |
| 8 | **Themable page furniture.** Headers, footers, callouts that take a theme object. | The theme is passed once and asked for colours and faces. | Catalogue; covered by 2 and 3 |
| 9 | **Test doubles and recorders.** An object that records the messages it receives and forwards them. | `/doesNotUnderstand` makes it a few lines; useful for testing the other use cases. | Phase 2 tests |

The three picks cover the three reasons above (many kinds, kept state,
extension without edits), and between them exercise every part of the
core: `super`, block sends, nested sends, class constants, objects holding
objects, and the functional library.

## 10. Phases 2 and 3, revised

### What changed from the issue's sketch, and why

- **Multiple inheritance is dropped for traits.** Change 8.
- **`classbegin` / `classend` are kept**, with fields as a dictionary of
  defaults. The NeWS surface is the brief, and it works.
- **Declared fields, closed classes, operator-name refusal, receiver swap
  and guarded unwinding are added to the core.** Changes 1 to 6. They are
  not extras: without them the core has the 1986 hazards.
- **`doesNotUnderstand` stays; `respondsto` becomes `/understands?`**, the
  NeWS 2.0 name.
- **Protocols, self-description and stack-effect checks are added**
  (changes 10 and 11), as the second slice of phase 2.
- **Advice is by decorated subclass** (change 9), not by editing methods.
- **"Keep the dictionary-stack depth bounded" is now a property of the
  design** (two dictionaries per send), not a measurement task.
- **Phase 2 is split into four tickets in one lane.** They all edit
  `lib/oop.ps`, so they run one after another.
- **Phase 3 gains the widget showcase and loses the "shape hierarchy" as a
  separate item**; it is part of the scene graph. Font functors as classes
  wait for #1773.
- **Three engine conformance gaps are proposed as optional issues.**
  Section 5.

### Phase 2: the object system, `lib/oop.ps`

1. **Core.** `classbegin`, `classend`, `send`, `self`, `super`, `/new` and
   `/init`, the flattened table, receiver swap, guarded unwinding, declared
   fields, operator-name refusal, bound method bodies, the errors of 7.4,
   `/doesNotUnderstand`, the introspection of 7.5, self-send rewriting.
   Tests on pscat and Ghostscript, starting from
   the prototype's `proto_check.ps` (section 8); step counts recorded.
2. **Traits, protocols and self-description.** 7.6, `/describe` with
   declared stack effects and summaries, the checked mode.
3. **Working with the other two libraries.** `oop-sender`, `oop-bound`,
   `oop-advise`, send tracing, `clone` and copy-with-changes.
4. **Guide and skill.** `docs/guides/objects.md`, the capability tags, the
   `object-postscript` skill beside `functional-postscript`.

### Phase 3: show it working

1. **Scene graph** as a gallery piece: a retained scene with groups and
   transforms that draws and hit-tests itself.
2. **Picture-frame widgets**: the two-state sketch grown into a showcase
   with a data file, and a psanim clip if it reads well.
3. **Document components** over `lib/pagekit.ps`.
4. **Font functors as classes**, once #1773 is on `main` (done, #1787).
5. **Retire the prototype** (done, #1788): the site page's examples run on
   `lib/oop.ps`, the gallery specimens point at the library programs, and
   `examples/oop/` is deleted.

### Later epics, with what phase 1 found for each

[`news-on-pscat.md`](news-on-pscat.md) (#1811) takes these up: what pscat
and psanim have for each today, an architecture, and a roadmap.

- **Processes.** NeWS copied send frames into a forked process (SRC, V).
  The library's send state is one dictionary; a process needs its own.
- **Events and interests.** The card stack and anything interactive wait
  on this.
- **Canvases as objects.** NeWS needed "magic dictionaries" (G20, V); in
  pscat this is engine work.
- **The agent protocol.** Shipping a class and then sending data is what
  the widget sketch imitates in one file. It needs objects that can write
  themselves out as PostScript, which declared fields make possible.
- **Security.** The CHAT thesis, that the pressures against NeWS weaken
  when the author is a model but security does not, matches what the
  Ghostscript record shows (Ormandy 2018-19). The engine gaps in section 5
  are the first, small steps; isolation is the real work.

## 11. Questions phase 2 settled

None of these is open. They were the prototype's open questions, kept here
with the answer beside each so the record shows what was asked. The reasons
are in [`notes/1780-oop-core.md`](../../notes/1780-oop-core.md) (1, 2 and 4
to 8, phase 2a, #1780) and
[`notes/1781-oop-traits-protocols.md`](../../notes/1781-oop-traits-protocols.md)
(3, phase 2b, #1781). What is still to come in this line of work (events,
timelines) is not a question about the object system and is tracked in
[`live-canvas.md`](live-canvas.md).

1. Error form: generated names as in the prototype, or fixed guard names
   plus a printed detail line as in `lib/functional.ps`? **Settled:**
   generated names stay.
2. Should a method be allowed to take an operator's name if it is only
   reached by `send`? The prototype refuses both fields and methods. The
   refusal cost two renames in three sketches (`/where`, `/mark`).
   **Settled:** refused for fields and methods, against a fixed list.
3. Spellings for traits and protocols (7.6). **Settled:** the 7.6
   spellings stand, with `oop-doc`, `oop-conforms?` and `oop-checked`
   beside them.
4. Whether `{...} obj send` should run its block through the `super`
   rewrite. NeWS needed `/doit` for that. **Settled:** block sends are
   not compiled.
5. What to do with an undeclared name when a method ends in an error.
   The prototype removes it and lets the method's own error travel on.
   **Settled:** as the prototype does.
6. Where the record of the current receiver lives. The prototype keeps it
   in a dictionary, which `restore` can roll back to a send that has
   ended; before trusting the record it checks that the receiver is still
   open on the dictionary stack at the recorded depth. That covers a
   `save` inside a method restored outside it, with other dictionaries
   open or not. NeWS 1.1 found the receiver by searching the dictionary
   stack (section 2.4), which no `restore` can disturb; phase 2 should
   weigh that against its cost. `restore` inside a method of an earlier
   `save` stays unsupported either way (7.8). **Settled:** the record
   stays in the library's state and each send's frame carries what its
   exit needs, so a `restore` of an earlier save in a method is refused by
   name.
7. Reserved names. The prototype refuses nine as fields or methods:
   `isa`, `Table`, `Fields`, `Super`, `ClassName`, `Own`, `self`, `send`,
   `super`. Phase 2 should move its own keys out of the user's namespace
   (one hidden key, say) so the list shrinks to the vocabulary.
   **Settled:** the library's keys are `oop--` names.
8. Packed arrays. The prototype compiles and binds a packed method body
   (so `true setpacking` is safe); the result is an ordinary array.
   **Settled:** packed bodies compile to ordinary arrays.

## 12. References

NeWS sources are in section 1. For the hindsight review:

- Anthropic, "Building effective agents", 19 December 2024. <https://www.anthropic.com/engineering/building-effective-agents>
- Anthropic, "Writing effective tools for agents", 11 September 2025. <https://www.anthropic.com/engineering/writing-tools-for-agents>
- J. Armstrong, "Making reliable distributed systems in the presence of software errors", PhD thesis, KTH, 2003. <https://erlang.org/download/armstrong_thesis_2003.pdf>
- K. Barrett et al., "A Monotonic Superclass Linearization for Dylan", OOPSLA 1996. <https://doi.org/10.1145/236337.236343>
- G. Bracha, W. Cook, "Mixin-based Inheritance", OOPSLA/ECOOP 1990. <https://doi.org/10.1145/97945.97982>
- M. Bynens, "SmooshGate FAQ". <https://developer.chrome.com/blog/smooshgate>
- E. Gamma, R. Helm, R. Johnson, J. Vlissides, *Design Patterns*, Addison-Wesley, 1994. Cited for "Program to an interface, not an implementation"; the book was not re-read for this document.
- A. Goldberg, D. Robson, *Smalltalk-80: The Language and its Implementation*, Addison-Wesley, 1983 (`doesNotUnderstand:`).
- C. Hewitt, P. Bishop, R. Steiger, "A Universal Modular ACTOR Formalism for Artificial Intelligence", IJCAI 1973. <https://www.ijcai.org/Proceedings/73/Papers/027B.pdf>
- R. Ierusalimschy, L. H. de Figueiredo, W. Celes, "The Evolution of Lua", HOPL III, 2007. <https://doi.org/10.1145/1238844.1238846>
- G. Kiczales et al., "Aspect-Oriented Programming", ECOOP 1997. <https://doi.org/10.1007/BFb0053381>
- M. S. Miller, "Robust Composition", PhD thesis, Johns Hopkins, 2006. <http://www.erights.org/talks/thesis/markm-thesis.pdf>
- T. Ormandy, oss-security posts on Ghostscript `-dSAFER`: 21 August 2018 <https://www.openwall.com/lists/oss-security/2018/08/21/2>; CVE-2019-6116, 23 January 2019 <https://www.openwall.com/lists/oss-security/2019/01/23/5>
- N. Schärli, S. Ducasse, O. Nierstrasz, A. Black, "Traits: Composable Units of Behaviour", ECOOP 2003. <https://doi.org/10.1007/978-3-540-45070-2_12>
- G. Steele, G. Sussman, "The Art of the Interpreter", MIT AI Memo 453, 1978. <https://dspace.mit.edu/handle/1721.1/6094> The abstract also grants dynamic scope a role as "a structured form of side effect"; the quotation in section 6 is its judgement on procedural abstraction.
- D. Ungar, R. Smith, "Self: The Power of Simplicity", OOPSLA 1987. <https://doi.org/10.1145/38765.38828>
- A. Wirfs-Brock, B. Eich, "JavaScript: The First 20 Years", HOPL 2020. <https://doi.org/10.1145/3386327>
- J. Yang et al., "SWE-agent: Agent-Computer Interfaces Enable Automated Software Engineering", NeurIPS 2024. <https://arxiv.org/abs/2405.15793>
- Apple, "Customizing Existing Classes" (categories) and "Message Forwarding", Objective-C documentation archive. <https://developer.apple.com/library/archive/documentation/Cocoa/Conceptual/ProgrammingWithObjectiveC/CustomizingExistingClasses/CustomizingExistingClasses.html>
- Go FAQ, <https://go.dev/doc/faq>; Clojure protocols, <https://clojure.org/reference/protocols>; PEP 544, <https://peps.python.org/pep-0544/>

All of the above were opened and checked on 2026-12-12 except where the
entry says otherwise. The sources on agents are about tool and interface
design; nothing reliable was found on programming-language design for
models, so changes 3 and 11 rest on analogy with those findings, not on a
direct result.
