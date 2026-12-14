# A response to "NeWS on pscat": a window system, not only a library

Status: a review of [`news-on-pscat.md`](news-on-pscat.md), written for
the owner on 2026-12-14 and shared with Codex and ChatGPT for a second
opinion. It is not adopted. It proposes changes to the roadmap in that
document's section 8, and in epic #1813. Nothing here is filed yet.

## Where the design is

All on `main` of [PSCatLabs/pscat](https://github.com/PSCatLabs/pscat)
(public), at commit `2fdbdd99`:

| What | Path | Added in |
|---|---|---|
| The design note (the subject of this review) | [`docs/design/news-on-pscat.md`](https://github.com/PSCatLabs/pscat/blob/2fdbdd99/docs/design/news-on-pscat.md) | PR #1812 (issue #1811), commit `d409a559` |
| The explainer page | [`site/news-on-pscat.html`](https://github.com/PSCatLabs/pscat/blob/2fdbdd99/site/news-on-pscat.html) | PR #1812 |
| The two sketches | [`examples/oop_psanim/desk.ps`](https://github.com/PSCatLabs/pscat/blob/2fdbdd99/examples/oop_psanim/desk.ps), [`cast.ps`](https://github.com/PSCatLabs/pscat/blob/2fdbdd99/examples/oop_psanim/cast.ps) | PR #1812 |
| The class system it builds on | [`docs/design/oop-postscript.md`](https://github.com/PSCatLabs/pscat/blob/2fdbdd99/docs/design/oop-postscript.md), `lib/oop.ps` | epic #1774 |
| The two explainer films | `site/video/news-explainer.mp4`, `news-product.mp4` | PR #1818 (issue #1817) |
| The roadmap as an epic | [issue #1813](https://github.com/PSCatLabs/pscat/issues/1813) | |
| psanim's own widget notes, which the design reads | [`docs/widgets.md`](https://github.com/PSCatLabs/psanim/blob/fdb4aba6/docs/widgets.md) (read at `fdb4aba6`) in PSCatLabs/psanim, especially "Brainstorm: NeWS on steroids", "A third repository, `pswidget`?" and "A desktop host" | |

## 1. Summary

The design answers the question it was given well: *what would it take to
run NeWS-style objects on pscat, `lib/oop.ps` and psanim?* Its answer is
a PostScript library (canvases, events, timers, widgets) running inside
**one interpreter on one host**. Agents reach that interpreter through one
of the existing MCP servers.

The owner meant a larger question: **a widget window system across
several hosts and displays**, built the way X11 and NeWS were built. A
display server owns the screen. Clients speak a protocol to it. Window
managers are programs that run on top of that protocol. Seen that way,
the design is a good plan for the **inside of one window**, and it is
missing the **window system**. The missing parts are a display server, a
protocol, a window manager, more than one client per display, rules
between clients, and anything that spans displays or hosts.

The design's own words show where the scope narrowed. Its map (section 4)
has a row for NeWS's wire format, and its answer there is "Use MCP".
Roadmap item 4.3, "Many surfaces in one host", is the only place several
surfaces share a host, and it sits in phase 4, "research first", after
the MCP sessions it depends on. Section 9, decision 4, asks
which of the two **render** servers should carry sessions. Those servers
are stateless by design: PostScript in, a picture or a film out. A live
surface on a monitor is a different product with a different lifetime,
security model and audience. It should not be added to them.

## 2. What holds up

These parts of the design are right and carry over unchanged:

- **Messages are data, never code** (section 6, point 2). After a program
  is installed, only data dictionaries cross the wire, read by a scanner.
  This is the most important rule for a display that strangers' programs
  can reach.
- **One sandboxed interpreter per client, metered per message**
  (section 6, points 1 and 3). This fixes NeWS's worst flaw, one shared
  memory, and X's, where any client could read another's window.
- **The canvas tree is the scene graph, and it describes itself**
  (sections 5 and 6, points 4 and 5). Text and hit regions next to the
  pixels make a surface readable by an agent and by a screen reader.
- **Runs can be replayed** (section 6, point 6), and **state must be
  writable as data** (section 5). The design asks for this so a host can
  keep state. A multi-host system needs it for more: it is how a widget
  moves between displays.
- **Code once, then small messages** (section 6, point 7). The cost model
  is model calls, not network round trips.
- **Phase 1 as pure PostScript on `lib/oop.ps`**, and **roadmap item
  2.1**: a host call that keeps what it changes. Both are needed whatever
  the window system looks like.
- **The evidence is real.** The sketches run, and the pixel-for-pixel
  comparison between pscat and psanim is checked (section 7).

## 3. What is missing

### 3.1 A display server and a protocol

The design's layer 6 (section 5) is five verbs: open, send, look,
describe, save/close. They act on one surface, through one MCP server.
The design does see clients other than the agent (item 3.3 has a
scheduled feed with no model in it, and 3.1 asks how a user's press gets
back to the agent), but all of them reach the surface through that MCP
server. A window system needs a **server per display**, or per machine
with several displays. The server owns the pixels and the input devices,
holds the surfaces of many clients at once, composites them and routes
input. It also needs a **protocol**: requests, events and errors with a
version, which any client can speak.

MCP is a poor fit for that protocol. It is shaped around an agent calling
tools. A data feed, a cron job, a window manager and a desk manager are
all clients too, and none of them is an agent. MCP should be **one client
of the protocol**: a gateway that turns tool calls into requests. It
should not be the protocol.

### 3.2 A window manager

The design has no window manager, and it puts windows inside the widget
set: `Window` is in roadmap item 1.4 next to button and gauge, and
`desk.ps` draws its own title bars. In X, placement, decoration (the
frame and title bar), focus and stacking are **policy**, decided by a
separate program that can be replaced. The server only offers the
**mechanism**. That split is why X could have dozens of window managers.
It also matters for security here. If the window manager draws every
frame, a widget cannot draw a frame that looks like another widget's, or
like the system's.

### 3.3 Several clients on one display, and rules between them

The design's item 4.3 starts on this: one interpreter per surface,
messages between surfaces copied through the host, memory counted per
interpreter, a scheduler that decides who draws. What it leaves out is
the rules. Several clients per display raises questions it does not ask.
Who may place a surface where? Who receives a key press? May one client
look at another's surface? May a client send to a surface it did not
create? X answered these badly (below), and Wayland was built largely to
answer them again. The design's per-surface sandbox is necessary but not
enough. The rules have to live in the server, as capabilities held per
connection.

### 3.4 More than one display and more than one host

Nothing in the design spans displays: no layout across monitors, no
widget that moves from the Mac to the kitchen screen, no question of how
a browser on a TV (which cannot accept a connection) joins the system.

### 3.5 What psanim already has, read as a window system

The design reads psanim's `docs/widgets.md`, but it misses one fact in
it. psanim's macOS host (`hosts/macos/`, issue #203) is already a small
**display server with its window manager built in**. It runs one movie
handle per widget, each on its own queue with its own budget. It places
widgets on the desktop or floating, moves them with a drag, resizes them,
locks and hides them, remembers positions per widget in a JSON file,
keeps windows on screen when displays change, and routes clicks and the
pointer to the right movie. That is the Wayland shape: server and window
manager in one program. It is a working seed, but it is fixed to one Mac
and has no protocol.

psanim's notes also ask whether widgets should move to a third repository
(`pswidget`). Their answer was "not now", until two things are true. The
first is that the C ABI (#160) and the menu-bar host (#161) have shipped,
and both have. The second is that host changes can land without engine
changes; that was not checked here. A window system is that third
repository, with a larger scope than the notes imagined.

## 4. Lessons from X11, NeWS and Wayland

Marks as in the design's section 10. **R**: recalled from general
knowledge, not checked against a source for this review. **V**: read in
the design or in psanim's notes. Every R claim should be checked before a
design depends on it.

| System | Lesson | Mark |
|---|---|---|
| X11 | The server is mechanism. A window manager is an ordinary client that asks for *redirection* of a window's map and configure requests (`SubstructureRedirectMask`), then decides where windows go. It usually *reparents* each window into a frame it draws itself. ICCCM and EWMH are the conventions between clients and window managers. | R |
| X11 | Network transparency through the protocol: a client on any host draws on any display (`DISPLAY=host:0`). But the protocol carries **drawing calls**, so every interaction is a round trip. | R |
| X11 | Security was weak. Access was by host or by a shared cookie (`MIT-MAGIC-COOKIE-1`), and once connected, any client could read other windows' contents and listen to the keyboard. The design (section 2) quotes NeWS's manual saying NeWS had "exactly the same security that the X window system has". | R; the quotation V |
| X11 | Several monitors on one server worked (screens, later Xinerama and RandR). Nothing standard spans *servers*: tools such as x2x or Synergy share one keyboard and mouse between machines; they do not move windows. Moving a live client between displays was rare. | R |
| NeWS | The client sends programs, not drawing calls, so a menu or a drag runs in the server with no round trip. | V (design section 2) |
| NeWS | The window manager and the toolkits ran *inside* the server as PostScript, sharing its one memory. | R in part; the design (section 2) has the shared memory and the toolkits as V, the window manager as R. Check in *The NeWS Book* |
| Wayland | The compositor is the server and the window manager at once. Clients cannot see each other's pixels or inject input, and the protocol is versioned and split into extensions. It gave up network transparency to get there. | R |

Taken together: keep **NeWS's programs at the display**, **X's
separation of mechanism from policy and its network protocol**, and
**Wayland's isolation between clients**. No earlier system had all
three. None of them had moving widgets between displays, or agents as
clients.

## 5. A shape for the window system (a proposal, not settled)

```text
  agents (via MCP gateway)    feeds, cron jobs    desk manager (a client)
            \                       |                     /
             \______________ protocol (requests, events, errors) ______
            /                       |                     \
   DISPLAY SERVER (Mac)      DISPLAY SERVER (TV browser)   DISPLAY SERVER (frame)
   2 monitors                1 display                     1 display
   - one sandboxed interpreter per surface (pscat, with psanim's clock)
   - a window-manager surface: privileged, its own interpreter
   - compositor, input routing, capabilities, per-surface budgets
```

**The display server** (Rust; one per machine) owns the displays and
input. It holds one sandboxed interpreter per surface, each behind a
process or WASM boundary, as the design requires (section 6, point 1, and
item 3.1: one child process per surface), since psanim calls its
in-process controls "not a sandbox". The window manager's interpreter
gets the same boundary. Each interpreter is pscat as a crate,
with psanim's clock, ticks, sleep rules and checkpoints for a surface that
animates. Each surface paints into its own buffer, and the server
composites the buffers. Input goes to the surface the window manager says
has it. Frontends draw the composite: AppKit/Swift on macOS (from
psanim's `hosts/macos/`), a browser page with WASM (from psanim's
`web/widget*`), and C for small devices.

**The protocol** carries programs and data, never drawing calls:

| Request | Meaning |
|---|---|
| `InstallClasses` | A bundle of PostScript classes, addressed by its hash and cached by the server, so it is sent once per server, not once per surface. |
| `CreateSurface` | A surface from installed classes, with size and placement **hints**. The window manager decides the real geometry. |
| `Send` | A data dictionary to a surface. |
| `Look` | Pixels, shown text and hit regions of a surface the caller may see. |
| `Describe` | The surface's canvas tree as data (roadmap item 1.5). |
| `Save`, `Restore` | The surface's state as data (roadmap items 2.3, 2.4). |
| `Destroy` | End a surface. |
| `SelectEvents` | Which events from the surface the client wants back, such as "the user pressed Approve". |

Events come back as data: things a surface chose to emit, placement
changes, focus, errors with the class and message named. Encoding (JSON
or CBOR over WebSocket, or the PostScript literal syntax psanim already
scans) is an open decision.

**The window manager.** This is the real fork, and the owner should
decide it:

- **A. X style: an external client.** The window manager connects like
  anyone else, with a redirect capability. It is fully replaceable and
  can be written in any language. But every drag or resize is a round
  trip.
- **B. NeWS style: PostScript in the server.** Drags, focus and frames
  have no latency, and an agent could write a window manager. In NeWS
  this meant sharing memory with every client, which section 6 of the
  design rightly rules out.
- **C. The two combined (the reviewer's preference).** The window
  manager is PostScript that runs in the server, in **its own privileged
  interpreter**, not shared with any client. It draws the frames and owns
  focus, stacking and drags, and it can be replaced by installing a
  different one. Policy *across* displays (which widget lives where, and
  when one moves) belongs to a separate **desk manager**. That is an
  ordinary client connected to several servers at once, which is how X
  would do it: the policy that spans hosts lives in a client, not in any
  one server. C keeps B's speed, A's ability to swap the window manager,
  and the design's rule that no two clients share an interpreter.

**Moving a widget** is save on server A, `InstallClasses` on B if B
lacks them, then create on B and restore. It works only if every object
can write its state out. That turns roadmap items 2.3 and 2.4 from
conveniences into requirements.

**Joining the network.** A Mac can accept connections. A browser on a
TV or a device behind NAT cannot. Either every server connects out to a
rendezvous point (local on the LAN, or hosted), or browsers can only
take part through one. This is a topology decision with security
consequences: pairing, who runs the relay, and what it can see.

**Security** follows Wayland, not X. Every connection holds capabilities
for the surfaces it created and nothing else. Only the window manager
places surfaces and draws frames. `Look` shows a client only its own
surfaces, unless it holds a grant. Input goes only to the focused
surface. Servers are paired explicitly. There is one log of installs,
moves and grants.

## 6. What this does to the roadmap in section 8

| Item | Verdict | Why |
|---|---|---|
| 0.1, 0.2, 0.3 | Keep | Unaffected. |
| 1.1 Canvas, 1.2 Events, 1.3 Timers | Keep | They are the inside of a surface, and also the window manager's own structure under option B or C. |
| 1.4 Widgets | Keep, but take `Window` out | Frames are the window manager's. |
| 1.5 A surface that describes itself | Keep, and promote | It becomes the `Describe` reply of the protocol. |
| 1.6 HyperLook showcase | Keep | |
| 2.1 A call that keeps its changes | Keep: required | It is how the server hands an event to a surface. |
| 2.2 psanim events with contents | Keep | Needed for psanim's clock to be the surface runtime. |
| 2.3, 2.4 Objects that write themselves out, saved state | Promote | Moving widgets depends on them. |
| 2.5 Measure repainting | Partly settled | With a buffer per surface, the compositor keeps pixels per surface, and inside a surface repainting stays immediate. Measuring is still needed for large single surfaces. |
| 3.1 to 3.3 Sessions in pscat-mcp or psanim-mcp | Replace | With: a protocol specification, the display server, a reference window manager, a desk manager, and an MCP gateway, in a new repository. The render servers stay stateless. 3.3 (the picture frame) becomes the new system's first installation. |
| 4.1 Execution contexts | Lower | Each surface already has its own interpreter, so concurrency comes from the server. Contexts would only help a dialogue inside one surface. |
| 4.2 Access attributes | Keep, lower priority | Less needed when clients never share an interpreter. |
| 4.3 Many surfaces in one host | Becomes the core | It is the display server. It needs the memory limit per interpreter to be exact
(`Limits::max_interp_memory` exists; #1670, counting frees between runs
and a C option, is open), and probably cloning an interpreter after setup (psanim's notes, item 8). |
| 4.4 `send` in the engine | Unchanged | |

**Repositories.** pscat keeps the engine work (2.1, #1670, cloning) and the PostScript libraries (phase 1, and a
reference window manager if option B or C is chosen). psanim keeps its
engine work (2.2, 2.4) and its films. The window system, meaning the
protocol, server, frontends, desk manager and MCP gateway, goes in a
**new repository**, seeded from psanim's `hosts/macos/` and `web/widget*`.
This is psanim's own `pswidget` question, with a larger scope; the psanim
session should agree to it. pscat-mcp and psanim-mcp stay render
servers.

**Languages.** PostScript for widgets, the toolkit and (under B or C) the
window manager. Rust for the engines, the display server, the desk
manager and the gateway. Swift and JavaScript/WASM for the frontends. A
specification document for the protocol, independent of any language.

## 7. Questions for a second design pass

For Fable, or whoever writes the next design:

1. Check the R claims of section 4 against sources: X's redirection and
   reparenting, ICCCM, X's security failures, NeWS's window manager in the
   server, Wayland's isolation, and earlier attempts to move a live client
   between X servers.
2. Choose between window manager options A, B and C, with a measurement:
   the latency of a drag under A over a LAN, against C.
3. Specify the protocol: requests, events, errors, versions and
   extensions, the encoding, and how classes are named by hash and cached.
4. Define the capability model, and pairing between servers.
5. Design the network topology for devices that cannot accept
   connections.
6. Define migration: what "the same widget" means on another host, what
   happens to its clock, and what happens when the target lacks a font or
   a size.
7. Define the layout model across displays. How does a desk manager
   describe "the kitchen screen, top right"?
8. Settle what the display server takes from psanim (clock, sleep rules,
   checkpoints, hosts) and what it does not, together with the psanim
   session.
9. Define the first demonstration, a story agreed with the owner before
   any rendering. For example: a Mac with two monitors and a TV browser,
   a window manager, three widgets, an agent installing one, and the
   owner dragging one from the Mac to the TV.

## 8. Decisions for the owner

1. Window manager option A, B or C (section 5).
2. Where rendezvous runs: on the LAN, hosted, or LAN first.
3. The name of the system and its repository (`pswidget` is psanim's
   earlier placeholder; "NeWS" was Sun's).
4. The first two kinds of display: macOS and a browser are cheapest,
   because psanim has both hosts.
5. Whether to tell the psanim session now that its widget hosts would
   seed the new repository.

The design's own decisions 1, 2 and 5 (section 9: where the phase 1
library lives, its name, how much of psanim's purity rule to keep) are
still open and unaffected by this review. Its decision 4 (which render
server carries sessions) is replaced by decisions 2 and 3 above, and its
decision 3 (real processes) becomes less pressing (section 6, item 4.1).
