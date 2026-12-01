## drykit: tiny incremental pieces, what was tried and measured (issue #1419, part 2, 2026-11-30)

Outcome: **not shipped.** PR #1561 (closed, unmerged) made a part own the pixels between its
cut lines. It made 1500 tiny `/From prev /To now` pieces exact on smooth strokes, but it cost
about 6x the time at 1500 pieces and 1.4 to 2x per growth frame, and a sharp zigzag stayed light
and gained cross-bands. main's drykit is unchanged. `/From 0 /To t` redrawn each frame (what
psanim does) is already exact since #1441 and is the supported way to animate; this note is
for whoever wants incremental pieces later. The branch `fix/1419-drykit-subpixel-pieces`
(head 224e6668, pushed, PR closed) holds the code and a longer version of this note under the same
filename; its review images are under `docs/dev/review-log/pending/1419-drykit-pieces-own-their-pixels/`
there. The PR was closed on the dispatcher's decision (2026-11-30) after the cost and the failed
perceptual review below, rather than merged as a partial fix.

The ask: a stroke built from 1500 tiny `/From prev /To now` pieces (0.12 pt, 0.24 pixel at 144
dpi on a 180 pt stroke) is as dark as the whole stroke. On main it is 8 to 15% light and flat on
`dkstroke`, chalk and charcoal, and `dycrayon` 11% heavy.

**Cause.** Each piece paints its whole level stack (faint level first, bright last) through
anti-aliased clip edges, and a piece's round end is repainted by every piece whose cap reaches the
same pixels (25 or more). A pixel at a cut gets the faint levels painted over the last piece's
finished colour at partial coverage; a tooth's rim is painted again and again. Under a device pixel
every pixel straddles several cuts. Flat ends at both cuts, a flat end a pixel past the cut, or a
shifted cut (all tried in #1441) cannot avoid it while two pieces paint the same pixel at all.

**What was built.** A part owns the pixels whose centres lie between the lines across the stroke
at its cuts: a hard clip of device-pixel rectangles under an identity matrix (pscat's clip is exact
for pixel-aligned edges), one half-open rule so two pieces of a cut share none and leave none. To
draw those pixels as the whole stroke does, the part is cut wider (a window of the runs and caps
within reach), and the pixels the neighbours own are taken out. `/From 0 /To t` keeps its round tip
(a second run for the tip, in its own catch group). Details that mattered:
- The window ends add a stop to the catch, and the whole run's catch is thinned to a lattice, so a
  window end must lie a few reaches from the owned pixels. Shrinking the windows by hand failed three
  seam tests.
- A half-plane only says which piece a pixel belongs to while the stroke goes on in the cut's
  direction. Near a sharp turn, or where the stroke comes back near itself (a loop, a U, a fold), the
  clip took ink out of the piece that draws it (a growing 150 degree V lost 389 pixels, a closed
  loop lost 10 pt of its start). Those cuts had to be "not owned" and fall back to main's flat start,
  #1444 overlap run and round end.
- The tip of a growing stroke starts up to a pitch before its window and needs the exclusion radius
  plus a pitch (found in review).

**Measured** (180 pt line, 144 dpi, `/Width 6 /Seed 4`; ink weight against the whole stroke / mean
|pixel - whole| over its ink, sum of 3 channels). Main before, #1561 after:

| medium | 300 pieces | 1500 pieces |
|---|---|---|
| `dkstroke` | 0.983 / 21.2 -> 1.000 / 0.17 | 0.919 / 51.0 -> 1.000 / 0.18 |
| `dcchalk` | 0.958 / 19.6 -> 1.000 / 0.06 | 0.852 / 45.8 -> 1.000 / 0.09 |
| `dhstroke /Medium /compressed` | 0.964 / 33.3 -> 1.000 / 0.04 | 0.876 / 82.4 -> 1.000 / 0.05 |
| `dycrayon` | 1.082 / 38.0 -> 1.001 / 0.28 | 1.113 / 52.1 -> 1.001 / 0.36 |

Interior pieces equal the whole stroke's pixels to within 2 levels; growth frames are exact behind
the pen. Halves at touch-band changes (216 dpi, worst level difference, seven cases): 4 to 31,
against 19 to 31 on main. The default path stayed byte-identical (`scripts/identity_check.sh --loader
lib/drykit.ps`, 13 of 13). Ghostscript ran three owned pieces and inked 1.000 of the whole stroke.

The sharp zigzag (126 degree turns every 50 pt, width 6) barely improved: 0.972 at 300 pieces (main
0.963) and 0.919 at 1500 (main 0.889), measured on the final head (the PR body had an earlier 0.966
and 0.921), still flat bands near each corner, plus faint cross-bands where
a run of owned cuts meets a run of not-owned ones. A cold perceptual review failed on exactly this
image; the other four media and growth passed. `/Tilt` chalk pieces still differ from the whole by
up to ~70 levels on a few pixels (each lane is cut by its own trimmed length).

**Cost.** The 300-piece table is a new measurement made when the PR was closed (user CPU seconds,
so main reads 1.33 where the PR body's earlier wall-clock figure was 1.5) for 300 `dkstroke` pieces of the 180 pt line (whole stroke 0.18 s):

| variant | seconds |
|---|---|
| main | 1.33 |
| #1561 (window of about 5 reaches, clip on) | 7.79 |
| #1561 with the ownership clip switched off | 7.58 |
| windows cut to about one reach (timing probe, not exact) | 2.93 |

At 1500 pieces: 38 s against 6 s (6x). Growth frames cost 1.4 to 2x main (25 frames of the 180 pt line
2.4 s against 1.7 s; a width 24 stroke at 432 dpi 14.3 s against 7.2 s). The clip is about 0.2 s of
7.8; the cost is the ink and catch of the window each piece draws. Even a one-reach window is 2.2x
main, so the dispatcher's bar for a second round (growth frames within 1.3x main and 1500 pieces within
2x) is out of reach for any design that re-draws the neighbours' ink
around each cut.

**Why ownership by the nearest arc would not help** (an inference from the table above, not a
measurement: the cells were never built). The exact replacement for the half-plane (a
convex cell per segment, split at the mitre lines; a part's exclusion is the union of its neighbours'
cells) removes the not-owned exception, the zigzag limit and the cross-bands. It does not change what
dominates the cost: the owner still needs the neighbours' runs and caps within reach of its pixels,
which is the window, and the window must stay several reaches because of the catch lattice.

**Remaining chunk shift.** A stroke long enough for drykit to draw in several chunks (thousands of
points) is thinned and inked per chunk, so a growing part changes once where it first needs a second
catch chunk, and its `/To 1` frame may differ from the last part's. Main has the same shift, and the
PR's wider window would have moved the crossing earlier by about the window's length. Stable chunking (the whole run's chunk
boundaries from stop 0) is the fix and is independent of ownership.

**Options, with their costs.**
1. Nearest-arc cells (above): exact at any turn and no window radius to size; large (polygon cells per
   segment, per row), and, by the inference above, the same window cost, so still ~6x at 1500 pieces.
2. Stable chunking: removes the chunk shift for growth frames; touches `dkZgroup`/`dkZest` and, as
   the whole run's chunks would apply to whole strokes too, probably changes default renders of very
   long strokes, so it needs the identity corpus.
3. `/Tilt` lanes: map `/From`/`/To` to each lane by position along the stroke (not by its trimmed
   length) in drychalk, so lanes share cut lines; small, #1420's lane.
4. Cheaper window: bound the catch's reach beyond a cut stop so the window can shrink, or end windows
   on whole-run lattice stops so a window end adds no catch stop; speculative, the best hope for
   cost, and it would also help growth frames.
5. Test gap: assert an interior piece has every pixel between its cut lines, not only that its inked
   pixels equal the whole's; trivial, only useful if ownership is revived.
6. Robustness: the clip radius under shear uses the larger of two axis lengths (a little under the
   true stretch) and the even-odd box is +-1e5 device pixels; small, only if ownership is revived.

A lone interior piece (`/From 0.2 /To 0.4` drawn alone) ended square and stair-stepped at 144 dpi
under ownership (clean at 432): a side effect of the hard cut, flagged as polish by the perceptual
reviewer; a dash drawn as one piece is rare in films.
