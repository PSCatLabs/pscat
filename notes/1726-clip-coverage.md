# #1726: read the current clip's coverage

`Interp::clip_coverage() -> Option<host::ClipCoverage>` reads the clip from the
graphics state without painting, for a host that composites its own layers
(psanim's moving layers, psanim#233 / psanim PR #266).

- `None`: every pixel fully covered (no clip, or a clip at least the page's size).
- `ClipCoverage::Rect(PixelBox)`: 255 inside an upright whole-pixel box, 0 outside;
  the empty box when nothing is left, and under `nulldevice`.
- `ClipCoverage::Mask(ClipMask)`: anything else; `data()` is one byte a pixel,
  `bounds()` the tight box of nonzero pixels.

## Why it reads the mask, not the path

The clip is already a page-sized `tiny_skia::Mask` (the product of every
link's coverage), and painting multiplies by it. Reading it is therefore exact
by construction, and the classification comes from the pixels: a box with one
fractional edge is a mask, a whole-pixel box cut from a large circle is a box.
That is what psanim's rim probe tried to work out by painting.
`tests/clip_coverage.rs` compares the reported coverage with the alpha of
opaque black painted over the page through the clip (on a swapped-in
transparent layer), byte for byte, for `rectfill` and a path `fill`: unclipped,
initclip, page-sized clips, whole-pixel and fractional rects, one soft edge, a
circle, a rotated rect, a quarter turn, nested clips, eoclip, several boxes, empty
clips, a 2x scale. It also covers `nulldevice`, grestore, a group and a `PaintProc` cell.

Not checked byte for byte: `shfill` with a `/BBox` costly enough to be painted in
strips (the `POLLED_BBOX_SHFILL_WORK` path, documented as up to a level off on an
edge pixel under a clip).

## Cost

The first read of a clip scans its mask once (zero rows and solid runs eight bytes
at a time) and caches the shape in `ClipState::shape`, an `Rc<OnceCell>` shared by
gsave copies. Release build, 1920x1080, M-series laptop, 200 runs each:

| clip | `clip` itself | first read | cached read |
|---|---|---|---|
| whole-pixel rect | 0.09 ms | 0.13 ms | 20 ns |
| fractional rect | 0.12 ms | 0.06 ms | 20 ns |
| circle r=400 | 0.19 ms | 0.08 ms | 20 ns |
| page-sized rect | 0.11 ms | 0.11 ms | 20 ns |

psanim's painted workaround cost up to about 1.5 ms a frame. Nothing is allocated
(the mask is an `Rc` clone), so no memory or step limit is charged.
