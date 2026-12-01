## Colour reproduction: black generation, undercolor removal, colour rendering (issue #1269, 2026-12-01)

`setblackgeneration`, `currentblackgeneration`, `setundercolorremoval`, `currentundercolorremoval`,
`setcolorrendering`, `currentcolorrendering` and `findcolorrendering` were `undefined`
(`matplotlib_usetex_rotation` stopped at `currentblackgeneration`, and the Adobe Illustrator prolog's
`get_gstate` reads it and `currentundercolorremoval` once #1602 lets it past `/Generic /Category findresource`).
Everything below was measured on Ghostscript 10.07.1 (`gs_lev2.ps` and `gs_init.ps` read for the PostScript parts) and
pinned in `tests/colour_reproduction.rs`; `ghostscript_gives_the_same_answers` runs 975 programs
(`tests/data/colour_reproduction_cases.txt`) through gs and pscat and compares the verdict and the top of the
operand stack of each, line for line.

### Do they change the output? No pixel; one readback

On gs's `png16m` a fill, an RGB, a CMYK, an HSB and a gray colour renders **byte-identically** (same md5) under any
black generation (BG), undercolor removal (UCR) or colour rendering dictionary (CRD): the device is RGB and the
CMYK-to-RGB direction never uses them. pscat's output is RGB, so it matches (`no_function_or_dictionary_changes_a_pixel`).

They do change one thing both gs and the PLRM define: **RGB to CMYK**, which in pscat is what `currentcmykcolor`
(and `currentcolor` in a CMYK space) reads back for a colour that is not natively CMYK. Per the PLRM, `k = BG(min(c, m, y))`
and each of `c m y` is reduced by `UCR(min(c, m, y))` (the original minimum, not `k`) and clamped to 0..1, so a negative
removal adds ink. gs does this for every colour that converts from RGB: `setrgbcolor`, `sethsbcolor`, Indexed with an RGB
base, Separation and DeviceN with an RGB alternate. A gray (`0 0 0 1-g`), a Separation over gray and a colour set as CMYK
are not converted and BG/UCR do not touch them. The initial `{pop 0}` for both gives `1-r 1-g 1-b 0`, exactly what
`Gfx::cmyk` always returned, so with neither set (the default `None` in the graphics state) nothing is computed.

The conversion happens when the colour is **read**, through whatever BG/UCR are in force then (gs does the same: the
colour stays what was set). Painting reads the RGB, so nothing painted changes.

### What gs does, and so what pscat does

- **A function is sampled once, when it is set**, exactly like `settransfer`: 256 calls with `k/255`, the top 256 results
  taken (a procedure that leaves two values leaves 256 on the stack), a function that leaves nothing is `stackunderflow`
  (nothing left on the stack), a non-number `typecheck` (256 left), an error in the procedure stops where it failed.
  A non-procedure (or a literal array, an operator, no operand) is `typecheck` / `stackunderflow` and the operand stays. The
  results are clamped to 0..1 for BG and -1..1 for UCR. pscat reuses #1267's `Run` (`src/transfer.rs`, a `Mode`), so the
  step and time limits charge and poll the 256 calls like any procedure and a stopped run installs nothing.
- **Lookup is one sample, by gs's index, and `{}` is exact.** gs reads its 256 samples without interpolating (0.1
  through `{dup mul}` is 0.010409, the 26th sample squared; a line between samples 25 and 26 gives 0.0100), with the
  value as a 15-bit fraction and the index `(fraction + 64) >> 7`, so entry j answers from j/256, not j/255 (0.75
  through `{dup mul}` is 0.5669, entry 192, where the nearest entry to 0.75 is 191). An empty procedure it treats as the
  identity and passes through exactly (`{}` BG at 0.1 is 0.1000, not 0.1020). pscat does both, and the data file has
  every probed value from 0.1 to 1.0 through four functions.
- **State.** `GraphicsState::black_generation`, `undercolor_removal` (each an `Option<Rc<Table>>`) and `color_rendering`
  (the program's own dictionary). `gsave`/`grestore`, `save`/`restore` and gstate objects carry them; `initgraphics`,
  `showpage`, `erasepage` and `setpagedevice` leave them alone (gs, measured: they are device parameters).
- **Readbacks.** `currentblackgeneration` and `currentundercolorremoval` give back the procedure as set (`eq`); until set,
  one read-only `{pop 0}` for both (gs: `currentblackgeneration currentundercolorremoval eq` is `true`).

### Colour rendering dictionaries

pscat has no CIE-based colour spaces (#1274), so there is nothing to render with a CRD: `setcolorrendering` validates a
dictionary, stores the program's own object, and `currentcolorrendering` gives it back (`eq`, not a copy; nothing is added to
it); the PostScript default is gs's sRGB CRD (D65 white, Bradford cone space; the same dictionary every call). It is
also the `/DefaultColorRendering` instance of the `ColorRendering` resource category (`findresource` and
`resourcestatus` agree: `0 -1 true`), which is seeded on first touch. `defineresource` into the category wants a
dictionary (`typecheck` otherwise; gs). The validation follows gs's order, which was probed pairwise (every ordered pair of
bad entries, 132 programs) and is in `src/colorrendering.rs`: `ColorRenderingType`, then `EncodeLMN`, `EncodeABC`,
`TransformPQR` (the one required procedure array), `RenderTable`, `MatrixLMN`, `RangeLMN`, `MatrixABC`, `RangeABC`,
`WhitePoint`, `BlackPoint`, then the two points' values, `MatrixPQR`, `RangePQR`. Number arrays are looked at element by
element before their length (`[(a)]` is a `typecheck`, `[1 2]` a `rangecheck`); procedure arrays check the length first.
`WhitePoint` needs X and Z above 0 and Y exactly 1; a missing one is a `rangecheck`.

`findcolorrendering` follows gs's PostScript (`gs_lev2.ps`): it takes a name or a string (anything else is a `typecheck`),
forms `intent.pagedevicename.halftonename` (`none` for a missing one), and if a `ColorRendering` resource of that name exists
returns the name and `true`, else `/DefaultColorRendering` and `false`. pscat's page device has no `/PageDeviceName`
(`setpagedevice` ignores it), so that part is always `none`; a halftone dictionary's `/HalftoneName` is used.

### Deviations from gs

| | gs 10.07.1 | pscat |
|---|---|---|
| `ColorRenderingType` 101 (a device CRD) | accepted | `rangecheck` (no device) |
| a missing `/WhitePoint` | `rangecheck` on a fresh interpreter, but `ok` after certain earlier calls in the same run (it has no default for it and likely reads what a freed CRD left behind: nondeterministic; no case in the data file omits it) | always `rangecheck` (the PLRM requires it) |
| `/Intent /Perceptual` (and the other three intent names) in a CRD | `undefined` (its own `.setrenderingintent` plumbing) | ignored, like any other key |
| BG/UCR values | 15-bit fractions (a clamped UCR of 1.0 reads 0.999969) | `f64`: the same samples, but not rounded to 15 bits, so a result can be 3e-5 off |
| the `ColorRendering` procedure set | `findcolorrendering` calls `GetPageDeviceName`, `GetHalftoneName` and `GetSubstituteCRD` from `/ColorRendering /ProcSet`, so a program can replace them | native; the procedure set is not a resource here, and a program's own is not called |
| `/DefaultColorRendering` | cannot be undefined | `undefineresource` removes it (the default CRD stays what `currentcolorrendering` gives) |
| the default CRD dictionary | read-only | writable (pscat does not model dictionary access); its arrays are read-only. `TransformPQR` is the PLRM's von Kries example in PostScript; gs's are C procedures |
| `noaccess` and `executeonly` CRD dictionaries | `invalidaccess` and `typecheck` | not looked at (as for halftones, #1268) |
| a BG or UCR procedure that fails (`{pop (a)}`, `{pop}`) | the table is zeroed and `currentblackgeneration` gives the new procedure (as `settransfer`, #1267) | nothing is installed: the old function and table stay |
| a BG or UCR procedure that runs `gsave` | installs into the gstate the procedure left, so one `grestore` keeps it | installs into the current one (as `settransfer`) |
| a `noaccess` procedure to `setblackgeneration` | `invalidaccess` | accepted (access is not modelled) |
| `findcolorrendering` of a string of bytes that are not UTF-8 | each distinct bytes a distinct name | each invalid byte is U+FFFD, so two such intents name the same CRD |
| `type` of the default functions | `packedarraytype` | `arraytype` (pscat's packed arrays are ordinary read-only ones) |
| `wcheck` of a function after `setundercolorremoval` | `false` | `true` |

### Limits

`setblackgeneration` and `setundercolorremoval` are `exempt P@0` in `tests/data/operator_cost_classes.txt`, as
`settransfer` is: the procedure is called 256 times and charged step for step, too slow for the harness to catch a hundred
calls. `setcolorrendering` charges its `RenderTable` walk (a step per 64 slots, after the table's length
equals `Na`, before the walk: `a_render_table_walk_is_charged`, mutation-checked) and every other check reads a fixed
number of entries. `findcolorrendering` charges the name it builds (`charge_copy`, six times its length: it is joined, then interned, and a string of bytes that are not UTF-8 grows threefold) before making any of it, and looks again before publishing; the walk of a `RenderTable` polls the limits (`poll_limits`, a step per 64 slots) rather than asking the memory cap for a copy it does not make.

### Sweep

See `notes/1280-corpus-sweep.md`.

### Proposed follow-ups

- `/SubFileDecode` (a PLRM filter pscat lacks; gs has it): the next gap of `matplotlib_usetex_rotation`, wrong output
  on a realistic file, meets the filing bar.
- `[/DeviceN [...] /DeviceRGB proc] setcolorspace` is `undefined` in pscat (gs has DeviceN, a Level 3 space): found
  testing the conversion for Separation and DeviceN alternates.
- A `ProcSet` category with the `ColorRendering` set in it, and `findcolorrendering` calling its members (nothing in the
  sweep needs it).
- `--halftone`-style output through a CRD is #1274's, once there are CIE spaces.
