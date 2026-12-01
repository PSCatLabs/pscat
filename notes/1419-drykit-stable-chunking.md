## drykit: a growing part keeps the whole stroke's chunks (issue #1419, part 3, 2026-12-01)

Scope: the film shimmer only. A growing `/From 0 /To t` must not change drawn pixels behind the
pen, including the frame where drykit's chunks change. The "1500 tiny pieces are greyer" half
of #1419 is out of scope: see `notes/1419-drykit-pieces-own-their-pixels.md`.

**What drykit chunks.** `dkZgroup` draws the runs of one pass that share a touch, a streak and a
colour through one catch. It keeps adding runs until their estimated cells pass `0.6 dkbudget`,
then draws and starts a new catch. A run too big for one catch is split into pieces that share an
end stop. Each catch thins its runs by their own stops (`dkZthin`), and each knuckle lies along
the nearest segment in its catch.

**Measured on main before the fix** (behind the pen's last 12 points, 144 dpi unless said):
- **A long single run never shifts as it grows.** The greedy piece boundaries only depend on
  the stops before them. When a part first needs a second piece, the boundary is at the pen.
- **Runs regroup.** A part's runs were counted as they were cut, so the point where the sum passed
  the budget moved as the stroke grew. In one frame a run went into a catch of its own, and the
  knuckles it had shared with a crossing run turned behind the pen.
  - An X of two subpaths at `/dkbudget 13000`: 7 pixels moved by up to 9 levels, and in a later
    frame 54 by up to 10.
  - `/Lanes 4 /Dropout 0.3` at low budgets: 1 to 5 levels on a few pixels.
  - A chalk dot that a piece leaves out, appearing mid-growth beside two crossing strokes: 17 pixels
    by 1 level (drychalk draws a dot whole or not at all, so its record was missing until then).
- **The last part did not match `/To 1`.** When the whole stroke chunks, it thins each piece by
  that piece's own stops, but a part was thinned by its whole run's.
  - In the frame that reached `/To 1`, a 180 pt curve at `/dkbudget 1500` moved 1265 pixels by up
    to 42 levels.
  - A `/Tilt` chalk line at `/dkbudget 3000` moved 1399 pixels by up to 10 (676 at the test's
    board and width).
  - A 9,000 pt spiral at the shipped budget and 72 dpi moved 240 pixels by up to 9 (the remaining
    cause is the renderer's, below).
- **Chalk Lecture: nothing to fix.** It is psanim's film of growing chalk (265 strokes, 649 growth
  frames at its own pace and size, rendered with its setup). Every frame matched the one before
  behind the pen on main: no stroke there reaches a second chunk at the shipped budget, which takes
  a stroke of several thousand points. The only pixels that moved were at the tip, on the
  frame that keeps the finished stroke.
- **The other films named.** In psanim's current sources Birthday and Evening Harbour use no dry
  media, and Chalk Proof reveals whole strokes through a clip. None of the four films draws
  anything this fixes.

**Fix** (`lib/drykit.ps`, and `lib/drychalk.ps` for its records):
- **Each part keeps its whole run.** `dkFrun` gives a part's run its whole run's stops, and the
  places of its first and last stops in them (an index, plus .5 for a stop cut inside a segment).
  A run the part leaves out stays in the record with no stops.
- **`dkZgroup` counts the whole runs.** It estimates and splits the whole run exactly as it would
  for the whole stroke (`dkZpieces`, the default path's own code). It counts every piece, the left-
  out ones too. It draws only the part's slice of each piece (`dkZGslice`), tagged with its
  piece.
- **A slice is drawn as its whole piece.** `dkZthin` takes the step and the lattice from the whole
  piece, through the stops the whole stroke's catch builds (`dkZcv`). `dkZink` takes the piece's
  ink branch.
- **The sum restarts even when nothing is pending.** That is equivalent for the default path, so
  a part's chunks are the whole stroke's chunks.
- **Overlap runs (#1444) are not counted.** They only exist with `/From` above 0, and are drawn in
  the catch they fall in.
- **drychalk keeps the strokes a piece leaves out.** These are a dot outside the range and a
  `/Tilt` lane the cut does not reach. drychalk draws them as `/From 0 /To 0` strokes (`dcnone`),
  which draw nothing but count in the batch's chunks.

**Result** (same cases):
- Every growth frame and the `/To 1` frame match behind the pen, on all the cases above, including
  lanes and `/Tilt` chalk.
- **Renders that do not change:**
  - The default path (no `/From` or `/To`) is byte-identical:
    - `scripts/identity_check.sh --loader lib/drykit.ps --loader lib/drychalk.ps`: 13 of 13 pages,
      and a part-mode control differs.
    - 24 whole strokes at `dkbudget` 800, 1500, 3000 and 13000, which do chunk and split: the X,
      a 4-lane curve, a curve whose width steps, `/Tilt` chalk, chalk X, and a batch of two strokes.
    - The 9,000 pt spiral at the shipped budget.
  - 112 of 117 part renders are byte-identical to main: unchunked growth and pieces, on the curve,
    a line and a zigzag, for dkstroke, chalk, crayon and charcoal.
- **The 5 parts that differ** are `/Tilt` pieces: 30 pieces of a dkstroke, and chalk `/From 0.2
  /To 0.9`. They differ by 1 level on 1 to 20 pixels and are no further from the whole stroke than
  before. The cause is the order of catches:
  - The runs a piece leaves out now stay in the record with no stops, so a pass makes its
    same-touch groups in the whole stroke's order. The catches draw in that order and overlap by a
    level.
  - `dkZgroup`'s first keys per call, main against branch, differ from the first call.
- **30 cut pieces at `/dkbudget 1500`** run without error, with slices crossing piece boundaries.
  The table gives ink weight against the whole stroke, and pixels over 32 levels, main then branch:

  | case | main | branch |
  |---|---|---|
  | curve with a width step | 1.021, 94 | 0.991, 51 |
  | `/Tilt` dkstroke | 0.997, 10 | 0.997, 10 |
  | `/Tilt` chalk | 0.914, 516 | 0.971, 62 |
  | chalk curve | 1.014, 1 | 0.997, 0 |

- Ghostscript renders a file of chunked parts (the X at budget 13000, `/Tilt` chalk at 3000, a
  4-lane cut piece, and a chalk dot left out) without error.

**Limits left:**
- **tiny-skia's clip off the canvas** (`src/gfx.rs`, outside this lane). Below `POLLED_CLIP_WORK`,
  pscat makes a clip's mask with tiny-skia's `fill_path`. Once any part of the clip path lies off
  the canvas, that fill anti-aliases the whole path a shade differently.
  - A growing catch whose knuckles first reach past the page edge shifts every edge pixel of that
    chunk once.
  - Found on the 9,000 pt spiral at 72 dpi. The last chunk's clip paths at `/To 0.995` and
    `0.99999` were identical apart from the cells at the pen, yet 210 pixels moved by up to 9 all
    along the arm. The new cells reached 0.47 pt past the page.
  - A one-pixel sliver added below the page to the earlier path reproduces the whole difference
    (2279 pixels as a clip). The same sliver inside the page changes nothing.
  - With the clip forced onto pscat's own rasteriser (padding past the work threshold), the two
    paths agree.
  - A film stroke's catch stays well inside the board.
- **`dkZsplit` on a slice.** When a catch overflows its cells, `dkZdraw` splits the chunk in two
  (`dkZsplit`), and a slice is split at its own middle rather than its piece's.
  - It shows only at budgets far below the shipped one: `/dkbudget 800` moved 228 pixels at `/To
    1`.
  - The shipped budget keeps chunks under it ("What renders today never comes here").
- **A run that loops back.** A run that comes back near what it drew can still turn knuckles there,
  as before: those pixels get new ink anyway.

**Cost.** CPU seconds, median of 3, main and branch interleaved, on a loaded machine.
- **The piece search.** The greedy search used to estimate each candidate piece from its start, so
  it was quadratic. That made the first frames of a very long stroke slow: `/To 0.01` of the
  spiral took 3.8x, since a part splits its whole run.
- **The fix is a running sum.** It adds the segment lengths in `dkZest`'s order, so every estimate
  is the same to the bit (the whole-stroke checks above were rerun after it).

The branch over main, by workload:

| workload | ratio |
|---|---|
| 24 growth frames of a 180 pt dkstroke line | 1.02 |
| a whole dkstroke line | 0.97 |
| 24 frames of a 4-lane curve | 1.02 |
| 24 frames of a chalk line | 1.01 |
| 24 frames of a `/Tilt` chalk line | 1.01 |
| 24 frames of chalk X plus a dot | 0.98 |
| 24 frames of the X at budget 13000 | 1.04 |
| 12 frames of width-24 chalk at 432 dpi | 0.99 |
| 9,000 pt spiral, `/To 0.01` | 1.05 |
| 9,000 pt spiral, `/To 0.035` | 1.02 |
| 9,000 pt spiral, `/To 0.1` | 0.98 |
| 9,000 pt spiral, `/To 0.5` | 0.95 |
| 9,000 pt spiral, whole | 1.02 |

The spiral rows are after the running sum, the others before it (no other code changed).

**psanim.** psanim builds against pscat `main` at ef600eeb, the 0.8.0 merge, which already has
#1441's fix. Chalk Lecture rendered with this repo's main was already clean (above).
