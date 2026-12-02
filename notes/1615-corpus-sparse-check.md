## The sweep's sparse-content check (#1615, 2026-12-02)

`tests/corpus.rs` compared a render against gs by the mean block difference (10 px blocks) and the count of blocks
dark in one render and white in the other. Both are blind to sparse marks: text at 72 dpi leaves a block 10 to 30 %
inked, never dark enough for the flip test, and a page that is mostly white averages its missing words away.
`matplotlib_usetex_rotation` scored 5.68 and **passed** with none of its text (#1603) and 0.70 with it. Two counts now
sit beside the mean in `block_diff` (which returns a `Diff`), used by the sweep and by round 2's `compare`.

| count | what is counted | what it sees |
|---|---|---|
| `isolated` | pixels with core ink (`255 - luminance` >= 64, a quarter covered) in one render and blank (< 16) everywhere within `SHIFT` (3) pixels of them in the other | a mark one render has and the other has nothing near: a missing or extra word, label or rule. A glyph a pixel or two off (another font, other antialiasing) stays inside the 3 px. Needs no dark cell and does not depend on where the text falls on the 10 px grid |
| `off` | 10 px cells whose ink (mean of `255 - luminance`) differs by more than 45 between the renders (about a fifth of the cell) | missing or extra ink that touches other ink (text across a rule), which has a neighbour in the other render and so is not `isolated` |

A page fails (class `differs`, never "near", so a `pass` row fails the test) when `isolated` > 2 + core / 50000 (`core`
is the pixels with core ink in gs's render) or `off` > 3 + marked / 25 (`marked`: cells with ink >= 12 in either render).
Each count is the fewest over the 49 alignments the sweep tries (a missing mark is missing at every one). A pass row's
detail line now carries the counts and limits (`isolated 0/2, off 6/24 of 534 marked`), so a different gs's margins show in a CI log.

**Why these numbers** (gs 10.07.1, the 35 `pass` files): `isolated` is 0 on every one; `off` is at most 6
(`matplotlib_hatches`, a hatch pattern, of 534 marked cells) and 2 (`matplotlib_multi_font_type42`). Looser settings
fail on gs's colour or glyph shapes: a 2 px reach gives 6 and 4 extra pixels on the two `imagemagick_input` files; `off`
at 30 gives 1122 cells on the four Illustrator files (gs converts their colour through its own profile, a `pass` at mean
4.15) and 239 on the hatches. A cell-level `isolated` (a cell with ink whose 3 x 3 neighbourhood is blank in the other
render) was tried first: it separates `usetex` (72 against 0) but not the two-letter label of `matplotlib_useafm`, which sits
on a hairline. The ink totals of the two renders are no use: they differ by 0.8 to 1.2 on files that match.

**Validation** (the issue's acceptance check, and a harder one):

1. #1603's drain fix reverted (`ctx.executing = Vec::new()` in `src/interp.rs`): `matplotlib_usetex_rotation` has mean 5.68,
   3909 isolated pixels (limit 2), 35 cells off (limit 13): `corpus_sweep_matches_ghostscript` fails with
   `matplotlib_usetex_rotation.eps: expected pass, got differs (mean 5.68, but 3909 isolated mark pixels ...)`; 34 of 42
   pass; no other row moves. Fix back: mean 0.70, 0 and 0.
2. Every glyph removed from the renders (three local edits in `src/font.rs`: the outline fills and Type 3 painting
   suppressed): every `pass` row whose pixels changed leaves `pass` (17 rows: the matplotlib text files, the Type 3,
   Type 42, TTC and AFM ones, `usetex`, the barcode, the ImageMagick and Pillow rows with text; 18 of 42 still pass).
   The ones through the new check alone, not the flip test, are `matplotlib_useafm` (a two-letter label across a
   hairline: 5 isolated pixels against a limit of 2, mean 0.13), `matplotlib_type42_without_prep` (100) and `pillow_zero_bb` and `pillow_non_zero_bb` (1215 each). The rows that stay `pass` have the same mean to two places, so no text
   was drawn there to remove.
3. `sparse_check_sees_missing_marks_and_not_drift` (no gs): a missing line, a missing two-glyph label, an extra line and
   text across a rule fail; the same text drawn 2 px over does not.

**Limits.** `off` sees only marks heavy enough to move a cell's ink by 45 (a fifth covered): small text across a rule is
outside it, and is seen by `isolated` only where it is more than 3 px from other ink. A single label immediately beside
an axis, within 3 px of it all round, is not seen. A different gs that antialiases text differently moves the counts a
little (the pass rows' margins are logged). A mark of a few pixels (a period, a
tick; the two-letter label is 5) is under `isolated`'s limit of 2 + core / 50000 only just. Not checked: the same marks in the
wrong colour (the mean sees a strong one); a mark that moved more than about 6 px (a global shift of up to 3 px, then the
3 px reach: the counts are minimised over the alignments separately, which is lenient); the 3 px border and the strip up to
9 px at the right and bottom that the 10 px grid drops (the mean has the same gap). `marked` and `core` in the report line
are from the alignment with the least mean difference, `isolated` and `off` the least over all of them.

**Seen on the way.** The ink totals show pscat's text lighter than gs's in the Type 3 matplotlib files (0.81 to 0.88 of
gs's ink) and heavier in `matplotlib_multi_font_type42` (1.21): a glyph-weight difference no check here fails on.
