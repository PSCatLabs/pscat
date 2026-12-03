## Transfer functions: settransfer, setcolortransfer and their readbacks (issue #1267, 2026-12-01)

`settransfer`, `currenttransfer`, `setcolortransfer` and `currentcolortransfer` were `undefined`. A
Photoshop prolog calls `settransfer` (and reads `currenttransfer`) before it draws, so four real EPS
files of the #1280 sweep stopped there. Everything below was measured on Ghostscript 10.07.1
(`png16m`, 72 dpi) and pinned in `tests/transfer.rs`; `ghostscript_paints_the_same` re-checks the
paint against gs where gs is installed.

### What gs does, and so what pscat does

- **The procedure is sampled once, when it is set.** 256 calls with the inputs `k/255` (a 32-bit
  real), the 256 results clamped to 0..1 and kept as a table. Painting reads the table, never the
  procedure: a side effect runs 256 times at the `settransfer` and never again. `setcolortransfer`
  samples its four procedures gray, blue, green, red (the reverse of the operands). pscat runs the
  loop as an execution-stack continuation (`PostOp::Transfer`, `src/transfer.rs` `Run`), so the step
  and time limits charge and poll it like any other procedure.
- **Results accumulate on the operand stack and the top 256 are the table.** A procedure that
  leaves nothing is a `stackunderflow` (`{pop} settransfer`), one that leaves a non-number a
  `typecheck` (`{(a)}`), both after the 256 calls; one that leaves two values is taken and the extra
  values stay on the stack (`{dup}`: 256 left). In a `setcolortransfer` a procedure that is not the
  last to run and leaves anything but its 256 results is a `typecheck` (gs finds the next loop's
  operands displaced). An error inside the procedure stops where it failed (`{1 foo}`: `undefined`
  with `0.0 1` on the stack). `settransfer` with a non-procedure or a literal array is a
  `typecheck`, with nothing popped.
- **The device is RGB, so three tables paint everything.** On `png16m` gs paints a `setgray`, an
  RGB and a CMYK colour through the red, green and blue procedures; the gray procedure is sampled and
  read back only (`{pop .2} {pop .4} {pop .6} {pop .8} setcolortransfer` paints (51, 102, 153) for
  every colour). pscat's colours are RGB already, so the same three tables are used.
- **Between samples the table is interpolated, linearly** (a step function gives 126 at 127.5/255,
  not a hard edge). gs does it in 15-bit fixed point and lands a few levels off the exact line
  (128/255 under a step gives 251, not 255); pscat uses f32 and agrees to a level on smooth curves
  and to about 6 on a step.
- **It applies where a device colour is made, not where it is set.** `0.25 setgray {1 exch sub}
  settransfer` paints 191, and `currentgray` still reads 0.25. So the source colour stays in
  `GraphicsState::rgb` and `Gfx::paint_rgb()` is what every painting and recording site reads
  (`paint()`, the 16-bit shadow's colour, `ink()` for the recorders and uncoloured patterns, text,
  image masks).
- **It is a device parameter in the graphics state.** `gsave`/`grestore`, `gstate`/`setgstate` and
  `save`/`restore` carry it; `initgraphics`, `showpage`, `erasepage` and `setpagedevice` leave it
  alone; `grestore` with nothing saved returns to `{}`. `GraphicsState::transfer` is an
  `Option<Rc<Transfer>>`: `None` is the initial `{}`, and with it nothing is computed, so a program
  that never calls `settransfer` renders byte for byte as before
  (`scripts/identity_check.sh`, below).
- **The initial transfer reads back as `{}`**, an executable empty array (the Photoshop prolog runs
  `0 _currenttransfer exec`). `currenttransfer` is the gray procedure (the fourth of
  `setcolortransfer`'s); `settransfer` sets all four to the one procedure.

### Where it reaches the output

| Mark | PNG | SVG | PDF |
|---|---|---|---|
| fill, stroke, text, `imagemask` colour | transferred | transferred colour | transferred colour |
| `image`, `colorimage` samples (and ImageType 3) | transferred | embedded PNG transferred | image data transferred |
| axial and radial `shfill` | stops mapped (#1595: first written as stops cut into pieces, which gs does not do) | the same stops | the same stops |
| function-based and mesh `shfill` | layer mapped | the embedded layer is mapped | the native shading's samples and vertex colours mapped (#1595) |
| the erase after `showpage` and `erasepage` | fills gray 1 through the transfer, as gs does (an inverting one leaves page 2 black) | the same backdrop (#1595) | the same backdrop (#1595) |
| shading patterns (`makepattern` PatternType 2) | the transfer at `makepattern` (#1595) | the same | the same |

The table above is as of #1595 (`notes/1595-transfer-shading-backdrop.md`); #1267 shipped shading
patterns, the native PDF function-based and mesh shadings and the SVG and PDF backdrop untransferred.

The vector exports bake the transfer into every colour they write, so the three outputs agree
for every mark, the page's backdrop included (the erase a `setpagedevice` makes goes through the
transfer too); this is the choice the issue asked to be stated, and
`svg_and_pdf_carry_the_transferred_colours` and `svg_gradient_stops_are_transferred` pin it. (gs's
`pdfwrite` writes a `/TR` entry instead and leaves the colours alone; a PDF that carries the curve
for the viewer to apply is a different product, and pscat's PDF is read as the page.)

A coloured tiling pattern is painted with the transfer in force at `makepattern`, as in gs
(`makepattern` under `{pop 0.5}` then used under an inversion paints 127; made before the
transfer and used after paints 64, untransferred): pscat already runs the `PaintProc` with the
graphics state of the `makepattern`, so this needed nothing. An uncoloured pattern takes the colour
through the transfer when it paints.

### Differences from gs, deliberate

- **A failed `settransfer` installs nothing.** gs reads the new procedure back after the error
  (`currenttransfer` gives `{x}`) and paints black afterwards (its map is reset to zeros). pscat
  keeps the transfer that was in force, procedures and tables, since nothing is installed until the
  last procedure has run.
- (Shading patterns and the native PDF function-based and mesh shadings were not transferred when
  this shipped; #1595 did them.)
- **gs's `-dPreserveTransferFunctions`-style output (`/TR`) is not written.**
- A transfer set inside a `PaintProc` applies inside it and is dropped with the graphics state,
  as any other state; nothing special was added.

### Limits

The 1024 calls are ordinary procedure calls on the execution stack, so `--max-steps` and
`--max-time` count and stop them (`a_step_limit_stops_a_procedure_that_runs_long_and_charges_it`:
the error, `steps_used()` nonzero, and nothing installed). The run is a fixed 3 KiB table behind an
`Rc`, asked of the memory cap with `check_alloc` before the operands are taken. Collecting the 256
results is a fixed-size read of the stack. Mapping a function-based or mesh shading's layer
(`Gfx::transfer_layer`) is a pass over its pixels: held against the step limit before it starts, a
step per 1024 pixels, a look after every `POLL_PIXELS` and one after the last, and its work added to
what the shading returns; mutation-checked by
`a_shading_layer_through_the_transfer_is_held_against_the_limits` (each look deleted in turn fails
it). The four operators are in `tests/data/operator_cost_classes.txt` (`settransfer` is `runs`, the
rest `O1`).

### Image samples

`ImageCtx::rgb_at` is the one function every sample reaches the page, the SVG and the PDF through,
so it carries the transfer (a field set when the image starts to paint). `/Interpolate` smooths the
transferred samples, where gs smooths and then transfers; the two agree for a linear table.

### Corpus sweep

Pass rate before and after, gs 10.07.1 (`scripts/corpus_sweep.sh`): **22 of 42 (52%), after
#1572** to **25 of 42 (60%)**; 30 of 49 (61%) with round 2's seven. The rows that moved:
`pillow_1`, `pillow_1_boundingbox_after_imagedata` and `pillow_1_second_imagedata` are `pass`
(mean 0.00). Their error was `settransfer`; they were also `differs` for a reason that was the
harness's: `tests/corpus.rs` decided `-dEPSCrop` from the first 4096 bytes of the file, and a DOS EPS
file's PostScript starts after its binary header and preview, so gs drew a 612 x 792 page against
pscat's bounding box. The harness now reads the PostScript section (`dos_eps::postscript_or_all`).
`pillow_binary_preview_map` runs and matches gs in page and shapes, but is `differs`: the prolog
chooses a colour or a gray band by `statusdict /processcolors` (3 in gs on `png16m`; pscat's
`statusdict` has no such entry) and falls to gray. Proposed follow-up.
