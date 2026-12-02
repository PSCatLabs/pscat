## The DeviceN colour space (issue #1275, 2026-12-01)

`[/DeviceN names alternate tintTransform]` and Level 3's five-element form with an attributes dictionary were
`undefined` (the #1269 agent met `[/DeviceN [...] /DeviceRGB proc] setcolorspace` testing the BG/UCR conversion).
DeviceN now works in `setcolorspace`, `setcolor`, `currentcolor` and `currentcolorspace`, in images, as a shading's
`/ColorSpace` (`shfill` and shading patterns) and as an Indexed space's base. Everything below was measured on
Ghostscript 10.07.1 and is pinned in `tests/devicen.rs`: `ghostscript_gives_the_same_answers` runs the 173 programs
of `tests/data/devicen_cases.txt` through gs and pscat and compares the verdict and the top of the stack line for
line, and `ghostscript_paints_the_same` compares pixels for fills, images (two, three and four components), an
Indexed image, axial shadings and the special colorants. The code is `src/tint.rs`, with the operators in
`src/ops/color.rs` and the shading gate in `src/ops/shading.rs`. Keeping separations in PDF output is #1276
(0.9.0), not this.

### What gs does with the tint transform

gs keeps two forms of it, and which one a colour comes from is the whole story:

- **`setcolor` runs the procedure**, once, through the machine (gs's `%setcolor_cont`). pscat does the same with
  Separation's `PostOp::SeparationColor` continuation, so a fill gets the exact colour. The operands are checked
  before any is taken (`stackunderflow`, `typecheck`), clamped to 0..1, and extra results stay on the stack.
- **Everything else reads a function made at `setcolorspace`**: the initial colour (every component 1.0), an
  image's samples, a shading's colours and an Indexed space's entries.
  - **Calculator function.** A procedure that uses only numbers, booleans, the `FunctionType` 4 operators (by name
    or bound) and nested procedures before `if`, `ifelse` or `repeat` (gs's own extension) becomes a calculator
    function. It is evaluated exactly and the procedure is never called (`tint::Calc`, a small evaluator
    #1273 can lift). Detected in gs by reading the initial colour back: `{pop pop 0.3 0.6 0.9}` gives 0.3 exactly.
  - **Sampled function.** Any other procedure (`min`, `store`, a name of its own, `exec`, a string) is sampled on a
    grid by calling it once per point. Readback after `setcolorspace` gives 0.300007641, a 16-bit fraction.
    - **Grid size.** 512 points for one input, at most 50 per axis otherwise, fewer until points times outputs fit
      4096, never fewer than 2 (`tint::grid_size`). That is 1296 calls for two inputs over RGB, 2500 over gray,
      1024 over CMYK, and 65536 for 16 inputs. It is pinned for 1 to 16 inputs.
    - **Point order.** The last input varies fastest.
    - **Results.** Each call's top `m` results are taken and must be numbers. Too few is a `typecheck`, because
      gs's own operands lie under them. Results are clamped to 0..1 and kept as 16-bit fractions of the 32-bit
      real, so 0.9 is 58981/65535. Extras are dropped.
    - **Errors and the operand.** An error in the procedure stops `setcolorspace` with its operand still on the
      stack, and nothing is installed.
    - **Interpolation.** pscat interpolates multilinearly, gs's order 1.
  - **Input limits.** gs refuses to sample more than 16 inputs (`rangecheck`); a calculator function takes up to
    64; 65 names is a `limitcheck`.
- **A space equal by content to the DeviceN space in force is not sampled again.** gs compares the names, the
  alternate and the procedure; the colour is still reset. pscat does the same, by a bounded, charged walk of the
  four elements.
- **Special colorants.** A space whose names are all `/None` or `/All` takes its `setcolor` colour from the function
  (gs does not call the procedure there). The single-colorant `[/All]` paints `1 - tint` gray whatever the
  procedure says. `/None` paints through the tint transform (an RGB device has no separations to leave untouched).

Checks, in gs's order:

1. **Length.** Fewer than 4 elements is a `rangecheck`.
2. **Names.**
   - not an array, or an empty array: `typecheck`;
   - an element that is neither a name nor a string: `typecheck`;
   - more than 64 names: `limitcheck`.
3. **Tint transform.** Not a procedure: `typecheck` (checked before the alternate).
4. **Alternate.**
   - a device space, as a name or an array (`[]` is a `rangecheck`);
   - an unknown name: `undefined`;
   - a Separation array: `rangecheck`;
   - `/Indexed`, `/Separation`, `/DeviceN`, `/Pattern`, or an array of those: `typecheck`.
5. **Attributes dictionary.**
   - not a dictionary (`null` included): `typecheck`;
   - `/Subtype` must be a name or a string;
   - `/Colorants` must be a dictionary of colour spaces, each checked;
   - `/Process` must be a dictionary with a `/ColorSpace` (checked) and a `/Components` array; a missing one is
     `undefined`;
   - nothing in it changes what paints (gs paints through the tint transform on an RGB device, `/Colorants` too).

A sixth element is ignored.

**Images** take the space's function per sample, through the decode table, with the last cell's colour kept for its
neighbouring device pixels. **Shadings**: `shfill` and `makepattern` make a DeviceN `/ColorSpace` ready before they
parse. A calculator function is compiled at once. A procedure is sampled by a run of calls with a retry frame of
the operator under it, as the pattern gate does (#1341). The run leaves the function in a one-shot slot keyed by the
procedure object itself, which the retried operator takes, so no cache can go stale if the procedure is changed with
`put`; gs too samples again at every `shfill` (1296 calls each, measured). **Indexed**: each entry goes through the function once, at `setcolorspace`, and is kept as the alternate's
components (`IndexedTable::alt`). `setcolor` then calls nothing, as in gs.

### Deviations from gs

| | gs 10.07.1 | pscat |
|---|---|---|
| `currentrgbcolor` (and the other readbacks) in `[/All]`, `[/None]` and all-`/None` spaces | `0 0 0` (the colour is not computed for readback), though they paint | the colour painted |
| a sampled result that leaves too few results with gs's own operands under it, or an error in the procedure during sampling | the operand stack shows gs's four internal operands | it shows the call's own operands only (the cases file leaves these out) |
| a sampling procedure that pops below its inputs (`{clear 0 0 0}`) | runs all 1296 calls, then `stackunderflow` | `typecheck` at the first call |
| a calculator function that fails (too few results, a bad operand) | `setcolorspace` succeeds; the readback or the paint is `rangecheck`/`typecheck` | the colour is the alternate's zero, no error |
| out-of-range calculator results (`{pop pop 2 -1 0.5}`) | `currentrgbcolor` is a `rangecheck` | clamped, as everywhere in pscat |
| a calculator function | no cap | at most 1024 operations an evaluation (a `repeat` loop is not a colour function; past it the colour is the alternate's zero), and at most 65 536 procedure elements, nesting 32 deep (a longer or deeper procedure is sampled) |
| `[/Pattern [/DeviceN ...]]` (an uncoloured pattern over DeviceN) | accepted | `undefined`, as any non-device pattern base (unchanged) |
| Indexed over Separation | accepted | `typecheck` (unchanged; Separation has no sampled form yet) |
| DeviceN with more than 4 components in a function-based (type 1) or mesh (4-7) shading | accepted | `rangecheck` (those hold four components a colour); axial and radial take any number |
| sampled interpolation with more than 8 inputs | multilinear (2^n corners) | simplex (n + 1 corners), equal for a linear function |
| a 16-input sampled space over gray (65 536 calls) | 10.07.1 samples it; the older gs CI installs on Linux is `VMerror` (left out of the cases file) | samples it |
| `/Process << /ColorSpace 5 ... >>` in the attributes | `typecheck`; the older Linux gs also leaves the 5 on the stack (left out of the cases file) | `typecheck`, the operand alone |
| a function-based or mesh shading over a calculator-function tint transform | evaluated exactly a pixel | sampled on gs's grid first (within 8 levels of gs at 72 dpi) |
| a program that redefines an operator a calculator tint transform names (`/mul {add} def`) | the calculator function uses the built-in operator (measured: `/mul {pop pop 0.25} def` with `{mul dup dup}` reads back 1.0 after `setcolorspace`), while `setcolor` runs the procedure | the same |
| more than 65 536 names and attribute entries to check (nested `/Colorants` spaces) | walked, however long | `limitcheck` |
| after a tint transform fails in `setcolor` | `currentcolor` gives the old components | the new ones (as for Separation's tint) |
| a sampling call that clears its own operands (`{clear 0.3}`) | `undefinedresult` | `typecheck` |
| `currentcolorspace eq` the operand | `false` (a copy) | `true` (as for Separation) |
| the same-space comparison of a procedure nested more than 32 deep | compared | not the same: sampled again |
| a DeviceN mesh shading without a `/Function` in PDF output | (gs writes no PDF here) | the vertex colours blended in RGB by the reader, as for CMYK: a nonlinear tint transform differs from the raster inside a triangle |
| `1 1 setcolor` with the colour already 1 1 | does not run the procedure | runs it |
| the attribute dictionary's checks after a same-space skip | skipped with the rest | made every time |
| calculator-function arithmetic | 32-bit floats | 64-bit, rounded to 32 at the colour |

PDF and SVG: `pdf_and_svg_paint_what_the_page_paints` rasterises the PDF (hayro) and the SVG (resvg) of three- and
four-component images, an Indexed image and an axial shading, and compares them with the page: within one level, and
four for the shading.

The issue's acceptance check, a two-ink swatch grid (64 swatches of a teal and an orange ink over RGB, 144 dpi),
matches gs to one level: [`1275-devicen-swatches.png`](1275-devicen-swatches.png), gs left, pscat right.

Pixels: fills and images agree with gs to one level, and a sampled image to two (gs rounds its interpolation in
fixed point). Shadings agree to four levels at 72 dpi, gs's own smooth approximation, as for a device space. All
comparisons use an RGB alternate: a CMYK alternate differs as every CMYK colour does (gs converts through its ICC
profile; #1276).

### Limits

- **Checking the space.** Colorant strings are compared in place (never copied: 64 copies of a 16 MB string were
  a gigabyte under any cap). The names and attribute entries read, nested `/Colorants` spaces included, are counted
  as they are read and refused past 65 536 (`limitcheck`). gs has no such cap: a dictionary of DeviceN spaces of
  dictionaries of them takes it minutes. They are charged a step per 64, as is the same-space comparison (bounded at
  65 536 elements and 32 deep).
- **The calculator compile** charges the top level's length before it reads the procedure, and the elements read
  after, a step per 64. It reads them in place (no copy) and gives up past 65 536, so its list is bounded.
- **The sampled table** is asked of the memory limit before the run starts (`check_alloc`, at most 1 MiB for 16
  inputs over CMYK). The calls are charged step for step by the machine like any procedure.
- **An Indexed conversion** charges its calculator operations as it goes, a step each, polling every 64 entries.
  Over a sampled function, it runs when the sampling run finishes (outside any operator), so `setcolorspace`
  charges it up front: the entries times the corners each evaluation reads.
- **The same-space test** compares with a deep copy of the space's first four elements, kept when the space was
  sampled (bounded at 65 536 elements, charged, and asked of the memory limit). The operand itself can be changed in
  place and set again, and must then be sampled again.
- **An image's cells.**
  - Each cell the data reached is converted once, before the image is painted, not once a device pixel. A cell no
    data reached reads all-zero samples and shares one colour, so the table and the work follow the data, not the size
    the image declares: a 2^31 x 2^31 image with four bytes converts two cells, and an image under `nulldevice` or a
    singular CTM converts none.
  - The table's size is asked of the memory limit first, and reserved without a panic.
  - The function's work (calculator operations; a sampled function's corners) is held against the step limit and
    the clock every 1024 cells, and charged when the image is done.
  - A page-sized 1024² image whose tint transform runs 1000 operations a colour stops at once under `--max-steps`,
    and at 2 s under `--max-time 2`; before this it ran 6.5 s.
- **Axial and radial shadings** run a calculator function exactly at their stops; the operations are counted and
  charged, a step each, before anything is painted (under `nulldevice` too).
- **Shadings that colour each device pixel** (types 1 and 4 to 7) take a calculator function sampled on gs's grid,
  charged a step an operation and polled every 64 points, so a pixel costs only the interpolation. Axial and radial
  shadings evaluate it exactly at their stops, a bounded number.
- **Tests.**
  - Each limit test sets one and asserts `steps_used() > 0`: the sampling run, the Indexed conversion, the compile,
    the image and the function shading.
  - Mutation-checked: deleting the Indexed charge, the compile charge, the image's poll and charge, the data-bounded table, the `nulldevice` skip, the shading's
    sampling poll, the walk cap or the table's `check_alloc` fails its test.
  - Memory tests (`tests/devicen_memory.rs`, one test at a time): the table is refused under a small cap, and a
    16 MB string colorant is not copied.
  - The review repros are tests: the 100 000-deep comparison (`a_deep_procedure_is_compared_without_deep_recursion`)
    and the colorant fan (`a_fan_of_nested_colorant_spaces_is_refused_not_walked`).
- **Cost class.** `setcolorspace` keeps its class in `tests/data/operator_cost_classes.txt`; the conformance test
  passes.

### Sweep and gaps file

No sweep file uses DeviceN, so the rate does not move (29 of 42 before and after on #1611's base, 34 of 42 after on #1603's): see `notes/1280-corpus-sweep.md`. `tests/data/plrm_operator_gaps.txt`
is unaffected (DeviceN is a colour space family, not an operator).

### Proposed follow-ups

- **Separation `/None` and `/All`.** Separation `/None` should never mark and `/All` should paint `1 - tint` gray, as
  gs does. pscat paints both through the tint transform: wrong output on realistic input, since Illustrator's
  registration colour is `[/Separation /All /DeviceCMYK {dup dup dup}]`.
  - gs png16m, `0.5 setcolor`: `/None` leaves the page white, `/All` is (127, 127, 127).
  - pscat gives the procedure's (255, 0, 255) and (0, 255, 255).
- **Separation images through the tint transform.** Today they are `1 - tint` gray (`ImageColor::SeparationApprox`).
  The sampled form here (`tint::Run`, 512 points) is what gs uses, so a Separation image could go through it. This
  is wrong output on realistic input.
- Indexed over Separation and Pattern over DeviceN, sharing the same function form.
- `#1273` can reuse `tint::Calc` for `FunctionType` 4.
