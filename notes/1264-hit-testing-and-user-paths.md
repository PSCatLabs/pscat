## Hit testing and user paths (issue #1264, 2026-11-27)

`infill`, `ineofill`, `instroke`, `inufill`, `inueofill`, `inustroke`,
`uappend`, `upath`, `ufill`, `ueofill`, `ustroke`, `ustrokepath`, `ucache`
and `setbbox` were undefined (the 2026-11-18 completeness audit). They are
operators now, in `src/ops/upath.rs`, each case pinned against gs 10.07.1 in
`tests/upath.rs` (182 programs, re-run through gs where it is installed).

**Left for follow-ups:** `stroke` and `ustroke` painting is not priced before
the stroker (`stroke_limited` is not grouped), and `setbbox` is not enforced by
`rectfill`/`charpath` nor carried through `flattenpath`/`reversepath`. The
region forms of the hit tests and encoded user paths, first left out, are the
second slice (below). `ucache` is a no-op, as in gs.

### What a user path is

An array (literal or executable, packed or not) of numbers and the operators
`moveto lineto rmoveto rlineto curveto rcurveto arc arcn arct closepath`,
led by `[ucache] llx lly urx ury setbbox`. The operators are executable names
or operator objects (a `bind` makes them those); a literal name is a
`typecheck`, as in gs. Anything else, a wrong operand count, a `ucache` that
is not first, a second `setbbox`, an empty array: `typecheck`. `arcto` is not
one of them.

`setbbox` is a real operator, as it is in gs: the box is a property of the
current path (`PsPath::bbox`), kept in device space, rounded outward onto
gs's 1/256 grid (`0.001 0.001 10.001 10.001 setbbox pathbbox` is `-3 -3 2564
2564` in 256ths) and then widened by 3/256 on every side; a point added past it is a `rangecheck`, compared in 1/256 steps
like gs's fixed-point path; `pathbbox` answers it; `newpath` forgets it and
`grestore` gives back the one `gsave` kept. The operator joins the path's own
points and any box already set; a user path's own box does not, so
`50 50 moveto { 0 0 10 10 setbbox 50 5 lineto } uappend` is a `rangecheck`.
Enforced by `moveto`, `lineto`, `rmoveto`, `rlineto`, `curveto`, `rcurveto`,
`arc`, `arcn`, `arcto` and `arct` (the last three whole or not at all); the
builders besides these are the third slice below.

`uappend` runs the array as those operators, against a path that has lost
its current point (a user path starting with a `lineto` is a `rangecheck`, not
`nocurrentpoint`), and keeps the box only while it runs. It also takes away a
pending lone `moveto`, as gs does, even for a user path that is a box alone
(`1 1 moveto { 0 0 10 10 setbbox } uappend` leaves no path element, the
current point 1, 1, and a `lineto` after it is `nocurrentpoint`;
`PsPath::can_extend`). Any failure, a
limit included, takes everything it added back (`PsPath::mark`/`rollback`,
which also undoes a `moveto` that overwrote a trailing `moveto`).

`upath` writes the current path as such an array of executable names: the
`pathbbox` as `setbbox` (the empty path is `0 0 0 0 setbbox`), a
`moveto` put back before a `lineto` or `curveto` that follows a `closepath`,
as `pathforall` shows it, `ucache` first for a `true` flag.

`ufill`, `ueofill`, `ustroke` and the in-operators run the user path on a path
of their own, swapped for the current path and swapped back, and the CTM too
(`ufill` is `gsave newpath userpath uappend fill grestore`). The matrix of
`ustroke`, `ustrokepath` and `inustroke` is the top operand when it is an
array of six numbers (any other array is a user path, as gs reads them), and
shapes the pen as `matrix concat` after the path is made; `inustroke`'s
point is in the space the operator was called in. `ustrokepath` keeps the
outline. A singular CTM strokes nothing.

### Hit tests

`x y infill` is true when pscat's own `fill` would paint the device pixel the
point falls in (`floor` of its device coordinates), whatever the clip, the
page and `nulldevice` say, and without painting. The implementation is the
area-coverage rasteriser `fill` uses (`coverage::rasterize_limited`), on a
1 x 1 mask with the path shifted so the pixel is at the origin, after the
subpaths that cannot reach the pixel are left out (`PsPath::near`: a closed
subpath's winding is zero outside its box, so this is exact for fills). A
pixel the path covers by less than about half of 1/255 (coverage rounds to the
nearest byte, so it comes to nothing) is not painted by `fill` and is not a
hit. `instroke` strokes the subpaths that can reach the pixel (the pixel grown
by half the widest pen times the miter limit or a square cap's corner) with
tiny-skia's stroker, the way `strokepath` does, a group of subpaths at a
time, and fills the outline nonzero. `Gfx::stroke_path` became
`stroke_outline_of(&PsPath)` for it.

gs agrees on every probe pinned in the tests, with stroke adjustment off
(`false setstrokeadjust` in the test prelude). With it on, which is gs's
default, gs moves a stroke's edges to pixel boundaries and also answers for
the pixel an edge only touches (`30 8 instroke` on a 4-wide line at y 10 is
true in gs, false in pscat, which does not adjust). A zero-area fill (`10 10
moveto 20 10 lineto closepath`) is a hit in gs and nothing here: `fill`
paints nothing for it either.

### Limits

Every loop over user data is polled, charged or priced before it runs
(`FLATTEN_POLL` = 4096 segments, a step per 1024):

- `near` scans every segment (polled, the whole count against the step limit
  at the end), and the hit test returns that count as work. Every copy asks
  the heap first (Codex, PR #1460): `near` for each subpath it keeps, `groups`
  for each piece it hands to the stroker, `to_skia_shifted` for the builder it
  makes (at its final size) and the shifted copy of a stroke outline. A refusal
  leaves the operands, the path, the CTM, the graphics state and the `setbbox`
  box as they were (`tests/limits_memory.rs`, which watches the heap while the
  operator runs).
- The rasteriser looks at the limits as it flattens and lays edges, as in
  `fill`.
- tiny-skia's stroker and dasher cannot be stopped. Each group handed to
  them is priced first (`Gfx::stroke_cost`: a line 8 units, a curve 64, a
  dash 2, and a dash count made from the path's length over the pattern's
  period, so a tiny pattern on a long path is millions of dashes; the heap
  the outline can take, 256 bytes a line, 1 KiB a curve, 128 a dash; measured
  on 2,000 segments, the finished outline is 64 bytes a line and 210 to 511 a
  curve, with the stroker's copy before it about as much again) and held
  against the step limit and the heap cap. A group is about 32,768 units.
  What a group made, not what it was priced at, is charged as well: the
  outline's elements in steps and against the heap, before the outline is made
  into a path and kept (Codex, PR #1460: a curve of 1e6 under a dash of 1e9 is
  priced at 68 units and makes 5,119 elements, a pen 1e6 wide on a curve of 1e8
  is priced at 64 and makes millions), so the sum over the groups is bounded
  though one call may overshoot its estimate. The per-curve price stays fixed:
  how many elements tiny-skia's stroker makes for one curve depends on the pen
  width, the curve's extent and the stroker's own limits in ways that do not
  reduce to a formula this code could trust (the two programs above differ by a
  factor of 500 in output for the same price), so a better guess would only
  move the failure. The single call that overshoots has already made its outline
  by the time it is charged, which is the open part of the limit.
  `strokepath` and `ustrokepath` do the same, a group at a time
  (`stroke_path_limited`, the outlines joined in order; `strokepath` had no
  limit before), polling and pricing between groups. What stays open: the
  time of one stroker call on one subpath of very many segments or curves,
  which is priced but not interruptible.
- `uappend` asks the heap cap for 64 bytes an element before it starts, looks
  at the limits every 4096 elements, and charges an arc by its segments
  (`arc_apply`, as `arc` does). `upath` asks for ten objects a segment first
  and polls as it writes.

Tests: `tests/upath.rs` (gs pins, a render agreement check of `infill` and
`instroke` against `fill` and `stroke`, far subpaths), the `issue_1264`
module of `tests/limits.rs` (a million segments, a million move/close-only
subpaths, huge curves, a long user path, a ten-turn arc, the stack and path
and CTM left alone), and unit tests in `src/gfx.rs` (`near`'s polling over
move/close-only subpaths, `groups`, rollback, stroke pricing).

### Deliberate differences from gs

Each program is pinned on both sides in `tests/upath.rs` (`DEVIATIONS`).

- **Curved hit tests (S3).** `newpath 10 10 moveto 20 35 30 5 40 30 curveto
  closepath 15 19.5 infill` is `true` here and `false` in gs (default
  flatness); `1 setflat newpath 50 50 20 0 360 arc closepath 2 setlinewidth
  43.5 29.5 instroke` likewise, and `100 setflat` turns gs's answer to `true`
  and changes nothing here. gs tests the curve as it flattens it for `setflat`;
  pscat tests what its own `fill` and `stroke` paint, and does not follow
  `setflat` (it never has). That agreement is the design.
- **Singular matrix, `ustrokepath` (S4).** `newpath 2 setlinewidth { 0 0 100
  100 setbbox 10 10 moveto 20 10 lineto } [0 0 0 0 0 0] ustrokepath pathbbox`:
  gs gives a one-pixel outline (y 9.5 to 10.5), pscat the hair of 0.1 device
  pixels every thin stroke gets (y 9.949 to 10.051). The hit tests treat a
  singular CTM as drawing nothing, as gs does.
- **Arc control points (S5).** `{ 0 0 100 100 setbbox 50 50 20 0 90 arc }
  uappend` has two control-point coordinates one 1/256 from gs's (15628, not
  15627, in 256ths); the plain `arc` operator is the same. gs rounds the path
  to a 1/256 grid after computing the curve, pscat does not.
- gs drops a current path that lies outside a user path's box when it is
  appended; pscat keeps it.
- (The first slice recorded `flattenpath`, `reversepath`, `rectfill` and
  `charpath` as differing from gs over `setbbox`. That was mis-read: the third
  slice measured each, and what differs is listed below.)
- `executeonly` and `noaccess` do not exist for arrays here, so gs's
  `invalidaccess` on a user path with them has no counterpart.

## Region hit tests and encoded user paths (issue #1264, second slice, 2026-11-28)

The forms that raised `typecheck` after the first slice are operators now,
pinned by 597 gs-measured programs in `tests/data/upath_region_cases.txt`
(`tests/upath_region.rs`, the layout of `tests/params.rs`; 21 differ on purpose,
listed with their reasons in `DEVIATIONS`).

### Region forms

`userpath infill`, `userpath ineofill` and `userpath instroke` take a user
path where the point goes (the top operand is an array); `userpath1 userpath2
inufill`, `inueofill` and `[matrix] inustroke` do the same under the point's
`x y`. gs answers whether the region (the aperture) shares a pixel with what the
fill or stroke of the other path paints. Read off gs:

- The aperture is the lower operand (`userpath1`, or the operand of `infill`);
  the path tested is the top one (`userpath2`, or the current path). `NEST DOT
  inueofill` is true and `DOT NEST inueofill` false.
- The aperture is always filled nonzero, whatever the rule of the test.
- Which form is read from the operand under the user path: an array means the
  region form, anything else the point form (`SQ 5 SQ inufill` is a `typecheck`).
- The path tested is built first, so its errors come first
  (`RNG BAD inufill` is a `typecheck`, `BAD RNG inufill` a `rangecheck`).
- An aperture with no current point (a box alone) is `nocurrentpoint`; with a
  lone `moveto` it is an aperture no pixel of which is painted, so `false`. An
  empty path tested is `false`.
- The clip, the page and `nulldevice` do not matter, as for the point forms.
- The aperture is made under the CTM at the call, before the matrix of `inustroke`
  is concatenated. **gs reads that matrix in the two-userpath form and then
  does not use it** (the pen, the dash and even a singular matrix change
  nothing; `2 setlinewidth 46 30 1 10 R VLINE [5 0 0 1 0 0] inustroke` is false
  in gs and the same without the matrix, true for the point form). pscat
  applies it, as the PLRM says, so those five cases are in `DEVIATIONS`.

Implementation (`Gfx::hit_fill_region`, `hit_stroke_region`,
`ink_meets_region`): the aperture is built as a path of its own (the current
path swapped out and back, on every error path, `aperture`), each side is cut
to the subpaths that meet the other's box out to whole pixels (`PsPath::near`),
and the pixels the two boxes share are rasterised, by the same area-coverage
rasteriser as `fill`, in tiles of at most 1024 x 1024: two masks and a
comparison buffer, a pixel counting when the rasteriser gives it coverage, as
in the point tests. The stroke form strokes the near subpaths a group at a
time as `instroke` does and tests each group's outline. The first tile with a
shared pixel ends it.

### Encoded user paths

A two-element array of a data array (or an encoded number string) and an
operator string is a user path wherever one is taken (`uappend`, `ufill`,
`ueofill`, `ustroke`, `ustrokepath`, every hit test, as path or as aperture).
Read off gs:

- Operator codes 0 `setbbox`, 1 `moveto`, 2 `rmoveto`, 3 `lineto`, 4 `rlineto`,
  5 `curveto`, 6 `rcurveto`, 7 `arc`, 8 `arcn`, 9 `arct`, 10 `closepath`,
  11 `ucache`. A byte from 33 to 255 means the operator after it runs 1 to 223
  times; a second count before the operator replaces the first, a count with no
  operator after it does nothing. `ucache` may come first, once, then `setbbox`
  once, then the rest; anything else is a `typecheck`. Numbers left over are
  ignored; too few are a `typecheck`. gs also takes a repeat count before the
  header's `ucache` (`<ff0b00>`, 2 to 223 `ucache`s) and pscat does not: it is
  a `typecheck` here, as two `ucache` codes in a row are in both (three cases
  in `DEVIATIONS`).
- A missing current point is `nocurrentpoint` here (it is `rangecheck` in the
  array form), and a bad operator code is `rangecheck`. The one precedence gs
  has that matters: an absolute `lineto` or `curveto` coordinate outside the
  `setbbox` box is a `rangecheck` before the missing current point is looked
  at, here too (`rlineto`, `rmoveto`, `rcurveto` and `arct` need the current
  point first, in both).
- A data string is an encoded number string: 149, a representation byte, a
  16-bit count, then the numbers. 0 to 31: 32-bit fixed point with that many
  fraction bits; 32 to 47: 16-bit, the byte less 32; 48: IEEE real; 49: real in
  the machine's order; 128 more is the same low byte first (the count too).
  A string that is short or does not start with 149 is a `typecheck`; an
  unknown representation or a length that does not hold the count (rounding
  down: one stray byte is allowed) a `rangecheck`; a NaN or infinity a
  `typecheck`. `cvx` on the pair or on a part changes nothing.
- gs, when an operator code is 12 to 32 or a repeat count outruns the numbers,
  raises the error and empties the operand stack (even what lay under the user
  path). pscat raises the error with the operands put back; six cases are in
  `DEVIATIONS` for it. A number past gs's fixed-point range is a `limitcheck`
  there and is taken here (two cases).

### Limits

- `ink_meets_region`: asks the heap for the two masks and the comparison
  buffer (3 MiB for a full tile) and 8 MiB for what the rasteriser keeps
  before any is made. The 8 MiB covers its band accumulators and the edge list
  it holds before it switches to streaming (at most 5 bytes a cell, 5 MiB for a
  tile); that list is polled, not asked of the heap, as it is for `fill`, so it
  is a bounded inherited gap, not one this slice adds. Every tile charges 1/1024
  of a step per 16 pixels of its scan (at least one unit, so 64 steps for a full
  tile), the copies it makes of the two paths and the rasteriser's own work, and
  looks at the clock, the heap and the step count before it starts; the whole
  is held against the step limit once more before the answer is pushed, so a
  call over its limit returns no answer. A box of 10^11 tiles with no shared
  pixel runs until a limit stops it, inside the operator. Boxes that do not
  overlap cost nothing.
- Encoded paths: the heap is asked for the next 4096 operators (and for the
  copy a `Vec` makes of the path when it grows) before they run, and the clock
  and step count are looked at after every 4096, a step per 1024, counting the
  operators *run*, not the bytes read, since one count byte makes 223.
- Every return of a region test, a hit found in the first tile and the early "nothing near" ones included, is held against the step limit first, so a call over its budget is refused inside the operator (Codex, PR #1514). A user path's `setbbox` no longer walks the current path (it joined a box it then threw away); the `setbbox` operator, which does join it, is charged a step per 1024 segments.
- A refused or stopped call leaves the operands (the ledger), the current path,
  the CTM and the line settings as they were; the tests assert it for every
  operator (`tests/upath_region_limits.rs`, `tests/upath_region_memory.rs`).
  The steps are asserted real: counted and in proportion to the tiles or
  operators, and each charge was deleted in turn to see a test fail.

## `stroke` pricing and `setbbox` in the other builders (issue #1264, third slice, 2026-11-28)

Nothing of the issue is left after this slice.

### `setbbox` in `rectfill`, `rectstroke`, `charpath`, `flattenpath`, `reversepath`

The issue assumed the box is enforced by `rectfill` and `charpath` and carried
by `flattenpath` and `reversepath`. It was measured, 146 programs under gs
10.07.1 (`tests/data/setbbox_builders_cases.txt`, `tests/setbbox_builders.rs`),
and the premise was half wrong:

- **`flattenpath` carries the box**, also over a path that is only the box
  (`0 0 100 100 setbbox flattenpath pathbbox` is the box; a point past it is
  still a `rangecheck`). pscat dropped it: fixed.
- **`reversepath` drops it** (the first slice's note said the opposite; its
  claim is withdrawn). pscat already did the same: pinned, no change.
- **`rectfill` does not enforce the box and leaves it standing** (path and box
  untouched), as long as the CTM is rectilinear. Under a rotated or sheared CTM
  gs builds the rectangles on the current path itself when that is empty: each
  device corner must be in the box (`rangecheck`, operands left) and the box is
  forgotten after, whether the call succeeded or not. With a current path
  (even a lone `moveto`) nothing of that happens. `rectstroke` does it for every
  CTM except in the form with a matrix operand. pscat builds the rectangles on a
  path of its own under `gsave`; `Gfx::rects_in_box` makes the same decision
  (rectilinear means the pair `kx`, `ky` or `sx`, `sy` is zero. gs tests for exact
  zeros; ours are single precision and a quarter turn leaves noise of 4e-8 (90) to
  2e-7 (360), so a pair counts when both entries are exactly zero, or both are
  nonzero and under 3e-7 of the largest entry. A shear has one entry, so one of 5e-7,
  1e-6 or 1e-9 is not rectilinear, as in gs (pinned). The two entries both at 1e-9,
  a rotation by 1e-8 degrees, and `36000 rotate` (noise 1e-5, where gs reduces the
  angle exactly) differ: four `DEVIATIONS` rows. Making `fmath::rotation` exact at
  quarter turns would remove them and moves a pixel in 6 of the 140 identity files),
  and `forget_bbox` runs
  only after a call that succeeded, so a limit that refuses it leaves the box. The
  corners are charged a step per 256 rectangles on every path out, a caught
  `rangecheck` included (a loop of caught errors is charged for its scans,
  Codex round 1 on PR #1520), and a scan over the budget is refused as that.
- **`charpath` enforces the box at the pen's advance, not on the outlines**: a
  glyph far outside a box in y is added without a word, and the `moveto` to the
  next glyph is the `rangecheck` (so is the advance of a space, and of a Type 3
  glyph, which has no outline). The outline of the glyph being drawn when the
  advance fails stays in the path, and so do the glyphs before it (gs does the
  same; counts differ since the fonts' outlines do). The operands are consumed,
  which they are in pscat too (the show frame popped them). The advance is
  `move_to_device_checked`; the Type 1 outline path went through the unlimited
  `append_path` and now through `append_path_limited` like the rest.
- **Deviation:** gs raises the same `rangecheck` for `show`, `widthshow` and
  `xshow` and for `ashow` (which leaves its operands, where `show` does not).
  pscat enforces the box in `charpath`, the show that builds a path, and not in
  the painting shows; six programs in `DEVIATIONS` record the gs line and ours.

### `stroke` and `ustroke` priced before the stroker

tiny-skia's stroker and dasher cannot be stopped, so the work is priced first
and what they made is charged before it is kept, as `strokepath` has been since
the first slice (`Gfx::stroke_limited_in`):

1. **Price, before any copy** (`stroke_cost`, now polled and giving the heap
   too): the path's segments (a line 8 units, a curve 64) and the dashes its
   length makes (2 units, 128 bytes each), held against the step limit and the
   heap cap (`check_alloc`) before the walks that drop zero-length segments, the
   pen-space copy or the skia path are made. A refusal leaves the operands, the
   path, the CTM, the line settings and the page as they were
   (`tests/stroke_limits.rs`, `tests/stroke_limits_memory.rs`).
2. **Grouped, measured.** A pen over a pixel wide is stroked as tiny-skia's
   `stroke_path` does it (dash, stroke, one nonzero fill), but here: a group of
   subpaths (about 4096 lines) at a time when the path is bigger than one,
   each group's dashed path and outline charged (`charge_made`: one step per
   1024 elements, and the heap asked for the copies before they are made)
   before it is mapped by L (pen space) and joined to the others. The strokes of
   the subpaths are independent, the joined outlines are one path, and one fill
   of it is what one stroker call paints (`a_stroke_cut_into_groups_paints_what_one_call_paints`
   in `src/gfx.rs` checks the pixels of nine pens against groups of 1 to 1500
   units, with translucent ink so a doubled edge shows). A pen of a pixel or
   less (a hairline scan) has the dasher run here, by groups, and the dashed
   path handed to `stroke_path` with no dash; a sub-pixel pen in pen space
   (`pen_hairlines`) takes the dashed pieces, its heap copies asked first and
   its flattening and walk polled. Painting groups separately would composite
   the overlaps of translucent strokes twice, so only the outlines are grouped.
3. **A look at the whole before painting**, and on the early `Ok` returns:
   `probe.check(work / 1024)` before `prepare_paint`, so a call over its limit
   paints nothing (`the_budget_is_looked_at_once_more_before_the_page_is_painted`,
   a hairline stroke whose last walk is the only thing past the limit).

`ustroke`, `rectstroke` and `ustrokepath` share the code (the last already did
for `strokepath`). What stays open, as for `strokepath`: one stroker call on one
group of subpaths, and one subpath of very many segments, is priced and not
interruptible; the per-curve price is fixed, but a curve of 1e8 under a pen 1e6
wide makes millions of segments, so the outline is charged as it comes and the
heap asked before the copies of it are made. **The outline itself is allocated by
tiny-skia before its size is known, so it is not asked of the heap first**
(#1523); and a pen of 1e10 wide panics in the rasteriser, on the base as well
(#1522, fixed since: `notes/1522-stroke-huge-width-panic.md`). Both were filed, not fixed here.

The point-form hit tests (`infill`, `ineofill`, `instroke`, first slice) had no
look at the whole before they answered either; they have it now (`hit_fill`,
`hit_stroke` wrap `_work` functions, as `hit_fill_region` does), pinned by
`the_point_form_hit_tests_look_at_the_whole_before_they_answer`.

### Where a grouped stroke can differ from one call

A path over one group (about 4096 lines or 512 curves) is cut into groups of
subpaths (`PsPath::near`, which gives every subpath its own `moveto`). Two
cases then differ from stroking the path whole, and are deliberate:

- `to_skia_for_stroke` flattens a small closed *curved* contour to 16 chords a
  curve (#169), deciding per `moveto`-to-`moveto` slice of the path. A line after a
  `closepath` with no `moveto` is in the same slice as the contour whole, and
  a slice of its own once `near` has given it a `moveto`: `50 50 moveto
  52 54 54 54 56 50 curveto closepath 300 300 lineto` under a wide pen on a
  path of 5000 other segments is flattened grouped and exact whole, a
  difference of well under a pixel. Paths under one group (nearly all) are not
  grouped and render as before.
- tiny-skia's dasher refuses a contour of more than a million dashes. A group is
  dashed on its own, but the cap is per contour, so a group changes nothing
  (checked: 201 subpaths of 50,000 dashes each, identical). The price is the
  whole path's dashes, so a dash pattern priced past the step limit is
  `limitexceeded` where it used to paint nothing (a contour past the cap) or
  paint slowly.
