## Object-oriented PostScript, phase 3b: picture-frame widgets showcase (issue #1785, 2026-12-13)

`examples/oop_frame_widgets.ps` grows the phase 1 sketch (`examples/oop/frame_widgets.ps`,
left in place until #1788) into a screen someone would hang on a wall: a 1280 x 800
smart picture frame / magic mirror with a bezel, five widgets and a day and a night
theme. `tests/oop_frame_widgets.rs` sits beside it. Nothing in `lib/` changed. Every
person, place and event in the data is made up (Marrow Bay, Ines, Tern Press ...).

### What it is

- The claim of the showcase: an agent ships the classes once, and the frame repaints
  from a new data dictionary with no code change. The data is two files that hold one
  dictionary each and nothing else, `examples/oop_frame_data/morning.ps` and
  `examples/oop_frame_data/evening.ps`. The example runs each file (the file leaves its
  dictionary on the stack), sends `/refresh` and `/paint` to the frame and `showpage`s:
  two pages from one program. `/OopFrameFeeds [ (my_data.ps) ] def` before running it
  paints any other data file (a test writes dictionaries and does the same through
  `/refresh`).
- Classes: `Component` (theme plus text helpers), `Theme` (colours by role; the frame
  holds a day and a night theme and picks one from sunrise and sunset in the feed),
  `Icon` with `Clear`, `Partly`, `Cloud`, `Rain` and `House`, `Widget` (a card), and the
  widgets `Clock`, `Weather`, `Agenda`, `Home`, `Scene` and `Frame` (a widget of widgets).
  `Agenda` keeps rows that are objects (`HeadRow`, `ItemRow`, `NoteRow`: each answers
  `/height` and `/draw`), the same shape as the invoice's lines (#1786).
- The weather icon for a kind of sky is a class chosen from a table on `Weather`, so a new
  sky is a new `Icon` subclass and an entry in the table (the test adds snow without
  editing the example).

### The three polish notes from #1776's review

| Note | What was done |
|---|---|
| Degree sign reads as a raised "o" | The text face is re-encoded with `ISOLatin1Encoding` (`/latin`), so `(\260)` is the font's own degree glyph. It is drawn by Jost on pscat and Helvetica on Ghostscript (both checked). `tests/oop_frame_widgets.rs` checks the byte and that the encoded font names it `degree`. A plain `findfont` leaves `\260` empty on both interpreters (StandardEncoding has no degree), which is why it needs the re-encoding. |
| The house roof floats | The roof in the first sketch is in `examples/oop/scene_graph.ps` (#1784's lane, being redrawn by another agent), not in the frame sketch. The frame showcase has a house of its own (the home widget, and a cottage in the picture): the roof's base and the wall's top are the same number (`/roofBase`, `/wallTop`), it overhangs the wall and is stroked in its own colour. A test checks a column from the ground to the roof is never blank at 200 pt, and that a roof 0.06 above the wall (a subclass written in the test) does leave a gap, so the check can see one. |
| The evening agenda is mostly empty | The agenda builds its rows from what is still ahead today, then tomorrow while the card has room (`/tomorrow` in the feed), and says "Nothing more today." when today is over or "N more today" when more is left than fits. At 19:45 it shows the 20:30 item and four from tomorrow: 372 of the 404 points. The test pins the rows and a fill of at least 90%. |

### Finding: a method's local names against `def` in an object

Same shape as #1786: a method that needs locals wraps its body in `{ ... } scratch`. In
the agenda's `/refresh` the scratch dictionary also holds small local procedures (`take`,
`fits`, `item`, `headrow`, `note`); one of them first had the name of the method
`/heading`, and shadowed it only inside that body. Locals get names no field or method
has.

### Deviations from the issue and the sketch

| What | Why |
|---|---|
| The widgets are not the sketch's four. | A screen someone would hang up wants a picture, a clock that reads at a glance and a home status. The sketch's analog dial became a large digital time with a day bar (sunrise, sunset, now): a magic mirror reads the time as digits. |
| The data files sit in `examples/oop_frame_data/`. | `scripts/identity_check.sh` sweeps `examples/*.ps`; two files that draw nothing and leave a dictionary on the stack stay out of that glob. |
| No psanim clip. | The design doc says "and a psanim clip if it reads well"; the page reads well as two stills, and a clip needs the psanim runner, which is not this PR's lane. |
| Not in the gallery. | `gallery/manifest.json` is owned by another change this wave. The example is a candidate for a `specimens` entry in the "Objects" group (it reads other files at run time, so `playground` stays false). |
| Ghostscript draws it with Helvetica and no sun glow. | Jost is a pscat catalog face (the example falls back to Helvetica when `setalpha` is missing, i.e. on Ghostscript) and the soft glow uses `setalpha`. Ghostscript 10.07.1 renders both pages cleanly; "Back door" and "Unlocked" nearly touch in Helvetica. No Ghostscript test: the object system's parity is tested in `tests/oop.rs`. |

### Known limits (from the agent review, all nitpicks)

- Text is Latin-1: a data file written in UTF-8 with accented letters shows mojibake; write `\303`-style octal or Latin-1 bytes. Long strings are clipped at the card edge, not shortened.
- The outlook's icons take day or night from the frame's current theme, not from each outlook hour against sunrise and sunset.
- Tomorrow's rows past the card are dropped without a count (today's get "N more today"); the Home card has room for three status rows and clips the rest; the "N more" note reserves 28 points where a `NoteRow` is 44, which is safe at the card's 480 points because rows are 42 + 60 k.
- An outlook shorter than four entries draws what it has, and a sky with no icon draws as a cloud (both added after the review and tested).

### Not done

- A second picture (the scene is one landscape lit by the sun's position and the theme).
- A seconds hand or a refresh clock: the frame draws what it is handed.
