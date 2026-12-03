## Separation `/All`, `/None` and images (issue #1638, 2026-12-02)

A follow-up of #1275 (`notes/1275-devicen.md`). Two wrong outputs on real files, both fixed and measured against
Ghostscript 10.07.1 (png16m and ppmraw at 72 dpi):

1. **`/All` and `/None` colorants.** gs paints a `[/Separation /All alt tint]` colour as `1 - tint` gray whatever
   the alternate and the procedure say, and marks nothing at all with a `/None` colour. pscat painted both through
   the tint transform. Illustrator's registration colour is `[/Separation /All /DeviceCMYK {dup dup dup}]`, so
   registration marks came out in whatever the procedure gave.
2. **Separation images** were `1 - tint` gray, an approximation. They now go through the tint transform's function,
   the way DeviceN images do: a calculator function evaluated exactly, any other procedure sampled on gs's
   512-point grid (`tint::Run`) and interpolated.

The colorant is a name or a string (`(All)` and `(None)` count, as in gs). The code is `tint::SepKind` and
`tint::separation_kind` (`src/tint.rs`), the `kind` field of `ColorSpace::Separation` (`src/gfx.rs`), `setcolor`
in `src/ops/color.rs` and the image gate (`separation_function`) in `src/ops/image.rs`.

### What gs does, measured

- **`setcolor`.** In an `/All` or `/None` space it calls nothing; a spot colorant runs the procedure once (a counter
  in the procedure: 512 after `setcolorspace`, still 512 after `0.5 setcolor` for `/All` and `/None`, 513 for a
  spot colorant).
- **`/All`** paints `1 - tint` gray under fills, strokes, text, `imagemask` and dictionary images: tint 0.5 is
  (127, 127, 127), tint 0.25 is (191, 191, 191). The initial colour, tint 1, is black.
- **`/None`** leaves the page as it was under `fill`, `rectfill`, `rectstroke`, `stroke`, `show`, `imagemask` and a
  dictionary `image`. A page whose only marks are `/None` ones comes out blank.
- **Operand-form `image`** (`w h bits matrix proc image`) is DeviceGray whatever the colour space, `/None` included:
  only the dictionary form reads the space. Unchanged, and now pinned.
- **Readback.** `currentrgbcolor`, `currentgray` and `currentcmykcolor` give zeros in an `/All` or `/None` space
  (the colour is not computed for readback), as for DeviceN's special colorants.

### How pscat does it

- `setcolorspace` and `setcolor` for `/All` and `/None` call nothing. `/All` sets the gray; `/None` sets black and
  `Gfx::ink` gives `None`, the null pattern's path, so every marking operator and both recorders (SVG, PDF) skip the
  mark. Text output is off under it (`text_ink`), so a glyph takes the outline path, which marks nothing too.
- A dictionary `image` in a spot Separation space makes the tint transform's function first, with the dictionary
  still on the stack: a calculator function at once (`compile_tint`, its walk charged); otherwise a sampling run
  with a retry frame of `image` under it, as `shfill` does for a DeviceN shading. The run leaves the function in
  the one-shot `pending_tint` slot keyed by the procedure object; the retried `image` takes it. The image is then
  an `ImageColor::DeviceN` of one component, so its cells are converted once each, under the limits, by the code
  DeviceN images already use.
- An `/All` image keeps the `1 - tint` gray path (`ImageColor::SeparationAll`, which is what gs paints); a `/None`
  image reads its data and paints nothing (`ImageColor::NoMark`).

### Deviations from gs

| | gs 10.07.1 | pscat |
|---|---|---|
| when a sampled tint transform is sampled | once, at `setcolorspace` (512 calls) | at each dictionary `image` in the space (512 calls each); `setcolorspace` runs it once at tint 1, as before, so fills are unchanged |
| a tint transform changed with `put` after `setcolorspace` | images use the procedure as it was | images use it as it is |
| a tint transform that fails on some tint other than 1 | `setcolorspace` fails | the first `image` in the space fails, its dictionary on the stack |
| `setcolorspace` of an `/All` or `/None` space | samples the procedure (an error in it stops `setcolorspace`) | does not call it |
| readback in an `/All` or `/None` space | zeros | `/All`: the gray painted; `/None`: black |
| an interpolated (`/Interpolate true`) Separation image | blends the tints, then converts | blends the converted colours (as for DeviceN; about 10 levels for a squared tint at 4 samples over 64 points) |

### Tests

`tests/devicen.rs`, section "Separation":

- `separation_all_and_none_do_not_call_the_procedure_in_setcolor`: no call in `setcolor`, name and string colorants,
  the initial colour, the spot colorant's one call.
- `separation_none_marks_nothing_and_all_paints_gray`: every marking operator over a red ground, pixel for pixel,
  and a page of `/None` marks only.
- `a_separation_image_samples_its_procedure_and_runs_again`: 512 calls an image, none for a calculator function or
  the operand form, and an error in the procedure leaving the dictionary.
- `a_step_limit_stops_a_separation_images_sampling_run`: the sampling run stops at `--max-steps`, `steps_used() > 0`.
- `ghostscript_paints_separations_the_same` (where gs is installed): calculator and sampled images over RGB and gray,
  an inverted `Decode`, a 4-bit image, Illustrator's registration colour (image and fill), `/All` fills, `/None`
  marks of every kind (exact), spot fills as before, and the operand-form image. All within one level.
- `pdf_and_svg_paint_separations_as_the_page_does`: the PDF (hayro) of a calculator and a sampled image and of
  `/None` marks agrees with the page to one level; the SVG (resvg) of the `/None` marks is exact, and it holds only
  the two images.

Mutation check: dropping the `/None` test in `Gfx::ink` fails the three pixel tests.

### Limits

The sampling run is the DeviceN one: its table (512 points times at most 4 outputs) is asked of the memory limit
before the run (`check_alloc`), the calls are charged by the machine step for step, and the calculator compile charges
its walk. The image's cell conversion is DeviceN's: table asked of the memory limit, the function's work polled every
1024 cells and charged when the image is done. No new loop.

### Not done here (proposed follow-ups)

- **Separation as a shading's `/ColorSpace`** was still a `typecheck` (done in #1654, `notes/1654-shadings-over-separation.md`). gs paints an `/All` axial shading as a
  `1 - tint` ramp and fills the shading's area black for `/None` (measured), and paints a spot one through the tint
  transform.
- **Indexed over Separation** was still a `typecheck` (gs accepts it); done in #1639 (`notes/1639-indexed-separation-pattern-devicen.md`).
