## live surface showcases: a morning frame, a film, a page (issue #1828, 2026-12-19)

Phase 1.4 of the live-surfaces line (epic #1813). The three libraries were
on main (`lib/canvas.ps` #1825, `lib/events.ps` #1826, `lib/timeline.ps`
#1827), each with one specimen. This ticket makes the case for them to
somebody who has never heard of any of it: a showcase that looks like a
product, a film with a story, a page, and gallery entries. No library and no
engine change.

### What shipped

| File | What it is |
| --- | --- |
| `examples/live_frame.ps` | The morning frame: a landscape that is the weather, a clock with a day-and-night window, a card that says when to leave for the school bus. One page on pscat, a 16 s clip in psanim. `LfBuild` makes a whole instance from a settings dictionary, so a host can hold several |
| `examples/live_film/film.ps` | The explainer film, 78 s. Two instances of the frame (one never ticked, one running), the departures board and the radio, all the real programs |
| `examples/live_film/radio_loop.ps` | The radio without its log line, for the page's loop |
| `examples/live_diagrams.ps` | The page's three diagrams (canvas tree, event delivery, one tick), drawn from a live frame |
| `site/live-surfaces.html` | The page |
| `site/video/live-*.mp4`, `.png` | The film and three loops (frame, board, radio), with posters |
| `docs/design/live-surfaces-storyboard.md` | The storyboard, as reviewed |
| `tests/live_showcases.rs` | Thirteen checks of what the film and the page say |

### Decisions

- **Story before mechanism.** The film #1817 made was judged a slideshow of
  boxes held up by captions. This one starts from a request ("Make us a
  morning frame. Tell us when to leave for the school bus."), shows the
  answer as a picture going wrong in three minutes, then plays the same
  morning again with the answer as a program. The storyboard was written
  first and reviewed by Codex twice before a frame was rendered: the first
  verdict was RETHINK, and both reviews and what changed are on the issue
  and in the storyboard's last section.
- **Picture against program, both from the AI.** The first draft compared
  "ask the AI again for each change" with a program. The review called that
  a strawman (nobody does it), so the film never says it.
- **No invented numbers.** The only figure in the film is the byte length of
  each update, and the film computes it: the update is kept as a string,
  that string is what is drawn, `cvx exec` makes the event from it, and
  `length` gives the count beside it. `tests/live_showcases.rs` pins both
  lines and both lengths.
- **A recorded morning, and it says so.** No host feeds a running frame from
  outside yet. The film carries "Demo: a recorded morning" from the moment
  the program appears and says at the end that live connections are planned.
- **The frame's advice is worked out, not sent.** `LfAdvise` takes the bus's
  time, the walk and the frame's own clock. That is why "Leave now" can
  arrive with no update, which is the film's central beat.
- **Widget classes stay in the example.** `LfPart`, `LfTurner`, `LfCard` and
  the rest are in `examples/live_frame.ps`. Nothing was added to `lib/`.
- **The showcases load as guests.** Each of `canvas_frame.ps`,
  `events_radio.ps`, `timeline_board.ps` and `live_frame.ps` leaves its own
  page and film out when `/LiveEmbed` is defined, so the film can hold them.
  The board also takes `/BoardStart` (its clock at tick 0) and `/BoardQuiet`
  (no script of its own) from a host, and `TbLateRow` makes any row late.
  Its default picture did not change by a pixel (checked at ticks 0, 132
  and 239 against the tree before the edit).
- **psanim's `run` is a procedure there**, so the film shadows `run` by name
  while it loads the showcases, to skip their second `(lib/oop.ps) run`
  (see "Found on the way").
- **The older picture frame stays out of the page and the gallery group.**
  `examples/canvas_frame.ps` is the canvas guide's specimen and reads as a
  catalogue of widgets; the morning frame replaces it as the showcase. It
  keeps its place in the guide.
- **Gallery.** A new group, "Live surfaces", with the morning frame (still
  and strip), the page's three diagrams, the board and the radio.

### Deviations

| From | What was done instead | Why |
| --- | --- | --- |
| Issue: "a composable picture-frame dashboard whose widgets update from data dictionaries" | One frame whose picture is the data (sky, rain, bus on the road) and one card, fed by event dictionaries | The review of the first storyboard: a grid of widgets reads as a catalogue, and #1785 already ships that dashboard. The parts are still composed objects fed by dictionaries |
| Issue: "nested components with transforms and non-rectangular clipping" as its own piece | Shown inside the frame: the clock is a disc holding a half-round window holding a turning wheel, the hills are shaped canvases, the reminder is tilted; the film's look inside spreads the layers | One strong example over four thin ones |
| Storyboard draft 3: the card reads "Leave in 3 min" after the bus update | "Leave in 4 min" in the film | The update lands at 07:42 and the bus is held until 07:50, as in the frame's own run; the frame works the number out |
| Storyboard: a hand takes the umbrella | The umbrella and the bag move by themselves | A drawn hand looked worse than none |
| Lane: examples, site, gallery, docs | Also `tests/live_showcases.rs`, `tests/test_classes.txt`, `tests/site.rs`, `tests/timeline.rs`, `tests/events.rs`, reference frames in `tests/data/live_film/` | New examples need tests; the board's and radio's polish (below) moved pinned ticks |
| Polish notes from the perceptual reviews of #1829, #1830 and #1831 | Done here: the board never shows "Now" beside another status, its rows flip in step, the radio's labels have contrast, its needle is not hidden by a preset mark, its log line can be switched off | They were carried to this issue as `polish:` lines |
| `notes/1827-timeline.md`, `notes/1826-live-events.md` | The strip's ticks and the radio's length there were updated in place | They are the commands to make the committed renders again |

### Found on the way

- **A second `(lib/oop.ps) run` breaks timelines that are attached to a
  surface.** After the reload, an owner callback fails with `oop: undeclared
  field /n defined in a method of Timeline` (pscat and Ghostscript). A plain
  timeline survives. Thirteen lines reproduce it; they are in the pull
  request. The film avoids it by loading `lib/oop.ps` once.
- psanim 0.2.0 still needs `--read-root .` for the three libraries.

### How it was checked

- `cargo test --profile ci --test live_showcases`: 13 passed. The claims it
  holds: the picture's model never changes while the program's clock stays
  on the wall's; "Leave now" arrives with nothing sent; each update is the
  text on screen and has the stated length; a tap opens the card; a weather
  update changes no pixel of the clock; every caption is up for a second
  plus a third of a second a word; four frames match psanim's, and the next
  tick does not.
- `psanim check --read-root .` on the film, the frame, the board and the
  radio loop: `ok: no problems found`.
- Frames from psanim against the same tick on pscat: identical when made.

### The committed renders

From the repository root, with a build of this tree, psanim 0.2.0 and ffmpeg:

```sh
pscat --page 960x600 --dpi 144 --png gallery/specimens/live_frame.png -e '/LfAt 110 def (examples/live_frame.ps) run'
pscat --page 1960x1300 --png gallery/specimens/live_frame_strip.png -e '/LfStrip true def (examples/live_frame.ps) run'
for k in 300 1000 1480 1670; do
  psanim frame --read-root . examples/live_film/film.ps --scale 0.5 --frame $k -o tests/data/live_film/film_$k.png
done
```

The films' commands are in `site/video/README.md`; the diagrams' are at the
top of `examples/live_diagrams.ps`.
