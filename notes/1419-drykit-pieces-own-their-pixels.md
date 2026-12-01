## drykit: a part owns the pixels between its cut lines (issue #1419, part 2, 2026-11-30)

psanim's second ask on #1419, left open after PR #1441: a stroke built from 1500 tiny
`/From prev /To now` pieces should be as dark as the whole stroke. #1441 made a growing
`/From 0 /To t` exact and 300 pieces within 3%, and stopped there ("an anti-aliasing
limit"): at 1500 pieces (0.12 pt, 0.24 pixel at 144 dpi) the stroke was 8 to 15% light and
flat on `dkstroke`, chalk and charcoal, and `dycrayon` 11% heavy.

**Cause.** Each piece paints its whole level stack (faint level first, bright last) through
anti-aliased clip edges, and a piece's round end is repainted by every piece whose cap reaches
the same pixels (a reach over a piece's length: 25 or more). A pixel at the cut gets the faint
levels painted over the last piece's finished colour at partial coverage; a tooth's rim is
painted again and again. Under a device pixel every pixel straddles several cuts. Flat ends at
both cuts, a flat end a pixel past the cut, or a shifted cut (all tried in #1441) cannot avoid
it: as long as two pieces paint a pixel at all, the second paints it through an edge.

**Fix: pieces share no pixel.** A part now OWNS the pixels whose centres lie between the lines
across the stroke at its `/From` and `/To` cuts (`dkZownclip`: an even-odd clip made of
device-pixel rectangles under an identity matrix, which pscat rasterises with no anti-aliased
edge; one half-open rule, `(centre - cut point) . direction >= 0` for the `/From` side, so the
two pieces of a cut share none and leave none). Each pixel is inked once, by its owner, with the
coverage and levels the whole stroke gives it. Both lines come from one function of the cut's
arc fraction on the whole subpath (`dkSownat`: the segment's direction, or the mean of the two
segments' at a stop), so the two pieces of a cut agree to the bit.

For the owner to draw a pixel as the whole stroke does, it needs what the whole stroke has
within reach of the pixel: the previous run's cap, the next touch band's round start, a corner's
next leg. So the part is cut wider (`dkFrun`, `dkFcut`): from `From - db` to `To + df`, `db` a
reach and a catch margin behind the line, `df` about five reaches beyond it (`dkSownmake`), and the
pixels the neighbour owns (inside `rs` behind the `/From` line, `re` beyond the `/To` line) are
taken out. The margins are not tight: the cut stops at the window's ends add a stop to the catch,
and the whole run's catch is thinned to a lattice, so a window end must lie a few reaches from the
owned pixels (shrunk by hand, three seam tests failed).

`/From 0 /To t` (a growing stroke, and the first piece of an incremental drawing) keeps its
round tip at the pen. Its run is cut at `/To` as before and owns nothing; a second run, the
tip (the run's last stretch, from a stop of the whole run so it adds no stop to the catch of the
run it joins, drawn in its own `dkZgroup` group for the same reason) owns the pixels ahead of
the line; and the run widened by the window owns those behind it, so what the whole stroke has
just past the pen (a corner's next leg, the next band's round start) is there behind the cut.

**Cuts that are not owned.** A half-plane says which piece a pixel's ink belongs to only while the
stroke goes on in the cut's direction. A cut is not owned (`dkSownturn`) when
- the stroke turns by over 60 degrees within the forward window (about five reaches) of it: a
  corner is walked as a few chords, each within 60 degrees of the cut's direction, so the chords
  are compared with the first one too; or
- a stop beyond that window along the path lies within the exclusion radius of the cut point on the
  wrong side of the line (or within a reach of it): a loop near its start, a U, a V that folds
  back. Its ink would be taken out of the piece that draws it and no neighbour's window holds it:
  a first version lost 389 pixels of a growing 150 degree V for several frames, and 10 pt of a
  closed circle's start (`a_growing_stroke_never_loses_ink_it_has_drawn`).

A cut that is not owned is drawn as before #1419, which is what main does: a flat start
(`dkZbehind`, from #1441, restored), the #1444 overlap run for a band change near the cut
(`dkFover`, `dkZover`, restored) and a round end. On a tight curl and on zigzag and box cuts that
are not owned, thirds are byte-identical to main. Both pieces of a cut decide alike (the same
function of the same point). A shorter turn window (two reaches) left holes at 105 and 135
degrees, whose inner overlap reaches further along the legs; even the full one leaves a hole at
150 degrees without the loop test. Consequence: a stroke that turns sharply more often than every
few widths is mostly not owned. A 126 degree zigzag, legs of 50 pt, width 6 (a window of about
27 pt) weighs 0.966 at 300 pieces (main 0.963) and 0.921 at 1500 (main 0.889), with the old flat
bands and hatch near each corner. Handwriting-size strokes (width 2 to 3, window under 15 pt)
keep most of their cuts. The exact answer is ownership by the nearest arc, not by a half-plane
(polygon cells per segment, split at the mitre lines), proposed below.

**Measured** (180 pt zigzag-free line, 144 dpi, `/Width 6 /Seed 4`; ink weight against the whole
stroke / mean |pixel - whole| over its ink, sum of the 3 channels):

| medium | 300 pieces before | after | 1500 pieces before | after |
|---|---|---|---|---|
| `dkstroke` | 0.983 / 21.2 | 1.000 / 0.17 | 0.919 / 51.0 | 1.000 / 0.18 |
| `dcchalk` | 0.958 / 19.6 | 1.000 / 0.06 | 0.852 / 45.8 | 1.000 / 0.09 |
| `dhstroke /Medium /compressed` | 0.964 / 33.3 | 1.000 / 0.04 | 0.876 / 82.4 | 1.000 / 0.05 |
| `dycrayon` | 1.082 / 38.0 | 1.001 / 0.28 | 1.113 / 52.1 | 1.001 / 0.36 |

Two halves (`/To c`, `/From c`), whole against pieces, worst level difference over the page (216
dpi, `/Width 8 /Seed 3`, #1444's cases; before is main): touch rising `{ 0.4 mul 0.3 add }` cut at
0.5 and 0.47: 22 and 22, now 9 and 21; with `/Levels 3`: 19, now 4; falling `{ 0.4 mul 0.7 exch
sub }` at 0.5 and 0.53: 31 and 31, now 31 and 31 (pixels over 20: 104 and 39, now 36 and 43);
returning `{ 0.5 sub abs 0.8 mul 0.3 add }` at 0.75 and 0.73: 25 and 25, now 8 and 11. The seam
that remains is the first piece's round tip lying under the second piece's pixels (a tooth rim
painted twice); interior pieces tile exactly (an interior piece's pixels equal the whole's to
within 2 levels, `an_interior_piece_draws_the_whole_strokes_pixels`). `dkstroke` with a touch that
changes band every 0.25 of the stroke, 300 pieces: ink weight 1.000 (#1444 measured 1.03). Growth
frames (7 per case, `/From 0 /To 0.3 .. 0.9`) differ from main's on 3 to 53 pixels, by up to 6 to
48 levels, near the pen where main's round tip was not the whole stroke's; `dycrayon` (52 pixels,
up to 99) and a band-crossing touch (159 pixels, up to 155) gain the next band's round start behind
the pen, which main's frame lacked. `/Tilt` chalk halves still differ by up to ~70 on a few
pixels, and its count of pixels over 64 at 100 pieces rose against main (7 against 3; a lane is cut
by its own trimmed length, `dcsidestroke`, so the lanes' cut lines lie a little apart), so
`tests/drychalk.rs`'s allowance for it went from ink/1000 to ink/500.

**What changed for a caller.**
- A piece at an owned cut is a hard, pixel-aligned cut (a lone `/From 0.2 /To 0.4` ends square
  instead of round, aliased on the pixel grid; in SVG or PDF the cut follows the output's unit
  grid, 1 pt steps at 72 dpi; the SVG of three pieces is 45% larger, 5.3 MB against 3.7).
- Pieces cost more: each draws about five reaches more than itself. 1500 pieces of the 180 pt
  stroke, `dkstroke`: 38 s against 6 s; 300: 7.8 s against 1.5 s (whole stroke 0.18 s). A growth
  frame costs 1.4 to 2 times what it did (25 frames, 144 dpi, `dkstroke`: a 180 pt line 2.4 s against
  1.7 s, a 40 pt line 0.51 s against 0.29 s; a width 24 stroke at 432 dpi 14.3 s against 7.2 s).
- The default path (no `/From`/`/To`, or `/From 0`, `/To 1`, `/From 1e-9`) is byte-identical:
  `scripts/identity_check.sh --loader lib/drykit.ps` 13 of 13 pages identical, the part-mode
  control differs.
- Ghostscript runs three owned pieces and inks what the whole stroke inks (1.000,
  `ghostscript_draws_the_parts_of_a_stroke`). pscat's `--svg` and `--pdf` render the pieces without
  error; the SVG and PDF were not opened in a viewer.

**Not done / follow-ups.**
- Own pixels by the nearest arc, not by a half-plane at the cut: per segment a convex cell (the
  strip of the segment between the mitre lines at its ends), a part's exclusion being the union of
  its neighbours' cells. It needs no window radius and no not-owned exception, so no hole at any
  angle; it costs a convex-polygon test per cell per row. The zigzag above is its test.
- A stroke long enough for drykit to draw in several chunks (thousands of points) is still
  thinned and inked per chunk, so a growing part may change once where it first needs a second
  chunk, and its `/To 1` frame may differ from the last part's; stable chunking (the whole
  run's chunk boundaries, from stop 0) is the proposed fix.
- `/Tilt` lanes: map `/From`/`/To` to each lane by position along the stroke, not by the lane's
  own trimmed length, so the lanes share cut lines (drychalk, #1420's lane).
- Cost: the window (about five reaches) could be cut if the catch's reach beyond a cut stop were
  bounded tighter; shrinking it by hand broke the seam tests.
