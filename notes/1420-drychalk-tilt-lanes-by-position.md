## drychalk /Tilt: lanes cut by the stroke's position (issue #1420, part 2, 2026-11-30)

Part 1 (`notes/1420-drychalk-tilt-whole-lanes.md`) gave drykit each `/Tilt` lane whole, so a
lane's dropout chain is the whole lane's. It still cut each lane at the same *fraction of the
lane's own trimmed length*. A lane is shorter than the path where a mark bends (the inner lane,
and the outer one is longer), and each lane's two ragged ends are trimmed off by a different
amount, so the lanes of one mark were cut at places scattered along it. A join of adjacent
pieces was a staggered row of cuts, each with its own round-start arc, instead of one line across
the mark, and a growing `/From 0 /To t` mark ended in a ragged, slanted tip.

**Fix** (`dcsidestroke`, part mode only). A cut at fraction `f` of the stroke is a place
`f * dcL` along the path. `dcpmpos` finds that place's segment on the path (`dcpmcum`, the path's
cumulative arc length, once per stroke) and takes the lane's point at the same segment and the
same share of it (`dcpmcum` of the lane, untrimmed, once per lane): the point of the lane across
the path from the cut. The lane's untrimmed arc position, less the ragged trim `dcs0`, over the
trimmed length, is the lane's own `/From` or `/To`, clamped to 0..1. `/From 0` and `/To 1` stay 0
and 1, so the whole stroke is unchanged, and a lane the cut does not reach draws nothing. Cost:
two passes over the path's vertices per lane, in part mode only (the default path is untouched
code, identity-checked).

**Measured.** 200x60 board at 144 dpi, `/Tilt 75 /Side 8` and `/Tilt 90 /Side 12 /Seed 5`, four
paths (the 180pt bent line of `tests/drychalk.rs`, a sharp bend, a curve, an S), `/Seed 2`,
`/Seed 1` and seedless. Sums over 16 cases of pixels that differ from the whole stroke by more
than 32 and more than 16 (max channel), and the worst single pixel:

| pieces | before: >32 / >16 / worst | after |
|---|---|---|
| halves | 62 / 243 / 69 | 7 / 98 / 59 |
| thirds | 114 / 438 / 70 | 20 / 155 / 67 |
| 20 | 723 / 3263 / 71 | 90 / 1361 / 71 |
| 100 | 3711 / 16216 / 71 | 723 / 8013 / 71 |

Along the bent line alone (worst / pixels over 64 / ink weight), halves 20 to 51 become 16 to 25,
20 pieces 46 to 67 become 28 to 61, 100 pieces weigh 0.93 to 0.97 of the whole and now 0.98 to
0.99, 300 pieces 0.88 to 0.92 and now 0.93 to 0.95. The worst single pixel stays near 60 to 70 at
many pieces: that is the round start drykit leaves just past a cut where a touch band changes
(below), a single pixel and no longer a staggered row of them. On the curve a 100-piece mark that
weighed 0.92 to 0.94 now weighs 0.99.

A growing `/From 0 /To t` mark (16 frames 5% apart, with and without `/Seed`) keeps what is
drawn behind the pen: 0 levels on a straight line (`a_growing_stroke_keeps_what_it_has_drawn`),
and 0 to 2 levels on a curve, the same frames and levels as on main. The tip is now one clean
cut across the mark instead of a slanted, ragged one (review images).

**Cost** (CPU seconds, user plus system, median of 3, base and head interleaved; the machine was
loaded, so read ratios, not seconds): whole line 1.04, halves 1.07, thirds 1.00, 20 pieces 1.02,
100 pieces 0.95, 300 pieces 1.01, 25 growth frames 1.00, a tenth of a 48-segment zigzag 1.00.
A path of 1500 vertices (a sine across the board): whole 1.00, 6 growth frames 1.04, 10
pieces 1.04, 30 pieces of 1/300 each 1.20 (a piece that cheap pays the two vertex passes
as a larger share: about 1 ms per lane per 1500 vertices). Ghostscript runs a three-piece `/Tilt`
file cleanly.

**Not better: a dab shorter than its own width.** A 6pt stroke with `/Side 24` (the ragged ends
are as long as the mark) cut into 5 pieces weighs 0.94 of the whole where it weighed 0.97
before: each lane's range is now what the stroke's cut leaves of the lane after its trim, so a
lane gets uneven slivers. Strokes that short are dots in practice (a stroke under 1.5 widths is
one); a film's `/Tilt` strokes are long.

**Not done: the round start past a cut (drykit, every medium).** See part 1's note: a run that
starts at a touch-band change within one reach past a `/From` cut keeps its round start and
paints its level back over the previous piece, a faint one-pixel arc about half the mark's
width behind the cut. Cutting every lane by one line leaves it as a single line across the mark,
no longer a staggered row.
