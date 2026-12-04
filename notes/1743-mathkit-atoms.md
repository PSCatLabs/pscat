## mathkit: a formula's atoms, for psanim's equation morphs (issue #1743, 2026-12-04)

psanim's `morphruns` (PSCatLabs/psanim#31, PR #280) pairs the terms of two
equations and moves each one from where it is to where it goes. Until now each
term had to be typeset on its own, as a `[/tex (...)]` run. That meant a fraction's
numerator, bar and denominator always moved together, and a relation set as its own
term lost TeX's spacing. `mkatoms` lays a formula out once and hands back its parts.

```postscript
(tex) x y opts mkatoms -> [record ...]
```

It takes the same arguments and options as `mkpath`, and computes the same layout,
seeds, slope and drift. It draws nothing and leaves the current path alone.

### The record

| key | value |
|---|---|
| `/Id` | the record's index in the array |
| `/Parent` | the `/Id` of the record it belongs to, -1 at the top |
| `/Level` | 0 at the top (not `/Depth`, which in `mkmetrics` and `mkalign` records is the depth below the baseline) |
| `/Kind` | see below |
| `/Path` | a procedure that appends the marks this record owns, never its children's |
| `/Box` | `[llx lly urx ury]`: the laid-out box of the record and everything under it |
| `/Ink` | the bounding box of the marks of that subtree, or null when it has none |
| `/Tex` | an atom read from the source: its source text, scripts included (`x_i^2`, `\frac{a+b}{2}`). The atoms that `\pmod`, `\pod` and `\mod` expand into have none, since one command makes several atoms; a trailing `\limits` with no script is left out |
| `/Name` | a glyph, a large operator or a grown delimiter (`/open`, `/close` parts): its strokeglyphs glyph name (`/x.curly`, `/plus`, `/summation`, `/parenleft`). `\not<` names the glyph it strikes (`/less`); `\big(` has none |
| `/Row` `/Col` | a matrix cell (`/Row` alone for a `\substack` row) |
| `/Accent` | an `/accent` part: `/vec /hat /bar /dot /ddot /tilde /overline /underline /boxed /overbrace /underbrace` |

`/Box` and `/Ink` are in the user space `mkatoms` was called in. With `/Irregular 0`
(and so no slope or drift), a top-level `/Box` is the TeX box (`[x, y - depth,
x + width, y + height]`), and its corners line up with `mkmetrics`. With a slope, the
box is the axis-aligned box of the turned box, widened by the drift's amplitude, as
`mkalign`'s `/BBox` is. `/Ink` is exact: it is `pathbbox` of the marks (a curve's
control points are included, as `pathbbox` includes them).

### What an atom is (TeX's noads)

The design follows the TeXbook (Appendix G and chapter 17). The records form a tree,
stored as a flat array in depth-first order with parent references:

- **Top-level and list atoms** carry their math class as `/Kind`: `/ord /op /bin
  /rel /open /close /punct /inner`. This is the class mathkit spaced them by, after
  TeX's rules: a `-` with nothing before it, or a `+` before a relation, is `/ord`. A
  fraction and a `\left ... \right` pair are `/inner`, as in TeX. A root, an accented
  atom and a `{group}` are `/ord`. An operator name (`\sin`, `\lim`) is one `/op`
  atom, and `\text{...}` is one `/ord` atom, as TeX treats them.
- **Parts** are children of their atom:
  - a fraction has `/frac-num`, `/frac-den` and `/frac-bar` (no bar for `\binom`, whose
    parentheses are `/open` and `/close`);
  - a root has `/rad-sign`, `/radicand` and `/rad-index`;
  - scripts are `/sup` and `/sub`. These are also the kinds for limits set over and under
    (TeX keeps them in the same fields), and for `\overset`'s and `\underset`'s labels,
    which amsmath defines as `\mathop{b}\limits^{a}`;
  - a grown delimiter (`\left(`, a matrix's brackets) is `/open` or `/close`;
  - `\vec`, `\hat`, `\overline`, `\underline`, `\boxed` and the braces of
    `\overbrace` and `\underbrace` are an `/accent` part, with `/Accent` naming which;
  - a matrix's cells are `/cell` parts and a `\substack`'s rows are `/row` parts.

  A part that is a list (`/frac-num`, `/radicand`, `/sup`, `/cell` ...) owns no marks
  itself: the atoms in it are its children.
- **The nucleus** is not a record of its own. Its marks belong to the atom: `x` in
  `x^2` owns the `x`, and the `2` is under its `/sup` child. A `{group}` nucleus's
  atoms are children of the atom. A space draws nothing and has no record; it shows
  only as the distance between boxes.
- **A root's bar is part of `/rad-sign`.** The radical's own stroke runs on from the
  hook's apex as the vinculum (one `sggrow` stroke, `notes/1741-mathkit-sqrt-bar-and-thick-space.md`),
  so it cannot be cut apart without changing the drawing.
- **The order is drawing order, not reading order.** A fraction lists its numerator,
  denominator, then bar; a root its sign, radicand, then index. Children always follow
  their parent, so a host gets a whole term as the record and every record after it
  with a greater `/Level`, up to the next record at its own depth or shallower.

A flat list with parent references was chosen over a nested tree for two reasons. A host
pairing terms between two equations can filter it (`/Parent -1` for the top-level terms,
or one `/Kind`) without recursion, and every record keeps one place, its `/Id`.

### Every mark in exactly one record

Each record's `/Path` replays the drawing items the layout made for that record (the
glyphs, grown symbols, rules, accents and frames). It replays them with the offsets
summed in `mkrender`'s order, and with the call's own glyph seed, slope and drift, kept
in the record. This means it goes through the same arithmetic as `mkpath`. So:

- running every record's `/Path` in order appends exactly `mkpath`'s path, element by
  element, which means the same pixels when the whole is stroked at once;
- a record drawn alone draws the same marks as in the whole, in any order, even after
  other mathkit calls in between: `/Path` restores what it sets.

Stroking each record separately (`{ newpath /Path get exec stroke } forall`) is the
same picture but for the anti-aliased pixels where two records' inks touch, which
composite twice. Measured on the 44 cases of the Rust test (22 formulas, 2 option sets),
0 to 12 pixels differ per formula, by at most 64 of 255 in one channel. The test allows
up to 32. A host that wants `mkpath`'s pixels exactly appends every path and strokes
once.

With no `/Seed`, the glyph jitter comes from the device position of `x y` when
`mkatoms` runs (as for `mkpath`), and the records keep it. Drawing a record under
another CTM moves it, but its wobble stays the same.

### How it works

`mkatoms` sets `mkTag` while it lays out (every entry point's `mkreadopts` clears it).
With the flag set, the layout constructors tag the boxes that are parts
(`[/b x y items tag]`, where the tag is `[kind llx lly urx ury extras]`). They also
put each lone mark that is a part of its own (a fraction bar, a radical sign, a
delimiter, an accent) in a tagged box at `0 0`, and the parser records each atom's
source span (`mkpone`). A walker (`mkawalk`) then turns the tagged tree into records.
`mkpath`, `mkmetrics`, `mkalign` and `mkproblems` lay out with the flag clear, so they
build exactly the boxes they built before, with no tags.

### Checked

- `%%SelfTest: mkatoms-is-mkpath-cut-into-atoms`: three formulas (a fraction with a
  root's index, `\left \right` with limits, primes, `\binom`, `\vec`, a matrix,
  `\boxed`, `\overbrace`, `\not`, `\text`) under three option sets (clean with a seed,
  default with no seed, `/Irregular 2` with `/Slant` in text style). It runs under a
  scaled, turned CTM, with an unrelated `mkpath` between `mkatoms` and drawing the
  records, and checks that the records' path equals `mkpath`'s element by element.
  It also draws each record alone, last first, and joins them, and checks that
  `mkatoms` leaves the current path alone.
- `%%SelfTest: mkatoms-names-the-parts`: the kinds and parents of a fraction, a root
  with an index, scripts and a leading minus, and `\left \right`. It also checks
  `/Tex` and `/Name`, that the top-level boxes agree with `mkmetrics`, that cells
  have their row and column, that accents and frames are parts, and the operand guards.
- A record moved by the CTM (`37 -11 translate 1.5 1.5 scale`) draws the same path in
  its own user space, with or without a `/Seed`: the wobble does not re-roll
  (`mkatoms-names-the-parts`). The same block checks that `/Tex` keeps whole UTF-8
  characters (`α^2`, `≤`, `β`).
- `tests/mathkit.rs`, `mkatoms_paints_the_same_pixels_as_mkpath`: the 14-formula test
  set plus 8 formulas covering what it lacks (every spacing command, `\tfrac` and
  `\dfrac`, every accent, both braces, `\substack`, `\overset`, `\underset` and
  `\stackrel`, `\not`, `\big`, `\pmod` and `\bmod`, `\int`, `\iint`, `\oint`, `\prod`,
  `\limits` and `\nolimits`, `cases`, `bmatrix`, `\left\{ ... \right.`). It strokes
  each formula, with a seed and clean or with no seed and default irregularity, under
  a scaled, turned CTM. The page's bytes are identical to `mkpath`'s when the records'
  paths are stroked once, and within 32 pixels when each record is stroked on its own.
- Mutation checks, each failing the identity tests: a fraction bar dropped from its
  record; a `/Path` that does not restore the call's state (the unrelated `mkpath` in
  between then changes it); an offset summed out of order.
- `mkpath` is unchanged: `scripts/identity_check.sh --loader lib/mathkit.ps` renders
  every example and gallery piece that loads mathkit byte-identical to `main`.

### Not done (follow-ups)

- `mkalign` lines cut into atoms (a derivation's lines, each with its own records).
- Exposing the records through `pscat::chalk` (and so pscat-mcp's `chalkboard_math`):
  the Rust driver renders a board and returns image bytes, and it lays every board out
  with `mkalign` (`src/chalk.rs`). So it needs the `mkalign` follow-up above first,
  then a structured result type and a PostScript-to-JSON step. It is not a cheap add.
- `/Tex` for parts: a `/frac-num` or a `/sup` has none (its atoms do). A host that
  wants the numerator's source joins its children's.
