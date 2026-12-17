## timeline: lib/timeline.ps, timers and tweens on a clock the host ticks (issue #1827, 2026-12-16)

Phase 1.3 of the live-surfaces line (`docs/design/news-on-pscat.md`, section
8; epic #1813, dispatch plan of 2026-12-16). One `lib/oop.ps` class,
`Timeline`: a clock of whole ticks that only the host moves, one-shot and
repeating timers, tweens of a field with psanim's easing, sequences and
groups, cancelling by id, owner or group, a fixed same-tick order, bounded
catch-up, contained callback errors, and a pure form for stateless hosts.
Pure Level 2 PostScript on `lib/oop.ps` alone; no engine change. The design
and every rule's reason are in `docs/design/timeline.md`, the user's page is
`docs/guides/timeline.md`. This fragment keeps what was decided on the way
and what was measured.

### Decisions

- **Three public names.** `Timeline`, `tl-ease` ( x /name -- y ),
  `tl-easings` ( -- array ). Helpers are global `tl--` procedures, not
  methods, so `/describe` shows the interface. A test pins the names a load
  adds to `userdict`.
- **Message names avoid psanim's words.** psanim has `after`, `step`, `now`,
  `frame`, `tween`, `sequence`, `then`, `wait`, `ease`, `clock`. So:
  `/later`, `/every`, `/advance`, `/ticks`, `/play`. `/ease`, `/group` and
  `/delay` are keys of a step's dictionary only.
- **Plays are flattened to absolute ticks at `/play`.** This gives
  `/endtick`, whole-play refusal, and `/pose` for free; a step's length
  cannot depend on what happens while it plays.
- **The queue is replaced, never edited.** A tick works from a snapshot, so
  an entry added in a tick first runs on the next, and a cancel is a mark
  checked before each entry.
- **Callback scope.** The first draft ran callbacks inside the timeline's
  method, where the timeline's fields hid the program's names. Now an owned
  callback is a block send to its owner; an unowned one is a block send to a
  blank object with the caller's top dictionary begun again.
- **User values are data until called.** The planner first fetched step
  values by bare name and so executed a user's procedure while planning. All
  such fetches are `get` or `load`.
- **Errors held by default, `/strict true` to pass them on.** The specimen
  had a `roll` inside `<< >>` that failed on every tick and was held, so a
  progress bar simply never moved. The specimen and the guide's advice now
  use `/strict true` while writing.
- **Catch-up passes over the excess first** and runs the newest `/catchup`
  ticks one by one; a repeating timer fires once for a gap and loses its
  phase.
- **`/attach` is by message.** `surface /attach clock send` sends
  `/time key proc /on` to the surface; `lib/canvas.ps` is not loaded or
  named by the library, and was not edited.

- **Found in review (Codex, round 1).** A `/via` that cancelled its own play
  on the tween's last tick still got its `/done`; and a `/via` run by `/pose`
  could advance or pose the same timeline, because only a tick closed the
  clock. Both fixed, each with a check that fails on the library before the
  fix. Round 2: a field removed with `undef` before its delayed tween started
  raised outside the containment on every tick (now a held failure that ends
  the tween), and a `/via` that cancelled during `/pose` did not stop the
  tweens posed after it (now it does).

### Measured (pscat, `--max-steps` bisection)

| What | Steps |
|---|---|
| load `lib/oop.ps` | 192,531 |
| load `lib/timeline.ps` after it | 505,289 |
| load it again | 508 |
| `/new Timeline` | 882 |
| `/advance`, nothing waiting | 350 |
| `/advance`, 1 / 10 / 50 / 200 / 1,000 cubic-out tweens in flight | 505 / 1,895 / 8,073 / 31,240 / 154,800 |
| `/advance`, 200 linear tweens | 25,840 |
| `/advance`, 200 tweens of a three-number array | 44,800 |
| `/advance`, 200 tweens not yet due | 360 |
| `/advance`, 10 / 200 timers every tick | 6,477 / 123,300 |
| `/later` and its one run | about 1,430 |
| `/play` of one tween | about 1,490 |
| `/pose`, 200 tweens | 49,338 |
| `/advanceby` 240, nothing waiting | 6,325 |

About 155 steps a tween a tick and 615 a callback. `tests/timeline.rs` holds
ceilings above these (idle 450; 200 tweens 40,000; 200 timers 155,000; pose
62,000) with a negative control, and holds an advance of a million ticks to
the cost of `/catchup`. Ghostscript was not timed.

### Checks

- `tests/data/timeline_checks.ps`: 136 checks in 11 sections (the clock,
  irregular steps, timers and order, tweens, sequences and groups,
  cancelling including from a callback, catch-up, errors and strict, scope,
  pose, easing values). The same text on pscat, pscat with packed
  procedures, Ghostscript 10.07, and Ghostscript with `true setpacking`.
- Easing: a Rust port of psanim's `ease.rs` in the test, 35 curves at 241
  points from -0.25 to 1.25, to 1e-9.
- The specimen at a tick: the same fields and the same pixels on a second
  run, and from a different way of getting there (`/advanceby` against
  single ticks).
- Two `%%SelfTest` blocks in the library for refusals.

### psanim (hand runs, psanim 0.2.0 at a9e8c746, pscat 0.8.0 engine)

pscat's CI does not build psanim, so these were run by hand from the
repository root with `--read-root .`:

- `psanim check examples/timeline_board.ps`: "960x600 units, 8s at 30 fps =
  240 frames, stateful", "ok: no problems found".
- `psanim sheet`: twelve frames, looked at: both departures, the delay
  notice and the flips are there.
- `psanim render -o board.mp4`: 240 frames in 2.1 s on one thread. The
  committed `gallery/specimens/timeline_board.gif` is
  `psanim render --read-root . examples/timeline_board.ps --width 640 --fps 20 --gif-colors 64`.
- `psanim bench`: load 61.8 ms, frame median 7.12 ms at 960 by 600.
- Easing probe: a scene that compares `tl-ease` with psanim's `ease` for the
  35 names at 101 points; worst difference 6.7e-16 (`back-in`).
- Pure probe: a scene with no `step` that starts with
  `globaltime 30 mul /pose`; `psanim check` passes and the frame at 1.0 s is
  byte-identical before and after rendering another frame.

Gaps: psanim needs `--read-root` until its pin moves to a pscat that carries
`lib/oop.ps` and `lib/timeline.ps`. In a pure scene, calls and `/done` do
not run (by design: `/pose` is a function of the tick). Nothing else.

### The committed renders

From the repository root, with a build of this tree:

```sh
pscat --page 960x600 --dpi 144 --png gallery/specimens/timeline_board.png examples/timeline_board.ps
(echo "/BoardStrip [ 0 76 84 100 126 164 ] def"; cat examples/timeline_board.ps) > strip.ps
pscat --page 1000x480 --dpi 144 --png gallery/specimens/timeline_board_strip.png strip.ps
psanim render --read-root . examples/timeline_board.ps --width 640 --fps 20 --gif-colors 64 \
  -o gallery/specimens/timeline_board.gif
```

The GIF (0.8 MB) is the first one in the repository; the films of #1817 are
MP4 under `site/video/`, which a Markdown page on GitHub does not play
inline.

### Left out

Looping and there-and-back tweens, `/finish`, dropping an older tween of the
same field, easing by a procedure, pause and time scale, `/by` tweens. The
table with the reason for each and what does the job today is in
`docs/design/timeline.md`, section 10. A callback that pops operands below
its own, or restores a `save`, cannot be put right by the containment.

### For the showcases (#1828)

`examples/timeline_board.ps` is a specimen, not a gallery piece: it is not in
`gallery/manifest.json`. Things a showcase could add: events from
`lib/events.ps` starting the animations (a press that reorders rows), a film
with sound cues on the flips, and a second specimen that uses the pure form.
