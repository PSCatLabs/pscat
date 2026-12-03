## Screens and halftone dictionaries: setscreen, setcolorscreen, sethalftone and their readbacks (issue #1268, 2026-12-01)

`setscreen`, `currentscreen`, `setcolorscreen`, `currentcolorscreen`, `sethalftone` and `currenthalftone` were
`undefined`. Four Adobe Illustrator 10 and CS6 EPS files and `imagemagick_logo` stopped at `currentscreen` or
`currenthalftone`, and `ghostpdl_ridt91` at `setscreen` (the #1280 sweep). Everything below was measured on
Ghostscript 10.07.1 and pinned in `tests/screens.rs`; `ghostscript_gives_the_same_errors_and_readbacks` runs
55 programs through gs and pscat and compares the verdict and the operand stack of each, line for line.

### The rendering choice: a screen changes no pixel

The issue asked whether the screen affects the raster. On gs's `png16m` (and `-dNODISPLAY`) it does not: a gray
ramp with a rectangle and a colour square, rendered under no screen, `5 45 {...} setscreen`, a type 1
dictionary with a `/TransferFunction {1 exch sub}`, and a type 3 threshold array, is **byte-identical in all
five** (same md5); only `settransfer`, which #1267 did, changes it. pscat matches that. The operators accept the
screen, validate it, hold it in the graphics state and read it back; nothing paints through it
(`no_screen_changes_a_pixel` renders four screens and compares the whole canvas to the unscreened one).

`--halftone` (`src/halftone.rs`) is a post-pass over the finished page with one fixed euclidean screen; it cannot
honour a screen set per mark and does not read these operators. Making it use the screen in force at `showpage`
is possible but would be a different feature (the cell size is fixed in device pixels, not in lines per
inch), so it is left as a follow-up. The default path is byte-identical (`scripts/identity_check.sh`, below).

### What is checked, as gs checks it

- **Operands.** `setscreen`: a number, a number and an executable array, else `typecheck`; a frequency below 0.1
  is a `rangecheck` (gs: 0.0999 at 72 dpi, 0.1 and up pass; its cut moves with the resolution, 0.12 at 300 dpi,
  pscat takes the 72 dpi one everywhere); too few operands `stackunderflow`. A procedure that is not an
  executable array (an operator, `/pop load`; a literal array) is a `typecheck`. The operands stay on the stack
  on any of these. Frequency and angle read back as reals (`7 3` is `7.0 3.0`).
- **Dictionaries (`sethalftone`).** `/HalftoneType` missing is `undefined`, a real or string `typecheck`, any
  integer but 1, 2, 3, 4, 5, 6, 10 and 16 a `rangecheck`. Each type's entries are `undefined` when absent,
  `typecheck` when of the wrong type, `rangecheck` when out of range: a frequency below 0.1, a `/Width` or
  `/Height` outside 1..65535, a `/Thresholds` string that is not exactly `Width x Height` bytes (type 3, 6, 4's
  colorants), `Xsquare^2 + Ysquare^2` (type 10) or `2 x (WxH + W2xH2)` (type 16; a `/Width2` without
  `/Height2` is `undefined`). A type 5 dictionary needs a `/Default` that is a dictionary of any type but 2, 4
  and 5 (`rangecheck` otherwise); gs does not look inside the colorant entries (an incomplete `/Cyan
  << /HalftoneType 1 >>` and a non-dictionary `/Red 1` are accepted), and neither does pscat. An optional
  `/TransferFunction` must be an executable array (`typecheck`). The dictionary stays on the stack on a
  validation error.
- **Spot functions are called**, when the screen is set (below), and each result must be a number from -1 to 1
  inclusive: `1.5` is a `rangecheck`, a string a `typecheck`, nothing left a `stackunderflow`. `setscreen` and
  `setcolorscreen` take the top of the stack as the result and leave whatever else the function left (gs: the
  `{pop dup}` function leaves a value a call). `sethalftone` wants exactly one result above its dictionary
  (anything else is a `typecheck`), and on any error in a spot function cuts the stack back to its depth with the
  dictionary on it (#1637 corrected this: it is not "just the dictionary"; a function that ate its way below the
  dictionary leaves what is left, and the dictionary is not put back).

### Readbacks

| after | `currentscreen` | `currentcolorscreen` | `currenthalftone` |
|---|---|---|---|
| nothing set | the device default: `4.4997 0.0 {proc}` at 72 dpi | that four times | a type 1 dictionary with 4 entries (a fresh one each call) |
| `setscreen` | `f a proc` as reals | the same four times | a fresh type 1 dictionary, 4 entries, no `/Actual*` |
| `setcolorscreen` | the gray screen | red, green, blue, gray as set (reals) | a fresh type 2 dictionary, 13 entries |
| `sethalftone` type 1 | `/Frequency /Angle <the dictionary>` **as given** (30 stays an integer), read when asked, so a key changed since shows; `currentscreen setscreen` reinstalls the very dictionary (#1637 fixed the third value: it was the spot function) | that four times | **the very dictionary** (`eq`; a key added later shows) |
| `sethalftone` of any other type | `60.0 0.0 <dictionary>` | `60.0 0.0 <dictionary>` four times | the very dictionary |

A type 1 dictionary the program gave that already has `/ActualFrequency` or `/ActualAngle` gets them filled in;
gs puts the frequency and angle its device made (29.67 and 15.95 for 30 and 15), pscat's screen is exactly what was
asked for, so it writes the requested values as reals. They are never added.

The initial screen is the device's default, which gs reads from the resolution: `r x 0.0624961` lines at 0
degrees below 150 dpi (4.49971914 at 72), then at 45 degrees `min(46, r x 0.249377)` below 300 dpi, 60 below 600,
106 below 1000, 133 below 2400 and 150 above (probed at 29 resolutions, 36 to 2400, in
`default_frequency_angle`; the boundaries between the probed values are guesses). The Adobe and ImageMagick
prologs read it (`currentscreen pop pop` and `currenthalftone /Frequency get` feed `deviceDPI` ratios), so it
follows the page resolution (`Gfx::device_dpi`, read from the default matrix as `72 0 matrix defaultmatrix
dtransform` reads it) rather than being a constant. Its spot function is the PLRM's example,
`{180 mul cos exch 180 mul cos add 2 div}` with systemdict's operators (gs's is a lookup in a 256-byte string);
`currenthalftone sethalftone`, the round trip the Illustrator prolog does on every object, validates and samples.

### The state

`GraphicsState::halftone: Option<Rc<Halftone>>`, `None` for the default. `gsave`, `grestore`, `save`/`restore` and
gstate objects carry it (`grestore` with nothing saved comes back to the default); `initgraphics`, `showpage` and
`erasepage` leave it alone (gs does: a device parameter). **`setpagedevice` puts the default back**, even for a call
that changes nothing (`<< /Duplex false >> setpagedevice`), as gs does, and leaves the transfer function
(#1267) alone.

### Sampling the spot functions, and the limits

gs calls a spot function once for each pixel of the screen's cell, a count that depends on its device, the
frequency and the angle (18 at 60 lines and 45 degrees at 72 dpi, 32 at 300; 20 808 for half a line); it keeps the
result as a threshold array. pscat keeps nothing, so it samples a grid: `n x n` points, `n` = the cell's side in
device pixels (`dpi / frequency`) rounded and clamped to 1..=32, strictly inside (-1, 1) (x at `(i + 0.4)` and y
at `(j + 0.6)` of `n`, so neither is ever exactly 0 or on an edge: a spot function that divides by a coordinate
works, and `imagemagick_logo`'s, which indexes a string by `(1 + x) / 2`, stays in range). So 4.5 lines at 72
dpi are 256 calls, 60 lines one call, and anything under 2.25 lines at 72 dpi 1024. At most four spot
functions are sampled a call (`setcolorscreen`, a type 2 dictionary), 4096 calls. The test pins the error names
and the readbacks, not the counts or the coordinates.

The calls run as a continuation on the execution stack (`PostOp::Screen`, `src/screen.rs` `Run`, as #1267's
`PostOp::Transfer`), so `--max-steps` and `--max-time` charge and poll them like any procedure
(`a_step_limit_stops_a_spot_function_that_runs_long_and_charges_it` and the `sethalftone` twin: the error,
`steps_used()` nonzero, nothing installed). Nothing is installed until every function has run, so a failed call
leaves the screen in force. A type 6 or 16 dictionary's `/Thresholds` file is read at set time, as many bytes as
the dimensions need (at most 64 MiB, else `rangecheck`), a step per KiB charged and polled every 64 KiB
(`a_threshold_file_is_charged_as_it_is_read`: mutation-checked, deleting the charge fails it). The six operators
are `O1` in `tests/data/operator_cost_classes.txt`: the continuation does the work, as `settransfer`'s does.
The only allocation is the `Run` and its (at most four) jobs, asked of the memory cap with `check_alloc` before
any operand is taken.

### Deviations from gs

| | gs 10.07.1 | pscat |
|---|---|---|
| spot function calls | one per pixel of the device's cell (18 .. 20 808) | an `n x n` grid, 1 to 1024 a function |
| `/Thresholds` of a type 6 or 16 | a **file**; a string is a `typecheck` | a string of exactly the right length (the PLRM) or a file with at least as many bytes. Types 3, 4 and 10 take a string in both |
| the threshold file after `sethalftone` | a later `read` returns the first byte again | the bytes read are consumed |
| a halftone `/TransferFunction` | sampled 256 times (`{pop pop}` is a `stackunderflow`) | checked to be an executable array, not called, as nothing paints through it |
| `/ActualFrequency`, `/ActualAngle` | what its device made (29.67 for 30) | what was asked for, as reals |
| readback of a spot function | packed array, in gs's `sethalftone` | an ordinary array (`type` says `arraytype`) |
| default screen | 4.49971914 lines at 72 dpi with a string-lookup procedure | 4.4997192 with the PLRM example procedure; the frequency table above |
| frequency cut | resolution dependent | 0.1 everywhere |
| operands left after a failing `setscreen` spot function | its own x and y (`-0.001 -0.003`) and a different count of leftovers | pscat's x and y; the count of values a function leaves is the same per call, the number of calls differs |
| `sethalftonephase`, `currenthalftonephase` | not defined | not defined (the issue's title names them; neither is in the PLRM operator index or gs) |
| `noaccess` and `readonly` dictionaries | `invalidaccess` (also when `sethalftone` would fill `/ActualFrequency` into a read-only one) | not looked at: pscat does not model dictionary access anywhere |
| `$error /command` of a failing spot function | `setscreen` / `setcolorscreen` / `sethalftone` | the last operator the function ran (the error name is right) |
| `/Width` and `/Height` as reals | an integer-valued real is accepted, `2.5` a `rangecheck` | `typecheck` |
| a huge frequency (1e12 and up) | `rangecheck` | accepted (one call) |
| `/ActualFrequency` of a type 5's `/Default` | filled in | only a top-level type 1 is |
| named spot functions (`/Round`, an array of names) | `typecheck` in this gs (no name resolver without a resource) | `typecheck` |

### Sweep

Pass rate before and after, gs 10.07.1 (`scripts/corpus_sweep.sh`): **25 of 42 (60%)** (main at #1267) to
**26 of 42 (62%)**; 31 of 49 (63%) with round 2's seven. `ghostpdl_ridt91` moved to `pass` (mean 7.29). The other
five files met their next gap in the same file: the four Illustrator files `undefinedresource` at
`/Generic /Category findresource` (the Adobe prolog, line 727: pscat has no `Category` resource category; gs has
it with `Generic` in it), and `imagemagick_logo` `typecheck` at `shfill` with `/ColorSpace` an array (the cause of
`matplotlib_pcolormesh`). The rows' notes name those errors. (The prolog's `get_gstate` also reads `currentblackgeneration` and `currentundercolorremoval`, #1269, which are
undefined; it runs after the `findresource` stops them, so they are the gap after that one.) `notes/1280-corpus-sweep.md`
has the tables.

### Identity

`scripts/identity_check.sh` with `--loader lib/artkit.ps`, the base binary built at the merge base (`9e7ba191`) and
the head binary here: **127 of 127 page renders identical across 96 files**, and the control (a driver that
paints red where `{ currentscreen } stopped` succeeds and black where it is undefined) differs between the trees,
as it must. A program that never calls these operators renders as before.

`/ActualFrequency` and `/ActualAngle` are written when the screen is set, before the spot functions run, through
the save journal (a `restore` undoes them; a later failure leaves them written).

### Proposed follow-ups

- `Category` as a resource category with `Generic` in it (`/Generic /Category findresource`): stops all four
  Adobe Illustrator 10 and CS6 files of the sweep. Wrong output on realistic input.
- `shfill` with `/ColorSpace [/DeviceRGB]` (already proposed; now also stops `imagemagick_logo`).
- `--halftone` honouring the screen in force at `showpage` (frequency, angle, spot function): a design choice
  (the cell is fixed in device pixels), not a gap.
- `/SubFileDecode` is `undefined` in pscat (a PLRM filter; gs has it): found while probing type 6 threshold files.
