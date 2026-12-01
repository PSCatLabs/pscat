## drychalk /Tilt: lanes cut by the stroke's position (issue #1420, part 2, 2026-11-30)

Part 1 (`notes/1420-drychalk-tilt-whole-lanes.md`) gave drykit each `/Tilt` lane whole, so a
lane's dropout chain is the whole lane's. It still cut each lane at the same *fraction of the
lane's own trimmed length*. A lane is shorter than the path where a mark bends (the inner lane,
and the outer one is longer), and each lane's two ragged ends are trimmed off by a different
amount, so the lanes of one mark were cut at places scattered along it. A join of adjacent
pieces was a staggered row of cuts, each with its own round-start arc, instead of one line across
the mark, and a growing `/From 0 /To t` mark ended in a ragged, slanted tip.

**Fix** (`dcsidestroke`, part mode only). A cut at fraction `f` of the stroke is a place
`f * dcL` along the path. Once per stroke `dcpmcum` gives the path's cumulative arc length and
`dcpmseg` the segment and share of it that hold each cut. Per lane `dcpmcum` of the untrimmed lane
and `dcpmat` give the lane's point at the same segment and share: the point of the lane across the
path from the cut. That arc position, less the ragged trim `dcs0`, over the trimmed length, is the
lane's own `/From` or `/To`, clamped to 0..1. `/From 0` and `/To 1` stay 0 and 1, so the whole
stroke is unchanged, and a lane the cut does not reach draws nothing. If `dctrim` hands the lane
back whole (nothing to keep), the offset is 0. Cost: two passes over the path's vertices per lane
(its cumulative length and the trimmed length), in part mode only; the default path is untouched
code, identity-checked.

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
A path of 1500 vertices (a sine across the board), the worst case, since a piece costs the same
vertex passes however short it is: whole 1.00, 6 growth frames 1.04, 10 pieces 1.04, 30 pieces
of 1/300 1.20, 30 pieces of 1/1500 (one vertex each) 1.30 and 0.86 on two runs, 100 pieces of
1/1000 1.16 and 1.09. Noisy, and the 1.30 was before the per-stroke `dcpmseg` change that
took the segment scan out of the per-lane loop. Ghostscript runs a three-piece `/Tilt`
file cleanly.

**Short strokes** (10 to 40pt lines, a 25pt arc, a 20pt box and an S glyph, `/Side 8` and 4,
seeded and not, 2, 3 and 5 pieces; sums over 18 cases of pixels over 32, and the worst): 2 pieces
92 before, 52 after; 3 pieces 127 and 78; 5 pieces 227 and 118; worst pixel 71 and 71. Growth frames
behind the pen are the same as on main (0 levels). Mixed at the extreme: a 10pt stroke at
`/Side 8` is a wash (5 pieces: 24, 13 and 14, 28 pixels over 32, before and after), the 20pt line
seedless at 5 pieces went from 4 to 9, and a 6pt stroke with `/Side 24` (ragged ends as long as the
mark) in 5 pieces weighs 0.94 of the whole where it weighed 0.97: a lane gets what the stroke's cut
leaves of it after its trim, so a short lane gets uneven slivers. A stroke under 1.5 widths of
`/Width` is a dot, but with `/Tilt` only a zero-length one is, so strokes this short are reachable
(`dctext` passes the keys to every glyph stroke); no case got worse by more than 14 pixels over 32 (the 10pt line).

**Where the residue is.** The worst remaining pixels (60 to 70 at many cuts, single pixels) lie
within about 2pt of a cut, along the mark and across it: the anti-aliased rim of a lane's round end
and the next piece's flat start, not a staggered line of cuts. Part 1 of this issue left a
"round start past a touch-band change" to drykit; #1444 fixed that (`notes/1444-drykit-band-change-cut.md`),
and no band-change cut shows up in these cases' worst pixels. On the curve with `/Seed 2` there are no
pixels over 32 at halves, thirds or 20 pieces (worst 20 to 23).
