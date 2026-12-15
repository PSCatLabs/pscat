# NeWS on pscat: objects, psanim and a display system for agents

Issue #1811, part of epic #1774. Written 2026-12-13. The short version, with
pictures, is the site page
[`site/news-on-pscat.html`](../../site/news-on-pscat.html) (served as
`news-on-pscat.html` on the pscat site from the next release). It follows
[`oop-postscript.md`](oop-postscript.md), which covers the object system
alone.

**What this is.** The owner asked for "an explainer about oops and the
architecture of NeWS on steroids using psanim". This document answers four
questions:

1. Do the objects of `lib/oop.ps` work for animation, and inside psanim,
   today? (Yes. Section 1.)
2. What did NeWS have besides objects, and what do pscat and psanim have
   that plays each part? (Sections 2 to 4.)
3. What would a NeWS for the age of AI agents look like, and what should it
   do differently from the 1986 one? (Sections 5 and 6.)
4. In what order could it be built? (Section 8: a roadmap of proposed
   issues. Nothing here is filed; the dispatcher decides.)

Nothing in this change edits `lib/oop.ps`, the interpreter or psanim. It adds
this document, the page, two runnable sketches in
[`examples/oop_psanim/`](../../examples/oop_psanim/) and their tests.

## Contents

1. [The direct answer](#1-the-direct-answer)
2. [What NeWS was, in five parts](#2-what-news-was-in-five-parts)
3. [psanim as it is](#3-psanim-as-it-is)
4. [The map: each NeWS idea, what exists, what is missing](#4-the-map-each-news-idea-what-exists-what-is-missing)
5. [The architecture](#5-the-architecture)
6. [What an agent-age version does differently](#6-what-an-agent-age-version-does-differently)
7. [The two sketches](#7-the-two-sketches)
8. [Roadmap: proposed epics and issues](#8-roadmap-proposed-epics-and-issues)
9. [Decisions for the owner](#9-decisions-for-the-owner)
10. [Sources and how far each was checked](#10-sources-and-how-far-each-was-checked)

Words used throughout:

- **pscat** is the PostScript interpreter in this repository: it runs a
  program and produces a picture.
- **psanim** ([PSCatLabs/psanim](https://github.com/PSCatLabs/psanim)) is a
  separate program built on pscat. It runs a PostScript program many times,
  once per frame, to make a film or a small live display it calls a widget.
- **A host** is whatever program holds the interpreter: the `pscat` command,
  psanim, a web page, a desktop app.
- **An agent** is an AI model that writes programs and calls tools.
- **MCP** (Model Context Protocol) is the usual way an agent calls a tool.
  `pscat-mcp` and `psanim mcp` are the MCP servers of the two programs.
- **A send** is one message to one object: `/draw sun send`.

## 1. The direct answer

**Yes: `lib/oop.ps` runs inside psanim today, unchanged, and objects there
keep their state from frame to frame.** It is plain PostScript, and psanim
runs plain PostScript. This was checked by running it, not by reading: the
two sketches of section 7 are each one file that pscat draws as a film strip
and psanim (0.2.0 at commit `61a8413`, built on pscat 0.8.0) plays as a clip,
and a frame from psanim is the same picture, pixel for pixel, as the same
tick on pscat (section 7, "Evidence").

There is one condition, and it is about *where* the state lives. A host can
call a drawing program in three ways, and they treat an object's state
differently:

| How the host calls the program | What happens to a change an object makes | Objects fit as |
|---|---|---|
| **A pure movie** (psanim's default): the host calls `scene` for each frame and rolls everything back first, so any frame can be drawn alone, in any order, on any core. | Undone before the next frame. An object built at the start is the same in every frame. | A description: a scene graph built once and asked to draw itself *at time t*. Nothing may accumulate. |
| **A stateful movie** (psanim, when the program defines `step`): the host calls `step` at a fixed rate and keeps what it changes; `scene` then draws, and what `scene` changes is rolled back. | Kept, if made in `step`. | **Actors.** `step` sends `/step` to each object, `scene` sends `/draw`. This is design use case 5, and it works. |
| **The `/redraw` convention** (pscat alone, [`docs/guides/interactive-programs.md`](../guides/interactive-programs.md)): the host sets named inputs and calls `/redraw`, between a `save` and a `restore`. | Undone after each call. What `/init` built stays. | Widgets that repaint from inputs. To *change* an object for good, the host has to run a line of PostScript between calls (`Interp::run_str`, `pscat_run`), which works but is not part of the convention. |

So the phrase in the first design, "an actor holds its state and answers
`/step` and `/draw`; a cast is a list", is now a running program
([`cast.ps`](../../examples/oop_psanim/cast.ps)), and the per-frame loop is
two lines:

```postscript
/tick  { cast { CastDt exch /step exch send } fp-each } def
/paint { castBackdrop  cast /draw oop-sender fp-each  quay } def
```

**What is missing**, in the order it would be noticed:

| # | Gap | Where | What it costs today |
|---|---|---|---|
| 1 | psanim 0.2.0 is built on pscat 0.8.0, which does not carry `lib/oop.ps`. | psanim (its pscat version) | The clip needs `--read-root .` to find the file, or the library pasted into the clip. The browser host and the C library read built-in libraries only (`crates/psanim-ffi/src/lib.rs` sets empty read roots; checked), so there it must be pasted in. Goes away when psanim moves to pscat 0.9.0. |
| 2 | `oop.ps` refuses a field or method named like a PostScript operator, but knows nothing of psanim's words. | `lib/oop.ps` | A field called `width` hides psanim's `width` inside that object's methods, silently (found by the research run). Avoid `now`, `dt`, `frame`, `width`, `height`, `span` as field names. The sketches themselves reused three psanim words they never call until #1815: `cast.ps` defined its own `backdrop` and had a field `ground`, and `desk.ps` had a field `note` (review of this PR; `psanim api backdrop` shows the word). Harmless there, and proof that the collision is easy to walk into. Since #1815 a host can name its words with `oop-reserve` so that such a field is refused at `classend`, and the sketches use `castBackdrop`, `sparkGround` and `deskNote`. |
| 3 | Nothing reaches a running movie except numbers, short strings and "an event happened at time t". There is no way to hand it a dictionary. | psanim | A message such as "the build is at 72%" has to be squeezed into a number signal, and "here is today's agenda" cannot be sent at all. The desk sketch reads its messages from a list inside the file. |
| 4 | A program hears about input only by asking every tick (`/click eventcount`). The host cannot call a procedure. | psanim | Works (the desk sketch does it), but every interactive program writes the same polling loop. |
| 5 | The state exists only inside one running interpreter. `psanim frame`, and each call through `psanim mcp`, starts a new process and replays every tick from zero. pscat's own MCP server and the separate `pscat-mcp` server keep no interpreter between calls either (the first holds only a table of render jobs). | psanim, the MCP servers | An agent cannot send a program now and a message later. This is the largest gap between what exists and NeWS. |
| 6 | An object cannot write itself out. | `lib/oop.ps` | State cannot be saved, moved to another host or shown to an agent as text. |
| 7 | Objects that are stepped are not processes: one cannot wait in the middle of a procedure for an event. | pscat (the interpreter has one thread of control) | Behaviour is written as small state machines (a countdown and a flag), not as straight-line code. Fine for actors, awkward for a dialogue. |

Cost is not on the list. A send costs about 270 to 320 interpreter steps
([`notes/1780-oop-core.md`](../../notes/1780-oop-core.md)). One tick of the
cast or of the desk is under 1 900 steps (1 884 and 1 845), measured with `--max-steps`
(section 7); psanim's budget for one tick of a program it does not trust is
200 million.

## 2. What NeWS was, in five parts

NeWS, the Network extensible Window System, began in 1984 at Sun as James
Gosling's SunDew; David Rosenthal joined it (BK §2.1, V), and Sun announced
it in 1986. The class system is covered in
[`oop-postscript.md`](oop-postscript.md); this section is about the rest.
Source keys and the V / S / I marks are those of section 10.

**1. The server is an interpreter.** A program did not send the display a
stream of drawing calls. It sent a PostScript program, which then lived in
the display server. "The client's ability to download programs into the NeWS
server makes it possible to execute complex tasks simply and quickly" (BK
ch. 2, V). The point was to stop crossing the network for every mouse
movement: a menu's code was already in the server when the mouse went down.
Don Hopkins later compared it to a web browser running scripts: "NeWS was
architecturally similar to what is now called AJAX" (DH, V).

**2. Canvases.** A canvas is a surface to draw on. "It is often
rectangular, but can in fact be an arbitrary shape. Canvases are arranged in
a hierarchy" (BK §5.2, V): a window is a canvas, and so is each button
inside it. A canvas could ask the server to remember its pixels while
something covered it ("retained"), though "the retained property of a canvas
is only a hint" (BK §5.2, V); a canvas that was not remembered received a
*damage* event and repainted the part that had been uncovered. Operators:
`newcanvas`, `setcanvas`, `reshapecanvas` (the shape is the current path),
`movecanvas`, `canvastotop`, `damagepath` (M11, V).

**3. Lightweight processes.** Many small PostScript programs ran at once in
the one server. `fork` started one; it got copies of the stacks, and all of
them shared the same memory: "NeWS processes share the same address space"
(BK §5.3, V). They took turns voluntarily: "NeWS currently has
non-preemptive scheduling" (BK §5.4, V), and `pause` let the others run. A
process that did not pause held everyone up; the book's own example is a
menu that would not appear "because the fan-of-lines procedure had not
finished running" (BK ch. 6, V).

**4. Events and interests.** Input arrived as *events*, which a program
read as dictionaries with keys such as `Name`, `Action`, `Canvas`,
`XLocation`, `YLocation` and `TimeStamp` (M11 §11.4, V). A process said
what it wanted to hear by *expressing an interest*, a template event in
which "null matches anything" (BK §5.5, V), and then waited
with `awaitevent`. A pointer event was offered through the canvas tree; in
NeWS 2.0 each canvas had "a pre-child and a post-child interest list"
(G20 §3.8, V), so a parent could hear an event before or after its
children. Programs could send events to each other, and "there is no way
for a lightweight process receiving an event to tell if it has come from an
external event source or from another process" (BK §5.5, V). "There are no
special timer events in NeWS" (BK §5.5, V): a timer was an event with a
time stamp in the future.

**5. Classes**, added by Owen Densmore in 1986 and written in PostScript
itself. Canvases, processes and events appeared to programs as dictionaries
the interpreter made specially ("magic dictionary objects", G20, V), so
they could be instances of classes too. The toolkits (Lite, then TNT) and
HyperLook were built from these five parts.

**Where it was weak.** The processes shared one memory and one
`systemdict`, the scheduler could not take the processor away from a
process, and the manual's security chapter is a list of trusted hosts,
"exactly the same security that the X window system has" (M11 §11.9, V).
Rosenthal in 2021: "The attack surface of an 'operating system' such as
NeWS is much greater than that of a fixed-function server" (DSHR, V). No
source read says in so many words that any client could redefine what
another relied on; that follows from the shared memory (I). NeWS lost to
X11 for other reasons as well: it was harder to port, programmers
distrusted interpreters, and it was Sun's property (DSHR, V).

## 3. psanim as it is

Read at commit `61a8413` (psanim 0.2.0, pscat 0.8.0), by a research run on
2026-12-13; the claims the roadmap rests on were then checked by hand in the
source and are marked (checked). File names are psanim's.

**The model.** "A frame is a function of its time" (its README). A clip is
one PostScript file: a declaration (`<< /Size ... /Duration ... >>
animation`), setup code that runs once, and a procedure `scene` that draws
the frame for the current moment, read with `now`. After setup psanim takes
a `save`; before every frame it runs `restore save`, so nothing a frame does
survives it (`docs/architecture.md`, "Purity by rollback"). That is what
lets it render any frame alone and many frames at once.

**Two declared exceptions** (`docs/architecture.md`, "Movies that are not
pure"). If the program defines `step`, psanim calls it at a fixed tick rate
and keeps what it changes: a *stateful* movie, rendered in order on one
thread. To go back in time it restores a checkpoint (one every two seconds)
and replays the ticks. And `/Persist true` keeps the picture itself between
frames, for a painting that builds up.

**What it adds to PostScript.** About 160 words: a clock (`now`, `dt`,
`frame`), scopes that shift time for a procedure (`during`, `delayed`,
`staggered`, `looped`), eased values (`tween`, `keyframes`), path operations
by length, raster layers (`faded`, `blurred`, `glowing`, at most 16 deep), a
pixel cache keyed by content (`cachedlayer`), a camera, reels and
storyboards, components (a movie placed inside a movie), and libraries for
type, charts and diagrams.

**Widgets** (`docs/widgets.md`). A widget is an ordinary movie kept running
by a host, with live inputs. "State lives in the host, not the program."
The channels in:

| Channel | In the program |
|---|---|
| Parameters, fixed when the movie opens | `/Name default param` |
| Signals: a named number that varies with time | `/name signal` |
| Text signals: a short string | `textsignal` |
| Event tracks: a named list of moments, with no contents | `/name sinceevent`, `/name eventcount` |
| The pointer, keys and the wall clock, filled in by the host | `/mousex signal`, `/click eventcount`, `/clock signal` |

and one channel out: a program names a shape with `path /name hitregion`
(pscat's operator), the host asks which name is under a press, and the
program hears `hit.NAME` as an event. Every value coming in is read as data
by a scanner of psanim's own, never run (`docs/security.md`). A movie that
would draw the same picture again is not redrawn (it tracks what each frame
read).

**Hosts.** A command line; `<psanim-widget>` and `<psanim-player>` in a web
page, one Worker each; a C library by handle; a macOS menu-bar and desktop
app whose feeds (clock, a command, a URL, a file) turn outside data into
signals. And `psanim mcp`, eight tools for agents (`check`, `sheet`,
`frame`, `api` and four for long renders).

**What it does not have** (checked where marked):

- **No call into a running movie.** The host's whole interface to a live
  movie is: set or record a signal, set a text, push an event moment, ask
  for a frame (`crates/psanim/src/engine.rs`, the `Movie` methods
  `set_signal`, `set_text`, `push_event`, `record_signal`; checked). It
  cannot run a named procedure or hand over a dictionary.
- **No memory between tool calls.** "The server runs each tool as a child
  process of its own executable" (`crates/psanim-cli/src/mcp.rs`, checked).
  That is a sound safety choice, and it means a stateful movie is replayed
  from tick zero on every call. The same holds on the pscat side: the
  server in this repository runs each render as a `pscat` child process and
  keeps a table of render jobs, not an interpreter
  (`src/mcp_server.rs`, checked), and the hosted server's README says
  "Stateless: no sessions, no storage"
  ([PSCatLabs/pscat-mcp](https://github.com/PSCatLabs/pscat-mcp), checked).
  `psanim-mcp`, a separate repository, holds a README and one open issue
  to scaffold it.
- **No processes, no event handlers, no retained canvases, no scene
  graph.** The last is on purpose: "There is no timeline and no scene
  graph."
- **No durable state.** Its own notes propose keeping it outside: "Keep the
  program pure and give the host a small store" (`docs/widgets.md`).

psanim has already thought about this direction. `docs/widgets.md` ends
with a section called "Brainstorm: NeWS on steroids" (hit regions, since
built; many widgets in one movie; state kept by the host; text input;
accessibility; a scheduler; trust), and states the rule this document
follows for deciding where a feature goes:

> A feature goes to PSCat if a host with no timeline would need it [...]. It
> stays in psanim if it involves time, scenes or the catalog. It goes to
> the host if it touches the OS or the page.

**What psanim uses from pscat** (its `docs/pscat-integration.md`; each name
below was found in its source by search; the pscat side is in `docs/dev/HANDOFF.md`):
`register_operator` for its roughly 70 native words; a save object held by
the host (`host::Value`) for the per-frame rollback; `swap_canvas` with a
transparent page for layers and the persistent canvas; `current_path` and
`set_current_path`; the canvas pixels; `Limits`, read roots and
`set_interrupt`; `set_clock_source`, so `realtime` reads movie time; the
group and graphics-state queries (`open_group_count`,
`innermost_group_serial`, `gsave_depth`); `hit_regions_at`; and shown text. It does not use the `/redraw` convention.
HANDOFF marks three behaviours as ones psanim relies on, which roadmap items
2.1 and 2.5 must leave alone: `swap_canvas` clears the 16-bit fill shadow
and leaves the hit regions in place, the clip cache starts empty for every
new clip, and the group queries are pure reads.

Its list of what pscat would have to add for a widget without psanim is
partly out of date, in pscat's favour. In this repository today: the
`/redraw` convention, hit regions (`hitregion`, `Interp::hit_regions_at`,
`pscat --hit`), the text a render showed with its boxes
(`Interp::shown_text`), a host clock (`set_clock_source`), a save the host
holds (`host_save`), a memory limit per interpreter (`max_interp_memory`),
and a C interface by handle (`include/pscat.h`: open, run, define, call,
pixels, close).

## 4. The map: each NeWS idea, what exists, what is missing

"Extension" means something not built. Where it would live follows
psanim's rule above.

| NeWS | pscat and psanim today | The sketch does | An extension would add | An agent-age version should |
|---|---|---|---|---|
| **The server is an interpreter.** A client sends a program, then talks to it. | The interpreter is there, sandboxed and budgeted. A host can hold one for hours (`pscat.h` handles, psanim widgets). But both MCP servers run one program per call and forget it. | Loads its classes, then plays a list of small dictionaries, the "messages". One file, one run. | **A session**: open a surface with a program, send it messages later, look at it, close it. As MCP tools. | Give each client its own interpreter, never a shared one. Take messages as data, never as code. Meter every message. |
| **Canvases**: shaped surfaces in a tree, with remembered pixels and damage. | One page per interpreter. Clipping, transparency groups, `infill`; psanim's layers and `cachedlayer`; hit regions. No object that *is* a surface. | `Canvas` objects: a box, an `/outline` of any shape, kids, a z-order. The whole tree is repainted every frame. | First a `Canvas` class in a library (no engine work). Later, remembered pixels per canvas, if measurement says repainting is too slow: `cachedlayer` in psanim, forms (`execform`) in pscat. | Let the tree describe itself: what is on screen, what each part says and what can be pressed, as text an agent can read without looking at pixels. |
| **Lightweight processes**: `fork`, `pause`, shared memory, taking turns. | None. One interpreter runs one thing. psanim's `step` is a single fixed-rate tick. Limits (steps, time, memory) apply to a whole run. | Objects sent `/step` in turn. Each is a small state machine. Not processes. | In a library: a scheduler, timers, and timelines ("move this field to 300 over 1.2 s"). In the engine, only if wanted: execution contexts, which Display PostScript defined (`fork`, `yield`, `join`, `lock`, `wait`, `notify`). | Never share memory between clients. Take the processor away by step count (NeWS could not). Kill and restart cheaply. |
| **Events and interests.** | psanim: signals, event moments, the pointer, `hit.NAME`. pscat: hit regions, inputs by name. All pulled by the program; none carries a dictionary. | Events are dictionaries. A canvas lists the names it `/wants`. A press goes to the top canvas under it, kids before parents; other events go by name. | In a library: the event vocabulary, interests as templates, focus, timers. In psanim: an event with contents (a data dictionary) and a queue to read. In pscat: a host call that runs a named procedure and *keeps* what it changes. | Record every event, so a session can be replayed exactly. Let an agent press its own buttons to test them. Send what the user pressed back to the agent as data. |
| **Classes.** | `lib/oop.ps`, with eleven changes from hindsight. | Uses them throughout. | Objects that can write themselves out; a way for a host to tell the library which names are taken. | Describe themselves (`/describe` already prints fields and messages with stack effects). |
| **A toolkit** (Lite, TNT, HyperLook). | pscat: `lib/pagekit.ps` for pages, the frame-widget example. psanim: a catalog of movies and components. | Window, Button, Gauge, Dial: 20 lines each. | A small widget set on the canvas and event libraries. | Be small enough for a model to hold in its head, and themable from data. |
| **A wire format** (compressed tokens, C stubs). | MCP and JSON. | n/a | Nothing. | Use MCP. |
| **Memory management** (reference counts, garbage collection). | `save` and `restore`; limits. psanim bounds its checkpoints. | n/a | Open question for a session that runs for days (roadmap 4.3). | Prefer restart from a saved state to a long-lived heap. |

## 5. The architecture

Six layers. The bottom three exist. The fourth exists as a sketch. The top
two are proposals.

```text
 6  AGENT PROTOCOL     open a surface with a program · send it a message ·
    (proposed)         look (picture, text, what can be pressed) · describe · close
                       over MCP; one sandboxed interpreter per surface
 ─────────────────────────────────────────────────────────────────────────────
 5  TOOLKIT            windows, buttons, gauges, lists, layout, themes
    (proposed)         a card stack in the style of HyperLook
 ─────────────────────────────────────────────────────────────────────────────
 4  CANVASES · EVENTS · PROCESSES          written in PostScript, as classes
    (sketched in       Canvas: shape, tree, z-order, hit   (= the scene graph)
    desk.ps)           Event: a dictionary; interests; delivery through the tree
                       Process: an object that is stepped; timers; timelines
 ─────────────────────────────────────────────────────────────────────────────
 3  OBJECTS            lib/oop.ps: classbegin classend send self super,
    (merged, 0.9.0)    traits, protocols, /describe
 ─────────────────────────────────────────────────────────────────────────────
 2  TIME AND SURFACES  psanim: the clock, ticks that keep state, checkpoints,
    (psanim 0.2.0)     layers, sleep when nothing changes, signals and events,
                       hosts (web, macOS, C)
 ─────────────────────────────────────────────────────────────────────────────
 1  IMAGING ENGINE     pscat: the PostScript interpreter, save/restore,
    (pscat)            limits on steps, time and memory, read roots,
                       hit regions, shown text, the C interface
```

**Layer 4 is the centre of the proposal**, and it needs no engine work to
start. In NeWS, canvases, events and processes were things the interpreter
made. Here the first version of each is a class:

- **A canvas is an object and the canvas tree is the scene graph.** They
  are one structure, not two. `gallery/still_water.ps` already showed that
  a tree of objects with one `/outline` method each can both draw itself
  and say what is at a point; a canvas adds a clip, a z-order and
  interests. Every frame repaints the tree (immediate mode). NeWS's
  remembered pixels and damage are an optimisation to add when a
  measurement asks for it, not a starting point: at the sizes measured in
  section 7 a whole desk repaints in a few milliseconds.
- **An event is a dictionary**, as in NeWS, and delivery is a method of
  `Canvas`. The host's part is small: turn a press into `<< /Name /Down /X
  97 /Y 195 >>` and put it in a queue.
- **A process is an object that is stepped.** This is the honest weak
  point. It gives timers, animation and simulation, and it does not give a
  procedure that waits. Section 8, phase 4 says what a real one needs.

**Where the state lives** is the one real tension. psanim's rule is that a
frame is a function of its time and that state belongs to the host. NeWS's
rule is that state belongs to the program in the display. Both are right
about something: pure frames can be rendered in any order, tested and
slept; a button that remembers it was pressed is simpler than a host that
remembers it for the button. The proposal keeps both and joins them with
one requirement: **an object must be able to write its state out as data**.
Then a live surface is a function of (the program, the last saved state,
the events since), which is as reproducible as a frame, and the host can
keep the saved state, as psanim's notes already suggest.

**Layer 6, the agent protocol.** The frame-widget example
(`examples/oop_frame_widgets.ps`) states the idea: an agent writes the
classes once; after that the display receives small dictionaries and no
model is called. For that to be more than one file imitating it, a host has
to keep the interpreter alive between calls and offer these verbs:

| Verb | What it does | Exists today as |
|---|---|---|
| open | Start a surface from a program (the classes and the first objects). Returns a handle. | `pscat_open` + `pscat_run`; `Movie::load`. Not in either MCP server. |
| send | Hand the surface one event or data dictionary. It may change objects. | psanim: numbers and moments only. pscat: `pscat_run` with program text, which is code, not data. |
| look | The picture, and beside it the text shown and the names that can be pressed. | `pscat_pixels`, `shown_text`, `hit_regions_at`; `psanim frame`. |
| describe | The classes, their messages with stack effects, the tree of objects. | `/describe` per object. No tree dump. |
| save, close | Write the state out; end the surface. | Missing (objects cannot write themselves out). |

## 6. What an agent-age version does differently

NeWS assumed a few trusted programmers at trusted workstations. The setting
now is the opposite: the author of the program is a model, the program may
come from a stranger, and the reader of the screen may be a model too.

1. **Trust is inverted.** NeWS put every client in one memory. Here each
   surface gets its own interpreter, with no file writes, no network, read
   access to named directories only, and a budget of steps, time and memory
   for every message (`docs/guides/agents.md`, psanim's
   `docs/security.md`). psanim's own warning applies in full: these are
   controls inside one process, "not a sandbox"; for hostile programs add a
   process, container or WebAssembly boundary. `psanim mcp` running each
   call in a child process is that boundary, and a session design must keep
   it (one child per surface).
2. **Messages are data, never code.** After the program is loaded, what an
   agent or a feed sends is a dictionary of numbers, strings, names and
   arrays, read by a scanner and not by the interpreter. psanim already
   does this for parameters. It is what stops a calendar entry or a web
   page that reaches a display from becoming a program.
3. **The processor can be taken away.** NeWS's scheduler waited for a
   process to `pause`. pscat counts interpreter steps, so a message or a
   tick that runs too long is stopped and the surface stays usable.
4. **Everything describes itself.** A model has no memory of what it wrote
   last week, and another model may meet the surface cold. Objects answer
   `/describe`; protocols are checked when a class is defined; errors name
   the class and the message. The next step is a description of a whole
   surface.
5. **The screen is legible without eyes.** pscat can report the text a
   render showed and which named shape is under a point. With the canvas
   tree, that is the equivalent of a web page's accessibility tree: an
   agent can find and press "Pause" without reading pixels, and a person
   using a screen reader gets the same benefit.
6. **Runs can be replayed.** Fixed ticks, a seeded `rand`, a recorded list
   of events: the same inputs give the same pixels. The sketches' tests
   depend on this, and it is what makes an interactive program testable by
   the agent that wrote it ("press my own button, look, compare").
7. **The cost model is tokens.** NeWS downloaded code to save network round
   trips. An agent sends code once to save *model calls*: a 300-line program
   once, then 40-byte messages from a cron job or a sensor with no model in
   the loop.
8. **Closed classes, by choice.** NeWS and HyperLook edited a running
   system. `lib/oop.ps` closes a class when it is defined, so the program
   an agent read is the program that runs. A new version is a new class and
   a new surface, started from the saved state.

What it should *not* do differently: keep PostScript's own idiom. Inside a
method the object's fields are plain names, a canvas's shape is the current
path, and an event is a dictionary. That is why this reads like NeWS and
why 1980s NeWS manuals are still useful documentation for it.

## 7. The two sketches

Both are in [`examples/oop_psanim/`](../../examples/oop_psanim/), run from
the repository root, and are covered by
[`tests/oop_psanim.rs`](../../tests/oop_psanim.rs). Each file looks for
psanim's word `animation`: if it is there the file declares a movie and
defines `step` and `scene`; if not it runs its own loop and paints a film
strip.

### `cast.ps`: actors

Five objects on a dusk harbour: two clouds, a boat, a lighthouse lamp and a
spark. Each keeps a different kind of state (a position that wraps; a
position and a phase; a countdown and a flag; a velocity and a trail of the
last 14 places it has been), and each answers `/step` and `/draw`. The set
behind them has no state, so it is plain procedures, not objects.

![Six frames of a harbour at dusk, 25 ticks apart](../../gallery/specimens/oop_cast.png)

*Drawn by pscat: six moments of one run. psanim plays the same file as a
5-second clip.*

### `desk.ps`: NeWS in miniature

A desk with two windows and a dial. It imitates canvases, events, interests
and processes as section 5 describes, and a list at the end of the file
stands for the agent: six small dictionaries, each with the tick it arrives
at. The status line under each frame says what the last event did.

![Six frames of a small desktop reacting to presses and to data](../../gallery/specimens/oop_desk.png)

*Drawn by pscat. In order: nothing yet; a press on Pause stops the ball; a
`/Build` message moves the gauge; a press on the covered window's title bar
lifts it; a press on the dial resets it; a press inside the dial's box but
outside its circle reaches only the desk, because a canvas is hit by its
shape.*

**What is real in it:** the canvas tree, clipping to a shape, z-order,
hit-testing by shape, delivery to the top canvas with kids asked first,
delivery by name, objects keeping state, one object calling another through
a stored callback (`oop-bound`), and, in psanim, real presses: the file
turns each psanim `click` into a `/Down` event.

**What is pretended:** the processes (section 5); the agent (the messages
are in the file); remembered pixels and damage (everything repaints);
keyboard focus, dragging, text entry and layout (absent).

### Evidence

Run on 2026-12-13 with this branch's `pscat` and psanim 0.2.0 (`61a8413`,
pscat 0.8.0) built from a read-only clone:

| Check | Result |
|---|---|
| `psanim info --read-root . examples/oop_psanim/cast.ps` | `mode  stateful (30 ticks/s, frames in order)`, 150 frames |
| `psanim check` on both files | `ok: no problems found`; mean 0.3 ms a frame (cast) and 1.6 to 4.0 ms over two runs (desk), at preview size; `psanim render` writes all 150 desk frames as PNG in 0.8 s on one thread |
| All 150 frames of `cast.ps` from `psanim render --format png` against `/CastFrameAt k` on pscat, k from 0 to 149 (640 by 360) | every pair identical, pixel for pixel |
| All 150 frames of `desk.ps` against `/DeskFrameAt k` (720 by 450) | every pair identical |
| `psanim frame --signals clicks.csv ... --frame 140` on `desk.ps`, the file holding one click at 4.2 s on the button (`4.2,97,195,1`) | The ball is paused again and the button reads Resume: psanim's own pointer events reach the objects |
| Steps to load and paint, then for 150 ticks more (`--max-steps`, by bisection) | cast: 242 692, then 525 239, so about 1 880 a tick. desk: 308 035, then 584 757, so about 1 840 a tick (the smallest budget that completes `pscat --max-steps N --page WxH --png f.png -e '/CastFrameAt 0 def (examples/oop_psanim/cast.ps) run'`, and the same with 150) |
| Ghostscript 10.07.1, `-dNOSAFER` | Both film strips render without error (not compared pixel by pixel) |
| psanim's `check` on the first draft of `desk.ps` | It refused the scene: "`scene` left 1 operand on the stack; `DeskPaint` returned with 1 more operand than it was called with". A stray `0`, which pscat had drawn without complaint. Fixed. |

CI has no psanim, so the psanim rows above are a record of a hand run, not
a test. The pscat side is tested.

## 8. Roadmap: proposed epics and issues

Proposed only. Each line is a candidate issue: a title, the repository, the
scope, and what it depends on. Phases 1 and 2 are independent of each other
and could run side by side; phase 3 needs both; phase 4 is research first.

### Phase 0: make what works today easy to find

| # | Title | Repo | Scope | Depends on |
|---|---|---|---|---|
| 0.1 | Objects guide and skill: a section on objects that move | pscat | Add the actor pattern (`/step`, `/draw`, a cast), the three ways a host treats state (section 1) and the psanim field-name hazard to `docs/guides/objects.md` and the `object-postscript` skill, pointing at `examples/oop_psanim/`. | none |
| 0.2 | `lib/oop.ps`: let a host name more words that fields and methods may not take | pscat | A call such as `[ /now /dt /width ... ] oop-reserve`, made before classes are defined, adds to the refusal list, so psanim's prelude can protect its own words and a clash is reported at `classend`. | none |
| 0.3 | Move to pscat 0.9.0 and document objects in a stateful movie | psanim | After pscat 0.9.0 ships: move the pin so `(lib/oop.ps) run` works with no read root, in the browser and C hosts too; add a reference page to its skill and one gallery clip with actors; call 0.2 from the prelude. | pscat 0.9.0 released; 0.2 |

### Phase 1: canvases, events and timelines as a library (epic)

Pure PostScript on `lib/oop.ps`; no engine change; runs on pscat alone and
inside psanim. Working name for the library: `deskkit` (section 9). All
its tickets edit one library file, so they run one after another.

| # | Title | Repo | Scope | Depends on |
|---|---|---|---|---|
| 1.1 | Canvas: a tree of shaped surfaces that paints and hit-tests itself | pscat | Turn `desk.ps`'s `Canvas` into a library class with tests: box and `/outline`, kids and z-order (`/adopt`, `/lift`, `/drop`), clip, mapping a point between a canvas and its kids under any transform, visibility. A protocol for "can be a kid". | none |
| 1.2 | Events: dictionaries, interests and delivery through the canvas tree | pscat | The event keys; an interest as a template where null matches anything; delivery before and after the kids (NeWS 2.0's two lists); keyboard focus; a queue; a log of delivered events that can be replayed. | 1.1 |
| 1.3 | Timers and timelines for objects | pscat | A scheduler object; `after` and `every` timers as events; "move field f to v over d seconds with easing e" as an object that is stepped; sequences. Inside psanim it uses psanim's clock. | 1.1 |
| 1.4 | A small widget set and layout | pscat | Window, button, label, gauge, list, toggle; row and column layout; a theme object passed down the tree (as the frame widgets do). | 1.2 |
| 1.5 | A surface that describes itself | pscat | One message that returns the canvas tree as data: class, box, interests, text shown, whether it can be pressed. Printed as PostScript and as JSON. | 1.1, 1.2 |
| 1.6 | Showcase: a card stack in the style of HyperLook | pscat | Design use case 6: cards, backgrounds, buttons with scripts, delegation from button to card to stack through `/doesNotUnderstand`. A gallery piece and a psanim clip. | 1.4 |

### Phase 2: the host side of events and state

| # | Title | Repo | Scope | Depends on |
|---|---|---|---|---|
| 2.1 | Interactive programs: a call that keeps what it changes | pscat | Beside `/redraw` (which is rolled back), a second kind of job: set inputs, run a named procedure, keep its changes to memory, do not touch the page. In `host.rs`, `pscat.h`, the command line and the browser build, with the same limits and error rules. This is how a host hands an event to a program without sending program text. Touches `src/host.rs` and the C interface: cross-family review. | none |
| 2.2 | Events with contents: a host posts a data dictionary, the program reads a queue | psanim | Beside event moments: `Movie::post(name, data)` with the data read by psanim's existing scanner (never run, same size caps), and a word in `step` that takes the next one. Offline, a JSON-lines file gives the same events at the same times, so a render stays reproducible. | none |
| 2.3 | `lib/oop.ps`: objects that write themselves out | pscat | A message that prints an object, and the objects it holds, as PostScript that rebuilds them; shared and circular references (a kid's `owner`) handled; a matching read. Declared fields make this possible (first design, "Later epics"). | none |
| 2.4 | Saved state for a stateful movie | psanim | Ask a running movie for its state (through 2.3) and start one from a saved state, so a host can keep it across restarts. Relates to psanim#358 (bounded checkpoints). | 2.3 |
| 2.5 | Measure repainting, then decide on remembered canvases | pscat, psanim | Time a 50-canvas desk at 1x and 2x on both hosts. Only if it misses a frame budget: cache a canvas's content (`cachedlayer` in psanim; a form in pscat) keyed by a change counter. | 1.1 |

### Phase 3: the agent protocol

The servers an agent reaches are the `pscat-mcp` and `psanim-mcp`
repositories, so these are proposals for the sessions that own them.

| # | Title | Repo | Scope | Depends on |
|---|---|---|---|---|
| 3.1 | Design: sessions for a live surface over MCP | pscat (design doc), with pscat-mcp and psanim-mcp | The verbs of section 5 as tools; one child process per surface; idle time-outs and a cap on surfaces; budgets per message; what `look` returns; how a press by a user gets back to the agent. Decide which server carries it (section 9). | 1.5, 2.1, 2.2 |
| 3.2 | Sessions in the MCP server | psanim-mcp or pscat-mcp | Build 3.1. psanim-mcp#1 (scaffold the server) is open and would be its base. | 3.1 |
| 3.3 | The picture frame, end to end | psanim (macOS host), pscat (example) | The frame widgets as a real installation: an agent ships the classes once; a scheduled feed with no model in it sends the day's data; the desktop host shows it and keeps its state. | 2.2, 2.4, 3.2 |

### Phase 4: processes and isolation (research first)

| # | Title | Repo | Scope | Depends on |
|---|---|---|---|---|
| 4.1 | Research and design: execution contexts for pscat | pscat (`model: fable`) | Whether a procedure that can wait is worth engine work. Compare (a) staying with stepped objects, (b) Display PostScript's contexts (`fork`, `join`, `detach`, `yield`, `lock`, `monitor`, `wait`, `notify`), which are Adobe's own operators and for which Ghostscript's source has an implementation (`zcontext.c`; whether its builds enable it was not checked), so they would be general PostScript and not domain logic in the engine, (c) NeWS's `fork`, `pause`, `awaitevent`. Cover step budgets per context, what `save` and `restore` mean with several contexts, and what `lib/oop.ps` must change (its record of the current receiver is one dictionary; each context needs its own). | 1.2 |
| 4.2 | Access attributes on dictionaries and arrays | pscat | Already filed: #1790, #1791, #983. They are what a facet (an object that passes on only chosen messages) needs. | none |
| 4.3 | Many surfaces in one host | pscat, psanim | One interpreter per surface, messages between surfaces copied through the host, memory counted per interpreter (#1670), a scheduler that decides who draws (psanim's brainstorm, "Scheduling across many widgets"). | 3.2 |
| 4.4 | `send` in the engine | pscat | Only if a phase 1 showcase measures a need. The first design recommends waiting; nothing here changes that. | 1.6 |

## 9. Decisions for the owner

None blocks this change. Each is a choice the roadmap leaves open.

1. **Where the library of phase 1 lives.** In pscat's `lib/` (recommended:
   it needs no timeline, so by psanim's own rule it is pscat's; it then
   works in a static page, a form and a film alike), as a psanim library, or
   in a third repository. psanim's notes weighed a third repository for
   widgets and said "not now".
2. **Its name.** "NeWS" was Sun's product name; this document uses it for
   the history and the homage, not as a name for anything shipped.
   `deskkit` is a placeholder.
3. **Whether to want real processes at all** (4.1). Stepped objects and
   timers cover clocks, dashboards, animation and forms. A procedure that
   waits is mainly for dialogues ("ask, wait for the answer, then ...").
4. **Which MCP server carries sessions** (3.1): psanim-mcp (it has time,
   and stateful movies already), pscat-mcp (simpler, no timeline), or both
   with one protocol.
5. **How much of psanim's purity rule to keep.** This document proposes:
   keep it for films, allow state in objects for live surfaces, and require
   that the state can be written out (section 5). The psanim session should
   agree before 2.2 and 2.4 are filed.

## 10. Sources and how far each was checked

Marks: **V**, the source text was read and says this (by a research run on
2026-12-13 working from the scanned books' OCR text, with the quotations in
section 2 then searched for by hand in that text, except where the entry
says otherwise); **S**, a secondary source; **I**, inferred here.

| Key | Source |
|---|---|
| BK | Gosling, Rosenthal, Arden, *The NeWS Book*, Springer, 1989. [bitsavers](https://bitsavers.org/pdf/sun/NeWS/The_NeWS_Book_1989.pdf) |
| M11 | NeWS 1.1 Manual, Sun, January 1988. [bitsavers](https://bitsavers.org/pdf/sun/NeWS/NeWS_1.1_Manual_198801.pdf) |
| G20 | NeWS 2.0 Programmer's Guide, August 1989. [bitsavers](https://bitsavers.org/pdf/sun/NeWS/800-2379-10_NeWS_2.0_Programmers_Guide_Aug89.pdf) |
| DSHR | David Rosenthal, "History of Window Systems", 2021. [blog.dshr.org](https://blog.dshr.org/2021/03/history-of-window-systems.html) |
| DH | Don Hopkins, [Hacker News comment](https://news.ycombinator.com/item?id=18314265), 27 October 2018 (quoted in the first design, read then). |
| DPS | Display PostScript's context operators: Ghostscript's [`zcontext.c`](https://sources.debian.org/src/ghostscript/9.06~dfsg-2/psi/zcontext.c) and the [Display PostScript](https://en.wikipedia.org/wiki/Display_PostScript) article. S: found by search on 2026-12-13; Adobe's own reference was not opened. Roadmap item 4.1 must read it. |
| psanim | [PSCatLabs/psanim](https://github.com/PSCatLabs/psanim) at `61a8413`: `README.md`, `docs/architecture.md`, `docs/widgets.md`, `docs/security.md`, `crates/psanim/src/engine.rs`, `crates/psanim-cli/src/mcp.rs`. |

Not done: the Densmore and Rosenthal 1987 toolkit paper was not found;
the pre-child and post-child rules were read in the 2.0 guide's contents and
one sentence, not worked through; psanim's Swift and JavaScript host sources
and most of its skill were not read; nothing was measured in a browser.
