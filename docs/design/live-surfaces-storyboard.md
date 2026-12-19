# Live surfaces: the story and the storyboard (#1828)

This is the plan for the showcase film, written and reviewed before anything was
rendered. The earlier explainer films (#1817) were found "not very compelling or
insightful": a slideshow of boxes and arrows held up by captions, a toy dashboard as
the only example, no problem statement and no real use, and jargon. This one starts
from a person, a use and a problem, and every shot is the real program running.

Draft 1 was reviewed by Codex (a reviewer from another model family) and sent back
with RETHINK. What that review changed is listed at the end.

## The story

Someone asks an AI: "Make us a morning frame. Tell us when to leave for the school
bus." The AI can answer with a picture. The picture is lovely, and it says "Leave in 2
min" for ever: it does not count down, it does not know that it has begun to rain or
that the bus is late, and a tap on it does nothing. Or the AI can answer with a small
program, sent once. Then the frame counts down by itself, rains in its own picture
when a one-line weather update arrives, changes its advice when the bus is late, and
answers a tap. The AI designed it once, around this household. The frame takes it from
there.

**The comparison is between two things an AI can hand over**, a picture or a program.
It is not a claim that screens need an AI to refresh them: an app someone has built
keeps time perfectly well. The point is that nobody had to build this app. It was
asked for in a sentence.

**Who it is for.** Someone building a picture frame, a hall mirror, a dashboard or a
device like Muse, who has seen an AI draw a good screen and wants what it draws to
keep working after the conversation ends. They need not know PostScript, and the film
never says "NeWS".

**What the viewer should be able to say afterwards.** "An AI can draw you a picture of
a clock, or build you a clock that works. This lets it build the one that works, for
your own frame, in one go."

## Rules the film keeps

1. **No diagram stands alone.** Every shot shows the frame, the board or the radio
   running. The one look inside (shot 9) is the running screen itself, pulled apart.
2. **The problem is in the picture.** The stale picture hangs on the same wall as the
   true clock and the rain in the window, and each thing on it that has become false is
   marked where it is.
3. **One morning, played twice, exactly.** The same list of happenings at the same
   times, against the picture and against the program. In the second half the picture
   stays on the wall beside the program, so the two can be compared at a glance.
4. **No meter and no invented numbers.** One kind of number appears: the length in bytes of
   an update, counted by the film from the text it sends, which is on screen.
   No time or price is given for anything.
5. **It says it is a demonstration.** From the moment the program runs, a small label
   on the wall reads "Demo: a recorded morning". Updates are not said to come from a
   service; the film shows the update and says it is all the frame needs.
6. **Plain words.** AI, picture, program, update, tap. No "agent", "model call",
   "canvas", "event", "interest" or "tween" in a caption.
7. **Captions are short** and one at a time, each on screen at least a quarter of a
   second a word. Where the picture says it, there is no caption.

## The frame

`examples/live_frame.ps`, 960 by 600, is a picture first: a hillside in the morning
with a road, a bus stop and a small house, under a sky that follows the time. It is
desirable as a picture, and all of it is alive:

- **The scene.** The sun climbs with the clock. When it rains, clouds close over the
  sun, the light cools and rain falls in the picture. The bus in the picture is bus 7:
  it comes down the road when the real one is due and waits at the far bend when it is
  held up.
- **The advice**, one quiet card: "Leave in 2 min", then "Leave in 1 min", then "Leave
  now", worked out from the bus's time, the four-minute walk and the frame's own
  clock. Under it, small: "Bus 7 at 07:46. 4 min walk." A tap opens it to show the
  sums and the bus after.
- **The clock**, small and round, with a half-round window where a wheel carries the
  sun and the moon round once a day.
- **A reminder** that appears only when it is needed: "Take the umbrella", when it is
  raining and someone still has to leave.

Every part is a canvas in a tree (`lib/canvas.ps`): round, half-round, tilted, nested,
clipped. The parts listen for updates and taps (`lib/events.ps`) and move on one
timeline (`lib/timeline.ps`). Nothing redraws it from outside.

## The morning

The one list, in the world's time. The film runs it much faster than life, as a time-lapse:
the wall clock's hands sweep.

| When | What happens | What the frame is sent |
|---|---|---|
| 07:40 | The frame is asked for and arrives. Sunny, 14°. Bus 7 at 07:46. | the picture, or the program |
| 07:40 to 07:42 | Time passes. | nothing |
| 07:41:15 | It starts to rain. | `<< /Name /Weather /Sky /Rain /Temp 11 >>` |
| 07:42 | Time to leave: 07:46 less the four-minute walk. | nothing |
| 07:42:15 | Bus 7 is held up until 07:50. | `<< /Name /Bus /Line (7) /At (07:50) >>` |
| 07:42:50 | One tap on the advice. | a press and a release at the finger's place |
| 07:46 | The new time to leave. | nothing |
| 07:50 | Bus 7 comes down the road. | nothing |

## Shots

1280 by 720, 30 frames a second, about 78 seconds, no sound. Times are targets.

### Act 1. The AI makes a picture (0 to 17 s)

| # | Time | On screen | Caption |
|---|---|---|---|
| 1 | 0 to 6 | A kitchen wall, warm and flat: a window with the sun in it, a wall clock at 07:40, a schoolbag and an umbrella on hooks by the door, and an empty frame. The request types itself across the top: "Make us a morning frame. Tell us when to leave for the school bus." The frame lights with the morning scene and its card: "Leave in 2 min". A small tag under the frame: "a picture, made by the AI". | the request itself |
| 2 | 6 to 13 | Time passes: the wall clock's hands sweep to 07:43. Clouds cross the window and it rains on the glass. The frame does not change: its sun still shines, its clock still says 07:40, its card still says "Leave in 2 min" (by now the bus is late, and the right advice is to wait). As each of these becomes false it gets a coral underline, in place: the clock at 07:41, the sun when the rain starts, the advice at 07:42. | "Three minutes later, it is wrong three times." |
| 3 | 13 to 17 | 07:43: a finger taps the card. A ring shows the tap. Nothing happens. | "And a tap does nothing. It is a picture." |

### Act 2. The AI makes a program (17 to 47 s)

| # | Time | On screen | Caption |
|---|---|---|---|
| 4 | 17 to 23 | The wall clock sweeps back to 07:40 and the rain lifts: the morning starts again. The picture slides to the right and shrinks, still hanging, still saying 07:40. A second frame hangs in the middle, dark. It puts itself together, part by part, in the order the program builds it: sky, hills, road, sun, the clock's disc and its window, the card. Tag under it: "a program, made by the AI. Sent once." On the wall: "Demo: a recorded morning". | "What if the AI made a frame that works?" |
| 5 | 23 to 30 | Time-lapse again, the same minutes. The frame's clock keeps step with the wall clock; its sun climbs; its card counts: "Leave in 2 min", "Leave in 1 min". Beside it the picture sits still. | "It keeps time by itself." |
| 6 | 30 to 37 | 07:41: rain on the window. Under the frame a line writes itself, the update in plain words first and then as sent: "Rain, 11°" and, smaller, `<< /Name /Weather /Sky /Rain /Temp 11 >>` with "40 bytes" (the film counts them). In the frame's picture the clouds close, the light cools and it rains. The reminder slides in: "Take the umbrella". | "One short update: it is raining." then "The picture rains. And it thinks of the umbrella." |
| 7 | 37 to 42 | 07:42. Nothing is sent. The card turns over by itself: "Leave now". The picture beside it still says "Leave in 2 min". The umbrella is lifted from its hook. | "No update this time. It counted down by itself." |
| 8 | 42 to 47 | 07:42:30. The second update, shown the same way: "Bus 7 is late: 07:50". In the picture the little bus waits at the far bend, an amber lamp blinking over it. The card turns over: "Leave in 4 min", under a new heading, "Bus 7 is late". The umbrella goes back on its hook. | "The bus is late. So the advice changes." |

### Act 3. A tap, and a look inside (47 to 54 s)

| # | Time | On screen | Caption |
|---|---|---|---|
| 9 | 47 to 54 | 07:43: the same tap as in shot 3, on the card. This time, as the finger comes down, the screen tips back and comes apart into its own parts, still running: sky, hills, clouds and rain, the bus, the clock with its half-round window, the card, the reminder. The finger lands on the card's layer, and that one part answers: it opens to show the sums (bus 07:50, walk 4 min, leave 07:46) and the bus after, while the rain keeps falling in its layer and the second hand keeps going in its own. Then the screen closes up, the card still open. | "Inside, it is made of small working parts." |

### Act 4. Not only this frame (54 to 64 s)

| # | Time | On screen | Caption |
|---|---|---|---|
| 10 | 54 to 59 | Cut to the bus stop, the same minute: the departures board, full frame, its clock at 07:42. The same update lands here. Bus 7's row turns amber, its minutes flip from 3 to 7, and a notice slides in: "Line 7. Held at Lime Street, about 4 minutes late". | "The same update, at the bus stop. The same parts run the board." |
| 11 | 59 to 64 | Cut to a shelf: the table radio. A pointer switches it on, presses a key, turns the knob; the needle follows. | "And a radio you can turn." |

### Act 5. The morning, resolved (64 to 77 s)

| # | Time | On screen | Caption |
|---|---|---|---|
| 12 | 64 to 70 | The kitchen at 07:46. The card: "Leave now". The schoolbag and the umbrella go from their hooks. The picture on the right still shows sun and "Leave in 2 min". | "The AI designed it once. The frame takes it from there." |
| 13 | 70 to 77 | The frame settles: the card folds away, time runs on to 07:50, and in the frame's picture the little bus comes down the road in the rain and stops: "Bus 7 is at the stop". Small type under it: "This film plays a recorded morning. Live connections to a running frame are planned." and "Made with pscat and psanim" with the page's address. | none |

## The loops

Three clips for an announcement, each a showcase alone, full frame, with no captions,
no tick counter and no log line, each ending on a settled picture:

- the morning frame, the whole morning (16 s);
- the departures board, two departures and a delay (8 s);
- the radio: switched on, tuned by key and by knob, turned up (7 s).

## What the film does not claim

- That a screen needs an AI to refresh it. The comparison is picture against program,
  both from the AI.
- Any time, price or count of anything except the length of an update.
- That updates come from a live service today. The morning is a list inside the
  program, which pscat and psanim play; the wall says "recorded" throughout, and the
  last card says live connections are planned (#1813, phase 2).
- That only one part is repainted. The whole screen is painted every tick; what the
  film shows is that only the parts that care about an update change.
- That the look inside is how pixels are stored. It is the tree of parts, drawn spread
  out; each part is painted by its own code in its own shape.
- That the clock reads a real clock. The frame counts ticks that its host gives it.

## How it is built

One PostScript file, `examples/live_film/film.ps`, a psanim stateful movie that also
paints frame `k` on plain pscat. It loads `examples/live_frame.ps`,
`examples/timeline_board.ps` and `examples/events_radio.ps` and runs their real
surfaces; it does not redraw them. The "picture" is the same program built once and
never ticked, so the two frames differ in one thing only: whether the screen can run.
The film's morning is one list of updates kept as text (the frame's own clip has
its own list, with the same two lines of news), so the text on screen and the bytes
counted are the update that is sent. A probe before the review put three real
surfaces, scaled and clipped into bezels and faded as a group, through psanim 0.2.0
and pscat: 0 pixels differed.

## What the review changed

Codex's review of draft 1 (on the issue) said RETHINK. The main findings and what was
done:

| Finding | Change |
|---|---|
| "A new picture for every change" is a strawman: an ordinary app keeps its own clock. The interesting claim is that an AI can make a bespoke working display without anyone building an app. | The film is now picture against program, both from the AI. The repeated "asking the model" shot is gone. |
| Nobody in the story has a reason to care. | A request, a school bus, a four-minute walk, a bag and an umbrella on hooks. The frame's advice is the stake. |
| The two mornings differed. | One list (above), replayed exactly; the picture stays on the wall beside the program. |
| The meter showed invented precision (sizes of pictures never made, a count of model calls never made, 41 bytes for a 40-byte line in draft 1). | No meter. One number, counted by the film from the text on screen. |
| The film implied a working service. | "Demo: a recorded morning" on the wall from shot 4; "all it needs", not "the service sends". |
| The frame read as a catalogue of widgets. | One picture that is alive, one card of advice, a small clock, a reminder that appears when needed. Switches, music and doorbell are gone. |
| Sixteen seconds of architecture (exploded layers, three lamps for the tick). | The tick shot is cut. The look inside is five seconds. The tick order is on the HTML page, where a reader wants it. |
| The ending left the story. | The board is now the board at the bus stop; the film returns to the kitchen and resolves the morning. |
| Jargon: agent, model calls, canvases, host, script of messages. | Replaced, per rule 6. |
| Accuracy: only one card "repaints"; "the clock runs itself"; a tap must land on the exposed part. | See "What the film does not claim". |

Not taken: a Muse-like face or a hall mirror as a new showcase. The issue's four
showcases are the frame, the radio, the board and nested parts; a conversational face
is its own project (psavatar). The page says where those fit.

A second, shorter pass by Codex on draft 2 said REVISE (small), and these went in: the
"x10" label is gone (the three minutes of shot 2 were never ten times life; it is a
time-lapse and looks like one); the tap is the same single tap both times; shot 7's
caption no longer says "nobody told it"; the card opens during the look inside, so one
part is seen answering while the others carry on; and the board at the bus stop takes
the same bus 7 update, so the cutaway moves the story on. Its note that "nobody had to
build this app" is unproven stands: the film does not show an AI writing the program,
and the page says the file was written by one (Claude, in this repository) and how.

## As rendered

The table of shots above gives targets. The film as rendered is 78 seconds (2,340
frames); `LmDay`, `LmSent` and `LmSaid` at the top of `examples/live_film/film.ps` are
the exact times, updates and captions. Differences from draft 3, each small: the card
reads "Leave in 4 min" when the bus update lands, since it lands at 07:42 and the bus
is held until 07:50; no hand is drawn, the umbrella and the bag move by themselves; the pointer on the
radio is the radio's own; and a few captions were reworded or held longer, so that
each is on screen for a second plus a third of a second a word (a test holds that).
