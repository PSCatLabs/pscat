## CIEBasedDEF and CIEBasedDEFG (issue #1274, 2026-12-04)

The rest of #1274, after `CIEBasedABC` and `CIEBasedA` (#1698, `notes/1698-cie-abc-a.md`) and their use
inside other spaces and by `shfill` (#1731, `notes/1731-cie-alternates-patterns-shadings.md`). Both table
spaces stopped with `undefined`; they now run everywhere the ABC spaces do: fills, images, an Indexed base,
a Separation or DeviceN alternate, a Pattern base, a shading's space and a shading pattern. Everything below
was measured on Ghostscript 10.07.1, and gs's own source (`psi/zcolor.c`, `psi/zcie.c`,
`base/gsicc_create.c`, `base/gsciemap.c` at tag `ghostpdl-10.07.1`) was read to explain what the probes
showed. `tests/data/level3_features.txt` lists both families as `present`.

### The conversion: gs's grid, not the PLRM's stages per colour

The PLRM's pipeline for `CIEBasedDEF` is: clamp to `RangeDEF`, `DecodeDEF`, clamp to `RangeHIJ`, look the
table up, map its bytes onto `RangeABC`, then the `CIEBasedABC` stages. gs does run those stages, but only
at the nodes of a grid: `gsicc_create_defg_common` always "mashes" the space into one ICC lookup table
(the branch that would keep the table as it is ends in `|| 1`). The grid has `max(9, dimension)` nodes along
each axis, evenly over `RangeDEF(G)`; each node's XYZ is kept in 16 bits (clamped to `1 + 32767/32768`);
lcms interpolates it tetrahedrally, and for `CIEBasedDEFG` linearly along the first input between two
tetrahedral lookups. So between nodes a colour paints as the grid interpolates it, not as the PLRM's
stages give it: with `DecodeDEF {3 exp}` over an identity table, 0.3 paints 48 in gs, where the stages
alone give 46 (the grid's straight line between the nodes at 0.25 and 0.375).

pscat builds the same grid (`cie::Grid`, at `setcolorspace`, once the procedures are sampled), each node
through the PLRM's stages (the table looked up multilinearly, as gs's `gx_color_interpolate_linear` does),
and interpolates it as lcms does. Measured against gs on smooth tables at 20 colours off the nodes:

| model | largest channel difference from gs |
|---|---|
| the PLRM's stages for each colour | up to 8 levels on a smooth table, 56 on a random one |
| gs's grid, interpolated trilinearly | up to 5 on a smooth table, 60 on a random one |
| gs's grid, interpolated tetrahedrally (pscat) | at most 1 to 3 on a smooth table, 6 on a random one |

The issue's acceptance check, a swatch chart per space beside gs with the difference listed:
`notes/1274-swatches.png` (20 colours of a smooth DEF and a DEFG space; every swatch within 1 level).

The conversion after the grid (XYZ at the space's white, Bradford to D50, the sRGB matrix and curve) is
#1698's. gs applies its chromatic adaptation as the table's matrix, as for ABC; a D65 space differs from gs
exactly where its ABC form does (#1698's clipping deviation). A DeviceN space naming the four process
colorants over a DEFG alternate, `/All` over one, and an image through a DeviceN space over one go
through the CIE space, not a CMYK shortcut (1, 0 and 3 levels off gs).

### Sampling, counts and the cache

`DecodeDEF(G)` is sampled like the other procedures (512 calls over `RangeDEF(G)`), first: gs calls them
G, F, E, D, then N, M, L, then C, B, A. Counts pinned against gs (`tests/cie_def_spaces.rs`):

| what | gs 10.07.1 and pscat |
|---|---|
| DEF with all nine procedures | 4608 calls |
| DEFG with `DecodeDEFG` and `DecodeABC` | 2048 + 1536 |
| the same space again, a new array and new strings | no call |
| a table byte changed, set after another space | sampled again |
| a kept table's string changed in place, set after another space | sampled again |
| `shfill` in a DEF space, three times | 1536, then none |
| a DeviceN space over a DEF alternate, two inputs | 1536 + 1296 |
| an Indexed space over DEFG; a Pattern space over DEF | once each |

The cache key holds a copy of the table's bytes, shared with the space (`Spec::copy_table`); a space is
found again by comparing them.

### Checking: two stages

gs checks a CIE dictionary twice: its `validate` function, then the reading of each parameter as the space
is set (`ciedefspace`, `cie_abc_param`, `cie_table_param`). Each catches different things, so the error
of a dictionary with two faults depends on which stage sees each. `cie::parse` now does both, for all four
families:

- **First stage:** `WhitePoint` (required: `undefined`; X and Z at least 0, Y exactly 1), the ABC (or A)
  keys, the LMN keys, `BlackPoint`'s form, then the `Table` (required: a `rangecheck`), `RangeDEF(G)`,
  `DecodeDEF(G)`, `RangeHIJ(K)`. Every number past +-10000 is a `limitcheck` (gs's `MAX_CIE_RANGE`; this
  applies to the ABC and A spaces too, which #1698 missed). A null value is skipped, except `RangeDEF`'s
  (gs's null test reads the wrong variable there: a `typecheck`). DEF's Table dimensions are compared as
  reals here, each above 1; DEFG's must be integers.
- **Second stage:** a null value is a `typecheck`; a packed array where gs wants a plain one (the Table, its
  arrays, a `Decode` array) a `typecheck`; a `WhitePoint` X or Z of 0, or a negative `BlackPoint`, a
  `rangecheck`; a Table dimension that is not an integer a `typecheck`, one past 65535 a `rangecheck`; then
  every array and string of the table.

`tests/cie_def_spaces.rs` runs every ordered pair of 60 (DEF) and 61 (DEFG) failure kinds through gs and
pscat (3250 and 3343 programs) and requires the same error. CI runs gs 10.06.0: its `validate`
functions for these spaces differ from 10.07.1's only in checking that each DEFG row is an array before
reading it (10.06.0 then fails in `array_get`, also a `typecheck`), so the same answers are expected. One
paint difference did show on CI: 10.06.0 paints a `CIEBasedDEF` image with no `Decode` differently (109
levels off at a pixel); 10.07.1 and the PLRM take the components' ranges, and so does pscat, so that image
is compared with gs through an explicit `Decode` and the default pinned against it in pscat alone; while writing it, the same was done for the ABC
and A families (1367 and 1095 programs): no difference in any of them.

### Deviations from gs

| | gs 10.07.1 | pscat |
|---|---|---|
| a table whose dimensions differ, one of them above 9 (`[2 17 2 ...]`) | the grid's nodes are placed by the first dimension's count on every axis, which scrambles the colours (measured: up to 162 levels off pscat's; a model of the scramble matches gs to 3) | each axis's nodes placed by its own count |
| a correct DEFG table with more rows than columns (`[3 2 2 2 ...]`) | `rangecheck` (its first stage reads element `i` of the `i`th array) | taken. An array of the wrong length is still that `rangecheck` |
| a space equal to the one in force except in its table, after a zero byte | taken for the space in force (it compares strings with `strncmp`): nothing changes | the new space |
| a space whose dictionary hashes like one gs made before (a null key hashes as an absent one) | its second stage is skipped, so a null `DecodeDEF` passes | checked every time: a `typecheck` |
| a DEFG table of more than 2^20 strings (`NH x NI`) | checked and copied as far as memory goes | `limitcheck` before the walk: rows that share one array make the walk far longer than the memory |
| a `noaccess` Table array | `invalidaccess` | taken (pscat's arrays carry no access flag); a `noaccess` string is `invalidaccess` in both |
| a procedure that leaves extra operands | every call's result collected on the stack first | the top operand of each call (as #1698) |

### Limits

Checking a table walks its strings (in both stages); the walk is counted and charged a step per 64
strings whether or not the space is good (`ops::color::parse_cie`; a DEFG table's strings are capped,
above). Before anything is copied or built, `find_cie` asks the memory cap for the table copy, the grid (`3` floats
a node) and the curves with the cache key (`Spec::space_bytes`), and charges the table copy a step per KiB
and the grid a step per 64 corner reads (`Spec::grid_steps`; a node reads `2^n` table entries). Finding a
space again charges the table comparison a step per KiB, after each kept space it is compared with. The
grid's build looks at the clock every 4096 nodes (its steps were charged before it began). Each charge was mutation-checked: without it its
test fails (`building_the_grid_and_copying_the_table_are_charged`, `finding_a_table_again_is_charged`,
`a_step_limit_stops_a_big_grid_before_it_is_built`,
`checking_a_table_is_charged_even_when_the_space_is_refused`, `a_time_limit_stops_a_grid_while_it_is_built`,
and in `tests/cie_spaces_memory.rs`
`a_grid_too_big_for_the_cap_is_refused_before_it_is_built`). The grid's allocation is fallible (a
`limitcheck`), so a table whose grid cannot exist (gs would fail its allocation too) is an error, not an
abort. The image fuzz recipe sets both spaces now.

### Size

The slim wasm build (`scripts/build_wasm.sh`): 14,236,036 bytes before, 14,235,415 after (621 bytes smaller; the new code is in it: `RangeHIJK` is among its strings).

### Proposed follow-ups

- A Separation space's tint transform sampled at `setcolorspace`, as gs does (from #1731, still open).
