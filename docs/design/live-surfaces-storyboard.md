# Live surfaces: the story and the storyboard (#1828)

This is the plan for the showcase film, written and reviewed before anything was
rendered. The earlier explainer films (#1817) were found "not very compelling or
insightful": a slideshow of boxes and arrows held up by captions, a toy dashboard as
the only example, no problem statement and no real use, and jargon. This one starts
from a use and a problem, and every shot is the real program running.

## The story in four sentences

A family has a screen on the kitchen wall. An AI agent can draw a lovely morning
picture for it, and the picture is wrong within three minutes: the clock has stopped,
the bus has gone, it has started to rain, and a tap on it does nothing. Keeping a
picture right means asking the model for a whole new one at every change. If the agent
sends the screen as a small program instead, once, the screen keeps itself right from
messages a few dozen bytes long and from touches, with no model in the loop.

**Who it is for.** Someone building a picture frame, a magic mirror, a dashboard or a
device like Muse, who has seen an agent draw a good screen and wants that screen to
stay true all day. They need not know PostScript, and the film never says "NeWS".

**What the viewer should be able to say afterwards.** "A picture goes stale and costs a
model call to refresh. A program sent once keeps up by itself from tiny messages and
taps. That is why you would want it on a frame."

## Rules the film keeps

1. **No diagram stands alone.** Every shot shows the frame, the board or the radio
   running. Where something is explained (what is inside, what one tick does), it is
   shown on the running screen itself, not on a drawing of it.
2. **The problem is in the picture.** The stale frame is on screen next to the clock on
   the wall and the rain in the window, and each thing that has become false is marked
   where it is. The caption is not what carries it.
3. **Numbers are measured, and drawn from the measurement.** The size of the program is
   the size of `examples/live_frame.ps`. The size of a message is the length of the
   text the film sends, which is on screen. The size of "a picture" is the size of the
   frame's own PNG. The film adds them up as it runs. No time is claimed for a model
   call: the film shows a wait without a number.
4. **Plain words.** Screen, program, message, tap, tick. "Canvas" appears once, with
   the thing it names on screen. No "interest", "broadcast", "hit test" or "tween".
5. **Captions are short**, twelve words or fewer where possible, one at a time, and on
   screen for at least a quarter of a second a word.
6. **What is not built yet is said to be not built.** Today the morning's messages come
   from a script inside the program (pscat and psanim play it). A host that feeds a
   running screen from outside is the next phase (#1813, phase 2). The end card says so.

## The cast

- **The kitchen wall**, drawn flat and warm: on the left a window (the weather outside)
  and a small wall clock (the true time); in the middle the frame in a wooden bezel.
  The wall is the world. The frame is the product.
- **The frame's screen**, `examples/live_frame.ps`, 960 by 600: a round clock with a
  half-round window where a wheel carries the sun and the moon; a weather card; a bus
  card with three departures; a music card with a turning record; three switches; a
  doorbell notice that is hidden until it is wanted. All of it is a tree of canvases
  (`lib/canvas.ps`) that listen for messages (`lib/events.ps`) and move on a timeline
  (`lib/timeline.ps`).
- **The morning**, a list of six things that happen between 07:40 and 07:46:

  | When | What happens in the world | The message, as sent |
  |---|---|---|
  | all along | time passes | none: the screen counts its own ticks |
  | 07:41 | a minute goes by: the bus is nearer | `<< /Name /Bus /Line (7) /Due 2 >>` |
  | 07:42 | it starts to rain | `<< /Name /Weather /Temp 11 /Sky /Rain >>` |
  | 07:43 | bus 7 is held up | `<< /Name /Bus /Line (7) /Due 6 /Late true >>` |
  | 07:44 | the doorbell | `<< /Name /Bell /Door (Front door) >>` |
  | 07:44 | a finger on the Lamp switch | `<< /Name /Down /X 176 /Y 70 >>` and its `/Up` |
  | 07:45 | the next song | `<< /Name /Track /Title (So What) /By (Miles Davis) >>` |

  The same list is played twice: once against a picture, once against a program.
- **A meter** on the bezel's lower edge, in two parts: `model calls` and `sent`. It is
  the only running number in the film.

## Shots

1280 by 720, 30 frames a second, about 90 seconds, no sound. Times are targets.

### Act 1. A picture goes stale (0 to 24 s)

| # | Time | On screen | Caption |
|---|---|---|---|
| 1 | 0 to 5 | The kitchen wall at 07:40, sun in the window. The frame lights up with the morning screen. A stamp on the bezel: "picture, drawn 07:40". Meter: `model calls 1`, `sent 290 KB` (the PNG). | "07:40. An AI agent draws the kitchen screen. It looks right." |
| 2 | 5 to 14 | The wall clock runs on to 07:43 (quickly, the hands sweep). Clouds cross the window and it rains. A bus goes by outside the window and is gone. The frame does not change. As each thing on it becomes false it gets a coral underline, where it is: its clock (still 07:40), "Bus 7 in 3 min", "Sunny 14°". | "Three minutes later it is wrong three times." then "A picture cannot notice." |
| 3 | 14 to 18 | A finger taps the Lamp switch on the frame, twice. A ring shows the tap. Nothing happens. | "And a tap does nothing." |
| 4 | 18 to 24 | The fix that exists: the frame dims with a "asking the model" mark, waits, and comes back as a whole new picture, right for a moment. It happens again for the next change, and again, while the clock on the wall keeps getting ahead of it. The meter climbs with each: `model calls 2, 3, 4`, `sent 580 KB, 870 KB, 1.2 MB`. | "Keeping it right means a new picture for every change." |

### Act 2. Send it as a program (24 to 36 s)

| # | Time | On screen | Caption |
|---|---|---|---|
| 5 | 24 to 27 | The wall clock's hands run back to 07:40; the rain lifts. The frame goes dark. The meter resets. | "Same morning, again." |
| 6 | 27 to 36 | Lines of the real program (`examples/live_frame.ps`, its own text) run up the dark screen, and as they pass the screen puts itself together in the order the program builds it: the clock's disc, its window and wheel, the hands, each card, the switches. Stamp: "program, sent 07:40". Meter: `model calls 1`, `sent 21 KB` (the file's size). Then the agent's mark on the meter goes grey: "model: not needed". | "This time the agent sends the screen as a program. Once." |

### Act 3. It keeps up (36 to 64 s)

The six things happen again, on the same wall.

| # | Time | On screen | Caption |
|---|---|---|---|
| 7 | 36 to 42 | The wall clock and the frame's clock run together, second hand for second hand. In the frame's little window the wheel creeps round. | "The clock runs itself." |
| 8 | 42 to 49 | Rain in the window. One line of text travels along the bezel's edge into the screen, legible, and stays under the screen while it acts: `<< /Name /Weather /Temp 11 /Sky /Rain >>`, with its size, `41 bytes`. The weather card, alone, turns over to rain and 11°. A thin outline marks the one card that took the message; nothing else on the screen moves except the second hand. | "It starts to rain. The weather service sends 41 bytes." then "One card changes." |
| 9 | 49 to 55 | The bus message arrives the same way. On the bus card the 7's number flips from 2 to 6, its light turns amber, and the rows change places, sliding. | "Bus 7 is late. One row flips." |
| 10 | 55 to 61 | The doorbell: the notice drops in from the top, stays, and leaves. The finger taps Lamp: the screen warms at once and the switch lights. The finger taps the weather card, which is tilted and half under another: that card comes to the front. | "A tap is one more small message." then "The screen works out what is under the finger." |
| 11 | 61 to 64 | The song changes; the record keeps turning. The meter, which has been counting all along, stops: `model calls 1`, `sent 21 KB + 318 bytes`. | "Six changes. No new model call." |

### Act 4. Why it can (64 to 80 s)

| # | Time | On screen | Caption |
|---|---|---|---|
| 12 | 64 to 72 | The wall falls back and the screen tips away from us and comes apart into its own layers, still running: the backdrop, the clock's disc with its half-round window, each tilted card, the switches, the hidden notice. Each layer keeps its real shape and goes on moving (the second hand, the record). The finger comes down through the stack and stops at the first layer it meets: the card. | "Inside, the screen is small canvases, stacked. Each knows its own shape," then "what it listens for, and how it moves." |
| 13 | 72 to 80 | The layers close up. Slow motion, one thirtieth of a second stretched to five seconds, on the bus row as its number flips. Three small lamps on the bezel light in turn, each with one word: `messages`, `time`, `paint`. On `messages` the bus line lands; on `time` the number turns one step; on `paint` the screen shows it. Then full speed: the lamps flicker thirty times a second. | "Thirty times a second: take the messages, move time on, paint." |

### Act 5. Not only this frame (80 to 92 s)

| # | Time | On screen | Caption |
|---|---|---|---|
| 14 | 80 to 87 | The bezel stays; the screen in it changes to the station's departures board, running (a row leaves, the rest move up), then to the table radio as the finger turns its knob and the needle follows, then back to the kitchen frame. | "The same parts run a station board, and a radio." |
| 15 | 87 to 92 | End card over the dimmed wall: "Send the screen once, as a program. Then send only what changed." Under it, smaller: "Today: runs in pscat and psanim, from a script of messages. Next: a host that feeds it live." and the page's address. | none |

## The loops

Three clips for an announcement, each the showcase alone, full frame, no captions and
no tick counter, ending where it starts:

- the kitchen frame, one morning (12 s);
- the departures board, two departures and a delay (10 s);
- the radio, switched on, tuned by key and by knob, turned up (8 s).

## What the film does not claim

- It gives no time for a model call and no price.
- It does not show a network. Messages are drawn arriving at the screen; where they
  come from is named in words (the weather service, the bus feed, the doorbell).
- It does not say the live wire exists. The end card says it is next.
- The "picture" frame in Act 1 is the same program held still, so the two halves differ
  in one thing only: whether the screen can run.

## How it is built

One PostScript file, `examples/live_film/film.ps`, a psanim stateful movie that also
paints frame `k` on plain pscat. It loads `examples/live_frame.ps`,
`examples/timeline_board.ps` and `examples/events_radio.ps` and runs their real
surfaces inside the bezel; it does not redraw them. The morning is one list of
messages, kept as text, so the text on screen and the bytes counted are the message
that is sent. A probe before this storyboard was reviewed put three real surfaces,
scaled and clipped into bezels and faded as a group, through psanim 0.2.0 and pscat:
0 pixels differed.
