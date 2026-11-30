## A sparser 9-pin face and a clearer Phosphor percent sign (issue #1539, 2026-11-29)

psanim redid its gallery films with the 0.8.0 pixel faces and had each one
reviewed blind, before against after. Two findings are fixed here, in
`lib/fonts/pinpoint.ps` and `lib/fonts/phosphor.ps`.

### /Pinpoint-Sparse

psanim's printer (`catalog/dotmatrix.ps`) reads a face's `/Bitmaps` through
pkpixel and draws its own dots, so `/DotSize` never reaches it. It sizes the
cell from the widest letter: `cellc` = width of M + 1, the dot pitch
`dp` = cell / `cellc`, and the dot radius cell/6 x 0.43, times 0.92 unless
`cellc` is 6. With /Pinpoint-Draft (M is 7 wide, so `cellc` 8) a dot is about
1.05 pitches across and the strokes run into lines; its 2x2 period printed
dotted leaders as squares. psanim's own 9-pin font (M 5 wide, `cellc` 6)
gives 0.86 of a pitch: the dots stay apart.

So the new face is a 5x7 design on the same nine pins (caps on rows 0-6,
descenders on 7-8), `/Cell 6`: five dot columns and a dark sixth, every row
of every glyph exactly 5 wide (pkpixel takes a glyph's width from its first
row and pads to `/Cell` - 1, so a narrower row would shift its letters), one-dot
strokes, a one-dot period (psanim's columns `0 0 64 0 0` against Draft's
`0 0 96 96 0 0 0`), a slashed zero, an `l` with a foot and a `1` with a flag so
`I l 1 |` stay apart. The first draw was made after reading psanim's own
9-pin table (to learn how pkpixel reads a face), and 53 of its glyphs came out
dot for dot the same as psanim's; every one with another legible 5x7 form was
then redrawn (an open-topped 4, a flat-topped 5, straight-tailed 6 and 9, a
serifed B, a single-storey a, a pointed A, a V with a one-dot point, ...). 27
drawn glyphs still match, all ones the grid leaves little choice about (E F H
L O T U X Z, o x z, 0 8, + - / < = > ^ and a few more); the file's provenance
paragraph says so. In pscat's own rendering its dots are 0.95 of the pitch
(Draft 1.05): apart, but not so small that the text goes pale at a small size
(0.85 was visibly lighter than Draft at 9 to 11 pt). It is an original design
drawn for this issue, like Draft; at 5x7 some letters have one legible form.

How it is built: a `pf-variant` of /Pinpoint-Draft whose dials dict carries
`/Cell`, `/FontBBox`, `/DotSize`, `/Bitmaps` and the prepared `/Glyphs`. The
glyphs are prepared with the shared `prep` while Draft's font dict and then the
anonymous key dict are on the dictionary stack, in that order, so `/Cell 6`
wins over Draft's 8. The renderer and `pf-variant` blocks are untouched (the
test that the copies match still holds), and the file still leaves only
`pf-variant` behind. The code runs after /Pinpoint-NLQ is defined, so Draft
and NLQ are unchanged: their `/Bitmaps`, `/Glyphs` and every other key dump
identically before and after (848 lines, only Phosphor's `/percent` differs).

The name is an open owner question (#1539 says keep it easy to change). It is
written once in `pinpoint.ps`, on the face's `pf-variant` line, and once in the
tests (`SPARSE` in `tests/retro_fonts.rs`); the docs that list the faces name
it too (`docs/guides/fonts.md`, `docs/dev/FONTS.md`, `docs/dev/HANDOFF.md`, the
two plugin skills, `site/fonts.html`, `scripts/build_font_gallery.sh`,
`examples/retro_fonts.ps`): `git grep Pinpoint-Sparse` lists them.

Not done here: a `Type3Face` row in `src/capabilities.rs`. That is `src/`
(cross-family review), outside this issue's lane, so until the row is added
/Pinpoint-Sparse does not appear in `describe_art_capabilities` or
`pscat fonts list` (which list /Pinpoint-Draft and /Pinpoint-NLQ). psanim
also has to add the name to its `.pxfaces` table before `pixelface` loads it.

### Phosphor's percent sign

The old `%` was two solid 2x2 blocks and a slash; the psanim reviewer read it
as "a slash with small dots". Three candidates were rendered at psanim's
terminal size (the builds-passed film: a 42x15 grid in an 800x600 box, about
two device pixels per font pixel) beside `o/o`, `0%` and `%d`: 3x3 square
rings with the two-pixel diagonal of `/`, 4x4 one-pixel round rings with a
one-pixel diagonal (lighter than the rest of the face), and a mixed form. The
square rings read best and keep the face's weight. The diagonal is the
slash's, steepened at its ends so it touches neither ring, even at a corner:

```
###..##
#.#.##.
###.##.
....##.
...##..
..##...
.##....
.##.###
.##.#.#
##..###
```

It uses the full cap height (rows 0-9; the old one left row 0 empty) and the
7 columns before the cell's dark eighth. The rings' sides are one pixel,
where the face's letters have two-pixel stems: a ring with two-pixel sides
needs five columns, and two of them and a diagonal do not fit in seven.

### Evidence

- `scripts/identity_check.sh` with `--files` over `examples/retro_fonts.ps`
  (the only tracked `.ps` that runs either file; `scripts/build_font_gallery.sh`
  renders untracked cards), run on the library commit before the specimen
  was edited: the control differed, the specimen was the one expected
  difference, and the only changed pixels were the two `%` cells.
- Draft, NLQ, Phosphor and Phosphor-Scan dumped key by key (`/Bitmaps`,
  `/Glyphs` and every other entry) in both trees: identical but for
  `/percent` on the two Phosphor faces.
- An emulation of psanim's dot drawing (pkpixel loaded in pscat, the
  dotmatrix geometry at the Banner film's 13.85-pixel cell) of psanim's own
  font, Draft and Sparse: Sparse gives `gwid 5 cellc 6`, the same as psanim's
  font, with separate dots and one-dot leaders; Draft gives `gwid 7 cellc 8`.

Tests (`tests/retro_fonts.rs`): Sparse runs through every existing check
(every ASCII code drawn, bitmaps in the cell, now checked on every face, not
only the first per file; true-size square marks pixel for pixel; caller's
colour; `/FontName`; the `/space` row 5 wide with a 6 advance; gs accepts
it), plus its shape (every row 5 wide, `/Cell 6`, period `0 0 64 0 0`, M five
columns), 95 distinct glyphs, and Phosphor's `%` as three edge-separate
strokes enclosing two holes.

The specimen (`examples/retro_fonts.ps`, `docs/dev/design/retro_fonts/specimen.png`)
gained the Sparse rows; the page grew from 1400 to 1540 points tall to fit
them.

### Follow-up: a full-height `#` (2026-11-29)

psanim's blind review of the finished film found Sparse lighter than its own
banner font where the Banner film builds its big letters from `#` (4388 dark
pixels against 5220 on one page): Sparse's `#` was 6 rows with a blank row 0
(five dots high) and 16 dots, psanim's is 7 rows and 20. `#` is now seven rows,
every row five wide, one-dot strokes and 20 dots, all in the Sparse face
(`/numbersign` in `lib/fonts/pinpoint.ps`; the cell and every other glyph are
as they were). It is drawn leaning, as an italic `#`: stems on columns 2 and 4
in rows 0-1, 1 and 3 in row 3, 0 and 2 in rows 5-6, joined by full bars on rows
2 and 4. The upright form (stems on columns 1 and 3, bars on rows 2 and 4) is
the common 5x7 form and could coincide with another face's, so it was not used:
the file's "27 glyphs match" count in the provenance paragraph is
unchanged. A bars-on-rows-1-and-5 form was tried and read as a ladder or an
`I`, not a `#`. On one review page (a 64 pt zoom, 9 to 11 pt text and a 13.5 pt banner of
`#` letters spelling HEY) the whole page has about 15% more dark pixels
(17361 against 15156 at 144 dpi; a page-level figure, not per region).
Test: `the_sparse_hash_is_a_full_height_seven_row_mark_of_one_dot_strokes`
(7 rows, 5 wide, dots on rows 0 and 6, at least 20 dots, no 2x2 block; the
distinct-from-the-other-94 check was already
`the_sparse_face_draws_every_ascii_glyph_differently`). The specimen
(`docs/dev/design/retro_fonts/specimen.png`) shows the new `#`; the only pixels
that changed are the Sparse row's `#`.
