## NeWS on pscat: explainer and architecture for objects + psanim (issue #1811, 2026-12-13)

Part of epic #1774. The owner asked for "an explainer about oops and the architecture of
NeWS on steroids using psanim". What landed:

- `docs/design/news-on-pscat.md`: the long form. The direct answer, NeWS in five parts with
  sources, psanim as it is, a map of each NeWS idea to what exists, six layers, what an
  agent-age version does differently, the evidence, a roadmap of proposed issues and five
  owner decisions.
- `site/news-on-pscat.html`: the plain-language page, linked from `site/guides.html` and
  from "What comes next" on `site/oop-postscript.html`. `tests/site.rs` expects it.
- `examples/oop_psanim/cast.ps` and `desk.ps`: two sketches on `lib/oop.ps`, each one file
  that pscat draws as a film strip and psanim plays as a stateful clip.
- `tests/oop_psanim.rs` (8 tests, pscat side only) and two specimens in the gallery's
  "Objects" group (`gallery/specimens/oop_cast.png`, `oop_desk.png`, 2x).

Nothing in `lib/`, `src/` or the psanim repositories changed.

### The answer, in one paragraph

`lib/oop.ps` runs in psanim 0.2.0 (commit `61a8413`, pscat 0.8.0) unchanged, and objects
keep state across frames in psanim's stateful mode (a program that defines `step`). In a
pure movie, and under pscat's `/redraw` convention, every frame is rolled back, so objects
there are a description, not a memory. What is missing is outside the library: psanim has
no `lib/oop.ps` until it moves to pscat 0.9.0 (use `--read-root .` or paste the library
in); nothing but numbers, short strings and event moments reaches a running movie; and
every `psanim` command and every MCP call starts a new process, so a stateful movie is
replayed from tick zero each time.

### How it was checked

psanim was cloned read-only into the session's scratch directory and its CLI built there
(`cargo build --release -p psanim-cli`, 37 s). From the worktree root:

| Command | Result |
|---|---|
| `psanim info --read-root . examples/oop_psanim/cast.ps` | `mode stateful (30 ticks/s, frames in order)`, 150 frames |
| `psanim check --read-root . examples/oop_psanim/cast.ps`, then the same for `desk.ps` (one file per command) | `ok: no problems found`; mean 0.3 ms a frame (cast), 1.6 to 4.0 ms over two runs (desk), at preview size |
| `psanim render --read-root . --format png` (150 frames) against `pscat --page 640x360 -e '/CastFrameAt k def (examples/oop_psanim/cast.ps) run'` for k = 0..149 | all 150 pairs identical, pixel for pixel |
| the same for `desk.ps` and `/DeskFrameAt k` at 720x450 | all 150 pairs identical |
| `psanim frame --signals clicks.csv ... desk.ps --frame 140`, the CSV being `t,mousex,mousey,click!` / `4.2,97,195,1` | the ball is paused again: psanim's own click reached the Button object |
| `--max-steps` by bisection, at 0 and at 150 ticks | cast 242 692 and 525 239; desk 308 035 and 584 757: about 1 880 and 1 840 steps a tick |
| `gs -dNOSAFER` 10.07.1 on both strips | render without error (not compared) |

CI has no psanim, so those rows are a record of a hand run. The psanim contact sheets are
in `docs/dev/review-log/pending/1811-news-on-pscat/`.

### Decisions

1. **One file for both hosts.** Each sketch tests `/animation where`: psanim defines that
   word, pscat does not. psanim probes the declaration in a first pass, and a declaration
   inside `{ ... } if` survives it (tried first, before anything was built on it).
2. **`(lib/oop.ps) run` with `--read-root .`**, not a pasted copy. Run from the repository
   root, the relative path resolves in the read root, and `lib/functional.ps` comes the
   same way. Pasting 1 500 lines into an example would hide the example. The browser and
   C hosts read built-in libraries only, so there it has to wait for psanim on pscat 0.9.0.
3. **Fixed ticks of 1/30 s in both hosts**, with psanim's `/StepRate` set to match, so tick
   k on pscat is frame k in psanim. psanim draws frame 0 before any tick; the strips' first
   cell does too.
4. **The desk repaints the whole tree every frame.** No remembered pixels, no damage. The
   design note argues for measuring before adding either.
5. **Stepped objects are called what they are.** The file header, the page and the design
   note all say they are not processes.
6. **The page is `news-on-pscat.html`**, the issue's "or a better name": it matches the
   design note's file name.
7. **Specimens, not a gallery piece.** The strips are diagrams of a mechanism, and a site
   page can only show an image the gallery manifest stages. `playground` stays false: both
   read `lib/`.
8. **NeWS facts.** The research run read the scanned books through their OCR text. Each
   quotation on the page and in section 2 of the design note was then searched for by hand
   in that text; section numbers are the research run's.

### Found on the way (none is a library defect)

- **A field named like a psanim word is not refused.** `lib/oop.ps` checks PostScript
  operators only, so a field `width` hides psanim's `width` inside methods (research run).
  The sketches avoid `now`, `dt`, `frame`, `width`, `height`, `span`, but the review found three
  psanim words they do reuse without calling them: `backdrop` (a procedure in `cast.ps`), `ground`
  (the spark's field) and `note` (the desk's field). No frame differs; a clip that defined
  `/backdrop` and then called psanim's would fail. Proposed: roadmap 0.2.
- **A field that holds a procedure runs when it is named.** `Button`'s `/action` is read as
  `action`, not `action exec`. That is plain PostScript, and worth a line in the guide.
- **`/floor` as a field is refused** (an operator name), as designed; the spark's is
  `/ground`.
- **psanim's `check` found a stack leak pscat drew through.** A stray `0` in the desk's
  wallpaper loop: psanim refuses a `scene` that leaves an operand. The tests now assert an
  empty operand stack after loading.
- **A send to the object that is already an outer receiver works.** A window's `/handle`,
  running inside the desk's `/tick`, sends `/say` back to the desk; the field is set and the
  outer method sees it.

### Deviations from the issue

| What | Why |
|---|---|
| psanim-mcp was not read beyond its README | The repository holds a one-line README and one open issue (scaffold the server). `psanim mcp`, the server inside psanim, was read instead. |
| No psanim-made image is on the site page | The site build has no psanim. The psanim contact sheets are in the review log folder and the PR. |
| No animated GIF | A GIF would be a tracked binary made by a tool CI does not have. The film strips carry the same information and are tested. |
| Roadmap items for psanim and the MCP repositories are proposals only | Those repositories belong to their own sessions. |
| The Densmore and Rosenthal 1987 toolkit paper was not found | Listed under "Not done" in the design note. |

### Not done

- Nothing was measured in a browser or through psanim's C interface.
- The pre-child and post-child delivery rules of NeWS 2.0 were not worked through; the desk
  asks kids first and has one list.
- Adobe's own description of Display PostScript contexts was not opened (roadmap 4.1 must).
