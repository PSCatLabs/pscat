## drykit: a /From part's catch keeps its whole run's lattice (issue #1500, 2026-11-28)

Found while measuring #1483 (PR #1496): a constant-touch cubic drawn as `/To c`
then `/From c` differed from the whole stroke by 77 levels on 186 to 326 pixels
at 432 dpi, with no band change involved. All numbers here: one binary, base lib
(feature/0.8.0 at 73060364) against head lib, 432 dpi, greenboard, worst channel
level and pixels over 32 levels against the whole stroke drawn by the same lib.

**Cause.** `dkZthin` thins a run's stops for its catch, keeping stops 0, k, 2k,
..., and the last (k is 2 on these curves). A part's step comes from its whole
run (#1419), but the kept indices were counted from the part's own first stop,
the interpolated cut. When the cut lies in segment i of the whole run and i is
not a multiple of k, every kept stop of the part is a different stop from the
whole run's. Each catch cell takes its knuckle's direction from its nearest
catch segment, so on a curve every knuckle of the part turned a little: the
differences were not at the seam but all along the part. For the repro
(`10 12 moveto 35 36 60 -8 90 28 curveto`, `/Width 8 /Touch 0.5 /Seed 3`), 110 to
218 of the pixels over 32 lay more than 7 pt from the cut point, up to 64 pt
away; on a straight line the chords are parallel and nothing moves, which is why
the straight-line tests never saw it. The same effect #1483 fixed for the overlap
tail.

**Fix.** `dkFrun` adds the cut segment's index `i` to the part's first stop's
flags (`[flags hwmax canvaslength n i]`; the part's stop m is the whole run's
stop i + m). `dkZthin` now aligns any run whose ref has more than 4 slots by the
last one: the overlap run's 15 (#1483, its `j`) and the cut part's 5. A run that
starts at the whole run's start (a whole stroke, any `/From 0` part, a run after
the cut) has no such flags and takes the old branch.

**Tried and dropped: the whole run's stops behind the cut.** A tighter version
built the part's catch from the whole run's stops from the kept stop at or behind
the cut (so even the first window was the whole run's). Over the grid below it
had slightly lower sums (const 4,686 pixels over 32 against 5,256) but was worse
than the base at 84 cuts (up to 8 pixels): the wider catch behind the cut lets
the part's leftover ink there (a wider stop just past the cut reaches back over
the line) through more of the faint level's knuckles, over the previous piece's
bright level. The lattice alignment is never worse than the base at any cut, so
it stays.

**Measured, the repro** (cuts at 0.15, 0.25, 0.35, 0.45, 0.60; worst level /
pixels over 32):

| | 0.15 | 0.25 | 0.35 | 0.45 | 0.60 |
|---|---|---|---|---|---|
| before | 77 / 326 | 77 / 245 | 77 / 191 | 77 / 204 | 77 / 186 |
| after | 72 / 63 | 59 / 30 | 36 / 6 | 39 / 11 | 44 / 12 |
| thinning forced off in both (#1483's floor) | 53 / 16 | 35 / 5 | 33 / 1 | 40 / 3 | 37 / 6 |

After the fix every pixel over 32 lies within 6.2 pt of the cut.

**Measured, the grid.** #1483's five families (touch rising `{ 0.4 mul 0.3 add }`,
falling `{ 0.4 mul 0.7 exch sub }`, rising with `/Levels 3`, rising at `/Width 5`,
returning `{ 0.5 sub abs 0.8 mul 0.3 add }`) plus the constant-touch repro family,
each on the cubic ending at x = 73, 79, 85, 91 and 97 (#1483's notes do not list
its end points; these are), 46 cuts each (0.30 to 0.75; 0.15 to 0.60 for the
constant touch), 1,380 cuts:

| family | cuts that change | pixels over 32, before | after | of them > 7 pt from the cut, before | after |
|---|---|---|---|---|---|
| rising | 108 | 10,813 | 3,044 | 4,945 | 17 |
| falling | 108 | 14,972 | 3,914 | 6,940 | 8 |
| `/Levels 3` | 108 | 3,049 | 495 | 1,243 | 5 |
| `/Width 5` | 95 | 756 | 457 | 105 | 0 |
| returning | 111 | 12,821 | 2,721 | 7,669 | 5 |
| constant 0.5 | 120 | 44,632 | 5,256 | 36,349 | 3 |

- 650 of the 1,380 cuts change (the rest cut in a segment whose index is already
  a multiple of k). The pixels over 32 go down at 580 of them and up at none.
- The worst level goes up at 38 cuts, by 1 to 7 levels (11 at one), each with
  fewer pixels over 32 or as many: seam noise.
- The pixels left more than 7 pt from the cut (1 to 4 at 29 cuts) lie 7.0 to
  8.8 pt from it, the seam's own reach at `/Width 8` with the faint level's halo,
  but for one pixel at 41 levels 9.7 to 10.6 pt away on the falling curve ending
  at 73, cuts 0.73 to 0.75.
- The worst cases left (constant touch at cuts 0.17 to 0.21, 131 to 147 pixels at
  94 to 99 levels; rising on the curve ending at 79, cut 0.61, 95 pixels) are a
  light band right at the cut. With both ends of the part aligned (below) they
  stay (constant, end 97, cut 0.17: 94 / 144; rising, end 79, cut 0.61: 90 / 93),
  and with the catch's thinning forced off they are 80 / 90 and 55 / 44 (a
  different texture), so they are not the lattice; most likely the seam's double
  coverage (#1487). Checked on those two cases only.

**What is left at the seam: the `/To` end.** The piece before the cut is a
`/From 0 /To c` part, and its catch ends on its own last window (the last kept
stop to the cut point) where the whole run's runs on to the next kept stop. A
trial that also ran that end on to the whole run's next kept stop brought the
repro to 66 / 43, 59 / 12, 35 / 3, 39 / 11, 43 / 3, but it changes every
`/From 0 /To t` growth frame, which this issue keeps byte-identical. Not done;
proposed as a follow-up.

**Incremental pieces** (`/From k/N /To (k+1)/N`, all on one canvas, against the
whole stroke): constant touch, 5 pieces 250 to 83 pixels over 32 (mean absolute
difference 0.69 to 0.34 levels), 25 pieces 1,023 to 814; rising touch, 25 pieces
699 to 547. The weight drift of many pieces (#1487) is unchanged in kind.

**Limits.** Only the first stop's ref carries `i`: a `dkZsplit` half or a later
`dkZgroup` chunk of a cut part thins from its own start (as an overlap run's
second half does, #1483), and a whole stroke long enough to chunk thins per chunk.

**Identity.** `scripts/identity_check.sh` over the four drykit loaders
(`lib/drykit.ps`, `drychalk.ps`, `drycharcoal.ps`, `drycrayon.ps`): 13 of 13 pages
identical without `--expect-diff`; the control (the repro cut at 0.15) differs
between the trees, as it must. No tracked file uses `/From` above 0.
`/From 0 /To t` growth, 25 frames each, base lib against head lib with one binary:
`dkstroke` with touch rising, crossing bands, falling with `/Levels 3` and
constant 0.5, `dcchalk /Tilt 75`, `dycrayon`, `dhstroke`: 175 of 175 byte-identical.

**Test.** `a_from_part_keeps_the_whole_runs_catch` (tests/drykit.rs): the repro at
the five cuts, no pixel more than about 10 pt past the cut (x = 32, 40, 49, 57,
70) over 32 levels. The base lib has 197, 180, 180, 178 and 72 there.

Crops (`1500-drykit-from-part-catch-lattice/`): `const-cut0.15.png`, `-0.35`,
`-0.60` (whole stroke, two pieces before and after, each with its pixels over 32
in magenta; 2x of 432 dpi); `const-73-cut0.21-seam.png` and
`rising-79-cut0.61-seam.png`, the worst cases left (3x, around the cut).
