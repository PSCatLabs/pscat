## The sweep's sparse-content check (#1615, 2026-12-02)

`tests/corpus.rs` compared a render against gs by the mean block difference (10 px blocks) and the count of blocks
dark in one render and white in the other. Both are blind to sparse marks: text at 72 dpi leaves a block 10 to 30 %
inked, never dark enough for the flip test, and a page that is mostly white averages its missing words away.
`matplotlib_usetex_rotation` scored 5.68 and **passed** with none of its text (#1603) and 0.70 with it. The check is
now two counts beside the mean, in `block_diff` (it returns a `Diff`), used by the sweep and by round 2's `compare`.

**What it counts**, per 10 px cell, `ink` = 255 minus the cell's mean luminance:

| count | a cell is counted when | what it sees |
|---|---|---|
| `isolated` | ink >= 12 in one render and every cell in the 3 x 3 around it in the other has ink < 4 | a mark one render has and the other has nothing near: missing text, an extra stroke. A glyph a pixel or two off, another font, other antialiasing stay inside the neighbourhood |
| `off` | the two renders' ink differs by more than 45 (about a fifth of the cell) | missing or extra ink beside other ink (text next to a rule), which has a neighbour and so is not `isolated` |

A page fails (class `differs`, never "near", so a `pass` row fails the test) when `isolated` > max(2, marked / 500) or
`off` > 3 + marked / 25, where `marked` is the cells with ink >= 12 in either render. As the mean, each count is the
fewest over the 49 alignments the sweep tries (a missing mark is missing at every one).

**Why these numbers** (gs 10.07.1, the 35 `pass` files, measured at every alignment): `isolated` is 0 for every one
(the largest `differs` file, `ghostpdl_alphabet` with another Palatino, has 5 and 6 and is `differs` already); `off` at
45 is at most 6 (`matplotlib_hatches`, a hatch pattern, of 569 marked cells) and 2 (`matplotlib_multi_font_type42`);
lower thresholds are not usable: at 30 the four Illustrator files, whose colour gs converts through its own profile
(a `pass`, mean 4.15), have 1122 cells off, and at 20 the hatches have 354. The ink totals of the two renders are no
use either: they differ by 0.8 to 1.2 on files that match.

**Validation.** `matplotlib_usetex_rotation` with #1603's drain fix reverted (`ctx.executing = Vec::new()` in
`src/interp.rs`, the one line that spares the executed stream): mean 5.68, `isolated` 72 (limit 2), `off` 35 (limit 13
of 257 marked): the row is `differs` and the sweep test fails; every other row is unchanged. With the fix: mean 0.70,
`isolated` 0 and `off` 0. `sparse_check_sees_missing_marks_and_not_drift` pins the same on synthetic pages without gs:
a missing line of text, an extra one and text beside a rule fail; the same text drawn 2 px over does not.

**Limits.** `off` sees only marks heavy enough to move a cell's ink by 45 (a fifth covered). Small text (a cell holds
25 to 50 ink at 72 dpi) beside heavy ink of the same cell is outside it; `isolated` still sees it when the neighbouring
cells are blank. A different gs that antialiases text differently moves `off` a little, and the limit is four times what
the passing files show. Not checked: the same marks in the wrong colour (the mean sees a strong one), and a mark that
moved more than 10 px.

**Seen on the way.** The ink totals show pscat's text lighter than gs's in the Type 3 matplotlib files (0.81 to 0.88 of
gs's ink) and heavier in `matplotlib_multi_font_type42` (1.21): a glyph-weight difference that no check here fails on.
