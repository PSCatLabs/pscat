## `ImageType 3` InterleaveType 1 and 2, and `ImageType 4` colour-key masks (issue #765, 2026-12-04)

`ImageType 3` took `InterleaveType 3` only (types 1 and 2 were `limitcheck`) and `ImageType 4` accepted
`/MaskColor` and ignored it, so a key pixel was painted. Both were Level 3 blockers in
`tests/data/level3_features.txt` (#1280). Both rows are now `present`.

### What Ghostscript 10.07.1 does, measured

Probed with `png16m` renders of 2x1 to 6x6 images; PLRM 4.10.6 does not say most of this.

**InterleaveType 1** (one data source, mask samples among the colour samples):

- A cell is its mask sample, THEN its components, every sample `BitsPerComponent` wide, rows padded to a byte
  (`<40 80>` for a 2x2 1-bit gray image is `mask 0, gray 1; mask 0, gray 0` / `mask 1, gray 0; ...`). RGB at 8 bits:
  `m r g b`.
- The MaskDict's BitsPerComponent equals the DataDict's (`rangecheck` otherwise), and so do its Width, Height and
  ImageMatrix. A mask sample that is not 0 is a 1 (any of 0x01 to 0xff at 8 bits, 1 to 15 at 4).
  Polarity as for `InterleaveType 3`: Decode `[1 0]` or none paints the 1s, `[0 1]` the 0s.
- `rangecheck`: a DataSource in the MaskDict; `/MultipleDataSources true` in the DataDict (also for type 2); any of
  Width and Height 0, in either dictionary; 16-bit samples (for every `ImageType 3`, type 3 included; pscat leaves
  type 3's 16-bit case alone). 12-bit samples work.

**InterleaveType 2** (mask rows among the image rows):

- Each mask row (1 bit a sample, `ceil(mw/8)` bytes) comes BEFORE the image rows it covers. The mask's BitsPerComponent
  is 1 and its Width is its own.
- The mask's ImageMatrix is not read at all: five different matrices (flipped, translated, rotated, scaled) paint the
  same picture. The mask lies over the image's footprint, its cells `mw/dw` by `mh/dh` of the image's. So the mask's
  Width may differ from the image's, and so may its Height as long as one divides the other (`rangecheck` if not):
  with `g` the smaller height, the data is `g` blocks of `mh/g` mask rows then `dh/g` image rows (`dh2 mh4`: two mask
  rows, one image row; `dh4 mh2`: one mask row, two image rows).

Short data in both is undefined (gs paints the stale row buffer: `<c0 30 40 c0>` painted the mask byte `c0` as a
gray), so nothing is pinned there; pscat reads what is missing as 0, which leaves it unpainted under Decode `[1 0]`.
`/Interpolate true` is not honoured on either (nor on type 3, which pscat still smooths; left alone).

**ImageType 4**:

- `/MaskColor` is an array (a procedure too) of `n` values (exact match) or `2n` values (`min max` per component,
  inclusive; `min` above `max` matches nothing), `n` the colour space's component count. Integers, or reals with no
  fraction (`128.0`), from 0 to `2^bits - 1`; `rangecheck` for a wrong length, a value out of that range, a fraction,
  an absent key; `typecheck` for a string or a name.
- The test is on the RAW sample, before Decode, in every space: Device\*, Indexed (the index; a key past `hival` is
  fine), Separation, DeviceN, CIE; with `/MultipleDataSources true` each plane is a component. All the components
  must match. A matching cell leaves its pixels unpainted (nearest sample, at every scale).
- 1 to 12 bits; 16 is `rangecheck`. `/Interpolate true` is ignored. `/MaskColor` on an `ImageType 1` dictionary is
  not read.
- Undefined, not copied: a missing `/Decode` paints every cell black in gs (pscat keeps the PLRM default `[0 1]`).

### How pscat does it

- `ops::image::image_type3_interleaved` validates as above and builds the image context (the DataDict's source) with an
  empty stencil already attached, so `recorder_bytes` (the SVG/PDF memory check, #1176/#1188) sees the mask's geometry
  before any data is read, as for type 3. For type 2 the stencil's matrix is the image's scaled by `mw/dw`, `mh/dh`.
- `ImageCtx::needed()` is the interleaved size, so the existing `fill` reads string, file, procedure and
  filter-over-procedure (#1697, `NeedInput`) sources unchanged, one data source whatever its kind. Once the data is
  complete `deinterleave` splits it (`split_cells`, `split_rows`) into the image's own samples and the stencil's
  packed 1-bit rows; painting, SVG and PDF then take the stencil path `InterleaveType 3` already has.
- `ImageType 4`: `ImageCtx::build_key_stencil` tests each cell the data reached once and writes the answer into the
  same kind of stencil (a bit where the cell's answer differs from the all-zero cell's, whose answer a cell no data
  reached has; the stencil's polarity says which). Painting, SVG and PDF need no key code of their own.
- Limits: both buffers are sized by the data that arrived (a row it stops inside included), never by the width the
  dictionary declares, and the memory cap is asked before they are made (`zeroed`). The work is a step per KiB of
  data scanned (`layer_work`, as a string scan is charged) and the step limit and the clock are looked at once a row,
  and every 65536 cells inside a long one. A cell the data never reached reads 0 (so key `[0]` leaves it unpainted).
  Under `nulldevice` or a singular CTM nothing is split or keyed, as nothing is converted for a DeviceN image.

### Checks

- `tests/imagetype3_interleave.rs`: types 1 and 2 against type 3 as the same picture in PNG, SVG and PDF at 1, 2, 4, 8
  and 12 bits, gray and RGB, many shapes (mask wider, narrower, taller, shorter); the layout and polarity in pixels;
  every source kind; Indexed, DeviceN, Separation and CIE; the refusals; short data; limits. `ghostscript_paints_the_same`
  runs ten of them against gs: pscat is within 1 level of gs 10.07.1, the tolerance is 3 for CI's gs 10.06.0.
- `tests/imagetype4.rs`: exact and range keys, raw samples under Decode, every depth, every space, planes, errors,
  geometry (two rows, a rotation), alpha, SVG and PDF, a live gs comparison (eleven cases; CMYK and CIE are compared
  by which pixels are painted, since their colours are pscat's own models).
- `tests/limits_memory.rs`: the recorders refuse a big `InterleaveType 2` mask and a big keyed image before they start.
  `src/image.rs` unit tests: the split and the key against a probe with a cap and a step budget, and a huge declared
  size with little data.
- Mutation checks (deleting a step charge or a check, running the test that has to fail): see the PR.

### Not done, for follow-ups

- gs gives `rangecheck` for 16-bit `InterleaveType 3` and pscat takes it; and pscat smooths `/Interpolate true` on
  type 3 where gs does not.
- An Indexed image with a non-default Decode and the key: gs and pscat disagree in how `rgb_at` rounds an index
  (pre-existing, not specific to the key).
- A missing `/Decode` on `ImageType 4` is black in gs and `[0 1]` here (a deliberate difference).
