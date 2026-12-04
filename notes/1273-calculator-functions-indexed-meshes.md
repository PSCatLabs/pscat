## Calculator functions, per-leg Range and Indexed meshes in `shfill` (issue #1273, 2026-12-04)

The issue asked for FunctionType 0 and 4, Indexed and Separation colour spaces, the array-of-functions form and
per-leg `/Range`. Re-measured on main against Ghostscript 10.07.1 first: FunctionType 0 (#1039), the
array-of-functions form (#1039) and Separation (#1654) already ran. Three things gs takes that pscat did not:

1. **FunctionType 4** (a PostScript calculator function, a PDF/gs extension: PLRM Table 3.12 lists 0, 2 and 3). It
   was a `rangecheck`. `pdftops` and `ps2write` write it.
2. **A stitching leg's own `/Range`**: ignored; only the top-level function's was applied.
3. **Indexed** as a shading's `ColorSpace`. gs gives `typecheck` for every type with a `/Function` (types 1 to 3 always
   have one; the PLRM forbids it there), and takes it on a mesh (types 4 to 7) without one. pscat gave `typecheck` for
   all. This is #1673's item 3.

### What gs does, measured

- **FunctionType 4** keys: `/Domain`, `/Range` and `/Function` (a procedure), all required (`rangecheck` when missing
  or malformed, a reversed pair included). The procedure's elements: numbers, booleans and the calculator operators,
  procedures only before `if`, `ifelse` and `repeat` (gs takes `repeat`, as for tint transforms). A literal name, a
  non-calculator operator (`def`), or a procedure not followed by one of those is `rangecheck`; a string, `null` or a
  non-procedure `/Function` is `typecheck`; a name gs does not find is `undefined`, one bound to a procedure
  (`showpage`) `typecheck`. `bind` and `true setpacking` are fine.
- **Evaluation**: inputs clamped to the Domain; the top `n` results are the outputs, clamped to the Range. An
  evaluation that fails (too few results, a boolean result, `0 div`) gives 0 for every output, *not* clamped into the
  Range (`/Range [0.5 1 ...]` with `{ pop }` paints black). gs has no cap on operations: 2000 of them paint fine.
  **Correction (after the merge):** that 0 is not a gs rule. gs leaves its colour buffer as it was when an evaluation
  fails, so what it paints is undefined. gs 10.07.1 happened to give 0. gs 10.06.0 (CI's, Ubuntu 26.04) paints the
  previous shading's colour (`28 56 112` after a shading of `0.11 0.22 0.44`), and a lone failing shading came out
  different in 3 of 100 runs. That failed `ghostscript_paints_the_same` on PR #1749. pscat keeps 0, its own
  deterministic choice, pinned by `a_failed_evaluation_paints_0` and not against gs.
- **Domain**: a shading `/Domain` reaching past the function's own is `rangecheck` (types 0, 2 and 4 alike; a Type 1
  shading's too).
- **Indexed mesh**: a vertex's value is floored and looked up (0.6 is entry 0, 3.99 entry 3); a floor past
  `0..hival` is `rangecheck` (gs's null device decodes no colours, so `-dNODISPLAY` reports nothing; measure painting).
  The mesh blends the entries in the base space: a red-to-yellow edge is orange, not a run through the green and blue
  entries between, and a CMYK base blends in CMYK (cyan to black's midpoint is `68 86 96`, not the RGB average).
  Packed data with a `/Decode` and types 5, 6 and 7 behave the same.
- **Per-leg Range**: applied, at any level.

### How pscat does it

- `PsFunction::Calculator`: the procedure compiled by `tint::Calc::compile_function` (the same compiler tint transforms
  use, now returning gs's error classes) and run by `Calc::eval_function` with no 0..1 input clamp and any number of
  outputs. A procedure is compiled once per shading by array identity (`CALC_DATA`, as `SAMPLE_DATA` shares sample
  bytes), and a shading may hold at most 65536 elements of calculator procedures (`limitcheck`).
- An axial or radial ramp is 64 uniform samples, then refined (`refine_stops`): a gap whose colour is more than
  half a level off the blend of its ends at a third or two thirds of the way is split there, down to 1/8192 of
  the axis and up to 1024 stops. It looks at the golden section of each gap, not its midpoint or thirds: a wave whose
  cycles fit the 64-sample grid reads as its mean at every sample and at those points (Codex rounds 2 and 3: 63 and
  189 cycles of a sine painted flat gray), never at an irrational fraction. A wave finer than the 1024 stops can hold
  (189 cycles on a 400-pixel axis) keeps its range but not gs's exact pixels. Without it a step
  function smeared over 6 pixels at 400 px and a ten-cycle sine wave was 16 levels off gs. Only ramps with a calculator
  function are refined, so every existing render is unchanged. SVG and PDF are written from the same stops, so all
  three outputs agree (`a_calculator_ramp_agrees_in_png_svg_and_pdf`: PNG, resvg's raster of the SVG, gs's raster of
  the PDF). A Type 1 shading evaluates the function per pixel; its PDF copy samples it on the 65x65 grid #1039 uses.
- `PsFunction::Ranged` wraps a type 2 or 3 function that has its own `/Range`; such a function never takes the exact
  piecewise-linear fast path.
- `CsKind::Indexed` (device bases only) is parsed as `setcolorspace` checks it; `parse_shading_dict` refuses it with
  `typecheck` where gs does, and `mesh::parse` turns it into a lookup at each vertex (`Reader::colour`) with the base as
  the mesh's space.

### Limits

- Each calculator operation is a step, counted into `mesh`'s pending-work pool (`mesh::spend_steps`), so it is charged
  whether `shfill` succeeds or fails. `build_stops` looks at the limits every 64 samples, before every refining split
  and before it returns; a Type 1 layer looks at them every row when a calculator drives it.
- A Type 1 layer also looks after its last row, and with PDF recording on, the PDF copy's 65 x 65 samples of a
  calculator function are made under the limits before anything is painted (`FunctionShading::prepare_pdf`, for
  `shfill` and for a shading pattern), a look each row (Codex round 1: both ran past a step limit before it was
  noticed). Within a row, the layer looks every 64 pixels (Codex round 3: an 8000-pixel row ran 240 million
  operations past a limit of 1000 steps).
- Compiling is a step per 64 elements, and the compiled list is asked of the memory cap first.
- A sampled function's `/DataSource` copy (#1039) is now a work unit a byte and asked of the memory cap before it is
  made (`tests/shading_functions_memory.rs` watches the heap's peak).
- Mutation-checked: removing the operation charge, the compile charge, the sample-copy preflight or the per-row look
  each fails a test. The final look in `build_stops` is covered by the looks before each refining split, so removing it
  alone fails nothing; it stays as the last look before return.

### Parity (pscat against gs 10.07.1, `tests/shading_functions.rs`)

| Case | Worst | Note |
|---|---|---|
| calculator ramp, 400 px | 3 levels | gs takes a pixel's colour a little off its centre, as for every axial |
| calculator step, 400 px | 0 | hard edge at 200 in both |
| ten-cycle sine, 400 px | 3 levels (last column 9) | gs reaches the end colour in the last column |
| failed evaluation | not compared | gs's colour is undefined there (above); pscat paints 0 |
| per-leg Range | 2 levels | |
| calculator leg, function array | 3 levels | |
| sampled ramp (FunctionType 0) | 4 levels | as before #1273 |
| calculator radial, hard rings | 20 edge pixels | the same as the rings made by a stitching function |
| calculator Type 1 | 6 levels | at the Domain's edge |
| Indexed triangle / lattice | 243 / 242 edge pixels | exactly as the same mesh in DeviceRGB; inside, within 3 |

Pscat's Indexed meshes paint byte for byte what the same mesh with the entries as vertex colours paints, in every
type and base (`indexed_meshes_paint_their_entries`). The 41 verdicts in `CHECKS` match gs.

### Left out (documented)

- Indexed over a DeviceN, Separation or CIE-based base in a shading: `typecheck` (gs takes them).
- A shading `/Domain` past a type 0 or 2 function's own: gs refuses it, pscat clamps (unchanged).
- gs's `undefined` (unknown name) and `typecheck` (name bound to a procedure) in a calculator procedure are
  `rangecheck` here: the parser has no dictionary stack.
- More than 65536 operations in one evaluation paints 0 (gs has no cap).
- Sampled `/Order 3` is still linear (gs is cubic), as #1039 left it.
