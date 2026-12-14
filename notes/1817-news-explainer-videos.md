## NeWS on pscat: two explainer films made with psanim (issue #1817, 2026-12-13)

Follows #1811 (the page, the design note, `cast.ps` and `desk.ps`). Epic for the roadmap the
films show: #1813. What landed:

- `examples/oop_psanim/news_scenes.ps`: the shared file. Palette and type from the site's
  dark theme, eased time, drawing helpers, seven scene classes, a port of `desk.ps`'s canvas
  tree, the spark from `cast.ps`, and the film object. It draws nothing by itself.
- `examples/oop_psanim/news_explainer.ps`: the engineering cut, 115 s, 10 scenes.
- `examples/oop_psanim/news_product.ps`: the product cut, 58 s, 5 scenes.
- `site/video/news-explainer.mp4` (2.3 MB) and `news-product.mp4` (1.0 MB), H.264 High,
  yuv420p, 1280 by 720, 30 frames a second, the index at the front, each with a poster PNG.
  `scripts/build_site.sh` copies them to `assets/video/`, and `site/news-on-pscat.html` shows
  the engineering cut at the top and the product cut under "In one minute".
- `tests/oop_psanim.rs`: six more tests, and five reference frames that psanim rendered in
  `tests/data/oop_psanim/`.
- `licenses/assets.json`: `site/video/*.mp4` and `*.png` under the CC0 creative entry, like
  the examples they are rendered from.

Nothing in `lib/`, `src/`, `examples/oop/` or the psanim repository changed.

### How a film is built

A film is a psanim stateful movie, as `cast.ps` is: psanim calls `step` thirty times a second
and keeps what it changes. `step` sends `/tick` to the film object, `scene` sends `/paint`.
The film holds a list of scene objects and a count of ticks; a scene answers `/step` and
`/draw`. Most of a scene is drawn from its own time with eased values. Two things are not,
on purpose: the surface in the "display" is a real tree of canvas objects that takes the
event dictionaries the scene posts (a press pauses the ball through `deliver`, a `/Build`
message moves the gauge through `announce`), and the spark is a real actor with a trail. So
the captions about objects keeping state describe what the film is doing while it says it.

Frame k is the film after k ticks in both hosts, so `/NewsFrameAt k` on pscat paints
psanim's frame k. A late frame replays its ticks first; frame 3449 takes 0.2 s.

### Storyboard: the engineering cut (115 s)

| From | Scene | Caption (words, seconds on screen) |
|---|---|---|
| 0 s | Title: "NeWS for the age of agents" | none |
| 5 s | 1986: a client, a wire, the display. One parcel, "a program", crosses once; the surface appears; the client dims; a press pauses the ball and is shown as its event dictionary | "1986, Sun's NeWS: a client sends the display a PostScript program, once." (12, 7 s). "From then on the program draws its own windows and answers its own input." (14, 8 s) |
| 20 s | Four cards: canvases, events, interests, light processes | "Canvases in a tree. Events as dictionaries. Interests. Lightweight processes." (10, 7 s) |
| 27 s | The pieces in a row: agent, MCP, host, pscat, lib/oop.ps, canvases. Then a program goes down, a picture comes back, and a brace says nothing is kept | "Today the pieces stack like this, from an agent down to canvases and events." (14, 9 s). "Each tool call sends one program, gets one picture back, and the interpreter is forgotten." (15, 9 s) |
| 45 s | `/draw sun send`: the selector goes to the class's table, the method runs in the instance, a sun is drawn | "send: one message to one object. The class's method runs with the object's fields as plain names." (17, 9 s) |
| 54 s | The spark, live, beside its fields counting | "An actor answers /step and /draw. Its fields live on from tick to tick." (14, 10 s) |
| 64 s | The canvas tree beside the surface; a press lights surface, window, button in turn | "A press becomes an event dictionary, offered down the canvas tree. The button takes it." (15, 11 s) |
| 75 s | Six layers, bottom up: three solid, one long-dashed, two short-dashed. Then roadmap phases 1 to 4 of #1813 (phase 0, making what works easy to find, is not drawn) | "Solid exists today: pscat, psanim 0.2.0, and objects that animate in it unchanged." (13, 9 s). "Long dashes: sketched. Short dashes: planned. A canvas and event library, host calls that keep state, MCP sessions, processes." (19, 10 s) |
| 94 s | An agent, a dashed wire labelled "a session: planned", a dashed clock sending `/Build` messages, a dashed line back | "The goal: a model sends a program once. Then a clock or a sensor sends forty-byte messages." (17, 9.2 s). "And the surface describes itself back: its text, and what can be pressed." (13, 5.8 s) |
| 109 s | End card with the page's address | none |

### Storyboard: the product cut (58 s)

| From | Scene | Caption |
|---|---|---|
| 0 s | Title: "Send a program once. Get a living surface." | none |
| 4 s | One long scene: the agent's one program crosses; the surface appears; a clock sets a named number twice (`build = 0.45`, then `0.72`) and the gauge rises; a press pauses the ball and another resumes it | "An AI agent writes one PostScript program. Out comes a surface: a dashboard, a set of widgets, a picture frame." (19, 9 s). "It redraws itself from small inputs. No model call for each update." (12, 9 s). "It answers its own clicks. The logic lives in the surface." (11, 9 s) |
| 31 s | Three cards: exact, print-ready, repeatable | "Exact and checkable: sharp vector output, print-ready PDF, and the same input gives the same pixels." (16, 10 s) |
| 41 s | Four cards: the browser, the command line, psanim (solid); agent sessions (dashed) | "Runs today in the browser, on the command line and in psanim. Live agent sessions are coming." (17, 10 s) |
| 51 s | End card: "Send a program once." and the site's address | none |

Both cuts use one caption band, one chapter mark, one progress line, one palette and one
transition (the stage fades through its own colour; the caption fades by itself).

### Decisions

1. **Stateful, not a pure movie.** A film about objects that keep state should keep some. It
   costs nothing that matters: both films render in 21 s and 11 s on one thread.
2. **No psanim words in the drawing code.** `tween`, `faded` and the rest do not exist on
   pscat, and the issue wants frame k on plain pscat. Easing is twelve lines of PostScript.
3. **Three looks for three statuses**, the page's own: a solid teal edge (exists), a
   long-dashed amber edge (sketched: layer 4, `desk.ps`), a short-dashed pink edge (planned).
   The key is on screen in the layers scene, and the product cut's last cards say "solid:
   today. dashed: coming."
4. **The message flow that is shown as real is the real one.** Part 2 shows what a tool call
   does today: one program down, one picture back, the interpreter forgotten. "Send once,
   then small messages" is shown in part 5 over a dashed wire labelled "a session: planned".
   There the clock, its arrow and the line back to the agent are dashed too, and the note
   under each message reads "planned: a message that carries a dictionary", because the
   design note's gap 3 stands: only numbers, short strings and event moments reach a running
   program today. The product cut therefore shows the input that exists, a number a host
   sets by name (`build = 0.45`, a psanim signal), says "small inputs", and marks agent
   sessions as coming. Inside the film the surface is still handed a dictionary by the
   scene, PostScript to PostScript; what the picture claims is only the named number.
5. **The helpers keep their working names in one dictionary, `NxLoc`.** A method may not
   `def` a name that is not a field. A method that needs loop variables opens `NxLoc` around
   them and sends no message to another object while it is open. No helper name is a field
   or method name of any class here (`rx ry rw rh`, not `x y w h`).
6. **Surfaces are made outside methods.** `NxSurfaceMake` sends while it has a dictionary of
   its own open, so a cut calls it at the top level and hands the surface to the scene.
7. **Reference frames are compared with a tolerance.** Five frames that psanim rendered at
   half size are committed, each taken while something moves, and the test allows 1 pixel
   in 10 000 to differ by more than 24 levels. Today the difference is zero. The test also
   renders one tick later and requires that to fail the same bound, so it can tell frame k
   from frame k+1. An exact comparison would tie this repository's
   rasteriser to the one in pscat 0.8.0, which psanim 0.2.0 is built on.
8. **The MP4s are committed.** The site build has no psanim and CI has no ffmpeg. Together
   they are 3.3 MB. `site/video/README.md` has the commands that make them.
9. **The product cut is on the same page**, under "In one minute", not on the home page: the
   home page does not yet mention objects, and a film there would promise more than it shows.

### How it was checked

psanim was cloned read-only into the session's scratch directory, at `835c063` (0.2.0, on
pscat 0.8.0), and built there. From the worktree root:

| Command | Result |
|---|---|
| `psanim info --read-root . examples/oop_psanim/news_explainer.ps` | `115 s at 30 fps = 3450 frames`, `mode stateful (30 ticks/s, frames in order)` |
| the same for `news_product.ps` | `58 s at 30 fps = 1740 frames`, stateful |
| `psanim check --read-root .` on each | `ok: no problems found`; mean 2.1 and 4.6 ms a frame at preview size |
| `psanim frame --scale 0.5 --frame K` against `0.5 0.5 scale /NewsFrameAt K` on pscat at 640 by 360, for the five committed frames | 0 of 230 400 pixels differ in each |
| a probe with every drawing device the films use (alpha, dashes, `arct`, clip, three faces) at 1280 by 720 and at half size, both hosts | 0 pixels differ |
| `psanim render --read-root . ... --crf 22 --poster ...` | 21 s and 11 s; 2 276 274 and 967 861 bytes |
| `ffprobe` on both files | `h264, High, 1280, 720, yuv420p, 30/1`, 3450 and 1740 frames; `moov` before `mdat` |
| every `/name` in the three files against `psanim api --json` (381 words) | one match, `animation`, which is meant |

To make the reference frames again after a change to the films:

```sh
for f in news_explainer:436 news_explainer:1700 news_explainer:3000 news_product:500 news_product:700; do
  psanim frame --read-root . examples/oop_psanim/${f%%:*}.ps --frame ${f##*:} --scale 0.5 \
    -o tests/data/oop_psanim/${f%%:*}_${f##*:}.png
done
```

### Deviations from the issue

| What | Why |
|---|---|
| The tests compare pscat with committed psanim frames, not with a psanim run | CI has no psanim. `tests/oop_psanim.rs` had no such comparison before; #1811 recorded a hand run. |
| The films use no psanim drawing word | They must paint on plain pscat. "Made with psanim" is true of the movie mode, the rendering and the encoding. |
| `scripts/build_site.sh` and `tests/site.rs` changed | Outside the lane the dispatch named, and needed: the build copies only `site/*.html`, and the test lists what the built site must hold. A few lines each. |

The four operator names on the 1986 cards (`newcanvas`, `awaitevent`, `expressinterest`,
`fork`) were each found in the text of the NeWS 1.1 Manual (January 1988).

### Not done

- No sound, as the issue says.
- No WebM. One H.264 file plays in every current browser.
- The films were not played in a browser other than Chromium (through Playwright).
- The pointer in the films is drawn by the scene, not by psanim's pointer signals.
