//! Graphics state and rasterization.
//!
//! Path points are stored in **device space**: PostScript transforms
//! coordinates through the CTM at path-construction time, not at paint
//! time, which is what lets programs change the CTM mid-path (the radial
//! burst in `examples/golden_spiral.ps` depends on this). Arcs are
//! flattened to cubic Béziers in user space and the control points
//! transformed, so an arc under a rotated or scaled CTM comes out as the
//! correct ellipse.
//!
//! Stroking. PostScript strokes in user space: a round pen of the line
//! width, transformed by the CTM, so an anisotropic CTM draws an
//! elliptical pen. Under a similarity CTM (uniform scale, rotation,
//! reflection) that pen is still round, and we stroke the device path
//! directly with the width scaled by √|det CTM|; so we do while that round
//! pen is within 1/16 px of the true one. Otherwise (#1196) the
//! CTM's linear part is split as `s·L` with `det L = ±1`; the device path
//! is mapped by `L⁻¹` into "pen space", stroked there with the same
//! `s`-scaled width and dashes, and mapped back by `L` (`Gfx::stroke_space`).

use tiny_skia::{
    Color, FillRule, GradientStop, LineCap, LineJoin, LinearGradient, Paint, PathBuilder, Pixmap,
    Point, RadialGradient, SpreadMode, Stroke, Transform,
};

use crate::error::PsError;
use crate::fmath;
use crate::font::FontState;

pub(crate) mod paint_record;

/// US Letter in points — the default page when none is specified.
pub const DEFAULT_PAGE: (u32, u32) = (612, 792);

/// Where the page size came from (#921, #909). Precedence, highest first:
/// an explicit size (`--page`, a tool's width/height, or any
/// [`Interp::with_page`](crate::Interp::with_page) caller), then the
/// program's own `setpagedevice /PageSize`, then the file's
/// `%%BoundingBox`, then [`DEFAULT_PAGE`]. Kept on the device so
/// `setpagedevice` can tell a size it may replace from one it must not.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub enum PageSizeSource {
    /// [`DEFAULT_PAGE`]: nothing chose a size.
    #[default]
    Default,
    /// The file's `%%BoundingBox` or `%%HiResBoundingBox`.
    BoundingBox,
    /// The program's `setpagedevice /PageSize` (#909).
    PageDevice,
    /// The caller's explicit size: it always wins.
    Explicit,
}

/// The installed page device (#909): what `setpagedevice` makes and
/// `currentpagedevice` reports. The graphics state holds the one it was
/// made under, so `grestore`, `restore` and `setgstate` bring an older
/// device back, as in Ghostscript: a page size set inside `gsave` ...
/// `grestore` does not outlive it. Compared by `Rc` identity: every
/// `setpagedevice` makes a new one, even with the same size.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct PageDevice {
    /// `/PageSize` in points, as asked for (`currentpagedevice` reports it).
    pub(crate) size: (f64, f64),
    /// The canvas, in device pixels.
    pub(crate) px: (u32, u32),
    /// The default user-space point at the page's lower-left corner.
    pub(crate) origin: (f32, f32),
    pub(crate) source: PageSizeSource,
    /// How DeviceCMYK becomes RGB (#1717): `--cmyk`, or the `UseFastColor`
    /// page device parameter. Part of the device, so `grestore` and
    /// `restore` bring an earlier choice back, as in gs.
    pub(crate) cmyk: crate::cmyk::CmykModel,
}

/// The device rows band `index` of `count` owns on a page `height` pixels
/// tall (`pscat --bands`, #736): `floor(i*H/K) .. floor((i+1)*H/K)`.
pub fn band_rows_of(index: u32, count: u32, height: u32) -> (u32, u32) {
    let at = |i: u32| (u64::from(i) * u64::from(height) / u64::from(count.max(1))) as u32;
    (at(index), at(index + 1))
}

/// `stroke`'s pen space under an anisotropic CTM (#1196,
/// `Gfx::stroke_space`): the current path mapped by `L⁻¹`, the map `L` back
/// to device space, and `L`'s larger singular value.
struct PenSpace {
    path: PsPath,
    to_device: Transform,
    stretch: f64,
}

/// Pixels on a side of the tiles a region hit test works in (#1264): two
/// masks and a comparison buffer of 3 MiB at most, however large the shapes.
const REGION_TILE: u32 = 1024;

/// What the coverage rasteriser keeps besides a tile's masks, as a bound for
/// [`Gfx::ink_meets_region`] to ask of the heap before it makes them: its band
/// accumulator (a megabyte of floats and as many flags), the edge list it
/// holds before it switches to streaming (at most 5 bytes a cell, 5 MiB for a
/// tile; the rasteriser polls it, as it does for `fill`, and does not ask for
/// it) and a margin for its runs.
const RASTER_SCRATCH: usize = 8 << 20;

/// The side of a region test that is tested against the other: the filled
/// subpaths of the current path, or the outline a stroke of it makes.
enum RegionInk<'a> {
    Fill(&'a PsPath, tiny_skia::FillRule),
    Outline(&'a tiny_skia::Path),
}

impl RegionInk<'_> {
    /// The ink with every point moved by `(-dx, -dy)`, as the hit tests
    /// shift the pixel under test to the origin of a mask.
    fn shifted(
        &self,
        dx: f32,
        dy: f32,
        probe: &crate::limits::LimitProbe,
    ) -> Result<Option<tiny_skia::Path>, PsError> {
        match self {
            RegionInk::Fill(p, _) => p.to_skia_shifted(dx, dy, probe),
            RegionInk::Outline(o) => {
                probe.check_alloc(o.len().saturating_mul(9))?;
                Ok((*o).clone().transform(Transform::from_translate(-dx, -dy)))
            }
        }
    }

    /// Segments it holds, for charging a copy.
    fn segment_count(&self) -> u64 {
        match self {
            RegionInk::Fill(p, _) => p.segs.len() as u64,
            RegionInk::Outline(o) => o.len() as u64,
        }
    }
}

/// `b` out to whole pixels: the pixels a box touches.
fn pixel_box(b: [f32; 4]) -> [f32; 4] {
    [b[0].floor(), b[1].floor(), b[2].ceil(), b[3].ceil()]
}

/// [`Gfx::stroke_cost`]'s estimate of what a stroker call will do.
struct StrokeCost {
    units: u64,
    bytes: usize,
    /// The part of `units` that is the path's segments, not its dashes: what
    /// [`PsPath::groups`] counts, to know whether one stroker call is a group.
    seg_units: u64,
}

/// What `Gfx::stroke` paints: a device path for tiny-skia's stroker, a
/// pen-space outline to fill mapped by L, or a sub-pixel pen's segments
/// grouped by device width.
enum StrokeDraw {
    /// A pen of a pixel or less in device space: the dashed path (the dasher
    /// has run, so the `Stroke` it is drawn with has no dash), for tiny-skia's
    /// hairline scan. `None`: the dasher made nothing.
    Device(Option<tiny_skia::Path>),
    /// The finished outline in device space, to fill nonzero: made by the
    /// stroker a group of subpaths at a time and charged what it came to
    /// before it was kept. `None`: the stroker made nothing.
    Outline(Option<tiny_skia::Path>),
    Hairlines(Vec<(Stroke, tiny_skia::Path)>),
}

impl StrokeDraw {
    /// Device pixels `[x0, y0, x1, y1]` holding everything this stroke
    /// paints with `stroke`, for a shading pattern's layer (#1298): the
    /// path's box grown by the furthest a join or cap reaches past it (a
    /// miter at most `miter_limit` half-widths, a square cap under one and
    /// a half), plus a pixel of anti-aliasing.
    fn device_bounds(&self, stroke: &Stroke) -> [i64; 4] {
        let grow = |b: tiny_skia::Rect, by: f32| {
            [
                (b.left() - by).floor() as i64,
                (b.top() - by).floor() as i64,
                (b.right() + by).ceil() as i64,
                (b.bottom() + by).ceil() as i64,
            ]
        };
        let reach = |s: &Stroke| s.width * 0.5 * s.miter_limit.max(1.5) + 2.0;
        match self {
            StrokeDraw::Device(Some(path)) => grow(path.bounds(), reach(stroke)),
            StrokeDraw::Outline(Some(outline)) => grow(outline.bounds(), 2.0),
            StrokeDraw::Device(None) | StrokeDraw::Outline(None) => [0, 0, 0, 0],
            StrokeDraw::Hairlines(groups) => groups.iter().fold(
                [i64::MAX, i64::MAX, i64::MIN, i64::MIN],
                |b, (thin, path)| {
                    let g = grow(path.bounds(), reach(thin));
                    [
                        b[0].min(g[0]),
                        b[1].min(g[1]),
                        b[2].max(g[2]),
                        b[3].max(g[3]),
                    ]
                },
            ),
        }
    }
}

impl PenSpace {
    /// Whether tiny-skia would draw a pen of diameter `width` under L as
    /// a hairline: both mapped axis vectors at most a pixel by its own
    /// `fast_len` (the longer component plus half the shorter).
    fn is_sub_pixel(&self, width: f32) -> bool {
        let fast_len = |x: f32, y: f32| {
            let (a, b) = (x.abs(), y.abs());
            a.max(b) + a.min(b) / 2.0
        };
        let l = &self.to_device;
        fast_len(l.sx * width, l.ky * width) <= 1.0 && fast_len(l.kx * width, l.sy * width) <= 1.0
    }

    /// Fractional digits to add, over device space's, when writing
    /// pen-space numbers (path, width, dashes) to SVG or PDF: L stretches a
    /// rounding error by up to `stretch`, and the width floor is
    /// `0.1/stretch`, so add the stretch's decimal magnitude.
    fn extra_decimals(&self) -> usize {
        let extra = fmath::log10(self.stretch).ceil().max(0.0) as usize;
        extra.min(6)
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DevPoint {
    pub x: f32,
    pub y: f32,
}

/// Units of work one `shfill` of a `w` x `h` page with `stops` gradient
/// stops is: tiny-skia walks the stops for each pixel, so the cost is the
/// pixels times a base plus a share of the walk (#1219). About 0.6 s at 300
/// dpi letter for 1024 stops.
fn shfill_work(w: usize, h: usize, stops: usize) -> u64 {
    (w as u64)
        .saturating_mul(h as u64)
        .saturating_mul(16 + (stops as u64) / 4)
}

/// Bytes the SVG's second gradient (the smaller root of a radial whose
/// circles are not nested, #1370) takes a stop: its `<stop>` tag and the
/// string it is formatted in, which is why it is held before anything is
/// painted.
const SVG_STOP_BYTES: usize = 256;
/// Work units a pixel of a PNG the SVG embeds costs to encode (#1368), as
/// `shfill_work` counts: a step per 1024.
const PNG_ENCODE_UNITS: u64 = 32;

/// The heap `encode_png` takes beyond its layer for a `px`-pixel image, at
/// most (#1368, #1477): [`PNG_ENCODER_FIXED_BYTES`] and 20 bytes a pixel.
///
/// The per-pixel part: tiny-skia clones the pixmap to demultiply it (4 bytes a
/// pixel); the png crate then deflates the whole image into one vector
/// (`zlib_encoded`) and only afterwards copies it in chunks into the output
/// vector, so at the peak both are alive and the output is growing by doubling
/// (the old and the new buffer together): the clone, a vector of up to twice
/// the compressed size `z`, and a growing one of up to three times: 4 + 5 z
/// bytes a pixel. A layer's colours are opaque inside the shading, so `z` is
/// its entropy, 3 bytes a pixel at the most (an image of independent random
/// colours: 3.4 measured, alpha and the filter bytes included; the BBox
/// mask's edges compress). Measured at eleven sizes from 300 to 2000 pixels a
/// side, the peak ran from 9.1 to 16.2 bytes a pixel with where the doubling
/// fell; the bound is 4 + 5 x 3.1 = 19.5, and 20 holds it. Re-measured with the
/// fixed part below (1 x 1 to 300 x 300, flat and random colours) the peak
/// stayed under `20 px` plus it.
fn png_encode_bytes(px: usize) -> usize {
    px.saturating_mul(20)
        .saturating_add(PNG_ENCODER_FIXED_BYTES)
}

/// The heap the png crate's default (miniz) compressor takes whatever the image
/// is (#1477): measured with the tracking allocator, a 1 x 1 image's
/// `encode_png` peaks 319,562 bytes past it (the buffers are the compressor's,
/// the same at 2 x 2 and 8 x 8, 320,702 at 16 x 16), the fixed part of every
/// peak at the sizes where it matters. 384 KiB holds it with room.
const PNG_ENCODER_FIXED_BYTES: usize = 384 * 1024;

/// Units of work writing that second gradient for `stops` stops is: a tag a
/// stop, about as much as painting 500 pixels.
fn svg_second_gradient_work(stops: usize) -> u64 {
    (stops as u64).saturating_mul(512)
}

/// Rows of the page one `shfill` strip paints between looks at the limits:
/// about [`SHFILL_STRIP_WORK`] units, so a strip is milliseconds.
fn shfill_strip_rows(w: usize, stops: usize) -> usize {
    (SHFILL_STRIP_WORK / shfill_work(w.max(1), 1, stops).max(1)).max(1) as usize
}

/// Units of `shfill` work between two looks at the limits.
const SHFILL_STRIP_WORK: u64 = 1 << 22;

/// A `shfill` with a `/BBox` whose box costs less than this many units (about
/// 0.07 s) is one `fill_path`, as with no limits; a dearer one is painted in
/// strips through a coverage mask (#1235), which can differ from the one
/// fill by a level on an edge pixel under a clip. Nothing ordinary reaches it:
/// 16 units a pixel is a box of 16 million pixels for a two-stop ramp.
const POLLED_BBOX_SHFILL_WORK: u64 = 1 << 28;

/// A clip whose [`PsPath::raster_work`] reaches this many units is rasterised
/// by [`crate::coverage`], which can be stopped, not by tiny-skia (#1219).
const POLLED_CLIP_WORK: u64 = 1 << 25;

/// The device coordinate past which tiny-skia's anti-aliased `fill_path` is not
/// trusted (#1522). It supersamples 4x4 and keeps coordinates in `i32` after
/// the shift, so a path reaching 2^29 (about 5e8) pixels either drops its ink or
/// panics on an `unwrap` in its `alpha_runs.rs` (the base panics on a diagonal
/// to 6e8 and draws nothing for some paths at 1e9). A path at or beyond this
/// (2^28, half that) goes to [`crate::coverage`], which clips each edge to the
/// canvas and, for a far one, does so in `f64`; every ordinary page is far
/// inside this range, so its pixels are tiny-skia's, unchanged.
const RASTER_SAFE_COORD: f32 = 268_435_456.0;

/// The widest pen the raster draws, in device pixels (2^24; in pen space, when
/// the CTM is not a similarity, it is 2^24 pen units, so the narrow device axis
/// of a pen stretched by 1e4 or more is narrower than the page). Past it `f32`
/// can no longer place the stroker's outline to a pixel, and the stroker's
/// arithmetic overflows (a width of 1e30 squares past `f32::MAX`) or paints
/// garbage, so a wider pen is drawn as this one (#1522). It still covers any
/// canvas the path is within millions of pixels of, which is all a wider pen
/// would have covered; gs, in fixed point, stops at 2^23 for the same reason
/// (`1e8 setlinewidth ... strokepath pathbbox` is clamped there).
const MAX_STROKE_WIDTH: f32 = 16_777_216.0;

/// The longest dash length or phase kept, in device pixels (2^60).
const MAX_DASH_PX: f64 = 1_152_921_504_606_846_976.0;

/// Whether tiny-skia's anti-aliased fill must not be given a path with these
/// bounds ([`RASTER_SAFE_COORD`]).
fn beyond_raster_range(b: &tiny_skia::Rect) -> bool {
    [b.left(), b.top(), b.right(), b.bottom()]
        .iter()
        .any(|c| c.abs() >= RASTER_SAFE_COORD)
}

/// Work units charged for making one edge in [`PsPath::raster_work`]: a
/// cubic's setup is a good deal more than one sub-scanline's walk.
const EDGE_SETUP_WORK: f64 = 16.0;

/// [`PsPath::raster_work`] for one cubic, given the y of its four points:
/// it is cut at the turns in y, and each piece is an edge.
fn cubic_y_work(y: [f64; 4], span: &impl Fn(f64, f64) -> f64) -> f64 {
    let at = |t: f64| {
        let s = 1.0 - t;
        s * s * s * y[0] + 3.0 * s * s * t * y[1] + 3.0 * s * t * t * y[2] + t * t * t * y[3]
    };
    // B'(t) / 3 = a t^2 + b t + c.
    let (d0, d1, d2) = (y[1] - y[0], y[2] - y[1], y[3] - y[2]);
    let (a, b, c) = (d0 - 2.0 * d1 + d2, 2.0 * (d1 - d0), d0);
    let mut ts = [0.0f64, 0.0, 0.0, 1.0];
    let mut n = 1;
    let mut add = |t: f64| {
        if t > 0.0 && t < 1.0 {
            ts[n] = t;
            n += 1;
        }
    };
    if a.abs() > 1e-12 * (b.abs() + c.abs()).max(1e-300) {
        let disc = b * b - 4.0 * a * c;
        if disc >= 0.0 {
            let q = disc.sqrt();
            let (r1, r2) = ((-b - q) / (2.0 * a), (-b + q) / (2.0 * a));
            add(r1.min(r2));
            add(r1.max(r2));
        }
    } else if b != 0.0 {
        add(-c / b);
    }
    ts[n] = 1.0;
    n += 1;
    let mut work = 0.0;
    for w in ts[..n].windows(2) {
        work += EDGE_SETUP_WORK + span(at(w[0]), at(w[1]));
    }
    work
}

#[derive(Clone, PartialEq)]
enum Seg {
    Move(DevPoint),
    Line(DevPoint),
    Curve(DevPoint, DevPoint, DevPoint),
    Close,
}

/// One current-path element, device space — `pathforall`'s snapshot
/// view (the ops layer converts to user space via `device_to_user`).
#[derive(Clone, Copy)]
pub enum PathElement {
    Move(DevPoint),
    Line(DevPoint),
    Curve(DevPoint, DevPoint, DevPoint),
    Close,
}

/// The current path, in device space, plus the bookkeeping `currentpoint`
/// and `closepath` need.
#[derive(Clone, Default, PartialEq)]
pub struct PsPath {
    segs: Vec<Seg>,
    current: Option<DevPoint>,
    subpath_start: Option<DevPoint>,
    /// What `setbbox` set (#1264): the device box every point added to the
    /// path must lie in, `[x0, y0, x1, y1]`. A path property as in gs, so
    /// `newpath` forgets it and `grestore` brings the old one back.
    bbox: Option<[f32; 4]>,
}

/// How much `setbbox` widens its box on every side, in 1/256ths of a device
/// pixel: 3, which gs does (`0 0 10 10 setbbox pathbbox` is `-0.0117 -0.0117
/// 10.0117 10.0117`), after rounding the box outward onto its grid
/// (`0.001 0.001 10.001 10.001` is `-3 -3 2564 2564` in 256ths). The box is
/// looked at in 1/256 steps, gs's own grid.
const BBOX_RIM: f64 = 3.0;

/// A path as it was, for taking back what an operator that failed part-way
/// had added ([`PsPath::mark`]). The newest segment is kept because a
/// `moveto` after a `moveto` overwrites it in place.
pub(crate) struct PathMark {
    len: usize,
    last: Option<Seg>,
    current: Option<DevPoint>,
    subpath_start: Option<DevPoint>,
    bbox: Option<[f32; 4]>,
}

impl PsPath {
    pub fn is_empty(&self) -> bool {
        self.segs.is_empty()
    }

    /// The bytes a copy of the path takes (a `gsave` copies it): what an
    /// operator that saves the state asks the memory limit about first.
    pub(crate) fn copy_bytes(&self) -> usize {
        self.segs.len().saturating_mul(std::mem::size_of::<Seg>())
    }

    /// True when the path has a line, curve or `closepath`, not just
    /// `moveto`s: a lone `moveto` bounds no region.
    pub(crate) fn has_drawing_segment(&self) -> bool {
        self.segs.iter().any(|s| !matches!(s, Seg::Move(_)))
    }

    pub fn current(&self) -> Option<DevPoint> {
        self.current
    }

    pub(crate) fn move_to(&mut self, p: DevPoint) {
        // Collapse consecutive moves: the earlier one starts an empty
        // subpath nothing can ever reference. Keeps show's per-glyph
        // pen advances from bloating the path.
        if let Some(Seg::Move(last)) = self.segs.last_mut() {
            *last = p;
        } else {
            self.segs.push(Seg::Move(p));
        }
        self.current = Some(p);
        self.subpath_start = Some(p);
    }

    pub(crate) fn line_to(&mut self, p: DevPoint) {
        self.segs.push(Seg::Line(p));
        self.current = Some(p);
    }

    /// Every point in the path, control points included — enough for a
    /// conservative bounding box.
    pub fn points(&self) -> Vec<DevPoint> {
        let mut out = Vec::new();
        for seg in &self.segs {
            match *seg {
                Seg::Move(p) | Seg::Line(p) => out.push(p),
                Seg::Curve(c1, c2, p) => out.extend([c1, c2, p]),
                Seg::Close => {}
            }
        }
        out
    }

    /// What filling this path costs a scan converter whose cost grows with
    /// the rows its edges cross (tiny-skia's 4x4 supersampler, which
    /// visits every active edge on each of four sub-scanlines a row): one
    /// unit per sub-scanline an edge spans on a canvas `height` rows tall,
    /// and [`EDGE_SETUP_WORK`] an edge for building it (#1219). A curve is
    /// split where it turns in y, as the scan converter does, and a
    /// subpath is closed as a fill closes it. An estimate from the
    /// endpoints and the turning points alone, in one pass over the
    /// segments, so a path can be told apart from a cheap one before
    /// anything is rasterised. A NaN or infinite coordinate counts as the edge
    /// of the canvas, so such an edge costs at most the canvas's rows.
    pub(crate) fn raster_work(&self, height: f32) -> u64 {
        let h = f64::from(height);
        // Sub-scanlines an edge from `a` to `b` crosses on the canvas.
        let span = |a: f64, b: f64| -> f64 {
            let (lo, hi) = if a < b { (a, b) } else { (b, a) };
            let (lo, hi) = (lo.max(0.0), hi.min(h));
            if hi > lo { (hi - lo) * 4.0 } else { 0.0 }
        };
        let mut work = 0.0f64;
        let (mut cur, mut start): (Option<DevPoint>, Option<DevPoint>) = (None, None);
        let close = |work: &mut f64, cur: Option<DevPoint>, start: Option<DevPoint>| {
            if let (Some(c), Some(s)) = (cur, start)
                && c != s
            {
                *work += EDGE_SETUP_WORK + span(f64::from(c.y), f64::from(s.y));
            }
        };
        for seg in &self.segs {
            match *seg {
                Seg::Move(p) => {
                    close(&mut work, cur, start);
                    cur = Some(p);
                    start = Some(p);
                }
                Seg::Line(p) => {
                    if let Some(c) = cur {
                        work += EDGE_SETUP_WORK + span(f64::from(c.y), f64::from(p.y));
                    }
                    cur = Some(p);
                }
                Seg::Curve(c1, c2, p) => {
                    if let Some(c) = cur {
                        let y = [c.y, c1.y, c2.y, p.y].map(f64::from);
                        work += cubic_y_work(y, &span);
                    }
                    cur = Some(p);
                }
                Seg::Close => {
                    close(&mut work, cur, start);
                    cur = start;
                }
            }
        }
        close(&mut work, cur, start);
        work as u64
    }

    /// Device-space bounding box `[llx, lly, urx, ury]` of every path
    /// point, curve control points included (the PLRM allows it, and gs
    /// does it). `None` for an empty path.
    fn device_bbox(&self) -> Option<[f32; 4]> {
        let mut b: Option<[f32; 4]> = None;
        let mut grow = |p: DevPoint| {
            b = Some(match b {
                None => [p.x, p.y, p.x, p.y],
                Some(b) => [b[0].min(p.x), b[1].min(p.y), b[2].max(p.x), b[3].max(p.y)],
            });
        };
        for seg in &self.segs {
            match *seg {
                Seg::Move(p) | Seg::Line(p) => grow(p),
                Seg::Curve(c1, c2, p) => {
                    grow(c1);
                    grow(c2);
                    grow(p);
                }
                Seg::Close => {}
            }
        }
        b
    }

    /// The exact box `[x0, y0, x1, y1]` of what the path draws, in device
    /// space (#1652): the extremes of each curve (not its control points) and
    /// of each line, and nothing for a `moveto` no segment leaves. `None` for
    /// a path that draws nothing. One pass over the segments, no allocation.
    pub(crate) fn tight_bounds(&self) -> Option<[f64; 4]> {
        let mut b = [
            f64::INFINITY,
            f64::INFINITY,
            f64::NEG_INFINITY,
            f64::NEG_INFINITY,
        ];
        let mut grow = |x: f64, y: f64| {
            b = [b[0].min(x), b[1].min(y), b[2].max(x), b[3].max(y)];
        };
        let at = |p: DevPoint| (f64::from(p.x), f64::from(p.y));
        let (mut cur, mut start, mut open) = ((0.0, 0.0), (0.0, 0.0), false);
        for seg in &self.segs {
            match *seg {
                Seg::Move(p) => {
                    cur = at(p);
                    start = cur;
                    open = false;
                }
                Seg::Line(p) => {
                    if !open {
                        grow(cur.0, cur.1);
                        open = true;
                    }
                    cur = at(p);
                    grow(cur.0, cur.1);
                }
                Seg::Curve(c1, c2, p) => {
                    if !open {
                        grow(cur.0, cur.1);
                        open = true;
                    }
                    let (c1, c2, end) = (at(c1), at(c2), at(p));
                    for t in cubic_extrema(cur.0, c1.0, c2.0, end.0) {
                        grow(cubic_at(cur.0, c1.0, c2.0, end.0, t), cur.1);
                    }
                    for t in cubic_extrema(cur.1, c1.1, c2.1, end.1) {
                        grow(cur.0, cubic_at(cur.1, c1.1, c2.1, end.1, t));
                    }
                    cur = end;
                    grow(cur.0, cur.1);
                }
                Seg::Close => cur = start,
            }
        }
        (b[0] <= b[2] && b[1] <= b[3]).then_some(b)
    }

    pub(crate) fn curve_to(&mut self, c1: DevPoint, c2: DevPoint, p: DevPoint) {
        self.segs.push(Seg::Curve(c1, c2, p));
        self.current = Some(p);
    }

    /// Whether a `lineto` or `curveto` can continue the path: there is a
    /// current point and a subpath it belongs to. After a user path took
    /// away a pending moveto there is the first and not the second.
    pub(crate) fn can_extend(&self) -> bool {
        self.current.is_some() && self.subpath_start.is_some()
    }

    /// Add `other`'s segments after this path's, the current point being
    /// where `other` ends.
    fn append(&mut self, other: PsPath) {
        if other.segs.is_empty() {
            return;
        }
        self.segs.extend(other.segs);
        self.current = other.current;
        self.subpath_start = other.subpath_start;
    }

    /// How many segments the path has.
    pub(crate) fn seg_count(&self) -> usize {
        self.segs.len()
    }

    /// Segment `i` as `pathforall` lists it, in device space.
    pub(crate) fn element_at(&self, i: usize) -> Option<PathElement> {
        self.segs.get(i).map(|s| match *s {
            Seg::Move(p) => PathElement::Move(p),
            Seg::Line(p) => PathElement::Line(p),
            Seg::Curve(a, b, p) => PathElement::Curve(a, b, p),
            Seg::Close => PathElement::Close,
        })
    }

    /// Where the path stands now, for [`rollback`](Self::rollback).
    fn mark(&self) -> PathMark {
        PathMark {
            len: self.segs.len(),
            last: self.segs.last().cloned(),
            current: self.current,
            subpath_start: self.subpath_start,
            bbox: self.bbox,
        }
    }

    /// Take back everything added since `mark`, including a `moveto` that
    /// overwrote the newest segment: the path is as it was.
    fn rollback(&mut self, mark: PathMark) {
        self.segs.truncate(mark.len);
        if let Some(last) = mark.last {
            // The newest segment as it was: overwritten in place by a
            // `moveto`, or taken away whole by a user path.
            if self.segs.len() == mark.len {
                if let Some(slot) = self.segs.last_mut() {
                    *slot = last;
                }
            } else {
                self.segs.push(last);
            }
        }
        self.current = mark.current;
        self.subpath_start = mark.subpath_start;
        self.bbox = mark.bbox;
    }

    /// Whether `p` lies in the `setbbox` box, if there is one. gs compares
    /// in 1/256 steps (it keeps every path point on that grid), so a
    /// coordinate a hair past the rim still rounds onto it.
    fn bbox_allows(&self, p: DevPoint) -> bool {
        let Some(b) = self.bbox else { return true };
        let q = |v: f32| (f64::from(v) * 256.0).round();
        q(p.x) >= q(b[0]) && q(p.x) <= q(b[2]) && q(p.y) >= q(b[1]) && q(p.y) <= q(b[3])
    }

    /// The points of the segments from `from` on, in a form the `setbbox`
    /// check can walk (control points included).
    fn bbox_allows_from(&self, from: usize) -> bool {
        self.bbox_allows_segs(&self.segs[from.min(self.segs.len())..])
    }

    /// Whether every point of `segs` (control points included) lies in the
    /// `setbbox` box, if there is one.
    fn bbox_allows_segs(&self, segs: &[Seg]) -> bool {
        segs.iter().all(|s| match *s {
            Seg::Move(p) | Seg::Line(p) => self.bbox_allows(p),
            Seg::Curve(a, b, p) => [a, b, p].into_iter().all(|q| self.bbox_allows(q)),
            Seg::Close => true,
        })
    }

    /// The subpaths of this path whose box (control points included) meets
    /// `rect`, `[x0, y0, x1, y1]` in device space, each beginning with its
    /// own `moveto` (#1264). For a fill this is exact, since a subpath is
    /// closed by a fill and a point outside its box has winding zero for
    /// it; for a stroke `rect` is the pixel grown by how far a stroke can
    /// reach. A path of a million subpaths and a pixel that touches three
    /// of them is then three subpaths' work for everything after this.
    ///
    /// One pass, the probe looked at every [`FLATTEN_POLL`] segments with
    /// the copy's heap growth in view, and the whole count held against the
    /// step limit at the end (a step per 1024 segments scanned, which the
    /// operator charges too).
    pub(crate) fn near(
        &self,
        rect: [f32; 4],
        probe: &crate::limits::LimitProbe,
    ) -> Result<PsPath, PsError> {
        const EMPTY: [f32; 4] = [
            f32::INFINITY,
            f32::INFINITY,
            f32::NEG_INFINITY,
            f32::NEG_INFINITY,
        ];
        let mut out = PsPath::default();
        // The subpath being scanned: its segments `lo..i`, its box, and the
        // point it starts at, which a subpath begun by a lineto after a
        // closepath takes from the one before it.
        let (mut lo, mut closed) = (0usize, false);
        let (mut bb, mut origin, mut implicit) = (EMPTY, None::<DevPoint>, None::<DevPoint>);
        let mut keep = |segs: &[Seg],
                        bb: [f32; 4],
                        implicit: Option<DevPoint>|
         -> Result<(), PsError> {
            let meets = !(bb[0] > rect[2] || bb[2] < rect[0] || bb[1] > rect[3] || bb[3] < rect[1]);
            if meets && !segs.is_empty() {
                // The heap is asked before the copy is made (Codex, PR #1460).
                probe.check_alloc((segs.len() + 1).saturating_mul(std::mem::size_of::<Seg>()))?;
                out.segs.extend(implicit.map(Seg::Move));
                out.segs.extend_from_slice(segs);
            }
            Ok(())
        };
        let grow = |bb: &mut [f32; 4], p: DevPoint| {
            bb[0] = bb[0].min(p.x);
            bb[1] = bb[1].min(p.y);
            bb[2] = bb[2].max(p.x);
            bb[3] = bb[3].max(p.y);
        };
        for (i, seg) in self.segs.iter().enumerate() {
            let begins = i > 0
                && match seg {
                    Seg::Move(_) => true,
                    Seg::Line(_) | Seg::Curve(..) => closed,
                    Seg::Close => false,
                };
            if begins {
                keep(&self.segs[lo..i], bb, implicit)?;
                (lo, closed, bb, implicit) = (i, false, EMPTY, None);
            }
            if i == lo {
                // A subpath's first segment: a moveto names its start, any
                // other segment starts where the subpath before left off.
                match seg {
                    Seg::Move(p) => origin = Some(*p),
                    _ => {
                        implicit = origin;
                        if let Some(p) = origin {
                            grow(&mut bb, p);
                        }
                    }
                }
            }
            match *seg {
                Seg::Move(p) | Seg::Line(p) => grow(&mut bb, p),
                Seg::Curve(a, b, p) => [a, b, p].into_iter().for_each(|q| grow(&mut bb, q)),
                Seg::Close => closed = true,
            }
            if i % FLATTEN_POLL == FLATTEN_POLL - 1 {
                probe.check((i / 1024) as u64)?;
            }
        }
        keep(&self.segs[lo..], bb, implicit)?;
        probe.check((self.segs.len() / 1024) as u64)?;
        out.current = self.current;
        out.subpath_start = self.subpath_start;
        Ok(out)
    }

    /// This path cut into pieces of about `max_units` of stroking work (a
    /// line or close 8, a curve 64: [`Gfx::stroke_cost`]'s units), each a
    /// whole number of subpaths. A single subpath dearer than that is a
    /// piece of its own. Needs every subpath to begin with a `moveto`, as
    /// [`near`](Self::near) leaves them.
    fn groups<'a>(
        &'a self,
        max_units: u64,
        probe: &'a crate::limits::LimitProbe,
    ) -> impl Iterator<Item = Result<PsPath, PsError>> + 'a {
        let mut at = 0;
        std::iter::from_fn(move || {
            if at >= self.segs.len() {
                return None;
            }
            let (mut end, mut units) = (at, 0u64);
            while end < self.segs.len() {
                if end > at && units >= max_units && matches!(self.segs[end], Seg::Move(_)) {
                    break;
                }
                units += match self.segs[end] {
                    Seg::Move(_) => 0,
                    Seg::Line(_) | Seg::Close => 8,
                    Seg::Curve(..) => 64,
                };
                end += 1;
            }
            // The piece is a copy: the heap is asked first.
            let bytes = (end - at).saturating_mul(std::mem::size_of::<Seg>());
            if let Err(e) = probe.check_alloc(bytes) {
                at = self.segs.len();
                return Some(Err(e));
            }
            let piece = PsPath {
                segs: self.segs[at..end].to_vec(),
                ..PsPath::default()
            };
            at = end;
            Some(Ok(piece))
        })
    }

    /// [`to_skia`](Self::to_skia) with every point moved by `(-dx, -dy)`:
    /// the hit tests rasterise the one pixel at `(dx, dy)` as the pixel at
    /// the origin of a 1 x 1 mask. Subtracting a whole number keeps what
    /// is near the pixel exact.
    fn to_skia_shifted(
        &self,
        dx: f32,
        dy: f32,
        probe: &crate::limits::LimitProbe,
    ) -> Result<Option<tiny_skia::Path>, PsError> {
        // The builder is made at its final size, after the heap is asked
        // for it (a point is 8 bytes, a verb 1).
        let points: usize = self
            .segs
            .iter()
            .map(|s| match s {
                Seg::Move(_) | Seg::Line(_) => 1,
                Seg::Curve(..) => 3,
                Seg::Close => 0,
            })
            .sum();
        probe.check_alloc(points.saturating_mul(8).saturating_add(self.segs.len()))?;
        let mut pb = PathBuilder::with_capacity(self.segs.len(), points);
        for (i, seg) in self.segs.iter().enumerate() {
            match *seg {
                Seg::Move(p) => pb.move_to(p.x - dx, p.y - dy),
                Seg::Line(p) => pb.line_to(p.x - dx, p.y - dy),
                Seg::Curve(a, b, p) => {
                    pb.cubic_to(a.x - dx, a.y - dy, b.x - dx, b.y - dy, p.x - dx, p.y - dy)
                }
                Seg::Close => pb.close(),
            }
            if i % FLATTEN_POLL == FLATTEN_POLL - 1 {
                probe.check((i / 1024) as u64)?;
            }
        }
        Ok(pb.finish())
    }

    /// Snapshot for `pathforall` enumeration.
    pub fn elements(&self) -> Vec<PathElement> {
        self.segs
            .iter()
            .map(|s| match *s {
                Seg::Move(p) => PathElement::Move(p),
                Seg::Line(p) => PathElement::Line(p),
                Seg::Curve(c1, c2, p) => PathElement::Curve(c1, c2, p),
                Seg::Close => PathElement::Close,
            })
            .collect()
    }

    /// `flattenpath`: the same path with every curve subdivided to line
    /// segments. Tolerance is fixed at a quarter device pixel — we
    /// don't model `setflat`, and found files that call flattenpath
    /// want the shape, not a particular chord count (documented
    /// deviation; gs honors flatness).
    ///
    /// Under the limits (#1188): a curve can
    /// come to 65,536 chords (depth 16), so a path of a few thousand huge
    /// curves was gigabytes in one `flattenpath`. The probe is looked at
    /// every [`FLATTEN_POLL`] segments it writes, its heap cap included
    /// (both paths are alive then), a step per 1024 segments, and the whole
    /// count once more at the end. Also gives that count, for the operator
    /// to charge.
    pub(crate) fn flattened_limited(
        &self,
        probe: &crate::limits::LimitProbe,
    ) -> Result<(PsPath, usize), PsError> {
        const TOL: f32 = 0.25;
        fn mid(a: DevPoint, b: DevPoint) -> DevPoint {
            DevPoint {
                x: (a.x + b.x) * 0.5,
                y: (a.y + b.y) * 0.5,
            }
        }
        // Distance from p to the chord a..b.
        fn chord_dist(p: DevPoint, a: DevPoint, b: DevPoint) -> f32 {
            let (dx, dy) = (b.x - a.x, b.y - a.y);
            let len2 = dx * dx + dy * dy;
            if len2 < 1e-12 {
                return crate::fmath::hypotf(p.x - a.x, p.y - a.y);
            }
            let t = (((p.x - a.x) * dx + (p.y - a.y) * dy) / len2).clamp(0.0, 1.0);
            crate::fmath::hypotf(p.x - (a.x + t * dx), p.y - (a.y + t * dy))
        }
        // De Casteljau: split at t=1/2 until the control points hug the
        // chord, then emit the chord.
        struct Flat<'a> {
            out: PsPath,
            /// Segments written: chords and the copied moves, lines and
            /// closes alike (a million straight lines are copied too).
            count: usize,
            probe: &'a crate::limits::LimitProbe,
        }
        impl Flat<'_> {
            fn wrote(&mut self) -> Result<(), PsError> {
                self.count += 1;
                if self.count.is_multiple_of(FLATTEN_POLL) {
                    self.probe.check((self.count / 1024) as u64)?;
                }
                Ok(())
            }
        }
        fn subdivide(
            f: &mut Flat,
            p0: DevPoint,
            c1: DevPoint,
            c2: DevPoint,
            p3: DevPoint,
            depth: u8,
        ) -> Result<(), PsError> {
            if depth >= 16 || (chord_dist(c1, p0, p3) <= TOL && chord_dist(c2, p0, p3) <= TOL) {
                f.out.line_to(p3);
                return f.wrote();
            }
            let (ab, bc, cd) = (mid(p0, c1), mid(c1, c2), mid(c2, p3));
            let (abc, bcd) = (mid(ab, bc), mid(bc, cd));
            let m = mid(abc, bcd);
            subdivide(f, p0, ab, abc, m, depth + 1)?;
            subdivide(f, m, bcd, cd, p3, depth + 1)
        }
        let mut f = Flat {
            out: PsPath::default(),
            count: 0,
            probe,
        };
        for seg in &self.segs {
            match *seg {
                Seg::Move(p) => f.out.move_to(p),
                Seg::Line(p) => f.out.line_to(p),
                Seg::Curve(c1, c2, p) => {
                    let start = f.out.current().unwrap_or(p);
                    subdivide(&mut f, start, c1, c2, p, 0)?;
                    continue;
                }
                Seg::Close => f.out.close(),
            }
            f.wrote()?;
        }
        // The whole count against the step limit before the caller takes
        // the path, so a limit leaves the current path as it was.
        probe.check((f.count / 1024) as u64)?;
        Ok((f.out, f.count))
    }

    /// `reversepath` (#1266): the same points walked the other way. Each
    /// subpath keeps its open or closed state; a curve's control points
    /// swap; the subpaths come out last first. A lineto or curveto right
    /// after a `closepath` starts a subpath at the closed one's start, as
    /// `pathforall` shows it, so it is its own subpath here. A trailing
    /// lone `moveto` is dropped when any other subpath exists and kept when
    /// it is the whole path, which is what Ghostscript does. The current
    /// point is the end of the last subpath written (the start of a closed
    /// one), as the builders leave it.
    ///
    /// Under the limits (#1188's shape): the copy is held against the heap
    /// cap before it is made, the probe is looked at every
    /// [`FLATTEN_POLL`] segments in both passes, and a step is charged per
    /// 1024 segments written (the count is given back for the operator to
    /// charge). Gives a new path, so a limit that stops it leaves the
    /// current path as it was.
    pub(crate) fn reversed_limited(
        &self,
        probe: &crate::limits::LimitProbe,
    ) -> Result<(PsPath, usize), PsError> {
        /// One subpath: its drawing segments are `segs[lo..hi]`, the last of
        /// them a `Close` if it is closed; `start` is where it begins.
        struct Sub {
            lo: usize,
            hi: usize,
            start: DevPoint,
        }
        let n = self.segs.len();
        // A subpath begins at a moveto, or at the first line or curve after
        // a close (it starts at the subpath that was closed).
        let begins = |i: usize| match self.segs[i] {
            Seg::Move(_) => true,
            Seg::Line(_) | Seg::Curve(..) => i > 0 && matches!(self.segs[i - 1], Seg::Close),
            Seg::Close => false,
        };
        let mut count = 0usize;
        for i in 0..n {
            if begins(i) {
                count += 1;
            }
            if i % FLATTEN_POLL == FLATTEN_POLL - 1 {
                probe.check((i / 1024) as u64)?;
            }
        }
        // The copy has the original's segments, and a moveto more for each
        // subpath that began without one. Both vectors are held against the
        // heap cap before either is made.
        let cap = n.saturating_add(count);
        probe.check_alloc(
            count
                .saturating_mul(std::mem::size_of::<Sub>())
                .saturating_add(cap.saturating_mul(std::mem::size_of::<Seg>())),
        )?;
        let mut subs: Vec<Sub> = Vec::with_capacity(count);
        let mut start = DevPoint { x: 0.0, y: 0.0 };
        for (i, seg) in self.segs.iter().enumerate() {
            if begins(i) {
                if let Some(last) = subs.last_mut() {
                    last.hi = i;
                }
                let lo = match *seg {
                    Seg::Move(p) => {
                        start = p;
                        i + 1
                    }
                    _ => i,
                };
                subs.push(Sub { lo, hi: n, start });
            }
            if i % FLATTEN_POLL == FLATTEN_POLL - 1 {
                probe.check((i / 1024) as u64)?;
            }
        }
        let end_of = |seg: &Seg| match *seg {
            Seg::Move(p) | Seg::Line(p) | Seg::Curve(_, _, p) => Some(p),
            Seg::Close => None,
        };
        let mut out = PsPath {
            segs: Vec::with_capacity(cap),
            ..PsPath::default()
        };
        let mut written = 0usize;
        for sub in subs.iter().rev() {
            let body = &self.segs[sub.lo..sub.hi];
            let closed = matches!(body.last(), Some(Seg::Close));
            let items = if closed {
                &body[..body.len() - 1]
            } else {
                body
            };
            if items.is_empty() && !closed && subs.len() > 1 {
                continue;
            }
            // Every segment written counts toward the look at the limits,
            // the movetos and closes of a path of empty subpaths as much as
            // its lines (#1266, Codex round 1).
            let mut wrote = |probe: &crate::limits::LimitProbe| -> Result<(), PsError> {
                written += 1;
                if written.is_multiple_of(FLATTEN_POLL) {
                    probe.check((written / 1024) as u64)?;
                }
                Ok(())
            };
            out.move_to(items.last().and_then(end_of).unwrap_or(sub.start));
            wrote(probe)?;
            for (j, seg) in items.iter().enumerate().rev() {
                // The point this segment started from.
                let from = match j.checked_sub(1) {
                    Some(k) => end_of(&items[k]).unwrap_or(sub.start),
                    None => sub.start,
                };
                match *seg {
                    Seg::Curve(c1, c2, _) => out.curve_to(c2, c1, from),
                    _ => out.line_to(from),
                }
                wrote(probe)?;
            }
            if closed {
                out.close();
                wrote(probe)?;
            }
        }
        probe.check((out.segs.len() / 1024) as u64)?;
        let total = out.segs.len();
        Ok((out, total))
    }

    /// Build a path from a tiny-skia one (the stroker's output). Goes
    /// through the builders so `current` and `subpath_start` stay right;
    /// quads become the equivalent cubics.
    pub(crate) fn from_skia(path: &tiny_skia::Path) -> PsPath {
        use tiny_skia::PathSegment;
        let dp = |p: tiny_skia::Point| DevPoint { x: p.x, y: p.y };
        let mut out = PsPath::default();
        let mut cur = DevPoint { x: 0.0, y: 0.0 };
        for seg in path.segments() {
            match seg {
                PathSegment::MoveTo(p) => {
                    cur = dp(p);
                    out.move_to(cur);
                }
                PathSegment::LineTo(p) => {
                    cur = dp(p);
                    out.line_to(cur);
                }
                PathSegment::QuadTo(q, p) => {
                    let (q, p) = (dp(q), dp(p));
                    let third = |a: DevPoint, b: DevPoint| DevPoint {
                        x: a.x + (b.x - a.x) * (2.0 / 3.0),
                        y: a.y + (b.y - a.y) * (2.0 / 3.0),
                    };
                    out.curve_to(third(cur, q), third(p, q), p);
                    cur = p;
                }
                PathSegment::CubicTo(a, b, p) => {
                    cur = dp(p);
                    out.curve_to(dp(a), dp(b), cur);
                }
                PathSegment::Close => out.close(),
            }
        }
        out
    }

    /// This path with every point mapped by the linear map `m`, laid out
    /// like a CTM's linear part (`[sx, ky, kx, sy]`: x' = sx·x + kx·y,
    /// y' = ky·x + sy·y) and applied in f64. `None` if a point leaves the
    /// f32 range. `stroke`'s pen space under an anisotropic CTM (#1196).
    fn linear_mapped(&self, m: [f64; 4]) -> Option<PsPath> {
        let map = |p: DevPoint| {
            let (x, y) = (f64::from(p.x), f64::from(p.y));
            let q = DevPoint {
                x: (m[0] * x + m[2] * y) as f32,
                y: (m[1] * x + m[3] * y) as f32,
            };
            (q.x.is_finite() && q.y.is_finite()).then_some(q)
        };
        let segs = self
            .segs
            .iter()
            .map(|s| {
                Some(match *s {
                    Seg::Move(p) => Seg::Move(map(p)?),
                    Seg::Line(p) => Seg::Line(map(p)?),
                    Seg::Curve(a, b, p) => Seg::Curve(map(a)?, map(b)?, map(p)?),
                    Seg::Close => Seg::Close,
                })
            })
            .collect::<Option<Vec<Seg>>>()?;
        Some(PsPath {
            segs,
            current: self.current.and_then(map),
            subpath_start: self.subpath_start.and_then(map),
            bbox: None,
        })
    }

    /// Each subpath's segments, its first point (`None` for a stray run
    /// with no point to start from), and whether it never leaves that
    /// point (`moveto closepath`, or a `lineto` back to the start).
    ///
    /// A subpath ends at the next `moveto`, and also at a `closepath`
    /// that a drawing segment follows: that segment begins a new subpath
    /// at the point the close returned to, as `pathforall` reports it.
    /// `same` says whether two points are one. Every segment looked at is
    /// counted on `meter`, which looks at the limits as it goes (an error
    /// from it ends the walk).
    fn subpaths<'a>(
        &'a self,
        same: impl Fn(DevPoint, DevPoint) -> bool + 'a,
        meter: &'a Meter<'a>,
    ) -> impl Iterator<Item = Result<(&'a [Seg], Option<DevPoint>, bool), PsError>> + 'a {
        let mut i = 0;
        let mut current: Option<DevPoint> = None;
        std::iter::from_fn(move || {
            if i >= self.segs.len() {
                return None;
            }
            let mut end = i + 1;
            let mut closed = false;
            while let Some(seg) = self.segs.get(end) {
                if let Err(e) = meter.tick(1) {
                    i = self.segs.len();
                    return Some(Err(e));
                }
                match seg {
                    Seg::Move(_) => break,
                    Seg::Close => closed = true,
                    _ if closed => break,
                    _ => {}
                }
                end += 1;
            }
            let sub = &self.segs[i..end];
            i = end;
            let start = match sub[0] {
                Seg::Move(p) => Some(p),
                _ => current,
            };
            current = start;
            let mut moves = false;
            for s in sub {
                if let Err(e) = meter.tick(1) {
                    i = self.segs.len();
                    return Some(Err(e));
                }
                moves = match *s {
                    Seg::Move(_) | Seg::Close => false,
                    Seg::Line(p) => !start.is_some_and(|st| same(st, p)),
                    Seg::Curve(a, b, p) => [a, b, p]
                        .iter()
                        .any(|q| !start.is_some_and(|st| same(st, *q))),
                };
                if moves {
                    break;
                }
            }
            Some(Ok((sub, start, start.is_some() && !moves)))
        })
    }

    /// This path as a stroke should see it, or `None` when it needs no
    /// change (so a caller clones nothing then):
    ///
    /// * with `drop_points`, without its subpaths that never leave their
    ///   first point (a zero-length subpath draws nothing under gs's square
    ///   caps);
    /// * without the zero-length segments of the other subpaths, at the
    ///   start, the end and the middle alike (#1224). gs ignores them: the
    ///   caps and joins follow the first and last real segments. tiny-skia
    ///   skips only a zero-length `lineto` whose point is bit-identical, and
    ///   gives the start of a subpath a cap (square, or round at the wrong
    ///   offset) along the default direction, or a join along a direction
    ///   made of rounding noise;
    /// * with a curve's first control point set to the curve's start when
    ///   it is on the same grid point, and its second to its end likewise.
    ///   gs rounds every point to the grid, so such a control point has no
    ///   direction and the cap or join follows the next one; tiny-skia only
    ///   does that for a control point that is the start to the bit, and
    ///   otherwise takes the hair's width for the tangent. A segment
    ///   dropped before the curve moves the start by under a grid step, so
    ///   the control point is made the start the curve now has.
    ///
    /// With `device_units`, points within gs's device grid (1/256 px, which
    /// it rounds every point to) count as one; without, only identical ones
    /// (for a path in pen space, whose grid is not that).
    ///
    /// Under the limits (#1224, Codex round 1 on PR #1454; #1266's shape):
    /// the path is walked to count what changes before a copy is made, the
    /// copy is held against the heap cap before it is made, and every walk
    /// looks at the probe every [`FLATTEN_POLL`] segments (a step per 1024
    /// counted). The segments looked at, over all the walks, are added to
    /// `work` for the operator to charge. A stop leaves the caller's path as
    /// it was (the result is a new one).
    fn without_degenerate_segments(
        &self,
        device_units: bool,
        drop_points: bool,
        probe: &crate::limits::LimitProbe,
        work: &mut u64,
    ) -> Result<Option<PsPath>, PsError> {
        let meter = Meter {
            ticks: std::cell::Cell::new(0),
            probe,
        };
        let out = self.degenerate_trimmed(device_units, drop_points, &meter);
        *work = work.saturating_add(meter.ticks.get());
        out
    }

    fn degenerate_trimmed(
        &self,
        device_units: bool,
        drop_points: bool,
        meter: &Meter,
    ) -> Result<Option<PsPath>, PsError> {
        // gs rounds half-grid ties toward +inf (not away from zero).
        let key = |v: f32| (f64::from(v) * 256.0 + 0.5).floor();
        let same = move |a: DevPoint, b: DevPoint| {
            if device_units {
                key(a.x) == key(b.x) && key(a.y) == key(b.y)
            } else {
                a == b
            }
        };
        // A segment that ends where it began (a curve: with both control
        // points there too) has no length and no direction.
        let empty = move |cur: DevPoint, seg: &Seg| match *seg {
            Seg::Line(p) => same(cur, p),
            Seg::Curve(a, b, p) => same(cur, a) && same(cur, b) && same(cur, p),
            Seg::Move(_) | Seg::Close => false,
        };
        // A curve with a control point on its anchor's grid point but not
        // exactly on it.
        let snaps = move |cur: DevPoint, seg: &Seg| match *seg {
            Seg::Curve(a, b, p) => (same(cur, a) && a != cur) || (same(p, b) && b != p),
            _ => false,
        };
        let changes = move |sub: &[Seg], start: Option<DevPoint>| -> Result<bool, PsError> {
            let mut cur = start;
            let mut found = false;
            for seg in sub {
                meter.tick(1)?;
                found |= cur.is_some_and(|c| empty(c, seg) || snaps(c, seg));
                match *seg {
                    Seg::Move(p) | Seg::Line(p) | Seg::Curve(_, _, p) => cur = Some(p),
                    Seg::Close => cur = start,
                }
            }
            Ok(found)
        };
        // The walk that finds out whether anything changes, and how many
        // subpaths there are (each may need a moveto back).
        let mut change = false;
        let mut subs = 0usize;
        for item in self.subpaths(same, meter) {
            let (sub, start, point) = item?;
            subs += 1;
            if point {
                change |= drop_points;
            } else if !change {
                change = changes(sub, start)?;
            }
        }
        if !change {
            return Ok(None);
        }
        // The copy is at most the path and a moveto for each subpath, held
        // against the heap cap before it is made.
        let cap = self.segs.len().saturating_add(subs);
        meter
            .probe
            .check_alloc(cap.saturating_mul(std::mem::size_of::<Seg>()))?;
        let mut out = PsPath {
            segs: Vec::with_capacity(cap),
            ..PsPath::default()
        };
        let mut dropped = false;
        for item in self.subpaths(same, meter) {
            let (sub, start, point) = item?;
            if point && drop_points {
                dropped = true;
                continue;
            }
            // A subpath begun by a `lineto` after a `closepath` needs its
            // start back once the subpath before it is gone.
            if dropped && !matches!(sub[0], Seg::Move(_)) {
                out.segs.extend(start.map(Seg::Move));
            }
            dropped = false;
            // `cur` is where the segment began in the path, `at` where it
            // begins in the copy (the same point, or one a grid step off
            // when a segment between them was dropped).
            let (mut cur, mut at) = (start, start);
            for seg in sub {
                meter.tick(1)?;
                let skip = !point && cur.is_some_and(|c| empty(c, seg));
                let mut seg = seg.clone();
                if let (false, false, Some(c), Seg::Curve(a, b, p)) = (skip, point, cur, &mut seg) {
                    if same(c, *a) {
                        *a = at.unwrap_or(c);
                    }
                    if same(*p, *b) {
                        *b = *p;
                    }
                }
                match seg {
                    Seg::Move(p) | Seg::Line(p) | Seg::Curve(_, _, p) => {
                        cur = Some(p);
                        if !skip {
                            at = Some(p);
                        }
                    }
                    Seg::Close => (cur, at) = (start, start),
                }
                if !skip {
                    out.segs.push(seg);
                }
            }
        }
        out.current = self.current;
        out.subpath_start = self.subpath_start;
        Ok(Some(out))
    }

    /// The length of the path's control polygon in device space, an upper
    /// bound on its arc length (subpath closes included).
    fn device_length(&self) -> f32 {
        // With no limit to exceed it cannot fail.
        self.device_length_limited(&crate::limits::LimitProbe::NONE)
            .unwrap_or(0.0)
    }

    /// [`device_length`](Self::device_length) looking at the limits every
    /// [`FLATTEN_POLL`] segments (a step per 1024).
    fn device_length_limited(&self, probe: &crate::limits::LimitProbe) -> Result<f32, PsError> {
        let mut total = 0.0;
        let (mut cur, mut start) = (None::<DevPoint>, None::<DevPoint>);
        let dist = |a: DevPoint, b: DevPoint| fmath::hypotf(b.x - a.x, b.y - a.y);
        for (i, seg) in self.segs.iter().enumerate() {
            if i % FLATTEN_POLL == FLATTEN_POLL - 1 {
                probe.check((i / 1024) as u64)?;
            }
            match *seg {
                Seg::Move(p) => {
                    cur = Some(p);
                    start = Some(p);
                }
                Seg::Line(p) => {
                    total += cur.map_or(0.0, |c| dist(c, p));
                    cur = Some(p);
                }
                Seg::Curve(a, b, p) => {
                    total += cur.map_or(0.0, |c| dist(c, a)) + dist(a, b) + dist(b, p);
                    cur = Some(p);
                }
                Seg::Close => {
                    if let (Some(c), Some(s0)) = (cur, start) {
                        total += dist(c, s0);
                    }
                    cur = start;
                }
            }
        }
        Ok(total)
    }

    /// Append another path's segments (charpath splicing glyph outlines
    /// into the current path).
    pub(crate) fn extend_from(&mut self, other: &PsPath) {
        self.segs.extend(other.segs.iter().cloned());
        if other.current.is_some() {
            self.current = other.current;
        }
        if other.subpath_start.is_some() {
            self.subpath_start = other.subpath_start;
        }
    }

    pub(crate) fn close(&mut self) {
        // closepath on an empty path is a legal no-op in PostScript, and so is
        // closepath on a subpath that is already closed (PLRM 3rd ed.): a second
        // record would show up in pathforall (#1178). A lineto after a close
        // pushes a segment, so "last record is Close" means "already closed".
        if let Some(start) = self.subpath_start {
            if !matches!(self.segs.last(), Some(Seg::Close)) {
                self.segs.push(Seg::Close);
            }
            self.current = Some(start);
        }
    }

    /// SVG path-data form of the same device-space segments.
    pub(crate) fn to_svg_data(&self) -> String {
        self.to_svg_data_with(3)
    }

    /// `to_svg_data` with `decimals` fractional digits. A pen-space path
    /// (#1196) needs more than device space's 3, since the SVG transform
    /// stretches it again.
    pub(crate) fn to_svg_data_with(&self, decimals: usize) -> String {
        use std::fmt::Write as _;
        let mut d = String::new();
        let f = |v: f32| {
            let s = format!("{v:.decimals$}");
            s.trim_end_matches('0').trim_end_matches('.').to_string()
        };
        for seg in &self.segs {
            match *seg {
                Seg::Move(p) => {
                    let _ = write!(d, "M{} {}", f(p.x), f(p.y));
                }
                Seg::Line(p) => {
                    let _ = write!(d, "L{} {}", f(p.x), f(p.y));
                }
                Seg::Curve(c1, c2, p) => {
                    let _ = write!(
                        d,
                        "C{} {} {} {} {} {}",
                        f(c1.x),
                        f(c1.y),
                        f(c2.x),
                        f(c2.y),
                        f(p.x),
                        f(p.y)
                    );
                }
                Seg::Close => d.push('Z'),
            }
        }
        d
    }

    /// PDF path-construction operators for the same segments, with
    /// coordinates at two decimals (`crate::pdf::path_coord`, #320).
    ///
    /// `area` is true when the path will be filled or used as a clip
    /// (never stroked): a zero-length `l` to the current point then
    /// contributes no area, so it is omitted (#254). `pkspray` specks
    /// are `m x y l x y` + four `c`, and the `l` is pure overhead there.
    /// A stroke is written from the path `stroke_dropped` leaves, which has
    /// no zero-length segments of a subpath with length (#1224), so one
    /// that survives to here is a dot's, and decides its cap.
    ///
    /// Rounding can itself collapse a short real `l` onto the current
    /// point. Such a segment is dropped in strokes too (it would be a
    /// zero-length segment that was never in the program), unless it is
    /// all there is of its subpath, where it stays so the dot survives.
    /// Equality is judged on the printed coordinates, i.e. on what gs
    /// would read.
    pub(crate) fn to_pdf_ops(&self, area: bool) -> String {
        self.to_pdf_ops_with(area, crate::pdf::PATH_DECIMALS)
    }

    /// `to_pdf_ops` with `decimals` fractional digits: more for a
    /// pen-space path, which the stroke's `cm` stretches again (#1196).
    pub(crate) fn to_pdf_ops_with(&self, area: bool, decimals: usize) -> String {
        use std::fmt::Write as _;
        let f = |v: f32| crate::pdf::fmt_num(v, decimals);
        let mut d = String::new();
        // The point the subpath is at, as printed and as in the program.
        let mut cur: Option<(String, String)> = None;
        let mut start: Option<(String, String)> = None;
        let mut raw_cur: Option<DevPoint> = None;
        let mut raw_start: Option<DevPoint> = None;
        // Whether this subpath has written an `l` or `c` after its `m`.
        let mut emitted = false;
        for (i, seg) in self.segs.iter().enumerate() {
            match *seg {
                Seg::Move(p) => {
                    let (x, y) = (f(p.x), f(p.y));
                    let _ = write!(d, "{x} {y} m ");
                    start = Some((x.clone(), y.clone()));
                    cur = Some((x, y));
                    raw_start = Some(p);
                    raw_cur = Some(p);
                    emitted = false;
                }
                Seg::Line(p) => {
                    let (x, y) = (f(p.x), f(p.y));
                    // Only when more real geometry follows in this
                    // subpath, so a bare `m` + `l` stays as it was.
                    let more = matches!(self.segs.get(i + 1), Some(Seg::Line(_) | Seg::Curve(..)));
                    let collapsed = cur.as_ref().is_some_and(|c| c.0 == x && c.1 == y);
                    let genuine = raw_cur == Some(p);
                    let drop = collapsed
                        && if genuine {
                            area && more
                        } else {
                            emitted || more
                        };
                    if !drop {
                        let _ = write!(d, "{x} {y} l ");
                        emitted = true;
                    }
                    cur = Some((x, y));
                    raw_cur = Some(p);
                }
                Seg::Curve(c1, c2, p) => {
                    let (x, y) = (f(p.x), f(p.y));
                    let _ = write!(
                        d,
                        "{} {} {} {} {x} {y} c ",
                        f(c1.x),
                        f(c1.y),
                        f(c2.x),
                        f(c2.y),
                    );
                    cur = Some((x, y));
                    raw_cur = Some(p);
                    emitted = true;
                }
                Seg::Close => {
                    d.push_str("h ");
                    // `h` returns the current point to the subpath start.
                    cur = start.clone();
                    raw_cur = raw_start;
                    emitted = false;
                }
            }
        }
        d.trim_end().to_string()
    }

    /// If this path is a single axis-aligned rectangle subpath (any
    /// corner order or winding), its device-space bounds. Used by
    /// `clippath`'s rect fast path (below) to keep a chain of nested
    /// `rectclip`-shaped clips exact and DPI-invariant instead of
    /// falling back to pixel tracing — the dominant real-world nested-
    /// clip shape. A rotated rect, a multi-rect `rectclip` numarray
    /// (more than one subpath), or any curve disqualifies it, safely
    /// falling back to the pixel trace instead of misreporting. A
    /// zero-width or zero-height box counts (its bounds have no area).
    ///
    /// Deliberately rule-agnostic (the caller never looks at
    /// `ClipNode::rule` here): for one non-self-intersecting closed
    /// loop, nonzero and even-odd always agree — a ray from any
    /// interior point crosses the boundary exactly once, so the
    /// crossing count is always odd (even-odd: inside) exactly when the
    /// winding number is always ±1 (nonzero: inside). Verified against
    /// gs with an `eoclip` on a single axis-aligned rectangle.
    pub(crate) fn as_axis_aligned_rect(&self) -> Option<(f32, f32, f32, f32)> {
        let mut pts: Vec<DevPoint> = Vec::new();
        for seg in &self.segs {
            match *seg {
                Seg::Move(p) => {
                    if !pts.is_empty() {
                        return None;
                    }
                    pts.push(p);
                }
                Seg::Line(p) => pts.push(p),
                Seg::Curve(..) => return None,
                Seg::Close => {}
            }
        }
        // An explicit closing lineto back to the start is equivalent to
        // `closepath` for this purpose — drop it before counting corners.
        if pts.len() == 5 && pts[4] == pts[0] {
            pts.pop();
        }
        if pts.len() != 4 {
            return None;
        }
        const EPS: f32 = 1e-3;
        let x0 = pts.iter().map(|p| p.x).fold(f32::INFINITY, f32::min);
        let x1 = pts.iter().map(|p| p.x).fold(f32::NEG_INFINITY, f32::max);
        let y0 = pts.iter().map(|p| p.y).fold(f32::INFINITY, f32::min);
        let y1 = pts.iter().map(|p| p.y).fold(f32::NEG_INFINITY, f32::max);
        let corners = [(x0, y0), (x0, y1), (x1, y0), (x1, y1)];
        let mut used = [false; 4];
        'points: for p in &pts {
            for (idx, &(cx, cy)) in corners.iter().enumerate() {
                if !used[idx] && (p.x - cx).abs() < EPS && (p.y - cy).abs() < EPS {
                    used[idx] = true;
                    continue 'points;
                }
            }
            return None;
        }
        // A zero-area box (a point, or a line along one axis, as `rectclip`
        // makes from a zero width or height, #1197) has edges that change
        // no coordinate at all; it is still a rectangle for `clippath`.
        // Exactly zero only: a span that is merely tiny is a real (thin)
        // rectangle or a retraced line, and the edge check below decides.
        if x1 == x0 || y1 == y0 {
            return Some((x0, y0, x1, y1));
        }
        // All four corners present isn't enough: a "bowtie"
        // (20,20 → 80,80 → 80,20 → 20,80) visits them too. Every edge
        // must be axis-aligned, i.e. change exactly one coordinate.
        for i in 0..4 {
            let (p, q) = (pts[i], pts[(i + 1) % 4]);
            if ((p.x - q.x).abs() < EPS) == ((p.y - q.y).abs() < EPS) {
                return None;
            }
        }
        Some((x0, y0, x1, y1))
    }

    fn to_skia(&self) -> Option<tiny_skia::Path> {
        let mut pb = PathBuilder::new();
        for seg in &self.segs {
            match *seg {
                Seg::Move(p) => pb.move_to(p.x, p.y),
                Seg::Line(p) => pb.line_to(p.x, p.y),
                Seg::Curve(c1, c2, p) => pb.cubic_to(c1.x, c1.y, c2.x, c2.y, p.x, p.y),
                Seg::Close => pb.close(),
            }
        }
        pb.finish()
    }

    /// Like `to_skia`, but subpaths (closed or not — `arc` alone emits no
    /// `Close`) that are small relative to the
    /// stroke `width` have their curves flattened to polylines first.
    /// tiny-skia's stroker leaves a hollow centre when a tiny closed
    /// *curve* is stroked wider than its diameter (issue #169), though
    /// the same width on a straight-edged contour comes out solid.
    /// Flattening only sub-width contours keeps ordinary strokes on the
    /// exact curve path; the error from 16 chords per Bézier is far
    /// below a pixel at that size.
    fn to_skia_for_stroke(&self, width: f32) -> Option<tiny_skia::Path> {
        const CHORDS: usize = 16;
        let mut pb = PathBuilder::new();
        let mut i = 0;
        while i < self.segs.len() {
            if !matches!(self.segs[i], Seg::Move(_)) {
                // Stray segment with no Move (shouldn't happen); copy as-is.
                push_seg(&mut pb, &self.segs[i]);
                i += 1;
                continue;
            }
            let end = self.segs[i + 1..]
                .iter()
                .position(|s| matches!(s, Seg::Move(_)))
                .map_or(self.segs.len(), |n| i + 1 + n);
            let sub = &self.segs[i..end];
            let has_curve = sub.iter().any(|s| matches!(s, Seg::Curve(..)));
            let (mut x0, mut y0, mut x1, mut y1) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
            for s in sub {
                let pts: &[DevPoint] = match s {
                    Seg::Move(p) | Seg::Line(p) => std::slice::from_ref(p),
                    Seg::Curve(..) | Seg::Close => &[],
                };
                for p in pts {
                    x0 = x0.min(p.x);
                    y0 = y0.min(p.y);
                    x1 = x1.max(p.x);
                    y1 = y1.max(p.y);
                }
                if let Seg::Curve(a, b, c) = s {
                    for p in [a, b, c] {
                        x0 = x0.min(p.x);
                        y0 = y0.min(p.y);
                        x1 = x1.max(p.x);
                        y1 = y1.max(p.y);
                    }
                }
            }
            let small = (x1 - x0).max(y1 - y0) < 2.0 * width;
            if has_curve && small {
                let mut cur = DevPoint { x: 0.0, y: 0.0 };
                let mut start = cur;
                for s in sub {
                    match *s {
                        Seg::Move(p) => {
                            pb.move_to(p.x, p.y);
                            cur = p;
                            start = p;
                        }
                        Seg::Line(p) => {
                            pb.line_to(p.x, p.y);
                            cur = p;
                        }
                        Seg::Curve(c1, c2, p) => {
                            for k in 1..=CHORDS {
                                let t = k as f32 / CHORDS as f32;
                                let u = 1.0 - t;
                                let (a, b, c, d) =
                                    (u * u * u, 3.0 * u * u * t, 3.0 * u * t * t, t * t * t);
                                pb.line_to(
                                    a * cur.x + b * c1.x + c * c2.x + d * p.x,
                                    a * cur.y + b * c1.y + c * c2.y + d * p.y,
                                );
                            }
                            cur = p;
                        }
                        Seg::Close => {
                            pb.close();
                            // closepath resets the current point, so a
                            // curveto that follows without a moveto
                            // starts from the subpath start.
                            cur = start;
                        }
                    }
                }
            } else {
                for s in sub {
                    push_seg(&mut pb, s);
                }
            }
            i = end;
        }
        pb.finish()
    }
}

/// `pts` with the points dropped that lie within `tol` of the chord the
/// kept points on either side make (greedy, at most 64 points per chord).
/// tiny-skia's anti-aliased hairline under-covers a run of very short
/// segments (a line drawn as 0.02 px steps gets about half its ink, under
/// any CTM), so `Gfx::pen_hairlines` hands it the run's real extent.
fn simplify_polyline(pts: &[DevPoint], tol: f32) -> Vec<DevPoint> {
    let mut out = vec![pts[0]];
    let mut pending: Vec<DevPoint> = Vec::new();
    let within = |a: DevPoint, b: DevPoint, q: DevPoint| {
        let (dx, dy) = (b.x - a.x, b.y - a.y);
        let len = fmath::hypotf(dx, dy);
        if len == 0.0 {
            return fmath::hypotf(q.x - a.x, q.y - a.y) <= tol;
        }
        // Distance from the chord's line, and inside the chord's span.
        let along = ((q.x - a.x) * dx + (q.y - a.y) * dy) / len;
        ((q.x - a.x) * dy - (q.y - a.y) * dx).abs() / len <= tol && (0.0..=len).contains(&along)
    };
    for &p in &pts[1..] {
        let anchor = out[out.len() - 1];
        if pending.len() < 64 && pending.iter().all(|&q| within(anchor, p, q)) {
            pending.push(p);
            continue;
        }
        if let Some(&last) = pending.last() {
            out.push(last);
        }
        pending.clear();
        pending.push(p);
    }
    out.extend(pending.last());
    out
}

fn push_seg(pb: &mut PathBuilder, seg: &Seg) {
    match *seg {
        Seg::Move(p) => pb.move_to(p.x, p.y),
        Seg::Line(p) => pb.line_to(p.x, p.y),
        Seg::Curve(c1, c2, p) => pb.cubic_to(c1.x, c1.y, c2.x, c2.y, p.x, p.y),
        Seg::Close => pb.close(),
    }
}

/// The current color space — what `setcolor` and the dict-form image
/// operator consult. Device spaces carry no payload; Indexed carries
/// its lookup table; Separation carries the tint-transform procedure
/// (run as a `Frame::PostOp` continuation — never recursively).
#[derive(Clone)]
pub(crate) enum ColorSpace {
    Gray,
    Rgb,
    Cmyk,
    Indexed {
        table: std::rc::Rc<IndexedTable>,
        /// The original setcolorspace operand, for currentcolorspace.
        src: crate::object::Object,
    },
    Separation {
        alt_ncomp: u32,
        tint_proc: crate::object::Object,
        src: crate::object::Object,
        /// `/All` or `/None` (#1638): painted without the tint transform.
        kind: crate::tint::SepKind,
        /// A CIE-based alternate (#1731), sampled: the tint transform's
        /// output goes through it.
        cie: Option<std::rc::Rc<crate::cie::Space>>,
    },
    /// `[/DeviceN names alt tint]` (#1275): the tint transform and the
    /// function made from it (`crate::tint`).
    DeviceN {
        dn: std::rc::Rc<crate::tint::DeviceN>,
        src: crate::object::Object,
    },
    /// `/Pattern` (#1038): the colour is a pattern from `makepattern`.
    /// `base` is the underlying space an uncoloured pattern's colour
    /// components are in (`[/Pattern /DeviceRGB]`), `None` for plain
    /// `/Pattern`.
    Pattern {
        base: Option<Box<ColorSpace>>,
        src: crate::object::Object,
    },
    /// `[/CIEBasedABC dict]` or `[/CIEBasedA dict]` (#1698): its procedures
    /// sampled, ready to convert (`crate::cie`). The components set are kept
    /// as DeviceN's are (`GraphicsState::devn`).
    Cie {
        space: std::rc::Rc<crate::cie::Space>,
        src: crate::object::Object,
    },
}

/// A pattern's raster source (#1038): the pixmap a fill uses as its
/// shader, the shader's transform, and its sampling.
pub(crate) type PatternSource = (std::rc::Rc<Pixmap>, Transform, tiny_skia::FilterQuality);

/// The current colour in a `/Pattern` space (#1038): the pattern (a
/// tiling pattern's tile once its `PaintProc` has run, #1341; a shading
/// pattern, #1298), and the pattern dictionary `currentcolor` gives back.
#[derive(Clone)]
pub(crate) struct PatternColor {
    pub(crate) pattern: crate::pattern::PatternRef,
    pub(crate) dict: crate::object::Object,
}

pub(crate) struct IndexedTable {
    pub base_ncomp: u32,
    pub hival: u32,
    /// (hival+1) * base_ncomp bytes, one 0..255 value per component.
    pub lookup: Vec<u8>,
    /// Over a DeviceN base (#1275): each entry already through the tint
    /// transform, as the alternate's components (their count, then
    /// (hival+1) of them). The device-space methods below read these.
    pub alt: Option<(u32, Vec<f32>)>,
    /// Over a Separation `/None` base (#1639): every colour of the space marks
    /// nothing, as in gs.
    pub no_ink: bool,
    /// How CMYK entries become RGB (#1717): the page device's choice when
    /// the space was made.
    pub cmyk: crate::cmyk::CmykModel,
}

impl IndexedTable {
    /// Components per entry in the space the entries paint in: the base
    /// space's, or a DeviceN base's alternate's.
    pub fn device_ncomp(&self) -> u32 {
        self.alt.as_ref().map_or(self.base_ncomp, |(m, _)| *m)
    }

    /// The entry at `idx` as CMYK components when the base is DeviceCMYK
    /// (so `currentcmykcolor` reads it back as the table holds it).
    pub fn cmyk_at(&self, idx: usize) -> Option<[f32; 4]> {
        if let Some((m, v)) = &self.alt {
            return (*m == 4).then(|| {
                let comp = |k: usize| v.get(idx * 4 + k).copied().unwrap_or(0.0);
                [comp(0), comp(1), comp(2), comp(3)]
            });
        }
        (self.base_ncomp == 4).then(|| {
            let comp =
                |k: usize| f32::from(self.lookup.get(idx * 4 + k).copied().unwrap_or(0)) / 255.0;
            [comp(0), comp(1), comp(2), comp(3)]
        })
    }

    /// The base-space color at `idx`, as RGB (CMYK converted the same
    /// way the image path converts it).
    pub fn rgb_at(&self, idx: usize) -> (f32, f32, f32) {
        self.rgb_at_by(idx, self.cmyk)
    }

    /// [`IndexedTable::rgb_at`] with CMYK entries converted by `model`: the
    /// formula gives what `currentrgbcolor` reads back (#1717).
    pub(crate) fn rgb_at_by(&self, idx: usize, model: crate::cmyk::CmykModel) -> (f32, f32, f32) {
        if let Some((m, v)) = &self.alt {
            let m = *m as usize;
            let mut c = [0.0; 4];
            for (k, slot) in c.iter_mut().enumerate().take(m) {
                *slot = f64::from(v.get(idx * m + k).copied().unwrap_or(0.0));
            }
            let (r, g, b) = crate::tint::alt_rgb(m, &c, model);
            return (r as f32, g as f32, b as f32);
        }
        let n = self.base_ncomp as usize;
        let comp = |k: usize| f32::from(self.lookup.get(idx * n + k).copied().unwrap_or(0)) / 255.0;
        match self.base_ncomp {
            1 => (comp(0), comp(0), comp(0)),
            3 => (comp(0), comp(1), comp(2)),
            _ => {
                let (c, m, y, k) = (comp(0), comp(1), comp(2), comp(3));
                if model == crate::cmyk::CmykModel::Ink {
                    return crate::cmyk::ink_rgb_f32(c, m, y, k);
                }
                (
                    (1.0 - c) * (1.0 - k),
                    (1.0 - m) * (1.0 - k),
                    (1.0 - y) * (1.0 - k),
                )
            }
        }
    }
}

impl ColorSpace {
    /// Whether the colour readbacks (`currentgray`, `currentrgbcolor`,
    /// `currenthsbcolor`, `currentcmykcolor`) give black, as gs gives them in
    /// a CIE-based space and an Indexed space over one (#1698), and in a
    /// Separation or DeviceN space with a CIE-based alternate or a Pattern
    /// space over a CIE-based base (#1731): the colour still paints converted.
    pub(crate) fn reads_black(&self) -> bool {
        match self {
            ColorSpace::Cie { .. } => true,
            ColorSpace::Indexed { src, .. } => crate::cie::indexed_over_cie(src),
            ColorSpace::Separation { cie, .. } => cie.is_some(),
            ColorSpace::DeviceN { dn, .. } => dn.cie.is_some(),
            ColorSpace::Pattern {
                base: Some(base), ..
            } => base.reads_black(),
            _ => false,
        }
    }

    /// Components per sample as image data sees it (Indexed samples
    /// are single indices; Separation samples are single tints).
    pub fn ncomp(&self) -> u32 {
        match self {
            ColorSpace::Gray | ColorSpace::Indexed { .. } | ColorSpace::Separation { .. } => 1,
            ColorSpace::Rgb => 3,
            ColorSpace::Cmyk => 4,
            ColorSpace::DeviceN { dn, .. } => dn.n as u32,
            ColorSpace::Cie { space, .. } => space.n() as u32,
            // Never image data (the image operators refuse a pattern
            // space); one, so nothing sizes a buffer by zero.
            ColorSpace::Pattern { .. } => 1,
        }
    }
}

/// How a fill/stroke composites with what's already on the page —
/// `setblendmode`/`currentblendmode` (issue #47). Deliberately just
/// the two modes the watercolor contract needs, and deliberately
/// pscat's own enum rather than a re-export of `tiny_skia::BlendMode`:
/// every variant here has to map to *three* targets (tiny-skia, SVG's
/// `mix-blend-mode`, PDF's `ExtGState` `/BM`), and an exhaustive match
/// on a two-variant local enum is what makes adding a third mode fail
/// to compile until all three exporters are taught about it.
///
/// `Multiply` matters to watercolor beyond looking right: unlike
/// source-over, it's commutative, so a stack of washes reads the same
/// regardless of the order they were laid down — the direct answer to
/// the order-dependence `docs/dev/design/WATERCOLOR.md` left open for this issue.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum BlendMode {
    /// Source-over: PostScript's ordinary compositing, and the default.
    Normal,
    /// Multiply the source and backdrop colors — darkens, never
    /// lightens; white is the identity.
    Multiply,
}

impl BlendMode {
    /// The PostScript name `setblendmode` accepts and `currentblendmode`
    /// hands back.
    pub fn as_ps_name(self) -> &'static str {
        match self {
            BlendMode::Normal => "Normal",
            BlendMode::Multiply => "Multiply",
        }
    }

    /// `None` for any name that isn't a mode — the operator turns that
    /// into a `rangecheck` rather than silently painting Normal, so a
    /// typo can't quietly diverge from what the program asked for.
    pub fn from_ps_name(name: &str) -> Option<BlendMode> {
        match name {
            "Normal" => Some(BlendMode::Normal),
            "Multiply" => Some(BlendMode::Multiply),
            _ => None,
        }
    }

    fn to_skia(self) -> tiny_skia::BlendMode {
        match self {
            BlendMode::Normal => tiny_skia::BlendMode::SourceOver,
            BlendMode::Multiply => tiny_skia::BlendMode::Multiply,
        }
    }
}

/// Pixels of a host raster handled between two looks at the limits (#1407).
const POLL_PIXELS: usize = 1 << 20;

/// Where a host raster lands on the canvas (`Gfx::plan_raster`, #1407).
pub(crate) struct RasterPlan {
    /// The raster's pixels to device space.
    t: Transform,
    /// The raster's footprint in device space: cut to a guard rectangle
    /// around the canvas, and to the band's rows under `--bands`, so the
    /// fill does the work that [`area`](Self::area) charges.
    poly: Vec<(f64, f64)>,
    /// The canvas rows `[top, bottom)` the footprint's box reaches.
    rows: (u32, u32),
    /// Device pixels of the canvas (and the band's rows) the footprint's
    /// box reaches: the work of painting it.
    pub(crate) area: u64,
}

/// The alpha/blend pair a recorded paint carries into `--svg`/`--pdf`
/// (issue #47) — bundled rather than threaded through the exporters'
/// already-long per-element signatures as two more positional
/// arguments.
#[derive(Clone, Copy, PartialEq)]
pub(crate) struct Composite {
    pub(crate) alpha: f32,
    pub(crate) blend: BlendMode,
}

impl Composite {
    /// Opaque source-over — what every program that never touches
    /// `setalpha`/`setblendmode` paints with. Both exporters emit
    /// *nothing* for this case, so their output for such a program is
    /// byte-identical to what it was before #47.
    pub(crate) fn is_default(self) -> bool {
        self.alpha >= 1.0 && self.blend == BlendMode::Normal
    }
}

/// Everything `gsave`/`grestore` snapshots. The current path is part of
/// the graphics state per the PLRM — that's what makes the
/// `gsave fill grestore stroke` idiom work.
#[derive(Clone)]
pub struct GraphicsState {
    pub ctm: Transform,
    pub rgb: (f32, f32, f32),
    /// The CMYK components the current colour was set with (#513), for
    /// `currentcmykcolor` and `currentcolor` to read back exactly; `rgb`
    /// above is what paints. `set_rgb` clears it, `set_cmyk` sets it, so it
    /// is `Some` only while it describes `rgb`.
    cmyk: Option<[f32; 4]>,
    /// The colour painted in place of `rgb` when a DeviceCMYK colour was set
    /// under the ink model (#1717). `rgb` stays the formula's, which is what
    /// gs's `currentrgbcolor`, `currentgray` and `currenthsbcolor` read back
    /// whatever its CMYK conversion. Set and cleared with `cmyk`.
    ink: Option<(f32, f32, f32)>,
    /// The Indexed index or the Separation tint `setcolor` last set, for
    /// `currentcolor` (#513). Meaningful only in those two spaces.
    spot: f32,
    /// The components a DeviceN `setcolor` last set (#1275), for
    /// `currentcolor`; shared, so a `gsave` copies no more than a pointer.
    devn: Option<std::rc::Rc<[f32]>>,
    /// `setstrokeadjust` flag (#513). Stored for round-tripping only:
    /// stroke adjustment does not change pscat's rasteriser output, as
    /// `tests/strokepath.rs` already assumes for gs with it off.
    /// `initgraphics` leaves it alone, as in gs.
    pub stroke_adjust: bool,
    /// `setoverprint` flag (#1270). Stored and read back only: pscat paints
    /// no separations, so nothing overprints. Part of the state `gsave`,
    /// `grestore` and gstates carry; `initgraphics` leaves it alone, as gs
    /// does (only `grestore` or `grestoreall` back to the initial state
    /// clears it).
    pub overprint: bool,
    /// The transfer function `settransfer`/`setcolortransfer` set (#1267):
    /// its procedures and the tables sampled from them. `None` is the
    /// initial `{}` (identity), which does no arithmetic at all. A device
    /// parameter, so `initgraphics` leaves it alone, as gs does; `gsave`,
    /// `grestore` and gstate objects carry it (an `Rc`, so a copy is free).
    transfer: Option<std::rc::Rc<crate::transfer::Transfer>>,
    /// The black-generation and undercolor-removal functions
    /// `setblackgeneration` and `setundercolorremoval` set (#1269). `None` is
    /// the initial `{pop 0}` of both: no black is generated and no ink
    /// removed, which is what `Gfx::cmyk` always did. They apply where an RGB
    /// colour is converted to CMYK (`currentcmykcolor`); gs's `png16m` paints
    /// the same pixels under any. Device parameters, so `initgraphics` leaves
    /// them alone; `gsave`, `grestore` and gstate objects carry them.
    black_generation: Option<std::rc::Rc<crate::transfer::Table>>,
    undercolor_removal: Option<std::rc::Rc<crate::transfer::Table>>,
    /// The colour rendering dictionary `setcolorrendering` set (#1269), the
    /// program's own dictionary (gs hands back the very object). `None` is
    /// the default CRD, which the interpreter builds when it is asked for.
    /// Stored and read back only: pscat has no CIE colour spaces to render
    /// (#1274). A device parameter, as above.
    color_rendering: Option<crate::object::Object>,
    /// The screen or halftone `setscreen`, `setcolorscreen` and `sethalftone`
    /// set (#1268). `None` is the device's default screen, which is read back
    /// from the page resolution and costs nothing here. A device parameter,
    /// so `initgraphics` leaves it alone, as gs does; `setpagedevice` resets
    /// it (gs does), and `gsave`, `grestore` and gstate objects carry it (an
    /// `Rc`, so a copy is free). Nothing paints through it: gs's `png16m`
    /// draws the same pixels with any screen set.
    halftone: Option<std::rc::Rc<crate::screen::Halftone>>,
    /// `setsmoothness` value (#1270), 0.0..=1.0 (the operand is clamped),
    /// initially 0.02 as in gs 10.07.1. Stored and read back only: the
    /// rasteriser does not shade by it. `initgraphics` (so `showpage` and
    /// `setpagedevice` too) resets it.
    pub smoothness: f32,
    /// Fill/stroke alpha, 0.0..1.0 — `setalpha`/`currentalpha`, the
    /// public contract issue #47 landed on top of issue #46's
    /// watercolor spike (`docs/dev/design/WATERCOLOR.md`). A pscat extension, not
    /// a PLRM operator: real Ghostscript has no PostScript-callable
    /// alpha operator at all (tested in the spike), so an alpha-bearing
    /// program is the first thing here that doesn't render under plain
    /// `gs file.ps` — see `lib/paintkit.ps`'s `pkwash` for the
    /// flatten-against-white fallback that keeps such programs usable
    /// there anyway.
    ///
    /// Applies to `fill`, `stroke`, glyph painting (`fill_path_direct`),
    /// `shfill` and, since #766, `image`/`imagemask`/`colorimage`
    /// (which blit into the pixmap in `crate::image` and composite there
    /// instead of through `paint()`). Exported by `--svg`
    /// (`fill-opacity`/`stroke-opacity`, `opacity` on an `<image>`) and
    /// `--pdf` (an `ExtGState`'s `ca`/`CA`).
    pub alpha: f32,
    /// Blend mode for fill/stroke compositing — `setblendmode`/
    /// `currentblendmode`, the other half of #47's contract. Same
    /// reach as `alpha` above (images included since #766).
    pub blend: BlendMode,
    /// Set implicitly by the color operators and explicitly by
    /// setcolorspace, per the PLRM; the Level 2 image dict form and
    /// setcolor read it.
    colorspace: ColorSpace,
    /// In user-space units, per the spec; converted at stroke time.
    pub line_width: f64,
    /// `setflat` hint; stored for round-tripping only — tiny-skia
    /// does its own curve flattening.
    pub flatness: f64,
    pub line_cap: LineCap,
    pub line_join: LineJoin,
    pub miter_limit: f32,
    /// Dash pattern and phase, in user-space units; empty pattern = solid.
    pub dash: Option<(Vec<f64>, f64)>,
    /// The current font, set by `setfont`; snapshotted here so gsave/
    /// grestore roll it back like everything else. None until the first
    /// setfont — `show` then reports invalidfont, per the PLRM.
    pub font: Option<FontState>,
    pub path: PsPath,
    /// Current clip: an alpha mask (intersection of all active clips) and
    /// the most recent clip path, which `clippath` hands back.
    clip: Option<ClipState>,
    /// Level 3 `clipsave` stack (#494), newest last: the clips `clipsave`
    /// saved at this `gsave` level (`None` = no clip). Part of the state,
    /// as in Ghostscript: a gstate object carries it and `setgstate` puts
    /// it back; `gsave` leaves the copy it pushes holding it and starts the
    /// new level empty (`Gfx::gsave`). Entries are `Rc` clones, so a save
    /// costs no mask copy.
    clip_stack: Vec<Option<ClipState>>,
    /// `nulldevice` is the current device (#739): every marking operator
    /// consumes its operands but paints nothing and records nothing.
    /// Part of the graphics state, so `grestore` (or `setgstate`) brings
    /// back the page device the matching `gsave` had.
    null_device: bool,
    /// The page device this state was made under (#909). A restored state
    /// whose device is not the current one reinstalls it
    /// ([`Gfx::sync_device`]).
    device: std::rc::Rc<PageDevice>,
    /// The pattern `setpattern`/`setcolor` set in a `/Pattern` space
    /// (#1038); `None` there is the initial null pattern, which paints
    /// nothing. Always `None` outside a pattern space.
    pattern: Option<PatternColor>,
    /// The paint recording (#1738) this state belongs to: set on the
    /// current state when a recording begins and carried by every copy
    /// made from it (`gsave`, `gstate`, `save`), so a state put back from
    /// before the recording (a `grestore` out of its level, `setgstate` of
    /// an older gstate, `restore`, `initgraphics`) is seen by its missing
    /// stamp. 0 is none; ids are never reused.
    rec_stamp: u64,
}

impl GraphicsState {
    /// The bytes a `gsave` takes to copy this state: the state itself, its
    /// path, its `clipsave` stack and its dash vector (the clip masks, the
    /// font and the page device are shared, not copied). What an operator that
    /// saves the state asks the memory limit about first.
    pub(crate) fn copy_bytes(&self) -> usize {
        std::mem::size_of::<GraphicsState>()
            .saturating_add(self.path.copy_bytes())
            .saturating_add(
                self.clip_stack
                    .len()
                    .saturating_mul(std::mem::size_of::<Option<ClipState>>()),
            )
            .saturating_add(self.dash.as_ref().map_or(0, |(v, _)| {
                v.len().saturating_mul(std::mem::size_of::<f64>())
            }))
    }

    /// The pattern colour, taken out (to free a chain of patterns
    /// iteratively: `LazyPattern`'s `Drop`).
    pub(crate) fn take_pattern(&mut self) -> Option<PatternColor> {
        self.pattern.take()
    }

    /// Move the objects this state keeps alive (the current font's
    /// dictionary, the colour space's operand objects) into `out`, for
    /// `Drop for Dict`'s iterative teardown, which must not let a chain
    /// recurse through them.
    pub(crate) fn drain_objects_into(&mut self, out: &mut Vec<crate::object::Object>) {
        use crate::object::{Object, Value};
        if let Some(font) = self.font.take() {
            out.push(Object::lit(Value::Dict(font.dict)));
        }
        if let Some(p) = self.pattern.take() {
            out.push(p.dict);
        }
        let mut cs = std::mem::replace(&mut self.colorspace, ColorSpace::Gray);
        loop {
            match cs {
                ColorSpace::Indexed { src, .. } | ColorSpace::Cie { src, .. } => out.push(src),
                ColorSpace::Separation { tint_proc, src, .. } => {
                    out.push(tint_proc);
                    out.push(src);
                }
                ColorSpace::DeviceN { dn, src } => {
                    out.push(src);
                    if let Ok(dn) = std::rc::Rc::try_unwrap(dn) {
                        out.push(dn.tint);
                    }
                }
                ColorSpace::Pattern { base, src } => {
                    out.push(src);
                    if let Some(base) = base {
                        cs = *base;
                        continue;
                    }
                }
                ColorSpace::Gray | ColorSpace::Rgb | ColorSpace::Cmyk => {}
            }
            break;
        }
    }
}

impl GraphicsState {
    /// Whether `other` holds the very clip in force here: both have none,
    /// or both hold the same chain `Rc` (#488, `.sameclip`). Identity, not
    /// geometry: a second `clip` with an identical path is a new chain and
    /// compares false. Exact while `other` is alive, since it keeps its
    /// chain alive and no new chain can reuse that allocation.
    pub fn same_clip(&self, other: &GraphicsState) -> bool {
        match (&self.clip, &other.clip) {
            (None, None) => true,
            (Some(a), Some(b)) => std::rc::Rc::ptr_eq(&a.node, &b.node),
            _ => false,
        }
    }
}

#[derive(Clone)]
struct ClipState {
    mask: std::rc::Rc<tiny_skia::Mask>,
    /// The chain of clip paths whose intersection this mask is —
    /// `clippath` reads the newest link; SVG export walks them all.
    node: std::rc::Rc<ClipNode>,
    /// What [`ClipShape::of`] found in `mask` (#1726), worked out the
    /// first time a host asks and shared by every copy of this state, so a
    /// clip read again (after a `gsave`, on the next call) is not scanned
    /// again. Whoever changes `mask` in place resets it.
    shape: std::rc::Rc<std::cell::OnceCell<ClipShape>>,
}

impl ClipState {
    /// The only way a clip is made, so the shape cache always starts
    /// empty beside a new mask.
    fn new(mask: tiny_skia::Mask, node: std::rc::Rc<ClipNode>) -> Self {
        ClipState {
            mask: std::rc::Rc::new(mask),
            node,
            shape: std::rc::Rc::default(),
        }
    }
}

/// What a clip mask's pixels come to (#1726), in pixels of the mask:
/// boxes are `[x0, y0, x1, y1]`, half-open, from the top-left.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ClipShape {
    /// Every pixel is fully covered: nothing is clipped away.
    Full,
    /// Fully covered inside the box and not at all outside it. An empty box
    /// (`[0, 0, 0, 0]`) when the clip leaves nothing.
    Rect([u32; 4]),
    /// Anything else; the box bounds the pixels with any coverage.
    Partial([u32; 4]),
}

/// [`ClipShape`] as [`Gfx::clip_read`] hands it to a host, with the mask
/// a partial shape needs (#1726).
pub(crate) enum ClipRead {
    Full,
    Rect([u32; 4]),
    Partial([u32; 4], std::rc::Rc<tiny_skia::Mask>),
}

impl ClipShape {
    /// Scan `mask` (#1726). Rows that are all zero, and the solid middle of
    /// a row, are passed over eight bytes at a time, so a page-sized mask
    /// costs about one pass over memory with little work per byte.
    pub(crate) fn of(mask: &tiny_skia::Mask) -> ClipShape {
        let (w, h) = (mask.width() as usize, mask.height() as usize);
        let data = mask.data();
        // The pixels with any coverage, whether every row so far fits one
        // solid box (same span, all 255, no empty row between), the first
        // covered row's span, and whether an empty row followed a covered one.
        let mut bounds: Option<[usize; 4]> = None;
        let mut rect = true;
        let mut span: Option<(usize, usize)> = None;
        let mut gap = false;
        for y in 0..h {
            let row = &data[y * w..(y + 1) * w];
            let Some(first) = first_nonzero(row) else {
                if bounds.is_some() {
                    gap = true;
                }
                continue;
            };
            let last = last_nonzero(row).unwrap_or(first) + 1;
            bounds = Some(match bounds {
                None => [first, y, last, y + 1],
                Some([x0, y0, x1, _]) => [x0.min(first), y0, x1.max(last), y + 1],
            });
            if rect {
                rect =
                    !gap && span.is_none_or(|s| s == (first, last)) && all_full(&row[first..last]);
                span = Some((first, last));
            }
        }
        let Some(b) = bounds else {
            return ClipShape::Rect([0; 4]);
        };
        let b = b.map(|v| v as u32);
        if !rect {
            ClipShape::Partial(b)
        } else if b == [0, 0, w as u32, h as u32] {
            ClipShape::Full
        } else {
            ClipShape::Rect(b)
        }
    }
}

/// The index of the first nonzero byte of `row`, eight at a time.
fn first_nonzero(row: &[u8]) -> Option<usize> {
    let (words, tail) = row.as_chunks::<8>();
    for (i, c) in words.iter().enumerate() {
        if u64::from_ne_bytes(*c) != 0 {
            return c.iter().position(|&b| b != 0).map(|p| i * 8 + p);
        }
    }
    let start = row.len() - tail.len();
    tail.iter().position(|&b| b != 0).map(|p| start + p)
}

/// The index of the last nonzero byte of `row`, eight at a time.
fn last_nonzero(row: &[u8]) -> Option<usize> {
    let (head, words) = row.as_rchunks::<8>();
    for (i, c) in words.iter().enumerate().rev() {
        if u64::from_ne_bytes(*c) != 0 {
            return c
                .iter()
                .rposition(|&b| b != 0)
                .map(|p| head.len() + i * 8 + p);
        }
    }
    head.iter().rposition(|&b| b != 0)
}

/// Whether every byte of `s` is 255, eight at a time.
fn all_full(s: &[u8]) -> bool {
    let (words, tail) = s.as_chunks::<8>();
    tail.iter().all(|&b| b == 255) && words.iter().all(|c| u64::from_ne_bytes(*c) == u64::MAX)
}

/// One link in the clip chain (newest first).
pub(crate) struct ClipNode {
    pub(crate) path: PsPath,
    pub(crate) rule: FillRule,
    pub(crate) parent: Option<std::rc::Rc<ClipNode>>,
}

pub struct Gfx {
    pub(crate) document_fonts: crate::font::DocumentFonts,
    /// A shading's DeviceN tint transform, sampled for the `shfill` or
    /// `makepattern` that runs again next (#1275): the procedure (held, so
    /// its identity is stable) and its function. Taken by that operator.
    pub(crate) pending_tint: Option<(crate::object::Object, std::rc::Rc<crate::tint::Sampled>)>,
    pub pixmap: Pixmap,
    state: GraphicsState,
    saved: Vec<GraphicsState>,
    /// The device CTM before any program transforms — what `initmatrix`
    /// restores and `defaultmatrix` reports.
    base_ctm: Transform,
    /// Device pixels per point (dpi / 72), fixed for the run.
    scale: f32,
    /// The installed page device: its size, origin and where the size came
    /// from (#909). The page origin is `(0, 0)` unless a bounding box with
    /// another origin set the page (#921).
    device: std::rc::Rc<PageDevice>,
    /// The page device the job started on: a `grestore` or `grestoreall`
    /// with nothing saved comes back to the job's initial state (#505),
    /// and that holds this device, as in gs (#909).
    initial_device: std::rc::Rc<PageDevice>,
    /// Set when a page device is installed; [`Gfx::take_device_changed`]
    /// reads and clears it.
    device_changed: bool,
    /// `--max-memory` as `(heap base, max bytes)`, so a canvas a restore
    /// would bring back is refused before it is made (#909).
    mem_budget: crate::limits::MemBudget,
    /// A canvas was refused for the budget; the interpreter's next limits
    /// check stops the run with `limitexceeded (memory)`.
    mem_refused: bool,
    /// Set by anything that paints; the window loop presents and clears it.
    pub dirty: bool,
    /// Set by `showpage`; lets the front end know the program considers
    /// the page complete.
    pub page_shown: bool,
    /// Pages completed by showpage/copypage, in order.
    completed: Vec<Pixmap>,
    /// Parallel to `completed`: whether anything was painted since the
    /// *previous* page boundary before this one was snapshotted.
    /// showpage's lazy erase (below) means two showpages with no paint
    /// between them snapshot the identical non-blank pixmap twice — a
    /// logically blank second page that `completed`'s pixel content
    /// alone can't distinguish from a deliberate repeat (issue #17's
    /// lint mode needs this to catch that case).
    completed_had_ink: Vec<bool>,
    /// showpage erases *lazily*: the finished page stays on the canvas
    /// until the program paints again — watching is the point, and
    /// single-page programs keep their final image. Multi-page
    /// programs get the erase the moment page N+1's first mark lands.
    pending_erase: bool,
    /// What the armed `showpage` erase fills with, when a transfer function
    /// made white something else at `showpage` (#1267); `None` fills with
    /// `background`, as it always did.
    pending_erase_fill: Option<tiny_skia::Color>,
    /// Colour a fresh or erased page starts as: opaque white by default,
    /// fully transparent under `--transparent` (see `set_transparent_background`).
    background: tiny_skia::Color,
    /// Anything painted since the last page boundary? Decides whether
    /// the trailing canvas counts as a final page.
    painted_since_page: bool,
    /// Nonzero while a Type 3 BuildChar runs for metrics only
    /// (stringwidth/charpath): painting operators consume their paths
    /// but leave the pixels alone. A counter, not a flag — shows nest.
    suppress_paint: u32,
    /// SVG export recorder (`--svg`); mirrors every paint when on.
    svg: Option<Box<crate::svg::SvgRecorder>>,
    /// How SVG output writes standard-font text (`--svg-text`, #1119).
    /// The recorder never needs it: `paint_glyph` decides per glyph.
    svg_text: crate::svg::SvgText,
    /// What SVG and PDF output records about where it came from (#1071),
    /// applied when the document is produced. PNG takes it per call.
    metadata: crate::metadata::Metadata,
    /// PDF export recorder (`--pdf`); same seams, PDF syntax.
    pdf: Option<Box<crate::pdf::PdfRecorder>>,
    /// How PDF output writes text (`--pdf-text`, #1193); read per glyph
    /// by `paint_glyph`, like `svg_text`.
    pdf_text: crate::pdf::PdfText,
    /// Scratch coverage mask for [`Gfx::fill_coverage`], page-sized and
    /// reused across fills; only the filled path's pixel bounds are
    /// written (and read) each time.
    coverage: Option<tiny_skia::Mask>,
    /// The 16-bit shadow of the page that fills and glyphs composite in
    /// (#731): a stack of faint layers reaches the colour the arithmetic
    /// gives rather than stalling at 8 bits. See [`crate::deep`].
    deep: crate::deep::Deep,
    /// `pscat --bands` (#736): this run is band `index` of `count`, so its
    /// page is composited from [`band_rows_of`] of the page's height (which
    /// `setpagedevice` can change, #909). Work that only touches other rows
    /// may be skipped; today only image rasterization does. Not a
    /// PostScript clip: `clippath` and every other operator still see the
    /// full page.
    band: Option<(u32, u32)>,
    /// Pattern `PaintProc`s running now (#1038), innermost last: each
    /// holds what its capture swapped out of the page.
    captures: Vec<crate::pattern::Capture>,
    /// Ids for captures and the tiles they make; 0 is the page.
    next_capture: usize,
    /// Transparency groups open now (#1406), innermost last.
    groups: Vec<Group>,
    /// Groups ever opened (#1494): the serial of the latest. Kept outside
    /// everything `save`, `restore` and the page's boundaries touch, so
    /// no serial repeats. At `u64::MAX` no serial is left: `begingroup` is
    /// `limitcheck` from then on (#1502), never a wrap.
    groups_opened: u64,
    /// The named regions `hitregion` tagged on this page (#1565), oldest
    /// first: paths in device space with their fill rule. Not graphics
    /// state and not VM, so neither `grestore` nor `restore` touches them;
    /// they belong to the page, and the erase that starts a new page
    /// (`erasepage`, the erase `showpage` arms, a new page device) clears
    /// them.
    hit_regions: Vec<HitRegion>,
    /// The strings the page's `show`s drew (#1563), in drawing order, when a
    /// host asked for them ([`set_text_recording`](Self::set_text_recording));
    /// `None` is off, which is the default and costs a test per glyph. Page
    /// state like `hit_regions`: `grestore` and `restore` leave it alone, and
    /// the erase that starts a new page clears it.
    shown_text: Option<ShownTextLog>,
    /// Type 3 glyph procedures open now (a `ShowCtx` is waiting for its
    /// `BuildChar`). Text a glyph procedure shows is part of that glyph, not
    /// a string of the page, so it is not recorded (#1563).
    glyph_procs_open: usize,
    /// The time and memory limits for a group that ends with no operator
    /// to charge it (a page boundary, a `restore`, the end of a program):
    /// its composite looks at them as it goes. Set by the interpreter.
    group_probe: crate::limits::LimitProbe,
    /// The work of those group ends, which the interpreter takes as steps
    /// when it next looks at its limits ([`take_group_work`](Gfx::take_group_work)).
    group_work: u64,
    /// The paint recording open now (#1738), if any: see
    /// [`paint_record`].
    recorder: Option<Box<paint_record::Recorder>>,
}

/// Most transparency groups open at once (#1406), as for pattern captures.
const MAX_GROUP_DEPTH: usize = 64;

/// Most layer pixels the open groups hold together (#1406): 1 GiB of
/// RGBA, so deep nesting on a large page is refused without `--max-memory`.
const MAX_GROUP_PIXELS: u64 = 1 << 28;

/// One region `hitregion` tagged (#1565): a copy of the current path as it
/// was then, in device space, the rule a fill of it uses, and its box (to
/// pass over a region far from the point without scanning its path).
struct HitRegion {
    name: String,
    path: PsPath,
    rule: FillRule,
    bbox: [f32; 4],
}

/// What a page's `show`s drew, for a host that reads it (#1563).
#[derive(Default)]
struct ShownTextLog {
    /// Every string recorded and not yet cleared, oldest first. The pages a
    /// program emitted (`showpage`, `copypage`) own ranges of it (`pages`),
    /// so the text of a finished page is kept without a copy (#1652).
    entries: Vec<ShownTextEntry>,
    /// The serial of the latest show that took one (`ShowCtx` asks for its
    /// own at its first recorded glyph). Never reset, so no serial repeats
    /// after a clear.
    shows: u64,
    /// Bytes recorded that are not yet charged: a show takes whole KiB of
    /// work only, so a page of one-glyph shows would round every entry down
    /// to nothing; the remainder waits here for the next glyph.
    uncharged: u64,
    /// Where the current page's strings start in `entries`: everything
    /// before it belongs to pages that were emitted and then erased.
    live_from: usize,
    /// For each page the program emitted, parallel to `Gfx::completed`: the
    /// range of `entries` it drew. Ranges only grow forward, and a clear
    /// keeps what the last one reaches, so a clear never takes text from a
    /// finished page.
    pages: Vec<(usize, usize)>,
    /// A page was emitted since the last string started: the next glyph
    /// starts a string of its own rather than joining the emitted page's
    /// last one (a `kshow` procedure can emit a page between two glyphs).
    sealed: bool,
    /// Paint operations seen, for telling whether a glyph's procedure painted
    /// before it emitted a page (a Type 3 `BuildGlyph` can do both).
    paints: u64,
    /// `paints` when the glyph being drawn began.
    glyph_paints: u64,
    /// The first page a procedure emitted after painting, since the glyph
    /// being drawn began: the glyph's ink is on it and on every later one,
    /// so the glyph's string is part of them (#1652).
    glyph_page: Option<usize>,
    /// The ink box of the glyph being painted: the union of the outlines
    /// the raster took for it, in device pixels, `None` while nothing has
    /// been painted (a space, a Type 3 glyph, a glyph under a null device).
    ink: Option<[f64; 4]>,
    /// The part of the page the clip leaves visible, for the glyph about to
    /// paint: `[x0, y0, x1, y1]`, the page's rectangle cut to the tight box
    /// of the clip mask's nonzero pixels (`Gfx::shown_text_clip`).
    visible: [f64; 4],
    /// The clip mask `visible` was measured for, so a run of glyphs under
    /// one clip scans the mask once. Weak, so a clip that is gone is not
    /// kept alive for it.
    measured: Option<std::rc::Weak<tiny_skia::Mask>>,
}

impl ShownTextLog {
    /// `bytes` more are recorded: the whole KiB now owing, in bytes.
    fn take_work(&mut self, bytes: usize) -> u64 {
        self.uncharged = self.uncharged.saturating_add(bytes as u64);
        let whole = self.uncharged - self.uncharged % 1024;
        self.uncharged -= whole;
        whole
    }

    /// Whether a glyph of this show, font and orientation joins the last
    /// string. The one test both `shown_text_reserve` (which asks for the
    /// room) and `shown_text_push` (which uses it) apply, so what is asked
    /// for is what is spent.
    fn extends(&self, show: u64, font: (i64, usize), frame: [f64; 4]) -> bool {
        !self.sealed
            && self
                .entries
                .last()
                .is_some_and(|e| e.show == show && e.font_key == font && e.frame == frame)
    }

    /// The strings of the page being drawn, oldest first. A string no glyph
    /// of which reaches the visible page is not one (#1652).
    fn live(&self) -> impl Iterator<Item = &ShownTextEntry> + Clone {
        self.entries[self.live_from.min(self.entries.len())..]
            .iter()
            .filter(|e| e.visible)
    }
}

/// One run of glyphs of one show in one font at one size and orientation.
struct ShownTextEntry {
    text: String,
    font: String,
    size: f64,
    bbox: [f64; 4],
    /// The exact box of the glyphs' outlines, where there are any.
    ink: Option<[f64; 4]>,
    /// Whether any glyph of it reaches the visible page: its line box or its
    /// ink meets what the clip (and the page's edge) leaves.
    visible: bool,
    show: u64,
    /// The font (see `ShownGlyph::font`) and the glyph-unit to device
    /// matrix: what makes the next glyph a continuation.
    font_key: (i64, usize),
    frame: [f64; 4],
}

/// A glyph for [`Gfx::shown_text_push`]: its place in the entry it joins.
pub(crate) struct ShownGlyph {
    pub(crate) show: u64,
    /// Which font: its registry id, and for a font with none (a Type 1 or
    /// Type 3 dict) the dict's address. A `selectfont` makes a new dict, so
    /// the address alone would split a string at each re-selection of the
    /// same face.
    pub(crate) font: (i64, usize),
    pub(crate) frame: [f64; 4],
    pub(crate) ch: char,
    pub(crate) size: f64,
    pub(crate) bbox: [f64; 4],
    /// The box of the outlines it painted, if it painted any.
    pub(crate) ink: Option<[f64; 4]>,
    /// Whether any of it reaches the page the clip leaves visible.
    pub(crate) visible: bool,
}

/// The parameters in (0, 1) where one coordinate of a cubic Bezier with
/// control values `a0..a3` has zero slope: the roots of its derivative, a
/// quadratic. At most two.
fn cubic_extrema(a0: f64, a1: f64, a2: f64, a3: f64) -> impl Iterator<Item = f64> {
    let (p, q, r) = (a1 - a0, a2 - a1, a3 - a2);
    // d/dt / 3 = A t^2 + B t + C
    let (a, b, c) = (p - 2.0 * q + r, 2.0 * (q - p), p);
    let mut roots = [f64::NAN; 2];
    if a.abs() < 1e-12 {
        if b.abs() > 1e-12 {
            roots[0] = -c / b;
        }
    } else {
        let disc = b * b - 4.0 * a * c;
        if disc >= 0.0 {
            let root = crate::fmath::sqrt(disc);
            roots = [(-b + root) / (2.0 * a), (-b - root) / (2.0 * a)];
        }
    }
    roots.into_iter().filter(|t| *t > 0.0 && *t < 1.0)
}

/// One coordinate of a cubic Bezier at `t`.
fn cubic_at(a0: f64, a1: f64, a2: f64, a3: f64, t: f64) -> f64 {
    let m = 1.0 - t;
    a0 * m * m * m + 3.0 * a1 * m * m * t + 3.0 * a2 * m * t * t + a3 * t * t * t
}

/// What a copy of these entries takes of the heap, for `check_alloc`.
fn copy_bytes<'a>(entries: impl Iterator<Item = &'a ShownTextEntry>) -> usize {
    entries.fold(0usize, |n, e| {
        n.saturating_add(std::mem::size_of::<crate::host::ShownText>())
            .saturating_add(e.text.len())
            .saturating_add(e.font.len())
    })
}

/// A copy of these entries in a list made at its final size.
fn copy_list<'a>(
    entries: impl Iterator<Item = &'a ShownTextEntry> + Clone,
) -> Vec<crate::host::ShownText> {
    // alloc-checked: every caller asks `check_alloc(copy_bytes(..))` first.
    let mut list = Vec::with_capacity(entries.clone().count());
    list.extend(entries.map(copy_entry));
    list
}

fn copy_entry(e: &ShownTextEntry) -> crate::host::ShownText {
    crate::host::ShownText {
        text: e.text.clone(),
        font: e.font.clone(),
        size: e.size,
        bbox: e.bbox,
        ink: e.ink,
        angle: frame_angle(e.frame),
    }
}

/// The direction a glyph frame's x axis points, in degrees counterclockwise
/// as seen on the page (device y runs down, so the sign of its y flips), in
/// `(-180, 180]` and rounded as `size` is: a quarter turn is exactly 90, and
/// no `-0` or `1e-15` reaches a host.
fn frame_angle(frame: [f64; 4]) -> f64 {
    let degrees = crate::fmath::atan2(-frame[1], frame[0]).to_degrees();
    let rounded = (degrees * 1e4).round() / 1e4;
    if rounded == 0.0 {
        0.0
    } else if rounded <= -180.0 {
        180.0
    } else {
        rounded
    }
}

/// Bytes a font name in an entry is cut to (as the lint's findings are).
const SHOWN_TEXT_FONT_BYTES: usize = crate::font::UTF8_FONT_NAME_MAX + 3;

/// An open transparency group (#1406, `begingroup`): its marks go to a
/// transparent layer of the canvas's size, composited at `endgroup`.
struct Group {
    /// The canvas and 16-bit shadow the layer replaced; `None` for a group
    /// opened while nothing paints (`nulldevice`, a metrics-only glyph),
    /// which keeps only its graphics-state level.
    below: Option<(Pixmap, crate::deep::Deep)>,
    /// How the layer composites onto the canvas below.
    comp: Composite,
    /// The gsave depth the group's content starts at: `grestore` there
    /// gives back `state` without popping, as at a `save` (#505).
    depth: usize,
    state: Box<GraphicsState>,
    /// The pattern captures open when it began: only `endgroup` at that
    /// level may close it.
    captures: usize,
    /// The SVG and PDF recorders were told about it.
    recorded: bool,
    /// Which group this is (#1494): the number of groups opened before it,
    /// counting from 1. Never reused, so a host that saw it can tell the
    /// same group from a later one at the same depth.
    serial: u64,
}

/// Composite one row of a group's layer (`src`) onto the same row of the
/// canvas below (`dst`), both premultiplied RGBA, at group alpha `g` (0..1,
/// above 0), in f32 with tiny-skia's source-over and Multiply formulas,
/// rounded to 8 bits. Pixels the layer left transparent are skipped. The
/// path for a canvas without a 16-bit shadow ([`crate::deep::Deep::composite_layer`]
/// is the other).
fn composite_row8(dst: &mut [u8], src: &[u8], g: f32, blend: BlendMode) {
    for (s, d) in src
        .as_chunks::<4>()
        .0
        .iter()
        .zip(dst.as_chunks_mut::<4>().0)
    {
        if s[3] == 0 {
            continue;
        }
        if g >= 1.0 && s[3] == 255 && blend == BlendMode::Normal {
            d.copy_from_slice(s);
            continue;
        }
        let sv = |i: usize| f32::from(s[i]) / 255.0 * g;
        let old = [d[0], d[1], d[2], d[3]];
        let dv = |i: usize| f32::from(old[i]) / 255.0;
        let (sa, da) = (sv(3), dv(3));
        let out_a = sa + da * (1.0 - sa);
        let a8 = (out_a.clamp(0.0, 1.0) * 255.0).round() as u8;
        for (i, out) in d.iter_mut().take(3).enumerate() {
            let (sc, dc) = (sv(i), dv(i));
            let o = match blend {
                BlendMode::Normal => sc + dc * (1.0 - sa),
                BlendMode::Multiply => sc * (1.0 - da) + dc * (1.0 - sa) + sc * dc,
            };
            // Premultiplied: a channel never above the alpha.
            *out = ((o.clamp(0.0, 1.0) * 255.0).round() as u8).min(a8);
        }
        d[3] = a8;
    }
}

/// Rows of a group's layer composited between looks at the limits (#1406).
const GROUP_POLL_ROWS: usize = 64;

/// Segments `arc`/`arcn` add between looks at the limits (#1176).
const ARC_POLL: usize = 4096;

/// Segments `flattenpath` writes between looks at the limits (#1188).
const FLATTEN_POLL: usize = 4096;

/// Units of stroking work ([`Gfx::stroke_cost`]) one stroker call is given
/// when `instroke` strokes a path's subpaths a group at a time (#1264): about
/// 4096 lines or 512 curves.
const STROKE_GROUP_UNITS: u64 = 32768;

/// Heap a verb of a tiny-skia path may take with its points (one verb byte,
/// up to three points of 8 bytes), for asking the heap before a copy.
const STROKE_PATH_BYTES: usize = 25;

/// How a stroke is cut into stroker calls: the segments of the path stroked
/// in [`stroke_cost`](Gfx::stroke_cost)'s units, and the units a call is given.
struct Grouping {
    seg_units: u64,
    group_units: u64,
}

/// Tiny-skia paths joined in order, as one `PathBuilder` is not made for
/// the common case of a single piece.
#[derive(Default)]
struct Joined {
    one: Option<tiny_skia::Path>,
    many: Option<PathBuilder>,
}

impl Joined {
    fn push(&mut self, piece: tiny_skia::Path) {
        if let Some(b) = &mut self.many {
            b.push_path(&piece);
        } else if let Some(first) = self.one.take() {
            let mut b = PathBuilder::new();
            b.push_path(&first);
            b.push_path(&piece);
            self.many = Some(b);
        } else {
            self.one = Some(piece);
        }
    }

    fn finish(self) -> Option<tiny_skia::Path> {
        match self.many {
            Some(b) => b.finish(),
            None => self.one,
        }
    }
}

/// Counts the segments a walk over a path looks at (#1224), looks at the
/// limits every [`FLATTEN_POLL`] of them (a step per 1024 counted), and
/// keeps the count for the operator to charge.
struct Meter<'a> {
    ticks: std::cell::Cell<u64>,
    probe: &'a crate::limits::LimitProbe,
}

impl Meter<'_> {
    fn tick(&self, n: usize) -> Result<(), PsError> {
        let poll = FLATTEN_POLL as u64;
        let before = self.ticks.get();
        let after = before.saturating_add(n as u64);
        self.ticks.set(after);
        if before / poll != after / poll {
            self.probe.check(after / 1024)?;
        }
        Ok(())
    }
}

/// `while a2 < a1 { a2 += TAU }` (`up`), or `while a2 > a1 { a2 -= TAU }`,
/// the bits of the result exactly as that loop leaves them, without its trip
/// per turn (#1176). Inside one binade (one sign and exponent) every value is
/// a multiple of the binade's ulp, and adding TAU to such a value, with a
/// result in the same binade, adds TAU rounded to that grid: the same amount
/// every trip. The one exception is a tie (TAU an odd number of half-ulps),
/// where round-half-to-even depends on the value's last bit; after one tie
/// the value is even, and so is every step after it. So once three plain
/// trips have stayed in one binade, the steps from the third on are all
/// equal, and the walk can skip to just before it leaves the binade or
/// reaches `a1`, then go on trip by trip. Crossing a binade boundary is
/// always a plain trip. Callers keep both angles well inside the range
/// where TAU still moves a value (`Gfx::arc_limited` refuses angles past
/// 2^53 degrees).
pub(crate) fn turn_past(mut a2: f64, a1: f64, up: bool) -> f64 {
    let step = if up {
        std::f64::consts::TAU
    } else {
        -std::f64::consts::TAU
    };
    let done = |x: f64| if up { x >= a1 } else { x <= a1 };
    // Strictly before `stop` in the walk's direction.
    let before = |x: f64, stop: f64| if up { x < stop } else { x > stop };
    // (sign, biased exponent) of a normal number; `None` for zero,
    // subnormals and anything not finite, which are walked trip by trip.
    let binade = |x: f64| {
        let e = (x.to_bits() >> 52) & 0x7ff;
        (e != 0 && e != 0x7ff).then_some((x.is_sign_negative(), e))
    };
    loop {
        // Three plain trips, each a possible end.
        if done(a2) || a2.is_nan() {
            return a2;
        }
        let x1 = a2 + step;
        if done(x1) || x1 == a2 {
            // (`x1 == a2`: TAU no longer moves the value, where the plain
            // loop would never end; the caller's angle cap keeps this away.)
            return x1;
        }
        let x2 = x1 + step;
        if done(x2) {
            return x2;
        }
        let x3 = x2 + step;
        if done(x3) {
            return x3;
        }
        a2 = x3;
        let b = binade(x1);
        let Some((neg, e)) = b else { continue };
        if binade(x2) != b || binade(x3) != b {
            continue;
        }
        let d = x3 - x2; // exact: two values on one grid
        // The binade's edge the walk runs towards. Its magnitudes are
        // [2^(e-1023), 2^(e-1022)), both powers of two, so exact; a value
        // strictly on the walk's near side of the edge is still inside.
        let low = f64::from_bits(e << 52);
        let high = f64::from_bits((e + 1) << 52);
        let edge = match (up, neg) {
            (true, false) => high,
            (true, true) => -low,
            (false, false) => low,
            (false, true) => -high,
        };
        let stop = if up { a1.min(edge) } else { a1.max(edge) };
        // Trips that stay strictly before both `a1` and the edge, estimated
        // in floating point and then checked exactly: x3 + j*d is exact for
        // any j that keeps it in the binade (a multiple of the ulp there).
        let est = ((stop - x3) / d).floor() - 1.0;
        if est.is_nan() || est < 1.0 {
            continue;
        }
        let mut j = est.min(9.0e15);
        loop {
            let y = x3 + j * d;
            if before(y, stop) && binade(y) == b {
                a2 = y;
                break;
            }
            j = (j / 2.0).floor();
            if j < 1.0 {
                break;
            }
        }
    }
}

impl Gfx {
    pub fn new(width: u32, height: u32) -> Option<Self> {
        Self::with_scale(width, height, 1.0)
    }

    /// A canvas of `width`x`height` device pixels where one PostScript
    /// point maps to `scale` pixels — the `--dpi` seam (scale =
    /// dpi/72). The CTM machinery needs nothing else; user space stays
    /// in points throughout.
    pub fn with_scale(width: u32, height: u32, scale: f32) -> Option<Self> {
        let mut pixmap = Pixmap::new(width, height)?;
        pixmap.fill(tiny_skia::Color::WHITE);
        // Device y grows downward; PostScript y grows upward. The base
        // CTM flips the axis so user (0,0) is the bottom-left corner, as
        // the LaserWriter intended.
        let base_ctm = Transform::from_row(scale, 0.0, 0.0, -scale, 0.0, height as f32);
        let device = std::rc::Rc::new(PageDevice {
            size: (
                f64::from(width) / f64::from(scale),
                f64::from(height) / f64::from(scale),
            ),
            px: (width, height),
            origin: (0.0, 0.0),
            source: PageSizeSource::Default,
            cmyk: crate::cmyk::CmykModel::Formula,
        });
        Some(Gfx {
            document_fonts: Default::default(),
            pending_tint: None,
            pixmap,
            state: Self::initial_state(base_ctm, device.clone()),
            saved: Vec::new(),
            base_ctm,
            scale,
            initial_device: device.clone(),
            device,
            device_changed: false,
            mem_budget: crate::limits::MemBudget::NONE,
            mem_refused: false,
            dirty: false,
            page_shown: false,
            completed: Vec::new(),
            completed_had_ink: Vec::new(),
            pending_erase: false,
            pending_erase_fill: None,
            background: tiny_skia::Color::WHITE,
            painted_since_page: false,
            svg: None,
            svg_text: crate::svg::SvgText::Paths,
            metadata: crate::metadata::Metadata::default(),
            pdf: None,
            pdf_text: crate::pdf::PdfText::default(),
            suppress_paint: 0,
            coverage: None,
            deep: crate::deep::Deep::default(),
            band: None,
            captures: Vec::new(),
            next_capture: 0,
            groups: Vec::new(),
            groups_opened: 0,
            hit_regions: Vec::new(),
            shown_text: None,
            glyph_procs_open: 0,
            group_probe: crate::limits::LimitProbe::NONE,
            group_work: 0,
            recorder: None,
        })
    }

    /// Mark this run as band `index` of `count` of a `pscat --bands` render
    /// (#736): only device rows [`band_rows_of`] of each page will be kept,
    /// so painting that falls wholly outside them may be skipped. Pixels
    /// inside the rows come out exactly as without a band. The rows follow
    /// the page's height when `setpagedevice` changes it (#909).
    pub fn set_band(&mut self, index: u32, count: u32) {
        self.band = Some((index, count));
    }

    /// This run's band, `(index, count)`, if it is one.
    pub fn band(&self) -> Option<(u32, u32)> {
        self.band
    }

    /// The device rows this band keeps of the current page, if a band.
    pub(crate) fn band_rows(&self) -> Option<(u32, u32)> {
        self.band
            .map(|(index, count)| band_rows_of(index, count, self.pixmap.height()))
    }

    pub fn state(&self) -> &GraphicsState {
        &self.state
    }

    pub(crate) fn state_mut(&mut self) -> &mut GraphicsState {
        &mut self.state
    }

    pub(crate) fn colorspace_ncomp(&self) -> u32 {
        self.state.colorspace.ncomp()
    }

    pub(crate) fn colorspace(&self) -> &ColorSpace {
        &self.state.colorspace
    }

    /// `flattenpath`: curves in the current path become chords. The path
    /// is replaced only once the whole of it is flat: a limit that stops
    /// it leaves the current path as it was. Gives the segment count.
    pub(crate) fn flatten_path(
        &mut self,
        probe: &crate::limits::LimitProbe,
    ) -> Result<usize, PsError> {
        let (mut flat, chords) = self.state.path.flattened_limited(probe)?;
        // gs keeps the `setbbox` box through `flattenpath`, on a path that is
        // only the box too (#1264).
        flat.bbox = self.state.path.bbox;
        self.state.path = flat;
        Ok(chords)
    }

    /// `reversepath`: the current path walked the other way. The path is
    /// replaced only once the whole of it is written: a limit that stops it
    /// leaves the current path as it was. Gives the segment count.
    pub(crate) fn reverse_path(
        &mut self,
        probe: &crate::limits::LimitProbe,
    ) -> Result<usize, PsError> {
        let (rev, segments) = self.state.path.reversed_limited(probe)?;
        self.state.path = rev;
        Ok(segments)
    }

    // --- coordinate plumbing -------------------------------------------

    pub fn user_to_device(&self, x: f64, y: f64) -> DevPoint {
        let m = &self.state.ctm;
        let (x, y) = (x as f32, y as f32);
        DevPoint {
            x: m.sx * x + m.kx * y + m.tx,
            y: m.ky * x + m.sy * y + m.ty,
        }
    }

    /// Inverse mapping, needed by `currentpoint` and the relative path
    /// operators. Fails only on a singular CTM (e.g. `0 0 scale`).
    pub fn device_to_user(&self, p: DevPoint) -> Result<(f64, f64), PsError> {
        let inv = self.state.ctm.invert().ok_or(PsError::UndefinedResult)?;
        Ok((
            f64::from(inv.sx * p.x + inv.kx * p.y + inv.tx),
            f64::from(inv.ky * p.x + inv.sy * p.y + inv.ty),
        ))
    }

    /// The current point as stored, in device space (`arcto` works from
    /// it exactly, where `current_user_point` adds inverse-CTM rounding).
    pub(crate) fn current_device_point(&self) -> Option<DevPoint> {
        self.state.path.current()
    }

    /// The user-space current point, or `nocurrentpoint`.
    pub fn current_user_point(&self) -> Result<(f64, f64), PsError> {
        let p = self.state.path.current().ok_or(PsError::NoCurrentPoint)?;
        self.device_to_user(p)
    }

    pub fn concat_ctm(&mut self, m: Transform) {
        // pre_concat: the new operation applies to points before the
        // existing CTM — PostScript's `translate`/`rotate`/`scale` order.
        self.state.ctm = self.state.ctm.pre_concat(m);
    }

    pub fn ctm(&self) -> Transform {
        self.state.ctm
    }

    pub fn set_ctm(&mut self, m: Transform) {
        self.state.ctm = m;
    }

    /// Put default user-space point (`llx`, `lly`) at the page's
    /// lower-left corner, as a bounding box with a non-zero origin asks
    /// (#921). Part of the default matrix, so `initmatrix`, `initgraphics`
    /// and the reset after `showpage` keep it. Call before the program runs.
    pub fn set_page_origin(&mut self, llx: f32, lly: f32) {
        let origin = self.device.origin;
        let (dx, dy) = (llx - origin.0, lly - origin.1);
        if dx == 0.0 && dy == 0.0 {
            return;
        }
        self.base_ctm = self.base_ctm.pre_translate(-dx, -dy);
        self.state.ctm = self.state.ctm.pre_translate(-dx, -dy);
        self.describe_device(|d| d.origin = (llx, lly));
    }

    /// The default user-space point at the page's lower-left corner.
    pub fn page_origin(&self) -> (f32, f32) {
        self.device.origin
    }

    /// Record where the page size came from ([`PageSizeSource`]). Call
    /// before the program runs.
    pub fn set_page_size_source(&mut self, source: PageSizeSource) {
        self.describe_device(|d| d.source = source);
    }

    /// Where the page size came from.
    pub fn page_size_source(&self) -> PageSizeSource {
        self.device.source
    }

    /// The page size in points: what `currentpagedevice` reports as
    /// `/PageSize` (#909).
    pub fn page_size(&self) -> (f64, f64) {
        self.device.size
    }

    /// Record the page's size in points, when the canvas was sized from
    /// whole points rather than pixels (`Interp::with_page_scaled`).
    pub(crate) fn set_page_points(&mut self, width: f64, height: f64) {
        self.describe_device(|d| d.size = (width, height));
    }

    /// Device pixels per point (dpi / 72).
    pub(crate) fn scale(&self) -> f32 {
        self.scale
    }

    pub(crate) fn page_device(&self) -> std::rc::Rc<PageDevice> {
        self.device.clone()
    }

    /// Change how the current device is described without installing a
    /// new one: the canvas and the page stay. Before the program runs only,
    /// when no saved state can hold the old description.
    fn describe_device(&mut self, f: impl FnOnce(&mut PageDevice)) {
        let mut d = (*self.device).clone();
        f(&mut d);
        let d = std::rc::Rc::new(d);
        if std::rc::Rc::ptr_eq(&self.initial_device, &self.device) {
            self.initial_device = d.clone();
        }
        for s in &mut self.saved {
            if std::rc::Rc::ptr_eq(&s.device, &self.device) {
                s.device = d.clone();
            }
        }
        self.state.device = d.clone();
        self.device = d;
    }

    /// Install `device` as the page device (#909): a new canvas when the
    /// size changes, erased either way, and the default matrix rebuilt for
    /// its size and origin. Marks not yet shown are discarded, not emitted
    /// (the PLRM's `EndPage` reason 2 returns false by default), so the
    /// page counts as unpainted. The graphics state is the caller's to
    /// reset. Fails, changing nothing, if the canvas cannot be allocated.
    pub(crate) fn install_device(
        &mut self,
        device: std::rc::Rc<PageDevice>,
    ) -> Result<(), PsError> {
        self.refuse_recording(paint_record::Refusal::Device);
        if !self.captures.is_empty() || !self.groups.is_empty() {
            // `setpagedevice` in a pattern's PaintProc (#1038), or in a
            // transparency group, whose layer is the page's size (#1406).
            return Err(PsError::InvalidAccess);
        }
        let (w, h) = device.px;
        if (w, h) != (self.pixmap.width(), self.pixmap.height()) {
            let bytes = w as usize * h as usize * 4;
            if self.mem_budget.exceeded_by(bytes) {
                self.mem_refused = true;
                return Err(PsError::MemoryExceeded);
            }
            self.pixmap = Pixmap::new(w, h).ok_or(PsError::ConfigurationError)?;
            self.coverage = None;
            if let Some(svg) = &mut self.svg {
                svg.set_size(w, h);
            }
            if let Some(pdf) = &mut self.pdf {
                pdf.set_size(w, h);
            }
        }
        // The erase a new page device makes goes through the transfer, as in
        // gs (#1267), and the SVG and PDF pages are given the same backdrop
        // (#1595).
        self.pixmap.fill(self.erase_fill());
        self.deep.clear();
        self.erase_recorders(self.transferred_white());
        self.base_ctm = self.default_matrix_of(&device);
        self.state.device = device.clone();
        self.device = device;
        self.hit_regions.clear();
        self.clear_shown_text();
        self.pending_erase = false;
        self.pending_erase_fill = None;
        self.painted_since_page = false;
        self.dirty = true;
        self.device_changed = true;
        Ok(())
    }

    /// The default matrix of a page device: y up from its lower-left
    /// corner, at its origin, at this run's scale.
    fn default_matrix_of(&self, device: &PageDevice) -> Transform {
        let (scale, (llx, lly)) = (self.scale, device.origin);
        Transform::from_row(scale, 0.0, 0.0, -scale, 0.0, device.px.1 as f32)
            .pre_translate(-llx, -lly)
    }

    /// The graphics state the job started in, on the device it started
    /// on (#505, #909).
    fn job_initial_state(&self) -> GraphicsState {
        let device = self.initial_device.clone();
        let ctm = if std::rc::Rc::ptr_eq(&device, &self.device) {
            self.base_ctm
        } else {
            self.default_matrix_of(&device)
        };
        Self::initial_state(ctm, device)
    }

    /// After a graphics state came back (`grestore`, `restore`,
    /// `setgstate`, a glyph's restore): if it was made under another page
    /// device, reinstall that one, as Ghostscript does, so
    /// `gsave << /PageSize ... >> setpagedevice ... grestore` leaves the
    /// page it found (erased, as gs leaves it). The state's own CTM and
    /// clip were made for that device, so they stay as restored.
    pub(crate) fn sync_device(&mut self) {
        if std::rc::Rc::ptr_eq(&self.state.device, &self.device) {
            return;
        }
        let device = self.state.device.clone();
        let resized = device.px != self.device.px;
        if self.install_device(device).is_ok() {
            // gs 10.07.1: a device of another size comes back with the
            // default matrix and no clip; the rest of the restored state
            // stays (same size: all of it stays).
            if resized {
                // `base_ctm()`: identity when the restored state is on
                // `nulldevice` (gs).
                self.state.ctm = self.base_ctm();
                self.state.clip = None;
            }
        } else {
            // No canvas for the old size: keep the current device, and make
            // the restored state agree with it. Its CTM and clip were made
            // for the other canvas, so they go back to the device's defaults
            // (a clip mask of another size would be read out of bounds).
            self.state.device = self.device.clone();
            self.state.ctm = self.base_ctm();
            self.state.clip = None;
            self.state.clip_stack.clear();
        }
    }

    /// The run's memory caps: `--max-memory` and the interpreter's own.
    pub(crate) fn set_memory_budget(&mut self, budget: crate::limits::MemBudget) {
        self.mem_budget = budget;
        self.mem_refused = false;
    }

    /// The interpreter's memory meter, now running or parked (#1567). A
    /// refusal stands: the caps did not change.
    pub(crate) fn set_interp_meter(&mut self, meter: crate::limits::InterpMeter) {
        self.mem_budget = self.mem_budget.with_meter(meter);
        self.group_probe.memory = self.group_probe.memory.with_meter(meter);
    }

    /// Forget a refusal: a new program starts (`Interp::begin_source`).
    pub(crate) fn clear_memory_refused(&mut self) {
        self.mem_refused = false;
    }

    /// Whether a canvas was refused for the budget since the program began.
    pub(crate) fn memory_refused(&self) -> bool {
        self.mem_refused
    }

    /// Whether a page device was installed since the last call (the
    /// `--bands` host redefines `/BandBBox` then, #909).
    pub(crate) fn take_device_changed(&mut self) -> bool {
        std::mem::take(&mut self.device_changed)
    }

    pub fn base_ctm(&self) -> Transform {
        if self.state.null_device {
            Transform::identity()
        } else {
            self.base_ctm
        }
    }

    // --- path construction ---------------------------------------------

    pub fn newpath(&mut self) {
        self.state.path = PsPath::default();
    }

    pub fn moveto(&mut self, x: f64, y: f64) {
        let p = self.user_to_device(x, y);
        self.state.path.move_to(p);
    }

    /// The bytes [`path_reserve`](Self::path_reserve)`(segs)` may allocate:
    /// nothing if the path has room, else the new store, which a `Vec`
    /// makes at least twice its old capacity, plus the old one, which is
    /// live beside it while it is copied. Asked of the heap cap before
    /// a path grows by many segments at once (`.appendovals`, #1587).
    pub(crate) fn path_reserve_bytes(&self, segs: usize) -> usize {
        let v = &self.state.path.segs;
        let need = v.len().saturating_add(segs);
        if need <= v.capacity() {
            0
        } else {
            need.max(v.capacity().saturating_mul(2))
                .saturating_add(v.capacity())
                .saturating_mul(std::mem::size_of::<Seg>())
        }
    }

    /// Make room for `segs` more path segments in one allocation.
    pub(crate) fn path_reserve(&mut self, segs: usize) {
        self.state.path.segs.reserve(segs);
    }

    /// The path as it stands, to be given to [`path_finish`](Self::path_finish).
    pub(crate) fn path_mark(&self) -> PathMark {
        self.state.path.mark()
    }

    /// Forget the current point, so a user path that begins with a `lineto`
    /// finds none, as in gs: it is not an extension of the path's last
    /// subpath. The path itself is untouched.
    pub(crate) fn path_detach(&mut self) {
        let path = &mut self.state.path;
        // A moveto no segment follows is gs's pending moveto: a user path
        // takes it away, even a user path of a box alone.
        if matches!(path.segs.last(), Some(Seg::Move(_))) {
            path.segs.pop();
        }
        path.current = None;
        path.subpath_start = None;
    }

    /// End an operator that added to the path in several steps: on failure
    /// everything since `mark` is taken back; on success the path keeps what
    /// it added and goes back to the `setbbox` box it had.
    pub(crate) fn path_finish(&mut self, mark: PathMark, ok: bool) {
        if ok {
            let path = &mut self.state.path;
            path.bbox = mark.bbox;
            // A user path that made no point leaves the current point as
            // it was ([`path_detach`](Self::path_detach)).
            if path.current.is_none() {
                path.current = mark.current;
                // Where a pending moveto was taken away the current point
                // is kept and no subpath is open: a lineto from it is
                // `nocurrentpoint`, as in gs ([`PsPath::can_extend`]).
                path.subpath_start = if matches!(mark.last, Some(Seg::Move(_))) {
                    None
                } else {
                    mark.subpath_start
                };
            }
        } else {
            self.state.path.rollback(mark);
        }
    }

    /// `moveto` as the operator does it: a point outside the box `setbbox`
    /// set is a `rangecheck` (#1264), and the path is as it was.
    pub fn moveto_checked(&mut self, x: f64, y: f64) -> Result<(), PsError> {
        let p = self.user_to_device(x, y);
        if !self.state.path.bbox_allows(p) {
            return Err(PsError::Rangecheck);
        }
        self.state.path.move_to(p);
        Ok(())
    }

    pub fn lineto(&mut self, x: f64, y: f64) -> Result<(), PsError> {
        if !self.state.path.can_extend() {
            return Err(PsError::NoCurrentPoint);
        }
        let p = self.user_to_device(x, y);
        if !self.state.path.bbox_allows(p) {
            return Err(PsError::Rangecheck);
        }
        self.state.path.line_to(p);
        Ok(())
    }

    pub fn rmoveto(&mut self, dx: f64, dy: f64) -> Result<(), PsError> {
        let (x, y) = self.current_user_point()?;
        self.moveto_checked(x + dx, y + dy)
    }

    pub fn rlineto(&mut self, dx: f64, dy: f64) -> Result<(), PsError> {
        let (x, y) = self.current_user_point()?;
        self.lineto(x + dx, y + dy)
    }

    #[allow(clippy::too_many_arguments)]
    pub fn curveto(
        &mut self,
        x1: f64,
        y1: f64,
        x2: f64,
        y2: f64,
        x3: f64,
        y3: f64,
    ) -> Result<(), PsError> {
        if !self.state.path.can_extend() {
            return Err(PsError::NoCurrentPoint);
        }
        let c1 = self.user_to_device(x1, y1);
        let c2 = self.user_to_device(x2, y2);
        let p = self.user_to_device(x3, y3);
        if ![c1, c2, p]
            .into_iter()
            .all(|q| self.state.path.bbox_allows(q))
        {
            return Err(PsError::Rangecheck);
        }
        self.state.path.curve_to(c1, c2, p);
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    pub fn rcurveto(
        &mut self,
        dx1: f64,
        dy1: f64,
        dx2: f64,
        dy2: f64,
        dx3: f64,
        dy3: f64,
    ) -> Result<(), PsError> {
        let (x, y) = self.current_user_point()?;
        self.curveto(x + dx1, y + dy1, x + dx2, y + dy2, x + dx3, y + dy3)
    }

    pub fn closepath(&mut self) {
        self.state.path.close();
    }

    /// `arc` (counterclockwise, `ccw = true`) and `arcn` (clockwise).
    /// Angles in degrees, per PostScript. Flattened to ≤90° Bézier
    /// segments in user space; each control point goes through the CTM.
    pub fn arc(
        &mut self,
        cx: f64,
        cy: f64,
        r: f64,
        ang1: f64,
        ang2: f64,
        ccw: bool,
    ) -> Result<(), PsError> {
        self.arc_limited(cx, cy, r, ang1, ang2, ccw, &crate::limits::LimitProbe::NONE)
            .map(|_| ())
    }

    /// [`Gfx::arc`] under the limits: `probe` is looked at every
    /// [`ARC_POLL`] segments (#1176), since a sweep of a billion degrees is
    /// ten million segments in this one call. Returns the number of
    /// segments added.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn arc_limited(
        &mut self,
        cx: f64,
        cy: f64,
        r: f64,
        ang1: f64,
        ang2: f64,
        ccw: bool,
        probe: &crate::limits::LimitProbe,
    ) -> Result<usize, PsError> {
        // gs refuses a huge positive angle (`0 0 10 2.15e9 0 arc` and
        // `0 0 10 0 1e10 arc` are limitcheck in gs 10; `2.14e9 0` draws) and
        // accepts a huge negative one. Past 2^53 degrees an angle has no
        // unit precision left, and turning one end to meet the other could
        // not finish (adding a full turn no longer changes it), so that is a
        // limitcheck here too, as is an angle that is not a number.
        const MAX_POSITIVE: f64 = 2_147_483_648.0; // 2^31 degrees
        const MAX_NEGATIVE: f64 = 9_007_199_254_740_992.0; // 2^53 degrees
        for a in [ang1, ang2] {
            if !a.is_finite() || a >= MAX_POSITIVE || a <= -MAX_NEGATIVE {
                return Err(PsError::Limitcheck);
            }
        }
        let (a1, mut a2) = (ang1.to_radians(), ang2.to_radians());
        // Turn ang2 past ang1 a full turn at a time, exactly as the plain
        // loop does, but in a few steps per binade (#1176: `1e15 0 arc` took
        // 1.6e14 trips).
        a2 = turn_past(a2, a1, ccw);

        let point_at = |a: f64| (cx + r * fmath::cos(a), cy + r * fmath::sin(a));
        let start = point_at(a1);
        // What a `setbbox` box refuses is taken back whole at the end.
        let mark = self.state.path.mark();
        // Arc connects to an existing path with a line, else starts one.
        if self.state.path.can_extend() {
            self.lineto(start.0, start.1)?;
        } else {
            self.moveto_checked(start.0, start.1)?;
        }

        let sweep = a2 - a1;
        let n = (sweep.abs() / std::f64::consts::FRAC_PI_2).ceil().max(1.0) as usize;
        let step = sweep / n as f64;
        let mut a = a1;
        for done in 0..n {
            if done % ARC_POLL == ARC_POLL - 1 {
                // A step per 1024 segments, as `arc_common` charges them.
                probe.check((done / 1024) as u64)?;
            }
            let b = a + step;
            // Standard cubic approximation of a circular arc segment.
            let k = 4.0 / 3.0 * fmath::tan(step / 4.0);
            let (x0, y0) = point_at(a);
            let (x3, y3) = point_at(b);
            let c1 = (x0 - k * r * fmath::sin(a), y0 + k * r * fmath::cos(a));
            let c2 = (x3 + k * r * fmath::sin(b), y3 - k * r * fmath::cos(b));
            let c1 = self.user_to_device(c1.0, c1.1);
            let c2 = self.user_to_device(c2.0, c2.1);
            let p = self.user_to_device(x3, y3);
            self.state.path.curve_to(c1, c2, p);
            a = b;
        }
        if self.state.path.bbox.is_some()
            && !self.state.path.bbox_allows_from(mark.len.saturating_sub(1))
        {
            self.state.path.rollback(mark);
            return Err(PsError::Rangecheck);
        }
        Ok(n)
    }

    // --- painting --------------------------------------------------------

    fn paint(&self) -> Paint<'static> {
        let mut paint = Paint::default();
        let (r, g, b) = self.paint_rgb();
        // `alpha`/`blend` default to opaque source-over, so every
        // ordinary render composites exactly as it did before issue
        // #47 gave PostScript the operators that can move them.
        paint.set_color_rgba8(to_u8(r), to_u8(g), to_u8(b), to_u8(self.state.alpha));
        paint.blend_mode = self.state.blend.to_skia();
        paint.anti_alias = true;
        // tiny-skia's f32 pipeline rounds each blend to the nearest level.
        // Its default lowp one divides by 255 as `(v+255)>>8` and lost more
        // than 8-bit storage forces on every stack of faint layers, whether
        // from a low `setalpha` or a sub-pixel shape's coverage (#731). The
        // alpha byte stays quantised: at 8-bit storage that stalls later
        // than an exact f32 alpha would. No measurable cost
        // (notes/731-hq-compositing-pipeline.md).
        paint.force_hq_pipeline = true;
        paint
    }

    /// The raster source of the current colour when it is a pattern
    /// (#1038): the period, its shader transform and sampling. `None`
    /// for a solid colour (and for the null pattern, which
    /// [`ink`](Self::ink) keeps from painting at all). A shading pattern
    /// (#1298) is painted into a layer over `region` (device pixels
    /// `[x0, y0, x1, y1]`, cut to the canvas), which must hold every pixel
    /// the mark paints; the second value is that work, which a limited
    /// caller charges.
    ///
    /// `pen` is a pen-space stroke's map to device (`None` for a fill and
    /// the rest): the recorder keys the shading's `<pattern>` by it, so the
    /// image's write is looked at for the same key it will be recorded under.
    pub(crate) fn pattern_source(
        &self,
        region: [i64; 4],
        pen: Option<Transform>,
        probe: &crate::limits::LimitProbe,
    ) -> Result<(Option<PatternSource>, u64), PsError> {
        // From `ink`, so the raster and the recorders never disagree.
        match self.ink() {
            Some(crate::pattern::Ink::Pattern(tile, rgb, place)) => {
                let canvas = (self.pixmap.width(), self.pixmap.height());
                // An uncoloured tile's period in this colour, made under the
                // limits before the raster reads it (#1505).
                let work = tile.prepare_recolor(rgb, canvas, self.here_to_gs(), probe)?;
                let src = tile.raster(rgb, place.as_ref(), canvas, self.here_to_gs());
                Ok((Some(src), work))
            }
            Some(crate::pattern::Ink::Shading(sp, place)) => {
                let matrix = match place {
                    Some(p) => p.hop.pre_concat(sp.matrix),
                    None => sp.matrix,
                };
                let (w, h) = (
                    i64::from(self.pixmap.width()),
                    i64::from(self.pixmap.height()),
                );
                let x0 = region[0].clamp(0, w);
                let y0 = region[1].clamp(0, h);
                let x1 = region[2].clamp(x0, w);
                let y1 = region[3].clamp(y0, h);
                let rect = (
                    x0 as i32,
                    y0 as i32,
                    (x1 - x0).max(1) as u32,
                    (y1 - y0).max(1) as u32,
                );
                let (layer, work) = shading_layer(
                    &sp.shading,
                    sp.background,
                    sp.transfer.as_deref(),
                    matrix,
                    rect,
                    probe,
                )?;
                // The SVG image of a use in another context is made now,
                // under the same limits and before anything is recorded.
                let use_work = self.svg_use_image(&sp, place.map(|p| p.hop), pen, probe, work)?;
                Ok((
                    Some((
                        std::rc::Rc::new(layer),
                        Transform::from_translate(x0 as f32, y0 as f32),
                        tiny_skia::FilterQuality::Nearest,
                    )),
                    work.saturating_add(use_work),
                ))
            }
            Some(crate::pattern::Ink::Rgb(_)) | None => Ok((None, 0)),
        }
    }

    /// The SVG image a Type 1 or mesh shading pattern needs for a mark here
    /// when it was made in another context or on a canvas of another size
    /// (#1368), made once per use (`ShadingPattern::svg_uses`) so the
    /// recorder only reads it. `makepattern` cut its image to the canvas it
    /// ran on; the PNG paints the shading under the mark whatever that
    /// canvas was, so the SVG's image covers this canvas where the shading
    /// reaches it, in this context's device space.
    ///
    /// `spent` is the work the mark's own layer has cost: the image is held
    /// to what the step limit has left after it, so the two together never
    /// pass it. Returns the image's work (its layer, its encoding and its
    /// serialization, a step per 1024 units) for the operator to charge.
    /// Everything is looked at before the entry is made and before the mark
    /// paints or records: the layer, the encoder's copy of it and an upper
    /// bound of its output, the recorder's def (base64 and the growth of its
    /// string) and the cache's own growth, with the clock polled after the
    /// encoding. A limit leaves no entry, the page and the SVG as they were.
    fn svg_use_image(
        &self,
        sp: &crate::pattern::ShadingPattern,
        hop: Option<Transform>,
        pen: Option<Transform>,
        probe: &crate::limits::LimitProbe,
        spent: u64,
    ) -> Result<u64, PsError> {
        let canvas = (self.pixmap.width(), self.pixmap.height());
        let Some(svg) = &self.svg else {
            return Ok(0);
        };
        // What the mark's layer left of the step limit.
        let mut left = *probe;
        left.steps_left = left.steps_left.map(|l| l.saturating_sub(spent / 1024));
        let probe = &left;
        let Some(key) = sp.svg.as_ref().and_then(|_| sp.svg_use_key(hop, canvas)) else {
            // The image `makepattern` made serves this mark: the recorder
            // writes it inline into a `<pattern>` before anything else is
            // recorded (one for each pen it strokes under). The write is held
            // against the cap, charged and looked at on the clock first, for
            // the key it will be recorded under (#1477).
            if let Some(img) = sp.svg.as_ref().and_then(|v| v.image.as_ref()) {
                let write = svg.made_image_cost(sp, hop, pen, img.0.len());
                if write > 0 {
                    probe.check_alloc(write)?;
                    probe.check(write as u64 / 1024)?;
                }
                return Ok(write as u64);
            }
            return Ok(0);
        };
        let cached = sp.svg_uses.borrow().get(&key).cloned();
        if let Some(entry) = cached {
            // Made for an earlier mark: only this recorder's def is new, if
            // it has not written it (another page, another tile).
            if let Some(img) = entry {
                probe.check_alloc(svg.image_cost(&img))?;
            }
            return Ok(0);
        }
        let Some(shape) = sp.svg.as_ref().and_then(|svg| svg.shape) else {
            return Ok(0);
        };
        // The cache's own growth, `None` entries included.
        {
            let uses = sp.svg_uses.borrow();
            if uses.len() == uses.capacity() {
                probe.check_alloc(uses.capacity().max(4).saturating_mul(2 * 64))?;
            }
        }
        // The shading's box in this context: the box of its corners.
        let hop = hop.unwrap_or_default();
        let [a, b, c, d, e, f] = [hop.sx, hop.ky, hop.kx, hop.sy, hop.tx, hop.ty].map(f64::from);
        let map = |x: f64, y: f64| (a * x + c * y + e, b * x + d * y + f);
        let here = corners_box([
            map(shape[0], shape[1]),
            map(shape[2], shape[1]),
            map(shape[2], shape[3]),
            map(shape[0], shape[3]),
        ]);
        let Some(rect) = canvas_rect(here, canvas) else {
            sp.svg_uses.borrow_mut().insert(key, None);
            return Ok(0);
        };
        let (layer, work) = shading_layer(
            &sp.shading,
            None,
            sp.transfer.as_deref(),
            hop.pre_concat(sp.matrix),
            rect,
            probe,
        )?;
        // The encoder copies the pixels and writes its output, which
        // deflate bounds by about the input: both held against the cap while
        // the layer is still live, and the encoding's work against the step
        // limit, before it runs.
        let px = (rect.2 as usize).saturating_mul(rect.3 as usize);
        let encode_work = (px as u64).saturating_mul(PNG_ENCODE_UNITS);
        probe.check(work.saturating_add(encode_work) / 1024)?;
        probe.check_alloc(png_encode_bytes(px))?;
        // An image embedded in an SVG, not a file pscat writes: no
        // resolution to record (as in `image.rs`).
        #[allow(clippy::disallowed_methods)]
        let png = layer.encode_png().map_err(|_| PsError::Limitcheck)?;
        drop(layer);
        let img = std::rc::Rc::new((png, rect.2, rect.3, rect.0, rect.1));
        // What this recorder will write for it, and a look at the clock
        // after the encoding, before anything is kept.
        let write = svg.image_cost(&img);
        probe.check_alloc(write)?;
        let total = work
            .saturating_add(encode_work)
            .saturating_add(write as u64);
        probe.check(total / 1024)?;
        sp.svg_uses.borrow_mut().insert(key, Some(img));
        Ok(total)
    }

    /// Lay out the cells of a fractional TilingType 2 pattern over the
    /// canvas before it paints (#1332), here or in another context than it
    /// was made in (#1373), adding the layout's work to `work`.
    /// Does nothing for any other colour. A layout that would not fit the
    /// limits' headroom is not made and the pattern paints from its
    /// period; a limit reached while laying out is the error.
    pub(crate) fn lay_pattern(
        &self,
        probe: &crate::limits::LimitProbe,
        work: &mut u64,
    ) -> Result<(), PsError> {
        if let Some(crate::pattern::Ink::Pattern(tile, rgb, _)) = self.ink() {
            let canvas = (self.pixmap.width(), self.pixmap.height());
            tile.lay(rgb, canvas, self.here_to_gs(), probe, work)?;
        }
        Ok(())
    }

    /// This context's coordinates to gs's device coordinates for it
    /// (#1300): identity on the page, a capture's `to_gs` inside a
    /// `PaintProc`.
    fn here_to_gs(&self) -> Transform {
        self.captures
            .last()
            .map_or(Transform::identity(), |c| c.to_gs)
    }

    /// Paint the current pattern through a stencil (`imagemask`, #1299):
    /// `cover` writes each device pixel's coverage (0-255, the clip already
    /// folded in) into a canvas-sized mask, `width` bytes a row, zeroed
    /// inside `rect` and written only there (`x0, y0, x1, y1` in device pixels); the pattern then
    /// fills `rect` through it, as a fill's coverage would, so alpha, blend
    /// and the shader's placement are a fill's. `src` is the pattern's
    /// raster source over `rect` (`pattern_source`, made before the image
    /// recorded or painted anything, under its limits). Does nothing for a
    /// solid colour. Returns whether `cover` marked any pixel.
    ///
    /// The mask is made here when the canvas has none, which the caller has
    /// asked the cap for ([`coverage_room`](Self::coverage_room)) before it
    /// recorded anything: a refusal here would leave the SVG and PDF with a
    /// mark the page does not have.
    pub(crate) fn fill_pattern_stencil(
        &mut self,
        rect: [u32; 4],
        src: Option<PatternSource>,
        cover: impl FnOnce(&mut [u8], usize) -> Result<bool, PsError>,
    ) -> Result<bool, PsError> {
        if src.is_none() {
            return Ok(false);
        }
        let (w, h) = (self.pixmap.width(), self.pixmap.height());
        let mut cov = match self.coverage.take() {
            Some(m) if m.width() == w && m.height() == h => m,
            _ => match tiny_skia::Mask::new(w, h) {
                Some(m) => m,
                None => return Ok(false),
            },
        };
        // Only `rect` is read back below, so only its rows are cleared; the
        // fills that share this mask read only the bytes they write.
        {
            let (x0, x1) = (rect[0].min(w) as usize, rect[2].min(w) as usize);
            let data = cov.data_mut();
            for y in rect[1].min(h)..rect[3].min(h) {
                let row = y as usize * w as usize;
                data[row + x0..row + x1.max(x0)].fill(0);
            }
        }
        let marked = match cover(cov.data_mut(), w as usize) {
            Ok(m) => m,
            Err(e) => {
                self.coverage = Some(cov);
                return Err(e);
            }
        };
        if marked
            && let Some(r) = tiny_skia::Rect::from_ltrb(
                rect[0] as f32,
                rect[1] as f32,
                rect[2] as f32,
                rect[3] as f32,
            )
        {
            let mut paint = self.paint_from(&src);
            paint.anti_alias = false;
            self.pixmap
                .fill_rect(r, &paint, Transform::identity(), Some(&cov));
        }
        self.coverage = Some(cov);
        Ok(marked)
    }

    /// [`paint`](Self::paint), with the pattern `src` as its shader when
    /// there is one. The shader takes the alpha the colour would have.
    fn paint_from<'a>(&self, src: &'a Option<PatternSource>) -> Paint<'a> {
        let mut paint: Paint<'a> = self.paint();
        if let Some((pm, t, quality)) = src {
            paint.shader = tiny_skia::Pattern::new(
                pm.as_ref().as_ref(),
                SpreadMode::Repeat,
                *quality,
                self.state.alpha,
                *t,
            );
        }
        paint
    }

    /// What a mark paints with, for the recorders: the colour, or the
    /// pattern (#1038). `None` paints nothing: the null pattern a
    /// pattern space starts with. A pattern made in another context (the
    /// page's used in a `PaintProc`, or the other way round) carries
    /// where it paints here, as gs places it (#1300, `crate::pattern`).
    pub(crate) fn ink(&self) -> Option<crate::pattern::Ink> {
        let rgb = self.paint_rgb();
        if !matches!(self.state.colorspace, ColorSpace::Pattern { .. }) {
            // A Separation `/None` colour marks nothing, as in gs (#1638).
            if self.marks_nothing() {
                return None;
            }
            return Some(crate::pattern::Ink::Rgb(rgb));
        }
        let p = self.state.pattern.as_ref()?;
        let here = self.here_to_gs();
        match &p.pattern {
            crate::pattern::PatternRef::Tile(lazy) => {
                // A pattern whose `PaintProc` has not run paints nothing:
                // every marking operator runs it first (`pending_pattern`).
                let tile = lazy.tile()?;
                let place = if tile.context == self.context() {
                    None
                } else {
                    Some(crate::pattern::foreign_placement(
                        &tile,
                        here,
                        self.pattern_default_space(),
                    )?)
                };
                Some(crate::pattern::Ink::Pattern(tile, rgb, place))
            }
            crate::pattern::PatternRef::Shading(sp) => {
                let hop = if sp.context == self.context() {
                    Transform::identity()
                } else {
                    crate::pattern::context_hop(sp.to_gs, here)?
                };
                // The PDF `/Matrix` maps to the default space of the stream
                // painting now, which a later page of another height moves
                // even in the same context: a variant whenever it differs
                // from the one written at `makepattern`.
                let pdf_matrix = self
                    .pattern_default_space()
                    .pre_concat(hop)
                    .pre_concat(sp.pdf_ctm);
                let place = (sp.context != self.context() || pdf_matrix != sp.pdf_matrix)
                    .then_some(crate::pattern::ShadingPlace { hop, pdf_matrix });
                Some(crate::pattern::Ink::Shading(sp.clone(), place))
            }
        }
    }

    /// The current context's coordinates to the default space of the PDF
    /// stream painting there (#1038): the page's (y up, `1 0 0 -1 0 H`
    /// from device), or the capturing pattern's space.
    fn pattern_default_space(&self) -> Transform {
        match self.captures.last() {
            Some(outer) => outer.geom.capture.invert().unwrap_or_default(),
            None => Transform::from_row(1.0, 0.0, 0.0, -1.0, 0.0, self.pixmap.height() as f32),
        }
    }

    /// The capture now painting (#1038), 0 for the page.
    pub(crate) fn context(&self) -> usize {
        self.captures.last().map_or(0, |c| c.id)
    }

    /// The current alpha/blend as the exporters want it.
    pub(crate) fn composite(&self) -> Composite {
        Composite {
            alpha: self.state.alpha,
            blend: self.state.blend,
        }
    }

    /// Rc clone so the mask can outlive the `&mut self.pixmap` borrow.
    pub(crate) fn clip_mask_data(&self) -> Option<std::rc::Rc<tiny_skia::Mask>> {
        // Only a mask of the canvas's size: image rasterising indexes it by
        // the canvas's stride.
        self.clip_mask()
            .filter(|m| m.width() == self.pixmap.width() && m.height() == self.pixmap.height())
    }

    fn clip_mask(&self) -> Option<std::rc::Rc<tiny_skia::Mask>> {
        self.state.clip.as_ref().map(|c| c.mask.clone())
    }

    /// The clip's coverage for a host (#1726): what its pixels come to,
    /// with the mask (shared, not copied) for a partial one; `None` with no
    /// clip. Under `nulldevice` nothing paints: an empty box. No limit is
    /// consulted: the scan allocates nothing and runs once per clip.
    pub(crate) fn clip_read(&self) -> Option<ClipRead> {
        if self.state.null_device {
            return Some(ClipRead::Rect([0; 4]));
        }
        let clip = self.state.clip.as_ref()?;
        Some(
            match *clip.shape.get_or_init(|| ClipShape::of(&clip.mask)) {
                ClipShape::Full => ClipRead::Full,
                ClipShape::Rect(b) => ClipRead::Rect(b),
                ClipShape::Partial(b) => ClipRead::Partial(b, clip.mask.clone()),
            },
        )
    }

    /// Every painting entry point calls this first: consume a pending
    /// showpage erase and note that the new page has art on it.
    pub(crate) fn prepare_paint(&mut self) {
        // A paint recording (#1738) replays fills and strokes only: any
        // other mark (a glyph, an image, `shfill`, a host raster) reaches
        // the page here outside a recorded mark, and the recording cannot
        // reproduce it.
        if self.recorder.as_ref().is_some_and(|r| !r.in_mark()) {
            self.refuse_recording(paint_record::Refusal::OtherPainting);
        }
        self.consume_pending_erase();
        self.painted_since_page = true;
        if let Some(log) = &mut self.shown_text {
            log.paints = log.paints.wrapping_add(1);
        }
    }

    /// Do a pending showpage erase now, without marking the page painted:
    /// `begingroup` (#1406) does it before swapping the canvas for a layer.
    fn consume_pending_erase(&mut self) {
        if self.pending_erase {
            self.pending_erase = false;
            // The regions belong to the page `showpage` emitted, as the
            // pixels this erase clears do (#1565).
            self.hit_regions.clear();
            self.clear_shown_text();
            let fill = self.pending_erase_fill.take();
            self.pixmap.fill(fill.unwrap_or(self.background));
            self.deep.clear();
            self.erase_recorders(fill);
            self.dirty = true;
        }
    }

    /// The coverage mask a fill or a stencil is about to make for this canvas
    /// (a byte a pixel, `w` x `h`), asked of the memory cap before it is made
    /// (#1505). Nothing to ask when the mask a fill made before is still the
    /// canvas's size (a tile's cell has its own, made when the capture began),
    /// and a mask of another size is dropped first, as the fill drops it.
    /// Callers ask before they change anything, so a refusal leaves the page,
    /// the recorders and the path as they were.
    pub(crate) fn coverage_room(
        &mut self,
        probe: &crate::limits::LimitProbe,
    ) -> Result<(), PsError> {
        let (w, h) = (self.pixmap.width(), self.pixmap.height());
        match &self.coverage {
            Some(m) if m.width() == w && m.height() == h => return Ok(()),
            Some(_) => self.coverage = None,
            None => {}
        }
        probe.check_alloc((w as usize).saturating_mul(h as usize))
    }

    /// Paint `path` (device space) with the current paint and clip,
    /// coverage computed analytically by [`crate::coverage`] rather than
    /// by tiny-skia's 4x4 supersampler, so a shape thinner than a pixel
    /// keeps a coverage proportional to its area (issue #692). The
    /// coverage mask is composited through `fill_rect` with AA off, one
    /// rectangle per run of [`crate::coverage::runs`]: the mask already
    /// holds the edge coverage, and colour, alpha and blend still go
    /// through tiny-skia's pipeline as before.
    ///
    /// Under the limits (#1188), with the rasteriser's work
    /// (`coverage::rasterize_limited`) and a fractional TilingType 2
    /// pattern's layout work returned. A limit stops it before anything is
    /// painted.
    fn fill_coverage_limited(
        &mut self,
        path: &tiny_skia::Path,
        rule: FillRule,
        probe: &crate::limits::LimitProbe,
    ) -> Result<u64, PsError> {
        self.fill_coverage_after(path, rule, probe, 0)
    }

    /// [`fill_coverage_limited`](Self::fill_coverage_limited) for a mark whose
    /// other work, `prior` units (a stroke's outline), is added to the
    /// rasteriser's and held against the step limit before anything is
    /// painted (#1522). The work returned is the fill's alone.
    fn fill_coverage_after(
        &mut self,
        path: &tiny_skia::Path,
        rule: FillRule,
        probe: &crate::limits::LimitProbe,
        prior: u64,
    ) -> Result<u64, PsError> {
        let (w, h) = (self.pixmap.width(), self.pixmap.height());
        // The mask is a byte a pixel and made at the first fill on a canvas
        // (a cell's is made with it): asked of the cap before it is, and
        // before anything else is done, so a refusal leaves the page, the
        // recorders and the path as they were (#1505).
        self.coverage_room(probe)?;
        let mut cov = match self.coverage.take() {
            Some(m) if m.width() == w && m.height() == h => m,
            _ => match tiny_skia::Mask::new(w, h) {
                Some(m) => m,
                None => {
                    self.prepare_paint();
                    return Ok(0);
                }
            },
        };
        let clip = self
            .clip_mask()
            .filter(|c| c.width() == w && c.height() == h);
        let rasterized =
            crate::coverage::rasterize_limited(path, rule.into(), &mut cov, clip.as_deref(), probe);
        let (runs, work) = match rasterized {
            Ok(r) => r,
            Err(e) => {
                self.coverage = Some(cov);
                return Err(e);
            }
        };
        let max_memory = self.mem_budget.tightest_max();
        let mut work = work;
        if let Err(e) = self.lay_pattern(probe, &mut work) {
            self.coverage = Some(cov);
            return Err(e);
        }
        // The shadow composites a flat colour, so a pattern fill (#1038)
        // and a pattern's capture canvas paint through tiny-skia instead.
        // A shading pattern's layer (#1298) covers the runs.
        let region = runs
            .iter()
            .fold([i64::MAX, i64::MAX, i64::MIN, i64::MIN], |b, run| {
                let r = run.rect;
                [
                    b[0].min(i64::from(r.x0)),
                    b[1].min(i64::from(r.y0)),
                    b[2].max(i64::from(r.x1)),
                    b[3].max(i64::from(r.y1)),
                ]
            });
        let (pattern, layer_work) = match self.pattern_source(region, None, probe) {
            Ok(p) => p,
            Err(e) => {
                self.coverage = Some(cov);
                return Err(e);
            }
        };
        let work = work.saturating_add(layer_work);
        // The mark's work all together, before anything is painted: the
        // layer's or the recoloured period's work comes on top of the
        // rasteriser's, which was held to the step limit alone (#1505), and
        // a stroke's outline work (`prior`) on top of both (#1522).
        if (layer_work > 0 || prior > 0)
            && let Err(e) = probe.check(work.saturating_add(prior) / 1024)
        {
            self.coverage = Some(cov);
            return Err(e);
        }
        let deep = !runs.is_empty()
            && pattern.is_none()
            && self.captures.is_empty()
            && crate::deep::Deep::allowed(w, h, max_memory);
        let opaque = self.state.alpha >= 1.0 && self.state.blend == BlendMode::Normal;
        // A `--bands` run keeps only its own rows, so only they get a
        // shadow: the rest paint on the 8-bit page as before, and the
        // bands' shadows add up to one page, not one page each.
        let (b0, b1) = self.band_rows().unwrap_or((0, h));
        if deep {
            // The shadow rows this fill will allocate, checked against the
            // memory cap before anything is painted (Codex round 1, #731):
            // `allowed` only compares a whole shadow with the cap, not with
            // the headroom left.
            let need = self.deep.new_bytes(
                w,
                h,
                self.pending_erase,
                runs.iter()
                    .filter(|run| !(run.solid && opaque))
                    .map(|run| (run.rect.y0.max(b0), run.rect.y1.min(b1))),
            );
            if let Err(e) = probe.check_alloc(need) {
                self.coverage = Some(cov);
                return Err(e);
            }
        }
        // Only now, so a fill a limit refuses leaves the page as it was: a
        // showpage's pending erase not done, nothing marked painted (Codex,
        // PR #1217: a refused fill after showpage made a blank last page).
        self.prepare_paint();
        if !runs.is_empty() {
            let mut paint = self.paint_from(&pattern);
            paint.anti_alias = false;
            let (r, g, b) = self.paint_rgb();
            let rgb8 = [to_u8(r), to_u8(g), to_u8(b)];
            let src = crate::deep::Source::new(
                rgb8,
                self.state.alpha,
                match self.state.blend {
                    BlendMode::Normal => crate::deep::Blend::Normal,
                    BlendMode::Multiply => crate::deep::Blend::Multiply,
                },
            );
            let stride = w as usize;
            let skia_rows = |pixmap: &mut Pixmap, run: &crate::coverage::Run, y0: u32, y1: u32| {
                let r = run.rect;
                if let Some(rect) =
                    tiny_skia::Rect::from_ltrb(r.x0 as f32, y0 as f32, r.x1 as f32, y1 as f32)
                {
                    let mask = if run.solid { None } else { Some(&cov) };
                    pixmap.fill_rect(rect, &paint, Transform::identity(), mask);
                }
            };
            for run in &runs {
                let r = run.rect;
                let (x0, x1) = (r.x0 as usize, r.x1 as usize);
                // Fully covered opaque runs go through tiny-skia without the
                // mask (its memset fast path), so a page-sized fill costs
                // what it did; the shadow only notes the new colour.
                if !deep || (run.solid && opaque) {
                    skia_rows(&mut self.pixmap, run, r.y0, r.y1);
                    if deep {
                        let color = tiny_skia::PremultipliedColorU8::from_rgba(
                            rgb8[0], rgb8[1], rgb8[2], 255,
                        )
                        .unwrap_or(tiny_skia::PremultipliedColorU8::TRANSPARENT);
                        for y in r.y0.max(b0) as usize..r.y1.min(b1) as usize {
                            self.deep.note_opaque(&self.pixmap, y, x0, x1, color);
                        }
                    }
                    continue;
                }
                let (d0, d1) = (r.y0.max(b0), r.y1.min(b1).max(r.y0.max(b0)));
                if r.y0 < d0 {
                    skia_rows(&mut self.pixmap, run, r.y0, d0.min(r.y1));
                }
                if d1 < r.y1 {
                    skia_rows(&mut self.pixmap, run, d1.max(r.y0), r.y1);
                }
                for y in d0 as usize..d1 as usize {
                    let mask = if run.solid {
                        None
                    } else {
                        Some(&cov.data()[y * stride + x0..y * stride + x1])
                    };
                    self.deep.composite(&mut self.pixmap, y, x0, x1, mask, &src);
                }
            }
        }
        self.coverage = Some(cov);
        Ok(work)
    }

    pub fn fill(&mut self, rule: FillRule) {
        // No limit to exceed, so it cannot fail.
        let _ = self.fill_limited(rule, &crate::limits::LimitProbe::NONE);
    }

    /// [`fill`](Self::fill) under the limits (#1188), and the rasteriser's
    /// work, for the operator to charge (a step per 1024). A limit stops it
    /// before anything is painted or recorded; the path is left as it was.
    pub(crate) fn fill_limited(
        &mut self,
        rule: FillRule,
        probe: &crate::limits::LimitProbe,
    ) -> Result<u64, PsError> {
        if self.recorder.is_some() {
            return self.record_mark(paint_record::Mark::Fill(rule), probe);
        }
        self.fill_limited_now(rule, probe)
    }

    /// [`fill_limited`](Self::fill_limited) itself, which a recorded fill
    /// (#1738) and its replay both run.
    fn fill_limited_now(
        &mut self,
        rule: FillRule,
        probe: &crate::limits::LimitProbe,
    ) -> Result<u64, PsError> {
        let mut work = 0;
        if !self.painting_off()
            && let Some(ink) = self.ink()
            && let Some(path) = self.state.path.to_skia()
        {
            work = self.fill_coverage_limited(&path, rule, probe)?;
            let comp = self.composite();
            if self.svg.is_some() {
                let d = self.state.path.to_svg_data();
                let chain = self.state.clip.as_ref().map(|c| c.node.clone());
                if let Some(svg) = &mut self.svg {
                    svg.fill(&d, rule, &ink, comp, &chain);
                }
            }
            {
                let chain = self.state.clip.as_ref().map(|c| c.node.clone());
                let Gfx { pdf, state, .. } = self;
                if let Some(pdf) = pdf {
                    pdf.fill(&state.path, rule, &ink, comp, &chain);
                }
            }
            self.dirty = true;
        }
        // Painting consumes the path (implicit newpath), filled or not.
        self.newpath();
        Ok(work)
    }

    /// `shfill` (issue #20): paint a shading's gradient within the
    /// current clip (the whole page, if unclipped) — same masked-full-
    /// page-rect mechanism `fill`/`clip` already use, so an arbitrary
    /// path clipped beforehand (`gsave <path> clip shfill grestore`,
    /// the usual idiom) bounds it exactly like any other paint
    /// operator.
    ///
    /// The shading's Coords/radii are passed through in *user space*,
    /// with the current CTM handed to the gradient shader as its own
    /// transform (mirroring how `tiny_skia`'s `LinearGradient`/
    /// `RadialGradient` already expect a local-space-to-device
    /// transform) rather than pre-mapping the two endpoints through
    /// `user_to_device` — that gets rotation and anisotropic scale
    /// exactly right, unlike the √|det CTM| approximation `stroke`
    /// needs for width (module doc). Verified empirically (render.rs's
    /// `shfill_axial_gradient_respects_rotation_and_scale`).
    ///
    /// `/Extend` (#1040): each end that does not extend (both, when the
    /// key is missing) leaves the region past it unpainted, as gs does: a
    /// transparent stop closes that end of the ramp (`extend_ramp`). A
    /// radial whose circles are not nested, with its end not extended,
    /// paints from a two-root layer (`two_root_layer`), and a degenerate
    /// radial paints gs's disk (`degenerate_radial_inside`).
    ///
    /// Under the limits (#1219) the page is painted in strips of rows, the
    /// limits looked at between them, and the work (a step per 1024 units,
    /// charged by the operator) is held against the step limit before
    /// anything is painted. It returns that work.
    pub(crate) fn shfill_limited(
        &mut self,
        shading: crate::shading::Shading,
        probe: &crate::limits::LimitProbe,
    ) -> Result<u64, PsError> {
        if self.painting_off() || self.capturing_uncolored() {
            return Ok(0);
        }
        // Through the transfer function (#1267): each stop mapped, for the
        // raster and both recorders.
        let shading = match self.state.transfer.clone() {
            None => shading,
            Some(t) => crate::shading::Shading {
                stops: t.apply_stops(&shading.stops),
                ..shading
            },
        };
        // An end that does not extend, but whose far side the painted
        // region never reaches, is painted as if it did: the same pixels,
        // and an opaque shader, which tiny-skia paints several times faster
        // than one with a transparent stop (#1040).
        let reached = self.shfill_ends_reached(&shading);
        let extend = [
            shading.extend[0] || !reached[0],
            shading.extend[1] || !reached[1],
        ];
        let ctm = self.state.ctm;
        let Some((shader, smaller_root, nstops)) = gradient_parts(&shading, ctm, extend) else {
            return Ok(0);
        };
        // Every pixel the page has costs the gradient a walk of its stops
        // (three walks with a two-root layer: two gradients and its paint).
        let (pw, ph) = (self.pixmap.width() as usize, self.pixmap.height() as usize);
        let passes = if smaller_root.is_some() { 3 } else { 1 };
        let mut work = shfill_work(pw, ph, nstops).saturating_mul(passes);
        if smaller_root.is_some() {
            // The SVG then holds a second gradient of every stop (#1370). The
            // SVG decides on `shading.extend`, the raster on the extend it
            // paints with; they agree because `shfill_ends_reached` takes a
            // cone to reach both ends, so a cone is never relaxed.
            work = work.saturating_add(svg_second_gradient_work(shading.stops.len()));
            probe.check_alloc(shading.stops.len().saturating_mul(SVG_STOP_BYTES))?;
        }
        probe.check(work / 1024)?;
        let layer = match smaller_root {
            Some(smaller) => Some(two_root_layer(
                smaller,
                shader.clone(),
                pw,
                ph,
                nstops,
                probe,
            )?),
            None => None,
        };
        let shader = match &layer {
            Some(layer) => tiny_skia::Pattern::new(
                layer.as_ref(),
                SpreadMode::Pad,
                tiny_skia::FilterQuality::Nearest,
                1.0,
                Transform::identity(),
            ),
            None => shader,
        };
        // /BBox further restricts the painted region to a rectangle in
        // the same user space as Coords (confirmed against gs: pixels
        // outside it stay untouched even though the shading's own
        // Coords/Extend would otherwise reach them) — corners go
        // through the CTM like any other user-space geometry, so a
        // BBox under a rotated CTM comes out as the correct
        // parallelogram, not an axis-aligned device-space box.
        let path = match shading.bbox {
            Some((llx, lly, urx, ury)) => {
                let mut p = PsPath::default();
                p.move_to(self.user_to_device(llx, lly));
                p.line_to(self.user_to_device(urx, lly));
                p.line_to(self.user_to_device(urx, ury));
                p.line_to(self.user_to_device(llx, ury));
                p.close();
                p
            }
            None => self.page_rect_path(),
        };
        let comp = self.composite();
        // The raster paints a copy of the box cut to a guard rectangle around
        // the page: tiny-skia's anti-aliased fill panics on a path whose
        // corners lie around 1e9 device pixels away, which a crafted `/BBox`
        // reaches (gs paints it). The guard is the page grown by its own size
        // on every side, so a box of ordinary size is never cut, and a cut one
        // still covers the same pixels. SVG and PDF keep the box as given.
        let cut = shading
            .bbox
            .and_then(|_| Self::bbox_in_guard(&path, pw, ph));
        if self.paint_shfill(
            shader,
            cut.as_ref().unwrap_or(&path),
            shading.bbox.is_none(),
            nstops,
            probe,
        )? {
            if self.svg.is_some() || self.pdf.is_some() {
                // The same shading for both vector recorders (#1028,
                // #1041): rescaled as the raster is, and its degenerate
                // radial recorded as the raster paints it.
                let vector = vector_shading(&shading, ctm);
                let chain = self.state.clip.as_ref().map(|c| c.node.clone());
                if let Some(svg) = &mut self.svg {
                    // The same device-space path the raster painted with
                    // (whole page, or the BBox parallelogram) — passing its
                    // SVG path data through means the exported region
                    // matches exactly, /BBox included, rather than always
                    // the whole page bounded only by the clip.
                    let region_d = path.to_svg_data();
                    match &vector {
                        VectorShading::Nothing => {}
                        VectorShading::Shading {
                            kind,
                            ctm,
                            stops,
                            extend,
                            ..
                        } => svg.shfill(kind, *ctm, stops, *extend, &region_d, comp, &chain),
                    }
                }
                if let Some(pdf) = &mut self.pdf {
                    match &vector {
                        VectorShading::Nothing => {}
                        VectorShading::Shading {
                            kind,
                            ctm,
                            stops,
                            extend,
                            ..
                        } => {
                            let region = shading.bbox.map(|_| &path);
                            pdf.shfill(kind, *ctm, stops, *extend, region, comp, &chain);
                        }
                    }
                }
            }
            self.dirty = true;
        }
        Ok(work)
    }

    /// The `/BBox` parallelogram `path` (four device corners) cut to the page
    /// grown by its own size on every side, or `path` itself when all its
    /// corners are inside that (#1324), which is `None`. Empty when the box
    /// lies wholly beyond it, which `paint_shfill` takes for nothing to paint.
    fn bbox_in_guard(path: &PsPath, pw: usize, ph: usize) -> Option<PsPath> {
        let poly: Vec<(f64, f64)> = path
            .segs
            .iter()
            .filter_map(|seg| match *seg {
                Seg::Move(p) | Seg::Line(p) => Some((f64::from(p.x), f64::from(p.y))),
                _ => None,
            })
            .collect();
        let (w, h) = (pw as f64, ph as f64);
        let guard = (-w, -h, 2.0 * w, 2.0 * h);
        let inside =
            |p: &(f64, f64)| p.0 >= guard.0 && p.0 <= guard.2 && p.1 >= guard.1 && p.1 <= guard.3;
        if poly.iter().all(inside) {
            return None;
        }
        let mut cut = PsPath::default();
        let clipped = clip_polygon(&poly, guard);
        for (i, &(x, y)) in clipped.iter().enumerate() {
            let p = DevPoint {
                x: x as f32,
                y: y as f32,
            };
            if i == 0 {
                cut.move_to(p);
            } else {
                cut.line_to(p);
            }
        }
        if clipped.len() >= 3 {
            cut.close();
        } else {
            cut = PsPath::default();
        }
        Some(cut)
    }

    /// Paints `shader` over the device-space `path` (the whole page when
    /// `whole_page`, else a `/BBox` parallelogram or another region) through
    /// the clip, with the current alpha and blend, for `shfill` (#20, #1039).
    /// `nstops` sizes the strips the limits are looked at between. Returns
    /// whether it painted; the page is begun either way.
    fn paint_shfill(
        &mut self,
        shader: tiny_skia::Shader<'_>,
        path: &PsPath,
        whole_page: bool,
        nstops: usize,
        probe: &crate::limits::LimitProbe,
    ) -> Result<bool, PsError> {
        let (pw, ph) = (self.pixmap.width() as usize, self.pixmap.height() as usize);
        if let Some(skia_path) = path.to_skia() {
            // A gradient carries its own shader rather than a flat
            // color, so `paint()`'s alpha byte can't reach it —
            // `apply_opacity` is the shader-side equivalent. Without
            // this, `setalpha` would silently do nothing to `shfill`
            // alone, exactly the per-target divergence issue #47
            // exists to close (docs/dev/design/WATERCOLOR.md's "public contract").
            let mut shader = shader;
            let alpha = self.state.alpha;
            if alpha < 1.0 {
                shader.apply_opacity(alpha);
            }
            let paint = Paint {
                shader,
                anti_alias: true,
                blend_mode: self.state.blend.to_skia(),
                // As in `paint()` (#731); gradients mostly run f32 anyway.
                force_hq_pipeline: true,
                ..Default::default()
            };
            let mask = self.clip_mask();
            // Under the limits the page is painted on a copy and kept only
            // once every strip has painted, so a limit leaves the page, the
            // pending erase and the SVG and PDF as they were, as a refused
            // `fill` does: output is still written after a limit error (the
            // CLI writes the canvas, and the exports, of a stopped run), so a
            // half-painted raster beside records of nothing would show.
            let mut scratch = if probe.is_none() {
                self.prepare_paint();
                None
            } else {
                probe.check_alloc((pw * ph).saturating_mul(4))?;
                let mut copy = self.pixmap.clone();
                if self.pending_erase {
                    copy.fill(self.pending_erase_fill.unwrap_or(self.background));
                }
                Some(copy)
            };
            let target = scratch.as_mut().unwrap_or(&mut self.pixmap);
            if whole_page {
                // The whole page, an integer rectangle with no edge to
                // anti-alias, so strips of its rows paint the same pixels
                // as the one fill (which, with nothing to look at, it is). A
                // `/BBox` is a parallelogram, whose edges a strip would cut:
                // it is the other branch, below.
                let rows = if probe.is_none() {
                    ph
                } else {
                    shfill_strip_rows(pw, nstops)
                };
                let mut y = 0;
                while y < ph {
                    let y1 = (y + rows).min(ph);
                    probe.check(0)?;
                    if let Some(strip) =
                        tiny_skia::Rect::from_ltrb(0.0, y as f32, pw as f32, y1 as f32)
                    {
                        target.fill_rect(strip, &paint, Transform::identity(), mask.as_deref());
                    }
                    y = y1;
                }
            } else {
                probe.check(0)?;
                // The box's pixels, to the page: what a strip must cover.
                let b = skia_path.bounds();
                let (bx0, by0) = (b.left().floor().max(0.0), b.top().floor().max(0.0));
                let (bx1, by1) = (
                    b.right().ceil().min(pw as f32),
                    b.bottom().ceil().min(ph as f32),
                );
                let (bw, bh) = ((bx1 - bx0).max(0.0) as usize, (by1 - by0).max(0.0) as usize);
                let box_work = shfill_work(bw, bh, nstops);
                if probe.is_none() || box_work < POLLED_BBOX_SHFILL_WORK {
                    target.fill_path(
                        &skia_path,
                        &paint,
                        FillRule::Winding,
                        Transform::identity(),
                        mask.as_deref(),
                    );
                } else if bw > 0 && bh > 0 {
                    // A box that costs more than the one fill may take is
                    // painted in strips of rows (#1235). Its edges are
                    // anti-aliased, so a strip cannot cut the path: the
                    // path's coverage is made once, as a mask (what
                    // `fill_path` computes, which a test pins), and each
                    // strip is a rectangle of the box's columns filled
                    // through it, the shader running only where the box
                    // is. Under a clip the two coverages are multiplied
                    // into one mask first, which rounds once where the
                    // pipeline rounds twice: an edge pixel can differ by
                    // one level (docs/dev/HANDOFF.md). Without a clip the
                    // pixels are the one fill's.
                    probe.check_alloc(pw * ph)?;
                    let mut cover =
                        tiny_skia::Mask::new(pw as u32, ph as u32).ok_or(PsError::Limitcheck)?;
                    cover.fill_path(&skia_path, FillRule::Winding, true, Transform::identity());
                    if let Some(clip) = mask.as_deref() {
                        for (c, k) in cover.data_mut().iter_mut().zip(clip.data()) {
                            *c = ((u16::from(*c) * u16::from(*k)) / 255) as u8;
                        }
                    }
                    let rows = shfill_strip_rows(bw, nstops);
                    let mut y = by0 as usize;
                    while y < by1 as usize {
                        let y1 = (y + rows).min(by1 as usize);
                        probe.check(0)?;
                        if let Some(strip) =
                            tiny_skia::Rect::from_ltrb(bx0, y as f32, bx1, y1 as f32)
                        {
                            target.fill_rect(strip, &paint, Transform::identity(), Some(&cover));
                        }
                        y = y1;
                    }
                }
            }
            if let Some(copy) = scratch {
                self.prepare_paint();
                self.pixmap = copy;
            }
            return Ok(true);
        }
        // Nothing to paint (a degenerate region), but the page is begun.
        self.prepare_paint();
        Ok(false)
    }

    /// `shfill` of a Type 1 (function-based) shading (#1039). The function
    /// is evaluated at each device pixel's centre, through the inverse of
    /// `/Matrix` then the CTM, into a layer covering the `/Domain`
    /// parallelogram (cut by the `/BBox` and the page), whose coverage is
    /// multiplied in, so its edges are anti-aliased as a fill's are. The
    /// layer is painted through the clip by `paint_shfill`, as a gradient
    /// is. SVG embeds the same layer as an image (it has no function
    /// shading); PDF gets a real `/ShadingType 1` with a sampled function.
    ///
    /// Under the limits the layer is built first, the limits looked at
    /// between rows and its work held against the step limit before, so a
    /// stopped `shfill` leaves the page as it was. It returns that work.
    pub(crate) fn shfill_function_limited(
        &mut self,
        shading: crate::shading::FunctionShading,
        probe: &crate::limits::LimitProbe,
    ) -> Result<u64, PsError> {
        if self.painting_off() || self.capturing_uncolored() {
            return Ok(0);
        }
        let ctm = self.state.ctm;
        // Shading space to device space: /Matrix, then the CTM.
        let t = function_to_device(shading.matrix, ctm);
        let [x0, x1, y0, y1] = shading.domain;
        let (pw, ph) = (self.pixmap.width() as usize, self.pixmap.height() as usize);
        let domain = function_domain_quad(&t, shading.domain);
        let bbox = shading.bbox.map(|(llx, lly, urx, ury)| {
            let d = |x, y| {
                let p = self.user_to_device(x, y);
                (f64::from(p.x), f64::from(p.y))
            };
            [d(llx, lly), d(urx, lly), d(urx, ury), d(llx, ury)]
        });
        // The pixels the layer covers: the Domain's box, cut by the
        // BBox's and the page.
        let mut b = corners_box(domain);
        if let Some(q) = bbox {
            let qb = corners_box(q);
            b = [
                b[0].max(qb[0]),
                b[1].max(qb[1]),
                b[2].min(qb[2]),
                b[3].min(qb[3]),
            ];
        }
        let bx0 = b[0].floor().max(0.0);
        let by0 = b[1].floor().max(0.0);
        let bx1 = b[2].ceil().min(pw as f64);
        let by1 = b[3].ceil().min(ph as f64);
        let inv = function_inverse(&t);
        if inv.is_none() || x0 == x1 || y0 == y1 || !(bx1 > bx0 && by1 > by0) {
            // Nothing to paint (an empty Domain, or off the page), but the
            // page is begun, as for a gradient.
            self.prepare_paint();
            return Ok(0);
        }
        let (bw, bh) = ((bx1 - bx0) as usize, (by1 - by0) as usize);
        // Evaluating the function costs about a 64-stop gradient's walk a
        // pixel; painting the layer, a two-stop one.
        let work = shfill_work(bw, bh, 64).saturating_add(shfill_work(bw, bh, 2));
        probe.check(work / 1024)?;
        probe.check_alloc(bw.saturating_mul(bh).saturating_mul(6))?;
        let inv = inv.unwrap_or_default();
        let to_shading = |dx: f64, dy: f64| {
            let (u, v) = (dx - t[4], dy - t[5]);
            (inv[0] * u + inv[2] * v, inv[1] * u + inv[3] * v)
        };
        // The PDF copy's samples of a calculator function, under the limits
        // before anything is painted (#1273).
        if self.pdf.is_some() {
            shading.prepare_pdf(probe)?;
        }
        let local = |q: &[(f64, f64)]| q.iter().map(|&(x, y)| (x - bx0, y - by0)).collect();
        let mut layer = function_layer(
            &shading,
            (bx0, by0, bw, bh),
            to_shading,
            local(&domain),
            bbox.as_ref().map(|q| local(q)),
            probe,
        )?;
        let transfer_work = self.transfer_layer(&mut layer, work, probe)?;
        let work = work.saturating_add(transfer_work);
        let shader = tiny_skia::Pattern::new(
            layer.as_ref(),
            SpreadMode::Pad,
            tiny_skia::FilterQuality::Nearest,
            1.0,
            Transform::from_translate(bx0 as f32, by0 as f32),
        );
        let region = Self::rect_path(bx0 as f32, by0 as f32, bx1 as f32, by1 as f32);
        let comp = self.composite();
        if self.paint_shfill(shader, &region, false, 2, probe)? {
            let chain = self.state.clip.as_ref().map(|c| c.node.clone());
            // An image embedded in an SVG, not a file pscat writes: no
            // resolution to record (as in `image.rs`).
            #[allow(clippy::disallowed_methods)]
            let encoded = self.svg.is_some().then(|| layer.encode_png());
            if let Some(svg) = &mut self.svg
                && let Some(Ok(png)) = encoded
            {
                let at = [1.0, 0.0, 0.0, 1.0, bx0 as f32, by0 as f32];
                svg.image(&png, bw, bh, at, true, comp, &chain);
            }
            let transfer = self.state.transfer.clone();
            if let Some(pdf) = &mut self.pdf {
                let ctm = [ctm.sx, ctm.ky, ctm.kx, ctm.sy, ctm.tx, ctm.ty];
                let bbox_path = bbox.map(|q| {
                    let mut p = PsPath::default();
                    let pt = |(x, y): (f64, f64)| DevPoint {
                        x: x as f32,
                        y: y as f32,
                    };
                    p.move_to(pt(q[0]));
                    for &corner in &q[1..] {
                        p.line_to(pt(corner));
                    }
                    p.close();
                    p
                });
                pdf.shfill_function(
                    &shading,
                    ctm,
                    bbox_path.as_ref(),
                    comp,
                    &chain,
                    transfer.as_deref(),
                );
            }
            self.dirty = true;
        }
        Ok(work)
    }

    /// A shading's raster layer through the transfer function, if one is
    /// set (#1267). Returns the work done: a unit per pixel, which the caller
    /// adds to what it returns (a step per 1024, as `shfill_work` counts
    /// painting the layer), held against the limits first.
    fn transfer_layer(
        &self,
        layer: &mut Pixmap,
        spent: u64,
        probe: &crate::limits::LimitProbe,
    ) -> Result<u64, PsError> {
        match &self.state.transfer {
            Some(t) => map_layer(t, layer, spent, probe),
            None => Ok(0),
        }
    }

    /// `shfill` of a mesh shading, types 4 to 7 (#1325). The mesh is
    /// decoded, painted into a layer over its device box (cut by the
    /// `/BBox`'s and the page) by `mesh::mesh_layer`, and the layer painted
    /// through the clip by `paint_shfill`, as a Type 1 shading's is. SVG
    /// embeds the layer as an image; PDF gets a real mesh shading.
    ///
    /// Under the limits the layer is built first, its work held against the
    /// step limit before, so a stopped `shfill` leaves the page as it was.
    /// It returns that work.
    pub(crate) fn shfill_mesh_limited(
        &mut self,
        shading: &crate::mesh::MeshShading,
        probe: &crate::limits::LimitProbe,
    ) -> Result<u64, PsError> {
        // Copying the DataSource, decoding and painting the layer are
        // counted by `mesh` as they are done, and charged on every path,
        // an error included; what this returns is painting the layer.
        if self.painting_off() || self.capturing_uncolored() {
            return Ok(0);
        }
        let mesh = shading.decode(probe)?;
        let ctm = self.state.ctm;
        let t = [ctm.sx, ctm.ky, ctm.kx, ctm.sy, ctm.tx, ctm.ty].map(f64::from);
        let (pw, ph) = (self.pixmap.width() as f64, self.pixmap.height() as f64);
        let bbox = shading.bbox.map(|(llx, lly, urx, ury)| {
            let d = |x, y| {
                let p = self.user_to_device(x, y);
                (f64::from(p.x), f64::from(p.y))
            };
            [d(llx, lly), d(urx, lly), d(urx, ury), d(llx, ury)]
        });
        let mut b = mesh.device_box(&t).unwrap_or([0.0; 4]);
        if let Some(q) = bbox {
            let qb = corners_box(q);
            b = [
                b[0].max(qb[0]),
                b[1].max(qb[1]),
                b[2].min(qb[2]),
                b[3].min(qb[3]),
            ];
        }
        let (bx0, by0) = (b[0].floor().max(0.0), b[1].floor().max(0.0));
        let (bx1, by1) = (b[2].ceil().min(pw), b[3].ceil().min(ph));
        if !(bx1 > bx0 && by1 > by0) {
            // Nothing to paint, but the page is begun, as for a gradient,
            // and the decoding is charged.
            self.prepare_paint();
            return Ok(0);
        }
        let (bw, bh) = ((bx1 - bx0) as usize, (by1 - by0) as usize);
        // Painting the layer onto the page, as a two-stop gradient; the
        // rasterizing is counted, and held against the limit, as it goes.
        let before = shfill_work(bw, bh, 2);
        crate::mesh::check(probe, before)?;
        // The layer, its coverage samples and the owned flags.
        probe.check_alloc(bw.saturating_mul(bh).saturating_mul(8))?;
        let local: Option<Vec<(f64, f64)>> =
            bbox.map(|q| q.iter().map(|&(x, y)| (x - bx0, y - by0)).collect());
        let layer = crate::mesh::mesh_layer(
            shading,
            &mesh,
            &t,
            (bx0, by0, bw, bh),
            local.as_deref(),
            before,
            self.state.transfer.as_deref(),
            probe,
        )?;
        // The layer is already mapped, where gs maps it (`mesh_layer`).
        let work = before;
        let shader = tiny_skia::Pattern::new(
            layer.as_ref(),
            SpreadMode::Pad,
            tiny_skia::FilterQuality::Nearest,
            1.0,
            Transform::from_translate(bx0 as f32, by0 as f32),
        );
        let region = Self::rect_path(bx0 as f32, by0 as f32, bx1 as f32, by1 as f32);
        let comp = self.composite();
        if self.paint_shfill(shader, &region, false, 2, probe)? {
            let chain = self.state.clip.as_ref().map(|c| c.node.clone());
            // An image embedded in an SVG, not a file pscat writes: no
            // resolution to record (as in `image.rs`).
            #[allow(clippy::disallowed_methods)]
            let encoded = self.svg.is_some().then(|| layer.encode_png());
            if let Some(svg) = &mut self.svg
                && let Some(Ok(png)) = encoded
            {
                let at = [1.0, 0.0, 0.0, 1.0, bx0 as f32, by0 as f32];
                svg.image(&png, bw, bh, at, true, comp, &chain);
            }
            let transfer = self.state.transfer.clone();
            if let Some(pdf) = &mut self.pdf {
                let ctm = [ctm.sx, ctm.ky, ctm.kx, ctm.sy, ctm.tx, ctm.ty];
                let bbox_path = bbox.map(|q| {
                    let mut p = PsPath::default();
                    let pt = |(x, y): (f64, f64)| DevPoint {
                        x: x as f32,
                        y: y as f32,
                    };
                    p.move_to(pt(q[0]));
                    for &corner in &q[1..] {
                        p.line_to(pt(corner));
                    }
                    p.close();
                    p
                });
                pdf.shfill_mesh(
                    shading,
                    &mesh,
                    ctm,
                    bbox_path.as_ref(),
                    comp,
                    &chain,
                    transfer.as_deref(),
                );
            }
            self.dirty = true;
        }
        Ok(work)
    }

    /// Whether the region a `shfill` can paint reaches past each end of
    /// `shading` (#1040), conservatively: a `true` may be wrong, a `false`
    /// never is. The region is bounded, in device space, by the page, the
    /// `/BBox` and every clip path's box; its corners, back in the
    /// shading's own space, are tested against the ends. An axial's t is
    /// affine, so its range over the region is at the corners. For nested
    /// circles, past the start is inside the first circle when they grow
    /// (outside it when they shrink) and past the end outside the second
    /// (inside it). Circles that are not nested are taken to reach both.
    fn shfill_ends_reached(&self, shading: &crate::shading::Shading) -> [bool; 2] {
        const BOTH: [bool; 2] = [true, true];
        // The shader is sampled at pixel centres: the page's outermost are
        // half a pixel in. An anti-aliased edge pixel of a clip or the
        // `/BBox` can have its centre outside the path, so their boxes are
        // taken a pixel wider.
        let (w, h) = (self.pixmap.width() as f32, self.pixmap.height() as f32);
        let mut b = [0.5, 0.5, w - 0.5, h - 0.5];
        let mut meet = |o: [f32; 4]| {
            b = [
                b[0].max(o[0] - 1.0),
                b[1].max(o[1] - 1.0),
                b[2].min(o[2] + 1.0),
                b[3].min(o[3] + 1.0),
            ];
        };
        if let Some((llx, lly, urx, ury)) = shading.bbox {
            let c = [(llx, lly), (urx, lly), (urx, ury), (llx, ury)].map(|(x, y)| {
                let p = self.user_to_device(x, y);
                (f64::from(p.x), f64::from(p.y))
            });
            meet(corners_box(c).map(|v| v as f32));
        }
        let mut node = self.state.clip.as_ref().map(|c| c.node.clone());
        while let Some(n) = node {
            if let Some(nb) = n.path.device_bbox() {
                meet(nb);
            }
            node = n.parent.clone();
        }
        if !(b[0] <= b[2] && b[1] <= b[3]) {
            return [false, false];
        }
        let Some(inv) = self.state.ctm.invert() else {
            return BOTH;
        };
        let corners = [(b[0], b[1]), (b[2], b[1]), (b[2], b[3]), (b[0], b[3])].map(|(x, y)| {
            let mut p = [Point::from_xy(x, y)];
            inv.map_points(&mut p);
            (f64::from(p[0].x), f64::from(p[0].y))
        });
        if corners
            .iter()
            .any(|&(x, y)| !x.is_finite() || !y.is_finite())
        {
            return BOTH;
        }
        match shading.kind {
            crate::shading::ShadingKind::Axial { x0, y0, x1, y1 } => {
                let (dx, dy) = (x1 - x0, y1 - y0);
                let len2 = dx * dx + dy * dy;
                if len2 == 0.0 || !len2.is_finite() {
                    return BOTH;
                }
                let t = corners.map(|(x, y)| ((x - x0) * dx + (y - y0) * dy) / len2);
                [
                    t.iter().any(|&t| t.is_nan() || t < 0.0),
                    t.iter().any(|&t| t.is_nan() || t > 1.0),
                ]
            }
            crate::shading::ShadingKind::Radial {
                x0,
                y0,
                r0,
                x1,
                y1,
                r1,
            } => {
                let dr = r1 - r0;
                // Not nested (or not a number): both, as promised above.
                let nested = fmath::hypot(x1 - x0, y1 - y0) <= dr.abs();
                if !nested || dr == 0.0 {
                    return BOTH;
                }
                // Some corner outside the circle: the region leaves it.
                let leaves = |cx: f64, cy: f64, r: f64| {
                    corners.iter().any(|&(x, y)| {
                        let d = fmath::hypot(x - cx, y - cy);
                        d.is_nan() || d > r
                    })
                };
                // The region's box meets the open disk.
                let meets = |cx: f64, cy: f64, r: f64| {
                    let [lx, ly, ux, uy] = corners_box(corners);
                    let d = fmath::hypot(cx.clamp(lx, ux) - cx, cy.clamp(ly, uy) - cy);
                    r > 0.0 && (d.is_nan() || d < r)
                };
                if dr > 0.0 {
                    [meets(x0, y0, r0), leaves(x1, y1, r1)]
                } else {
                    [leaves(x0, y0, r0), meets(x1, y1, r1)]
                }
            }
        }
    }

    pub fn stroke(&mut self) {
        // No limit to exceed: only a layer that cannot be allocated fails,
        // and that paints nothing.
        if self
            .stroke_limited(&crate::limits::LimitProbe::NONE)
            .is_err()
        {
            self.newpath();
        }
    }

    /// [`stroke`](Self::stroke) under the limits: a shading pattern's
    /// layer (#1298) is made, its work held against the step limit and its
    /// memory against the cap, before anything is painted or recorded, and
    /// the work comes back for the operator to charge. A limit leaves the
    /// path as it was.
    pub(crate) fn stroke_limited(
        &mut self,
        probe: &crate::limits::LimitProbe,
    ) -> Result<u64, PsError> {
        self.stroke_limited_in(probe, STROKE_GROUP_UNITS)
    }

    /// [`stroke_limited`](Self::stroke_limited) with the units of stroking
    /// work one stroker call is given (a test makes it small to see a path cut
    /// into many groups paint what one call paints).
    ///
    /// tiny-skia's stroker and dasher cannot be stopped once they run, so the
    /// work is priced first ([`stroke_cost`](Self::stroke_cost): the path's
    /// segments and the dashes its length makes), before any copy of the path
    /// is made, and held against the step limit and the heap cap. What the
    /// stroker and dasher then make is charged too, before it is kept (the
    /// price of a curve is fixed, its outline is not), a group of subpaths at
    /// a time, and the total looked at once more before anything is painted.
    /// A refusal leaves the path, the graphics state and the page as they
    /// were. What stays open is one stroker call on one group: priced, but not
    /// interruptible.
    pub(crate) fn stroke_limited_in(
        &mut self,
        probe: &crate::limits::LimitProbe,
        group_units: u64,
    ) -> Result<u64, PsError> {
        if self.recorder.is_some() {
            return self.record_mark(paint_record::Mark::Stroke(group_units), probe);
        }
        self.stroke_limited_now(probe, group_units)
    }

    /// [`stroke_limited_in`](Self::stroke_limited_in) itself, which a
    /// recorded stroke (#1738) and its replay both run.
    fn stroke_limited_now(
        &mut self,
        probe: &crate::limits::LimitProbe,
        group_units: u64,
    ) -> Result<u64, PsError> {
        let Some(ink) = self.ink().filter(|_| !self.painting_off()) else {
            self.newpath();
            return Ok(0);
        };
        let cost = self.stroke_cost(&self.state.path, probe)?;
        let mut work = (self.state.path.segs.len() as u64).saturating_add(cost.units);
        probe.check_alloc(cost.bytes)?;
        probe.check(work / 1024)?;
        // The walks that drop zero-length segments come first and give a
        // new path, so a limit stops here with the path and the graphics
        // state as they were. They are charged a step per 1024 segments
        // looked at: once for the path, and once more for pen space.
        let dropped = self.stroke_dropped(probe, &mut work)?;
        let pen = self.stroke_space(
            dropped.as_ref().unwrap_or(&self.state.path),
            &|| self.state.path.device_length(),
            probe,
            &mut work,
        )?;
        let (mut stroke, scaled_dash) = self.stroke_params(pen.as_ref());
        // In pen space (#1196) the outline is made here and filled, mapped
        // by L, which is what tiny-skia's `stroke_path` does for any pen it
        // does not treat as a hairline. A pen under a pixel every way it
        // would draw as one device hairline of averaged coverage, losing
        // the anisotropy: `pen_hairlines` draws each segment at its own
        // device width instead.
        let drawable = self.stroke_drawable(
            dropped.as_ref().unwrap_or(&self.state.path),
            pen.as_ref(),
            &stroke,
            (cost.seg_units, group_units),
            probe,
            &mut work,
        )?;
        // The dasher has run (or there was no dash), and the hairline scan
        // must not run it again.
        stroke.dash = None;
        // An outline reaching past tiny-skia's range (a pen thousands of
        // times the page, a path millions of pixels off it: #1522) is not
        // given to its anti-aliased fill, which drops it or panics, but to the
        // coverage rasteriser, which makes its own pattern layer and looks at
        // the limits as it goes.
        let by_coverage = matches!(
            &drawable,
            Some(StrokeDraw::Outline(Some(o))) if beyond_raster_range(&o.bounds())
        );
        let prepared = match drawable {
            Some(draw) if by_coverage => Some((draw, None)),
            Some(draw) => {
                // The layout of a fractional TilingType 2 pattern (#1332)
                // comes before the raster source reads it; its work is
                // charged too.
                let mut lay_work = 0;
                self.lay_pattern(probe, &mut lay_work)?;
                let (src, layer_work) = self.pattern_source(
                    draw.device_bounds(&stroke),
                    pen.as_ref().map(|p| p.to_device),
                    probe,
                )?;
                work = work.saturating_add(layer_work).saturating_add(lay_work);
                Some((draw, Some(src)))
            }
            None => None,
        };
        // The whole, before anything is painted or recorded, and before
        // either return: a call over its budget is refused with the page as
        // it was.
        probe.check(work / 1024)?;
        if let Some((draw, src)) = prepared {
            if let Some(src) = &src {
                self.prepare_paint();
                let paint = self.paint_from(src);
                let mask = self.clip_mask();
                match &draw {
                    StrokeDraw::Device(Some(path)) => self.pixmap.stroke_path(
                        path,
                        &paint,
                        &stroke,
                        Transform::identity(),
                        mask.as_deref(),
                    ),
                    // Already mapped to device space (a pen in pen space was
                    // mapped by L group by group), rather than by `fill_path`'s
                    // transform, which would also move a pattern shader off the
                    // device-space placement `makepattern` gave it. This is what
                    // tiny-skia's `stroke_path` does for a pen over a pixel.
                    StrokeDraw::Outline(Some(outline)) => self.pixmap.fill_path(
                        outline,
                        &paint,
                        FillRule::Winding,
                        Transform::identity(),
                        mask.as_deref(),
                    ),
                    StrokeDraw::Device(None) | StrokeDraw::Outline(None) => {}
                    StrokeDraw::Hairlines(groups) => {
                        for (thin, path) in groups {
                            self.pixmap.stroke_path(
                                path,
                                &paint,
                                thin,
                                Transform::identity(),
                                mask.as_deref(),
                            );
                        }
                    }
                }
            } else if let StrokeDraw::Outline(Some(outline)) = &draw {
                // Past tiny-skia's range (`by_coverage`): the rasteriser holds
                // its own work and the page's memory against the limits before
                // it paints anything, and prepares the page when it does.
                work = work.saturating_add(self.fill_coverage_after(
                    outline,
                    FillRule::Winding,
                    probe,
                    work,
                )?);
            }
            let (w, cap, join, ml) = (
                stroke.width,
                self.state.line_cap,
                self.state.line_join,
                self.state.miter_limit,
            );
            // SVG and PDF recording are independent output targets —
            // gating one behind the other (as this block used to do,
            // nesting the PDF write inside `if self.svg.is_some()`)
            // silently dropped every stroked line from `--pdf`-only
            // exports. `fill`/`fill_path_direct` already get this
            // right by checking each recorder's own `Option`; match
            // that here.
            let comp = self.composite();
            if self.svg.is_some() {
                let d = match &pen {
                    Some(pen) => pen.path.to_svg_data_with(3 + pen.extra_decimals()),
                    None => dropped.as_ref().unwrap_or(&self.state.path).to_svg_data(),
                };
                let chain = self.state.clip.as_ref().map(|c| c.node.clone());
                let pen_map = pen.as_ref().map(|p| (p.to_device, p.extra_decimals()));
                if let Some(svg) = &mut self.svg {
                    svg.stroke(
                        &d,
                        pen_map,
                        &ink,
                        w,
                        cap,
                        join,
                        ml,
                        scaled_dash.as_ref().map(|(p, ph)| (p.as_slice(), *ph)),
                        comp,
                        &chain,
                    );
                }
            }
            if self.pdf.is_some() {
                let chain = self.state.clip.as_ref().map(|c| c.node.clone());
                let Gfx { pdf, state, .. } = self;
                if let Some(pdf) = pdf {
                    let (path, pen_map) = match &pen {
                        Some(pen) => (&pen.path, Some((pen.to_device, pen.extra_decimals()))),
                        None => (dropped.as_ref().unwrap_or(&state.path), None),
                    };
                    pdf.stroke(
                        path,
                        pen_map,
                        &ink,
                        w,
                        cap,
                        join,
                        ml,
                        scaled_dash.as_ref().map(|(p, ph)| (p.as_slice(), *ph)),
                        comp,
                        &chain,
                    );
                }
            }
            self.dirty = true;
        }
        self.newpath();
        Ok(work)
    }

    /// The stroker settings the current graphics state implies, plus the
    /// scaled dash `(pattern, phase)` the SVG/PDF recorders want: in
    /// device space, or in `pen` space when there is one (the width and
    /// dashes are the same `s`-scaled numbers; only the width's floor
    /// differs). One place for `stroke` and `strokepath`, so the outline
    /// `strokepath` hands back is the one `stroke` paints.
    fn stroke_params(&self, pen: Option<&PenSpace>) -> (Stroke, Option<(Vec<f32>, f32)>) {
        let scale = self.ctm_scale();
        let scaled_dash = self.state.dash.as_ref().map(|(pattern, phase)| {
            // Dash lengths are user-space; scale them like the width.
            // An odd-length array repeats to itself-then-itself (PLRM:
            // `[3] 0 setdash` is 3 on, 3 off; `[2 1 3]` alternates
            // on/off across two periods), which is the array doubled --
            // tiny-skia rejects odd arrays outright, which used to turn
            // them into solid lines.
            // A length or a phase too big for `f32` would be `inf`, which the
            // stroker rejects (a solid line, `inf` in the SVG and PDF) and
            // which overflows a period's sum. Clamped to 2^60, far past any
            // page and still a number the sum of two cannot overflow; one
            // that `f32` holds is left as it is (#1522).
            let wide = |v: f64| (v * scale).clamp(-MAX_DASH_PX, MAX_DASH_PX) as f32;
            let mut scaled: Vec<f32> = pattern.iter().map(|d| wide(*d)).collect();
            if scaled.len() % 2 == 1 {
                scaled.extend_from_within(..);
            }
            (scaled, wide(*phase))
        });
        let dash = scaled_dash
            .clone()
            .and_then(|(p, phase)| tiny_skia::StrokeDash::new(p, phase));
        let width = match pen {
            // The 0.1 px floor is a device width: in pen space it is
            // divided by L's largest stretch, so the pen's widest device
            // extent is at least 0.1 px. A floor of 0.1 pen units would be
            // magnified by that stretch instead.
            Some(pen) => ((self.state.line_width * scale) as f32).max((0.1 / pen.stretch) as f32),
            None => self.device_line_width(),
        }
        // The pen the raster can draw, whatever the width asked for (#1522).
        .min(MAX_STROKE_WIDTH);
        let stroke = Stroke {
            width,
            line_cap: self.state.line_cap,
            line_join: self.state.line_join,
            miter_limit: self.state.miter_limit,
            dash,
        };
        (stroke, scaled_dash)
    }

    /// What `stroke` paints for `path` (the current path less what
    /// [`stroke_dropped`](Self::stroke_dropped) drops), by the route the pen
    /// takes, every stroker and dasher call a group of subpaths at a time
    /// and charged what it made. `None` for a path tiny-skia cannot be given
    /// (nothing to draw and nothing to record).
    fn stroke_drawable(
        &self,
        path: &PsPath,
        pen: Option<&PenSpace>,
        stroke: &Stroke,
        (seg_units, group_units): (u64, u64),
        probe: &crate::limits::LimitProbe,
        work: &mut u64,
    ) -> Result<Option<StrokeDraw>, PsError> {
        let grouping = Grouping {
            seg_units,
            group_units,
        };
        match pen {
            Some(pen) => {
                let res_scale = tiny_skia::PathStroker::compute_resolution_scale(&pen.to_device);
                if pen.is_sub_pixel(stroke.width) {
                    let Some(Some(dashed)) = self
                        .dashed_in_groups(&pen.path, stroke, res_scale, &grouping, probe, work)?
                    else {
                        return Ok(None);
                    };
                    Ok(self
                        .pen_hairlines(pen, dashed, stroke, probe, work)?
                        .map(StrokeDraw::Hairlines))
                } else {
                    self.outlined_in_groups(
                        &pen.path,
                        stroke,
                        res_scale,
                        Some(pen.to_device),
                        &grouping,
                        probe,
                        work,
                    )
                }
            }
            // A pen over a pixel wide is stroked to an outline, as tiny-skia's
            // `stroke_path` does after the dasher, and the outline filled.
            None if stroke.width > 1.0 => {
                self.outlined_in_groups(path, stroke, 1.0, None, &grouping, probe, work)
            }
            // Under it tiny-skia scans hairlines: only the dasher is run here.
            None => Ok(self
                .dashed_in_groups(path, stroke, 1.0, &grouping, probe, work)?
                .map(StrokeDraw::Device)),
        }
    }

    /// Runs `f` on `path` whole when one stroker call is a group (its
    /// segments come to `grouping.group_units` or less), else on each group
    /// of its subpaths ([`PsPath::near`] and [`PsPath::groups`], which ask the
    /// heap before each copy). The stroke of a path is the strokes of its
    /// subpaths, joined in order.
    fn for_each_group(
        path: &PsPath,
        grouping: &Grouping,
        probe: &crate::limits::LimitProbe,
        mut f: impl FnMut(&PsPath) -> Result<(), PsError>,
    ) -> Result<(), PsError> {
        if grouping.seg_units <= grouping.group_units {
            return f(path);
        }
        let all = path.near([-f32::MAX, -f32::MAX, f32::MAX, f32::MAX], probe)?;
        for group in all.groups(grouping.group_units, probe) {
            f(&group?)?;
        }
        Ok(())
    }

    /// Charges a path the stroker or dasher just made of `elements`, in steps
    /// and against the heap, before the copies of it that follow are made
    /// (`copies` of them): what a call made, not what it was priced at, is
    /// what bounds the sum over the groups (Codex, PR #1460).
    fn charge_made(
        elements: usize,
        copies: usize,
        probe: &crate::limits::LimitProbe,
        work: &mut u64,
    ) -> Result<(), PsError> {
        *work = work.saturating_add(elements as u64);
        probe.check(*work / 1024)?;
        probe.check_alloc(
            elements
                .saturating_mul(STROKE_PATH_BYTES)
                .saturating_mul(copies),
        )
    }

    /// `path` (in the space the pen is round in) cut into groups, each given
    /// to tiny-skia and dashed, the dashed pieces joined: `Some(None)` when the
    /// dasher made nothing, `None` when there is no path to give it. Without
    /// a dash, the path itself.
    fn dashed_in_groups(
        &self,
        path: &PsPath,
        stroke: &Stroke,
        res_scale: f32,
        grouping: &Grouping,
        probe: &crate::limits::LimitProbe,
        work: &mut u64,
    ) -> Result<Option<Option<tiny_skia::Path>>, PsError> {
        let Some(dash) = &stroke.dash else {
            return Ok(path.to_skia_for_stroke(stroke.width).map(Some));
        };
        let (mut given, mut joined) = (false, Joined::default());
        Self::for_each_group(path, grouping, probe, |group| {
            let Some(skia) = group.to_skia_for_stroke(stroke.width) else {
                return Ok(());
            };
            given = true;
            if let Some(dashed) = skia.dash(dash, res_scale) {
                Self::charge_made(dashed.len(), 2, probe, work)?;
                joined.push(dashed);
            }
            Ok(())
        })?;
        Ok(given.then(|| joined.finish()))
    }

    /// The outline `stroke` paints for `path`, dashed and stroked a group at a
    /// time and mapped by `to_device` when the pen is in pen space (#1196),
    /// the pieces joined in order: one nonzero fill of them is what
    /// tiny-skia's `stroke_path` paints. `None` for a path there is nothing
    /// to give the stroker.
    #[allow(clippy::too_many_arguments)]
    fn outlined_in_groups(
        &self,
        path: &PsPath,
        stroke: &Stroke,
        res_scale: f32,
        to_device: Option<Transform>,
        grouping: &Grouping,
        probe: &crate::limits::LimitProbe,
        work: &mut u64,
    ) -> Result<Option<StrokeDraw>, PsError> {
        let (mut given, mut joined) = (false, Joined::default());
        Self::for_each_group(path, grouping, probe, |group| {
            let Some(skia) = group.to_skia_for_stroke(stroke.width) else {
                return Ok(());
            };
            given = true;
            let dashed = match &stroke.dash {
                Some(d) => match skia.dash(d, res_scale) {
                    Some(p) => {
                        Self::charge_made(p.len(), 2, probe, work)?;
                        p
                    }
                    None => return Ok(()),
                },
                None => skia,
            };
            let Some(outline) = dashed.stroke(stroke, res_scale) else {
                return Ok(());
            };
            drop(dashed);
            // The mapped copy and the joined path are asked of the heap
            // before they are made.
            Self::charge_made(outline.len(), 2, probe, work)?;
            let outline = match to_device {
                Some(l) => match outline.transform(l) {
                    Some(p) => p,
                    None => return Ok(()),
                },
                None => outline,
            };
            joined.push(outline);
            Ok(())
        })?;
        Ok(given.then(|| StrokeDraw::Outline(joined.finish())))
    }

    /// The stroke outline in pen space, before the map by L: dashed and
    /// stroked at L's resolution scale, as tiny-skia's `stroke_path` would.
    fn pen_outline(&self, pen: &PenSpace, stroke: &Stroke) -> Option<tiny_skia::Path> {
        let path = pen.path.to_skia_for_stroke(stroke.width)?;
        let res_scale = tiny_skia::PathStroker::compute_resolution_scale(&pen.to_device);
        let dashed = match &stroke.dash {
            Some(d) => path.dash(d, res_scale)?,
            None => path,
        };
        dashed.stroke(stroke, res_scale)
    }

    /// A sub-pixel pen's stroke as device-space hairlines grouped by
    /// their own device width (#1196): `p·|Lᵀn|` across a segment with unit
    /// normal `n`, floored at the 0.1 px every thin stroke gets, in steps
    /// of 1/256 px. Each group then draws as tiny-skia's modulated
    /// hairline, exactly as a thin line under a similarity CTM does, so a
    /// side's ink is its own width wherever it falls on the pixel grid.
    /// Dashes are cut in pen space first, so their lengths stay right.
    ///
    /// Consecutive segments of one width stay one connected polyline, so
    /// their joins are a hairline's joins, as before. Every group is drawn
    /// butt-capped (`LineCap::Butt` in the returned strokes); a round or
    /// square cap is instead added at the true ends of an open subpath, by
    /// extending its first and last points as far as tiny-skia's hairline
    /// cap would (π/8 or 1/2 px). A subpath with no length (`moveto
    /// closepath`, a zero-length dash) is a dot under round or square caps,
    /// drawn as a zero-length hairline with its cap, and nothing under butt
    /// caps, as in PostScript.
    fn pen_hairlines(
        &self,
        pen: &PenSpace,
        dashed: tiny_skia::Path,
        stroke: &Stroke,
        probe: &crate::limits::LimitProbe,
        work: &mut u64,
    ) -> Result<Option<Vec<(Stroke, tiny_skia::Path)>>, PsError> {
        // The copies (mapped to device space, as a `PsPath`, flattened) are
        // asked of the heap before each is made, and the flattening and the
        // walk below look at the limits.
        probe.check_alloc(dashed.len().saturating_mul(STROKE_PATH_BYTES))?;
        let Some(mapped) = dashed.transform(pen.to_device) else {
            return Ok(None);
        };
        probe.check_alloc(mapped.len().saturating_mul(std::mem::size_of::<Seg>() * 2))?;
        let (device, chords) = PsPath::from_skia(&mapped).flattened_limited(probe)?;
        *work = work.saturating_add(chords as u64);
        probe.check(*work / 1024)?;
        let l = pen.to_device;
        let across = |a: DevPoint, b: DevPoint| {
            let (ux, uy) = (b.x - a.x, b.y - a.y);
            let len = fmath::hypotf(ux, uy);
            let (nx, ny) = (-uy / len, ux / len);
            stroke.width * fmath::hypotf(l.sx * nx + l.ky * ny, l.kx * nx + l.sy * ny)
        };
        let key_of = |width: f32| (width.max(0.1) * 256.0).round() as u32;
        let cap_outset = match stroke.line_cap {
            LineCap::Butt => 0.0,
            LineCap::Square => 0.5,
            LineCap::Round => std::f32::consts::PI / 8.0,
        };
        // (width key, dot) -> the group's path.
        let mut groups: std::collections::BTreeMap<(u32, bool), PathBuilder> =
            std::collections::BTreeMap::new();
        let mut subpath = |pts: &mut Vec<DevPoint>, closed: bool| {
            pts.dedup();
            if closed && pts.len() > 1 && pts.first() != pts.last() {
                pts.push(pts[0]);
            }
            // Merge before measuring: each merged segment's width comes
            // from its own direction, so a fine zigzag straightened into
            // one line gets that line's width, not its diagonals'.
            if pts.len() > 2 {
                *pts = simplify_polyline(pts, 1.0 / 32.0);
            }
            if pts.len() < 2 {
                // A dot under round caps only: gs paints nothing for a
                // zero-length subpath under square caps (`stroke_dropped`
                // drops those before they get here).
                if let (Some(&p), LineCap::Round) = (pts.first(), stroke.line_cap) {
                    // A dot: the pen's mean device width (det L = ±1).
                    let pb = groups.entry((key_of(stroke.width), true)).or_default();
                    pb.move_to(p.x, p.y);
                    pb.line_to(p.x, p.y);
                }
                return;
            }
            if !closed && cap_outset > 0.0 {
                let n = pts.len();
                let extend = |end: DevPoint, from: DevPoint| {
                    let (dx, dy) = (end.x - from.x, end.y - from.y);
                    let len = fmath::hypotf(dx, dy);
                    DevPoint {
                        x: end.x + dx / len * cap_outset,
                        y: end.y + dy / len * cap_outset,
                    }
                };
                pts[0] = extend(pts[0], pts[1]);
                pts[n - 1] = extend(pts[n - 1], pts[n - 2]);
            }
            // Runs of one width, each a polyline.
            let mut chains: Vec<(u32, Vec<DevPoint>)> = Vec::new();
            for w in pts.windows(2) {
                let key = key_of(across(w[0], w[1]));
                match chains.last_mut() {
                    Some((k, run)) if *k == key => run.push(w[1]),
                    _ => chains.push((key, vec![w[0], w[1]])),
                }
            }
            for (key, run) in chains {
                let pb = groups.entry((key, false)).or_default();
                pb.move_to(run[0].x, run[0].y);
                for p in &run[1..] {
                    pb.line_to(p.x, p.y);
                }
            }
        };
        // The open subpath so far, and whether it has a segment: a lone
        // moveto (or the start point a closepath leaves) draws nothing.
        let mut pts: Vec<DevPoint> = Vec::new();
        let mut drawn = false;
        for (i, seg) in device.segs.iter().enumerate() {
            if i % FLATTEN_POLL == FLATTEN_POLL - 1 {
                probe.check((*work).saturating_add((i / 1024) as u64) / 1024)?;
            }
            match *seg {
                Seg::Move(p) => {
                    if drawn {
                        subpath(&mut pts, false);
                    }
                    pts.clear();
                    pts.push(p);
                    drawn = false;
                }
                Seg::Line(p) | Seg::Curve(_, _, p) => {
                    pts.push(p);
                    drawn = true;
                }
                Seg::Close => {
                    let start = pts.first().copied();
                    subpath(&mut pts, true);
                    pts.clear();
                    // closepath leaves the current point at the start: a
                    // segment after it, without a moveto, begins there.
                    pts.extend(start);
                    drawn = false;
                }
            }
        }
        if drawn {
            subpath(&mut pts, false);
        }
        let out: Vec<(Stroke, tiny_skia::Path)> = groups
            .into_iter()
            .filter_map(|((key, dot), pb)| {
                let thin = Stroke {
                    width: key as f32 / 256.0,
                    line_cap: if dot { stroke.line_cap } else { LineCap::Butt },
                    dash: None,
                    ..stroke.clone()
                };
                Some((thin, pb.finish()?))
            })
            .collect();
        Ok((!out.is_empty()).then_some(out))
    }

    /// `strokepath`: replace the current path with the outline `stroke`
    /// would paint (device space, so `pathbbox`/`pathforall` report it
    /// in the current user space). Runs the same sequence tiny-skia's
    /// `stroke_path` does before rasterizing: dash, then stroke, at
    /// resolution scale 1 (the path is already in device space), or in
    /// pen space and mapped by L (#1196). Paints nothing, so it works
    /// under `suppress_paint` too. A path with no drawable stroke (empty,
    /// a lone moveto, a zero-length subpath under butt caps) leaves an
    /// empty path, as in gs.
    pub fn stroke_path(&mut self) {
        // No limit to exceed, so it cannot fail.
        let _ = self.stroke_path_limited(&crate::limits::LimitProbe::NONE);
    }

    /// [`stroke_path`](Self::stroke_path) under the limits (#1264). tiny-skia's
    /// stroker and dasher cannot be stopped once they run, so what they will
    /// make is estimated first ([`PsPath::stroke_cost`]) and held against
    /// the step limit and the heap cap before the call. The path is replaced
    /// only by a finished outline, so a limit leaves it as it was. Gives the
    /// work, for the operator to charge a step per 1024 units.
    ///
    /// What stays unbounded is the time of one stroker call on one subpath
    /// of very many segments, which the estimate prices but cannot
    /// interrupt: the path goes to the stroker a group of subpaths (about
    /// [`STROKE_GROUP_UNITS`]) at a time, the limits looked at between.
    pub(crate) fn stroke_path_limited(
        &mut self,
        probe: &crate::limits::LimitProbe,
    ) -> Result<u64, PsError> {
        let full = &self.state.path;
        // Every subpath with its own moveto, so they can be stroked in
        // groups: the stroke of a path is the strokes of its subpaths
        // (dashes start again in each), joined in order.
        let all = full.near([-f32::MAX, -f32::MAX, f32::MAX, f32::MAX], probe)?;
        let length = std::cell::OnceCell::new();
        let full_len = || *length.get_or_init(|| full.device_length());
        let mut work = full.segs.len() as u64;
        let mut out = PsPath::default();
        for group in all.groups(STROKE_GROUP_UNITS, probe) {
            let group = group?;
            let cost = self.stroke_cost(&group, probe)?;
            work = work.saturating_add(cost.units);
            probe.check_alloc(cost.bytes)?;
            probe.check(work / 1024)?;
            if let Some(outline) = self.stroke_outline_of(&group, &full_len, probe, &mut work)? {
                // What the stroker made, not what it was priced at, is what
                // is charged, in steps and against the heap, before it is
                // made into a path and kept: a price that undercuts one
                // curve cannot undercut the sum (Codex, PR #1460).
                work = work.saturating_add(outline.len() as u64);
                probe.check(work / 1024)?;
                probe.check_alloc(outline.len().saturating_mul(std::mem::size_of::<Seg>()))?;
                out.append(PsPath::from_skia(&outline));
            }
        }
        probe.check(work / 1024)?;
        self.state.path = out;
        Ok(work)
    }

    /// The corner of the device pixel the device point `d` is in (`None`
    /// for a point that is not on the device at all).
    fn hit_pixel(d: DevPoint) -> Option<(f32, f32)> {
        let (px, py) = (d.x.floor(), d.y.floor());
        (px.is_finite() && py.is_finite()).then_some((px, py))
    }

    /// Whether `shifted` (a path made so the pixel under test is the one at
    /// the origin) puts ink on that pixel: the area-coverage rasteriser fill
    /// uses, on a 1 x 1 mask, so the answer is whether pscat's own `fill`
    /// would paint it. Gives the rasteriser's work too.
    fn pixel_inked(
        shifted: &tiny_skia::Path,
        rule: FillRule,
        probe: &crate::limits::LimitProbe,
    ) -> Result<(bool, u64), PsError> {
        let Some(mut mask) = tiny_skia::Mask::new(1, 1) else {
            return Ok((false, 0));
        };
        let (runs, work) =
            crate::coverage::rasterize_limited(shifted, rule.into(), &mut mask, None, probe)?;
        // A pixel the path covers wholly is a solid run, which is not
        // written into the mask.
        let inked = mask.data().first().is_some_and(|c| *c > 0) || runs.iter().any(|r| r.solid);
        Ok((inked, work))
    }

    /// `infill` / `ineofill` (#1264): whether `fill` (`rule`) of the current
    /// path would paint the device pixel the device point `at` is in,
    /// whatever the clip, the page and the paint say. Nothing is painted
    /// and the path is not touched.
    ///
    /// Only the subpaths that meet the pixel are rasterised ([`PsPath::near`]),
    /// all of it under the limits: the scan is polled and held against the
    /// heap cap, and the rasteriser looks at the probe as it goes. Gives
    /// the work (segments scanned plus the rasteriser's), a step per 1024.
    pub(crate) fn hit_fill(
        &self,
        rule: FillRule,
        at: DevPoint,
        probe: &crate::limits::LimitProbe,
    ) -> Result<(bool, u64), PsError> {
        let (hit, work) = self.hit_fill_work(rule, at, probe)?;
        // The whole, before any answer, as the region forms do: an early
        // return and a hit found at once are looked at as the long way round.
        probe.check(work / 1024)?;
        Ok((hit, work))
    }

    fn hit_fill_work(
        &self,
        rule: FillRule,
        at: DevPoint,
        probe: &crate::limits::LimitProbe,
    ) -> Result<(bool, u64), PsError> {
        Self::path_inks(&self.state.path, rule, at, probe)
    }

    /// Whether `fill` (`rule`) of `path` would paint the device pixel the
    /// device point `at` is in, and the work: `infill`'s answer, for any
    /// device-space path.
    fn path_inks(
        path: &PsPath,
        rule: FillRule,
        at: DevPoint,
        probe: &crate::limits::LimitProbe,
    ) -> Result<(bool, u64), PsError> {
        let Some((px, py)) = Self::hit_pixel(at) else {
            return Ok((false, 0));
        };
        let scanned = path.segs.len() as u64;
        let near = path.near([px, py, px + 1.0, py + 1.0], probe)?;
        let Some(shifted) = near.to_skia_shifted(px, py, probe)? else {
            return Ok((false, scanned));
        };
        let (inked, work) = Self::pixel_inked(&shifted, rule, probe)?;
        Ok((inked, scanned.saturating_add(work)))
    }

    /// `instroke` (#1264): whether `stroke` of the current path would paint
    /// the pixel the device point `at` is in. The subpaths a stroke can
    /// reach the pixel from are found first (the pixel grown by half the
    /// widest the pen is, times the miter limit or a square cap's corner),
    /// and they are stroked a group at a time, each group priced and held
    /// against the limits before tiny-skia's stroker runs, the first group
    /// that inks the pixel ending it. A subpath's dashes and joins do not
    /// depend on any other subpath, so the strokes of the groups together
    /// are the stroke of the whole.
    pub(crate) fn hit_stroke(
        &self,
        at: DevPoint,
        probe: &crate::limits::LimitProbe,
    ) -> Result<(bool, u64), PsError> {
        let (hit, work) = self.hit_stroke_work(at, probe)?;
        // The whole, before any answer (see `hit_fill`).
        probe.check(work / 1024)?;
        Ok((hit, work))
    }

    fn hit_stroke_work(
        &self,
        at: DevPoint,
        probe: &crate::limits::LimitProbe,
    ) -> Result<(bool, u64), PsError> {
        // A pen with no area draws nothing, as gs finds.
        let m = &self.state.ctm;
        let det = f64::from(m.sx) * f64::from(m.sy) - f64::from(m.kx) * f64::from(m.ky);
        if !(det.is_finite() && det != 0.0) {
            return Ok((false, 0));
        }
        let Some((px, py)) = Self::hit_pixel(at) else {
            return Ok((false, 0));
        };
        let reach = self.stroke_reach();
        let rect = [px - reach, py - reach, px + 1.0 + reach, py + 1.0 + reach];
        let full = &self.state.path;
        let mut work = full.segs.len() as u64;
        let near = full.near(rect, probe)?;
        // The length of the whole path decides the pen for a dashed
        // anisotropic stroke; found once, on the first group that asks.
        let length = std::cell::OnceCell::new();
        let full_len = || *length.get_or_init(|| full.device_length());
        for group in near.groups(STROKE_GROUP_UNITS, probe) {
            let group = group?;
            let cost = self.stroke_cost(&group, probe)?;
            work = work.saturating_add(cost.units);
            probe.check_alloc(cost.bytes)?;
            probe.check(work / 1024)?;
            let Some(outline) = self.stroke_outline_of(&group, &full_len, probe, &mut work)? else {
                continue;
            };
            // The outline is charged for what it came to, and the shifted
            // copy of it asked of the heap, before it is made.
            work = work.saturating_add(outline.len() as u64);
            probe.check(work / 1024)?;
            probe.check_alloc(outline.len().saturating_mul(9))?;
            let Some(shifted) = outline.transform(Transform::from_translate(-px, -py)) else {
                continue;
            };
            let (inked, w) = Self::pixel_inked(&shifted, FillRule::Winding, probe)?;
            work = work.saturating_add(w);
            if inked {
                return Ok((true, work));
            }
        }
        Ok((false, work))
    }

    /// `userpath infill` / `userpath ineofill` (#1264): whether any pixel
    /// that `fill` (`rule`) of the current path would paint is a pixel
    /// `fill` of `region` (the user path's own path, device space) would
    /// paint too. The aperture is filled nonzero, whatever `rule` is, as gs
    /// does. Nothing is painted and the path is not touched.
    ///
    /// Only the subpaths of each side that meet the other's box are kept
    /// ([`PsPath::near`], to whole pixels), and what is left is rasterised
    /// by [`ink_meets_region`](Self::ink_meets_region) in bounded tiles.
    /// Gives the work, a step per 1024.
    pub(crate) fn hit_fill_region(
        &self,
        rule: FillRule,
        region: &PsPath,
        probe: &crate::limits::LimitProbe,
    ) -> Result<(bool, u64), PsError> {
        let (hit, work) = self.hit_fill_region_work(rule, region, probe)?;
        // The whole, before any answer: an early return and a hit found in
        // the first tile are looked at as the long way round is (Codex, PR
        // #1514), so a call over its budget is refused inside the operator.
        probe.check(work / 1024)?;
        Ok((hit, work))
    }

    fn hit_fill_region_work(
        &self,
        rule: FillRule,
        region: &PsPath,
        probe: &crate::limits::LimitProbe,
    ) -> Result<(bool, u64), PsError> {
        let Some(rb) = region.device_bbox() else {
            return Ok((false, 0));
        };
        let mut work = (self.state.path.segs.len() + region.segs.len()) as u64;
        let near = self.state.path.near(pixel_box(rb), probe)?;
        let Some(nb) = near.device_bbox() else {
            return Ok((false, work));
        };
        let region_near = region.near(pixel_box(nb), probe)?;
        let hit = Self::ink_meets_region(
            &RegionInk::Fill(&near, rule),
            &region_near,
            probe,
            &mut work,
        )?;
        probe.check(work / 1024)?;
        Ok((hit, work))
    }

    /// `userpath instroke` (#1264): the same for the stroke of the current
    /// path. The subpaths a stroke of them can reach the aperture from are
    /// found first, and they are stroked a group at a time as `instroke`
    /// does, each group priced and held against the limits before the
    /// stroker runs; the first group whose outline meets the aperture ends
    /// it.
    pub(crate) fn hit_stroke_region(
        &self,
        region: &PsPath,
        probe: &crate::limits::LimitProbe,
    ) -> Result<(bool, u64), PsError> {
        let (hit, work) = self.hit_stroke_region_work(region, probe)?;
        probe.check(work / 1024)?;
        Ok((hit, work))
    }

    fn hit_stroke_region_work(
        &self,
        region: &PsPath,
        probe: &crate::limits::LimitProbe,
    ) -> Result<(bool, u64), PsError> {
        // A pen with no area draws nothing, as gs finds.
        let m = &self.state.ctm;
        let det = f64::from(m.sx) * f64::from(m.sy) - f64::from(m.kx) * f64::from(m.ky);
        if !(det.is_finite() && det != 0.0) {
            return Ok((false, 0));
        }
        let Some(rb) = region.device_bbox() else {
            return Ok((false, 0));
        };
        let reach = self.stroke_reach();
        let grown =
            |b: [f32; 4]| pixel_box([b[0] - reach, b[1] - reach, b[2] + reach, b[3] + reach]);
        let full = &self.state.path;
        let mut work = (full.segs.len() + region.segs.len()) as u64;
        let near = full.near(grown(rb), probe)?;
        let Some(nb) = near.device_bbox() else {
            return Ok((false, work));
        };
        let region_near = region.near(grown(nb), probe)?;
        let length = std::cell::OnceCell::new();
        let full_len = || *length.get_or_init(|| full.device_length());
        for group in near.groups(STROKE_GROUP_UNITS, probe) {
            let group = group?;
            let cost = self.stroke_cost(&group, probe)?;
            work = work.saturating_add(cost.units);
            probe.check_alloc(cost.bytes)?;
            probe.check(work / 1024)?;
            let Some(outline) = self.stroke_outline_of(&group, &full_len, probe, &mut work)? else {
                continue;
            };
            // What the stroker made is charged and asked of the heap
            // before anything is done with it, as `instroke` does.
            work = work.saturating_add(outline.len() as u64);
            probe.check(work / 1024)?;
            if Self::ink_meets_region(
                &RegionInk::Outline(&outline),
                &region_near,
                probe,
                &mut work,
            )? {
                return Ok((true, work));
            }
        }
        Ok((false, work))
    }

    /// Whether some device pixel is painted by both `ink` and `region`
    /// (filled nonzero): the area-coverage rasteriser of `fill`, on both,
    /// over the pixels their boxes share, in tiles of at most
    /// [`REGION_TILE`] on a side, so the masks never grow with the page or
    /// the shapes. A pixel counts for each when the rasteriser gives it
    /// coverage, as for the point tests. The first tile with a shared pixel
    /// ends it.
    ///
    /// Held against the limits as it goes (`work` is the running total, in
    /// units of 1024 to a step, the same total [`PsPath::near`] and the
    /// rasteriser add to): the masks are asked of the heap before they are
    /// made, and every tile charges its copies of the two paths, their
    /// rasterising and the scan that compares the masks, and looks at the
    /// clock, the heap and the step count before it starts.
    fn ink_meets_region(
        ink: &RegionInk,
        region: &PsPath,
        probe: &crate::limits::LimitProbe,
        work: &mut u64,
    ) -> Result<bool, PsError> {
        use crate::coverage::rasterize_limited;
        let (ink_box, rule) = match ink {
            RegionInk::Fill(p, rule) => (p.device_bbox(), *rule),
            RegionInk::Outline(o) => {
                let b = o.bounds();
                (
                    Some([b.left(), b.top(), b.right(), b.bottom()]),
                    FillRule::Winding,
                )
            }
        };
        let (Some(a), Some(b)) = (ink_box, region.device_bbox()) else {
            return Ok(false);
        };
        // The pixels both can paint lie in the overlap of the two boxes,
        // out to whole pixels.
        let x0 = f64::from(a[0].max(b[0])).floor();
        let y0 = f64::from(a[1].max(b[1])).floor();
        let x1 = f64::from(a[2].min(b[2])).ceil();
        let y1 = f64::from(a[3].min(b[3])).ceil();
        if !(x0.is_finite()
            && y0.is_finite()
            && x1.is_finite()
            && y1.is_finite()
            && x0 < x1
            && y0 < y1)
        {
            return Ok(false);
        }
        let tw = (x1 - x0).min(f64::from(REGION_TILE)) as u32;
        let th = (y1 - y0).min(f64::from(REGION_TILE)) as u32;
        let tile_px = tw as usize * th as usize;
        // Two masks and the comparison buffer, and what the rasteriser
        // keeps for a band: asked of the heap before any is made.
        probe.check_alloc(tile_px.saturating_mul(3).saturating_add(RASTER_SCRATCH))?;
        let (Some(mut mask_a), Some(mut mask_b)) =
            (tiny_skia::Mask::new(tw, th), tiny_skia::Mask::new(tw, th))
        else {
            return Ok(false);
        };
        let mut seen = vec![0u8; tile_px];
        let (nx, ny) = (
            ((x1 - x0) / f64::from(tw)).ceil(),
            ((y1 - y0) / f64::from(th)).ceil(),
        );
        let mut row = 0.0;
        while row < ny {
            let mut col = 0.0;
            while col < nx {
                let (ox, oy) = (
                    (x0 + col * f64::from(tw)) as f32,
                    (y0 + row * f64::from(th)) as f32,
                );
                col += 1.0;
                // A tile costs at least the mask scan, so a box of billions
                // of empty tiles still runs into a limit.
                *work = work.saturating_add(tile_px as u64 / 16 + 1);
                probe.check(*work / 1024)?;
                let (pa, pb) = (
                    ink.shifted(ox, oy, probe)?,
                    region.to_skia_shifted(ox, oy, probe)?,
                );
                *work = work.saturating_add(ink.segment_count() + region.segs.len() as u64);
                let (Some(pa), Some(pb)) = (pa, pb) else {
                    continue;
                };
                let (runs_a, wa) = rasterize_limited(&pa, rule.into(), &mut mask_a, None, probe)?;
                *work = work.saturating_add(wa);
                if runs_a.is_empty() {
                    continue;
                }
                let (runs_b, wb) = rasterize_limited(
                    &pb,
                    crate::coverage::Rule::NonZero,
                    &mut mask_b,
                    None,
                    probe,
                )?;
                *work = work.saturating_add(wb);
                if runs_b.is_empty() {
                    continue;
                }
                // The comparison: what `ink` paints, as ones, and then a
                // look for one of them under what `region` paints.
                let stride = tw as usize;
                seen.fill(0);
                for r in &runs_a {
                    for y in r.rect.y0 as usize..r.rect.y1 as usize {
                        let (lo, hi) = (
                            y * stride + r.rect.x0 as usize,
                            y * stride + r.rect.x1 as usize,
                        );
                        if r.solid {
                            seen[lo..hi].fill(1);
                        } else {
                            for (s, m) in seen[lo..hi].iter_mut().zip(&mask_a.data()[lo..hi]) {
                                *s = u8::from(*m > 0);
                            }
                        }
                    }
                }
                for r in &runs_b {
                    for y in r.rect.y0 as usize..r.rect.y1 as usize {
                        let (lo, hi) = (
                            y * stride + r.rect.x0 as usize,
                            y * stride + r.rect.x1 as usize,
                        );
                        let shared = if r.solid {
                            seen[lo..hi].iter().any(|s| *s != 0)
                        } else {
                            seen[lo..hi]
                                .iter()
                                .zip(&mask_b.data()[lo..hi])
                                .any(|(s, m)| *s != 0 && *m > 0)
                        };
                        if shared {
                            return Ok(true);
                        }
                    }
                }
            }
            row += 1.0;
        }
        Ok(false)
    }

    /// How far, in device pixels, a stroke of the current path can lie from
    /// the path: half the pen's widest extent (the width times the CTM's
    /// Frobenius norm, which is never under its larger singular value)
    /// times the miter limit or a square cap's corner, whichever is larger,
    /// and two pixels over.
    fn stroke_reach(&self) -> f32 {
        let m = &self.state.ctm;
        let norm = f64::from(m.sx * m.sx + m.kx * m.kx + m.ky * m.ky + m.sy * m.sy).sqrt();
        let width = if self.state.line_width <= 0.0 {
            1.0
        } else {
            (self.state.line_width * norm).max(0.1)
        };
        let miter = f64::from(self.state.miter_limit).max(std::f64::consts::SQRT_2);
        let reach = width * 0.5 * miter + 2.0;
        if reach.is_finite() {
            reach as f32
        } else {
            f32::MAX
        }
    }

    /// The outline `stroke` would paint for `path` under the current line
    /// settings and CTM, as a device-space path (`None` for no ink): the
    /// zero-length subpaths a square cap does not draw left out, then the
    /// pen either round in device space or, under an anisotropic CTM,
    /// stroked in pen space and mapped back (#1196). `full_len` is the
    /// length of the whole path the `path` is a part of, which decides
    /// whether a dash is long enough to need that pen space.
    fn stroke_outline_of(
        &self,
        path: &PsPath,
        full_len: &dyn Fn() -> f32,
        probe: &crate::limits::LimitProbe,
        work: &mut u64,
    ) -> Result<Option<tiny_skia::Path>, PsError> {
        let dropped = self.stroke_dropped_of(path, probe, work)?;
        let path = dropped.as_ref().unwrap_or(path);
        let pen = self.stroke_space(path, full_len, probe, work)?;
        let (stroke, _) = self.stroke_params(pen.as_ref());
        Ok(match &pen {
            Some(pen) => self
                .pen_outline(pen, &stroke)
                .and_then(|o| o.transform(pen.to_device)),
            None => path.to_skia_for_stroke(stroke.width).and_then(|path| {
                let dashed = match &stroke.dash {
                    Some(d) => path.dash(d, 1.0)?,
                    None => path,
                };
                dashed.stroke(&stroke, 1.0)
            }),
        })
    }

    /// What stroking `path` costs, estimated before the stroker runs
    /// (#1264): units of work (a line 8, a curve 64, a dash 2) and the
    /// heap the outline may take (a line 256 bytes, a curve 1 KiB, a dash
    /// 128). Measured on 2,000 segments of width 1 and 2: the finished path
    /// is 64 bytes a line, 210 a small curve and 511 a page-sized one, and
    /// the stroker's own copy before it about as much again, so the
    /// estimate is 2 to 4 times the peak. A dash pattern is priced by how many dashes the path's
    /// length makes, since a short pattern on a long path is millions of
    /// pieces. Generous on purpose: it decides only what a limit refuses.
    fn stroke_cost(
        &self,
        path: &PsPath,
        probe: &crate::limits::LimitProbe,
    ) -> Result<StrokeCost, PsError> {
        let (mut lines, mut curves) = (0u64, 0u64);
        for (i, seg) in path.segs.iter().enumerate() {
            match seg {
                Seg::Line(_) | Seg::Close => lines += 1,
                Seg::Curve(..) => curves += 1,
                Seg::Move(_) => {}
            }
            if i % FLATTEN_POLL == FLATTEN_POLL - 1 {
                probe.check((i / 1024) as u64)?;
            }
        }
        let dashes = match &self.state.dash {
            Some((pattern, _)) => {
                let period = pattern.iter().map(|d| d.abs()).sum::<f64>() * self.ctm_scale();
                if period > 0.0 {
                    let pieces = f64::from(path.device_length_limited(probe)?) / period + 1.0;
                    (pieces * pattern.len().max(1) as f64).min(1e15) as u64
                } else {
                    0
                }
            }
            None => 0,
        };
        let seg_units = lines
            .saturating_mul(8)
            .saturating_add(curves.saturating_mul(64));
        Ok(StrokeCost {
            units: seg_units.saturating_add(dashes.saturating_mul(2)),
            bytes: usize::try_from(
                lines
                    .saturating_mul(256)
                    .saturating_add(curves.saturating_mul(1024))
                    .saturating_add(dashes.saturating_mul(128)),
            )
            .unwrap_or(usize::MAX),
            seg_units,
        })
    }

    /// The current path as it is stroked, when that differs from it, and
    /// `None` when the path is stroked as it is. gs paints nothing for a
    /// zero-length subpath under square caps (`moveto closepath`, or a
    /// `lineto` back to the point, at any width, hairline included), and
    /// reads none back from a PDF either. tiny-skia and SVG would draw the
    /// square, so every output stroke takes the path through here (#1215),
    /// before dashing. A round cap still makes a dot. Zero-length dashes of
    /// a real subpath are not subpaths and stay.
    ///
    /// Under any cap, a zero-length segment of a subpath that has length is
    /// dropped as well (#1224): gs ignores it, so the caps and joins follow
    /// the real segments around it, and tiny-skia would aim them wrongly.
    fn stroke_dropped(
        &self,
        probe: &crate::limits::LimitProbe,
        work: &mut u64,
    ) -> Result<Option<PsPath>, PsError> {
        self.stroke_dropped_of(&self.state.path, probe, work)
    }

    /// [`stroke_dropped`](Self::stroke_dropped) for any path (a part of the
    /// current path, for `instroke`'s groups of subpaths).
    fn stroke_dropped_of(
        &self,
        path: &PsPath,
        probe: &crate::limits::LimitProbe,
        work: &mut u64,
    ) -> Result<Option<PsPath>, PsError> {
        path.without_degenerate_segments(true, self.state.line_cap == LineCap::Square, probe, work)
    }

    /// Where `stroke` strokes `path` (the current path, less what
    /// `stroke_dropped` removes) when the pen is not round
    /// in device space (#1196). `None` means "stroke the device path as
    /// it is", the exact answer when the CTM is a similarity, and the
    /// only change-free one for every render that never uses an
    /// anisotropic CTM.
    ///
    /// The CTM's linear part `M` is `s·L` with `s = √|det M|` (the
    /// `ctm_scale` the width and dashes are already multiplied by) and
    /// `det L = ±1`. A user path `U` reaches the device as `M·U + t`, so
    /// `L⁻¹` of it is `s·U` plus a constant: stroking that with a round
    /// pen of `s·w`, dashes `s·d`, and mapping the outline by `L` is
    /// exactly `M` applied to the user-space stroke, as PostScript draws
    /// it. Miter limits are ratios and need nothing.
    ///
    /// The round device pen is kept when it is within 1/16 px of the true
    /// one: L stretches by at most `σ` (its larger singular value; the
    /// smaller is `1/σ`), so a point of the outline `r·s·w/2` from the path
    /// moves by up to `(σ - 1)·r·s·w/2`, where `r` is 1 for an edge or a
    /// round join or cap, the miter limit under miter joins, and √2 under
    /// square caps. With a dash set, a dash boundary moves by up to
    /// `(σ - 1)` times the path's length. Also `None` for a hairline (`0 setlinewidth` is one
    /// device pixel, whatever the CTM), a singular CTM, and a pen so flat
    /// (`σ²` past 10⁶) or a path so far out that pen space leaves f32
    /// range: those keep the device-space approximation rather than risk
    /// a stroke tiny-skia would silently drop.
    fn stroke_space(
        &self,
        path: &PsPath,
        full_len: &dyn Fn() -> f32,
        probe: &crate::limits::LimitProbe,
        work: &mut u64,
    ) -> Result<Option<PenSpace>, PsError> {
        const MAX_ERROR_PX: f64 = 1.0 / 16.0;
        const MAX_NORM_SQ: f64 = 1e6;
        if self.state.line_width <= 0.0 {
            return Ok(None);
        }
        let s = self.ctm_scale();
        if !(s.is_finite() && s > 0.0) {
            return Ok(None);
        }
        let m = &self.state.ctm;
        let l = [m.sx, m.ky, m.kx, m.sy].map(|v| f64::from(v) / s);
        // ‖L‖² (Frobenius) is σ² + 1/σ², since the singular values'
        // product is |det L| = 1: exactly 2 for a similarity.
        let norm_sq: f64 = l.iter().map(|v| v * v).sum();
        if !(norm_sq > 2.0 && norm_sq <= MAX_NORM_SQ) {
            return Ok(None);
        }
        let stretch = fmath::sqrt((norm_sq + fmath::sqrt(norm_sq * norm_sq - 4.0)) / 2.0);
        let excess = stretch - 1.0;
        // A pen edge is half a width from the path, but a miter tip is up
        // to `miter limit` half-widths out and a square cap's corner √2,
        // and the round pen's error grows with that distance.
        let reach = match self.state.line_join {
            LineJoin::Miter | LineJoin::MiterClip => f64::from(self.state.miter_limit),
            _ => 1.0,
        }
        .max(if self.state.line_cap == LineCap::Square {
            std::f64::consts::SQRT_2
        } else {
            1.0
        });
        let pen_error = excess * self.state.line_width * s / 2.0 * reach;
        let dash_error = || excess * f64::from(full_len());
        if pen_error <= MAX_ERROR_PX && (self.state.dash.is_none() || dash_error() <= MAX_ERROR_PX)
        {
            return Ok(None);
        }
        let det = l[0] * l[3] - l[1] * l[2];
        let inverse = [l[3] / det, -l[1] / det, -l[2] / det, l[0] / det];
        let Some(mut path) = path.linear_mapped(inverse) else {
            return Ok(None);
        };
        // Distinct device points can land on one pen-space point once
        // mapped (f32 rounding); gs, which drops by the mapped point,
        // draws nothing for those either.
        if let Some(kept) = path.without_degenerate_segments(
            false,
            self.state.line_cap == LineCap::Square,
            probe,
            work,
        )? {
            path = kept;
        }
        let to_device =
            Transform::from_row(l[0] as f32, l[1] as f32, l[2] as f32, l[3] as f32, 0.0, 0.0);
        Ok(Some(PenSpace {
            path,
            to_device,
            stretch,
        }))
    }

    /// √|det CTM| — the user-to-device scale factor for widths and dash
    /// lengths: exact for a similarity CTM, and the `s` of pen space
    /// otherwise (`stroke_space`, the module comment).
    fn ctm_scale(&self) -> f64 {
        let m = &self.state.ctm;
        fmath::sqrt(f64::from(m.sx * m.sy - m.kx * m.ky).abs())
    }

    fn device_line_width(&self) -> f32 {
        let w = self.state.line_width * self.ctm_scale();
        if self.state.line_width <= 0.0 {
            // PostScript width 0 means "thinnest line the device can
            // render" — one device pixel, never invisible.
            1.0
        } else {
            (w as f32).max(0.1)
        }
    }

    /// Make the page background transparent instead of opaque white, so
    /// PNG output carries a real alpha channel and SVG output omits its
    /// white backdrop rect (issue #146: artwork for garments must not
    /// carry a white rectangle). Call before anything is painted; it
    /// also resets the page raster. While a transparency group is open
    /// (#1406) that is the page below its layer, which keeps what the
    /// group has painted.
    pub fn set_transparent_background(&mut self) {
        self.background = tiny_skia::Color::TRANSPARENT;
        let background = self.background;
        if let Some((page, deep)) = self.page_slot_mut() {
            page.fill(background);
            deep.clear();
        }
        if let Some(svg) = &mut self.svg {
            svg.set_transparent(true);
        }
    }

    /// The page raster and its 16-bit shadow, for a host that exchanges or
    /// resets the canvas ([`Interp::swap_canvas`](crate::Interp::swap_canvas)):
    /// the one [`page_pixmap`](Self::page_pixmap) shows. While a
    /// transparency group is open (#1406) the raster the program paints
    /// on is its layer, and the page is the canvas the group swapped out,
    /// which the group composites onto at `endgroup`. `None` inside a
    /// pattern's `PaintProc` with no group opened before it: the raster
    /// is then a tile, and the page is the capture's to give back.
    fn page_slot_mut(&mut self) -> Option<(&mut Pixmap, &mut crate::deep::Deep)> {
        let open = self
            .groups
            .iter()
            .position(|g| g.captures == 0 && g.below.is_some());
        if let Some(i) = open {
            return self.groups[i].below.as_mut().map(|(p, d)| (p, d));
        }
        self.captures
            .is_empty()
            .then_some((&mut self.pixmap, &mut self.deep))
    }

    /// Exchange the page raster for `pixmap`, which the caller has checked
    /// is the page's size ([`Interp::swap_canvas`](crate::Interp::swap_canvas)).
    /// The 16-bit shadow described the old raster, so it is dropped; the
    /// new raster counts as painted, since nothing here knows what it holds.
    /// With a transparency group open it is the page below the group's
    /// layer that is exchanged (#1406), so the group still composites
    /// onto the canvas the host handed over. Handed back as the error
    /// inside a pattern's `PaintProc` with no page group open, where there
    /// is no page to exchange.
    pub(crate) fn swap_pixmap(&mut self, pixmap: Pixmap) -> Result<Pixmap, Pixmap> {
        self.refuse_recording(paint_record::Refusal::Page("a canvas swap"));
        let Some((page, deep)) = self.page_slot_mut() else {
            return Err(pixmap);
        };
        if (pixmap.width(), pixmap.height()) != (page.width(), page.height()) {
            return Err(pixmap);
        }
        deep.clear();
        let old = std::mem::replace(page, pixmap);
        self.pending_erase = false;
        self.pending_erase_fill = None;
        self.painted_since_page = true;
        self.dirty = true;
        Ok(old)
    }

    /// Drop the 16-bit shadow of the canvas, the one `swap_pixmap`
    /// exchanges ([`page_slot_mut`](Self::page_slot_mut)), and nothing else
    /// (#1506): no pixel changes, and unlike `swap_pixmap` an armed
    /// `showpage` erase stays armed and the page is not marked painted or
    /// dirty. `false` where there is no page to reach (inside a pattern's
    /// `PaintProc` with no page group opened before it): nothing is dropped.
    pub(crate) fn drop_fill_shadow(&mut self) -> bool {
        self.refuse_recording(paint_record::Refusal::Page("a dropped fill shadow"));
        match self.page_slot_mut() {
            Some((_, deep)) => {
                deep.clear();
                true
            }
            None => false,
        }
    }

    /// White as the transfer function in force makes it (#1267), for an
    /// erase on an opaque page: gs fills `erasepage` and the page after a
    /// `showpage` with gray 1 through the transfer, so an inverting one
    /// leaves a black page. `None` with no transfer, or a transparent
    /// background, which is not white to begin with.
    fn transferred_white(&self) -> Option<tiny_skia::Color> {
        let t = self.state.transfer.as_ref()?;
        if self.background.alpha() < 1.0 {
            return None;
        }
        let (r, g, b) = t.apply((1.0, 1.0, 1.0));
        tiny_skia::Color::from_rgba(r, g, b, 1.0)
    }

    /// What `erasepage` fills with now.
    fn erase_fill(&self) -> tiny_skia::Color {
        self.transferred_white().unwrap_or(self.background)
    }

    pub fn erase(&mut self) {
        self.refuse_recording(paint_record::Refusal::Page("erasepage"));
        if self.painting_off() || !self.captures.is_empty() {
            return;
        }
        self.end_page_groups();
        self.pending_erase = false;
        self.pending_erase_fill = None;
        self.painted_since_page = true;
        // A new page has no regions yet (#1565). After the guard above: an
        // `erasepage` that does not reach the page (a null device, a
        // pattern's `PaintProc`) leaves the page's regions too.
        self.hit_regions.clear();
        self.clear_shown_text();
        self.pixmap.fill(self.erase_fill());
        self.deep.clear();
        self.erase_recorders(self.transferred_white());
        self.dirty = true;
    }

    /// Start a new page in the SVG and PDF recorders. `fill` is the colour
    /// the raster was erased to when it is not the background (white as a
    /// transfer function makes it, #1595): the recorders paint it behind
    /// the page, so the three outputs agree. `None` leaves their pages as
    /// they always were, white (or transparent, `--transparent`).
    fn erase_recorders(&mut self, fill: Option<tiny_skia::Color>) {
        let rgb = fill.map(|c| (c.red(), c.green(), c.blue()));
        if let Some(svg) = &mut self.svg {
            svg.erase(rgb);
        }
        if let Some(pdf) = &mut self.pdf {
            pdf.erase(rgb);
        }
    }

    // --- pages ------------------------------------------------------------

    /// `showpage`: snapshot the finished page and arm the lazy erase.
    /// The graphics-state reset (initgraphics, pinned against gs) is
    /// the operator's job.
    pub fn showpage(&mut self) {
        self.refuse_recording(paint_record::Refusal::Page("showpage"));
        // The null device emits no page (#739); nor does a pattern's
        // PaintProc, which paints a tile, not a page (#1038).
        if self.state.null_device || !self.captures.is_empty() {
            return;
        }
        self.end_page_groups();
        self.completed.push(self.pixmap.clone());
        self.completed_had_ink.push(self.painted_since_page);
        self.note_page_text();
        if let Some(svg) = &mut self.svg {
            svg.end_page();
        }
        if let Some(pdf) = &mut self.pdf {
            pdf.end_page();
        }
        self.page_shown = true;
        self.pending_erase = true;
        self.pending_erase_fill = self.transferred_white();
        self.painted_since_page = false;
    }

    /// `copypage` (Level 1): emit the page but keep canvas and state.
    pub fn copypage(&mut self) {
        self.refuse_recording(paint_record::Refusal::Page("copypage"));
        if self.state.null_device || !self.captures.is_empty() {
            return;
        }
        self.end_page_groups();
        self.completed.push(self.pixmap.clone());
        self.completed_had_ink.push(self.painted_since_page);
        self.note_page_text();
        if let Some(svg) = &mut self.svg {
            svg.end_page();
        }
        if let Some(pdf) = &mut self.pdf {
            pdf.end_page();
        }
        self.page_shown = true;
    }

    // --- hit regions (#1565) ----------------------------------------------

    /// What `hitregion` would record now: `None` when it records nothing
    /// (an empty path; painting off, as under `nulldevice`; inside a
    /// pattern's `PaintProc`, whose device space is a tile's), else the
    /// path's segments and the bytes a record asks of the heap: the copy of
    /// the path, the name, and the table's new buffer if it must grow.
    pub(crate) fn hit_region_cost(&self, name_len: usize) -> Option<(usize, usize)> {
        if self.painting_off() || !self.captures.is_empty() || self.state.path.segs.is_empty() {
            return None;
        }
        let segs = self.state.path.segs.len();
        let table = &self.hit_regions;
        let grow = if table.len() == table.capacity() {
            table.capacity().saturating_mul(2).max(4)
        } else {
            0
        };
        let bytes = segs
            .saturating_add(1)
            .saturating_mul(std::mem::size_of::<Seg>())
            .saturating_add(name_len)
            .saturating_add(grow.saturating_mul(std::mem::size_of::<HitRegion>()));
        Some((segs, bytes))
    }

    /// A copy of the current path, for [`push_hit_region`](Self::push_hit_region).
    pub(crate) fn hit_region_path(&self) -> PsPath {
        self.state.path.clone()
    }

    /// Put `path` (a copy of the current path) on top of the page's regions
    /// as `name`, filled by `rule`. An erase `showpage` armed is done first,
    /// so the region is the new page's and the next paint does not clear it.
    pub(crate) fn push_hit_region(&mut self, name: String, path: PsPath, rule: FillRule) {
        self.refuse_recording(paint_record::Refusal::HitRegion);
        let Some(bbox) = path.device_bbox() else {
            return;
        };
        self.consume_pending_erase();
        self.hit_regions.push(HitRegion {
            name,
            path,
            rule,
            bbox,
        });
    }

    /// Forget every region of the page.
    pub(crate) fn clear_hit_regions(&mut self) {
        self.hit_regions.clear();
    }

    /// How many regions the page holds (a name tagged twice counts twice).
    pub(crate) fn hit_region_count(&self) -> usize {
        self.hit_regions.len()
    }

    /// The names of the regions whose fill would paint the device pixel the
    /// device point `at` is in, topmost (last tagged) first, each name once,
    /// at its topmost place. Each region answers as `infill` of its path
    /// would ([`path_inks`](Self::path_inks)); a region whose box misses
    /// that pixel is passed over without a look at its path.
    pub(crate) fn hit_regions_at(
        &self,
        at: DevPoint,
        probe: &crate::limits::LimitProbe,
    ) -> Result<Vec<String>, PsError> {
        let mut names: Vec<String> = Vec::new();
        let Some((px, py)) = Self::hit_pixel(at) else {
            return Ok(names);
        };
        // The names found so far, for a dedupe that stays linear however
        // many distinct names hold the point (agent review, PR #1600).
        let mut found: std::collections::HashSet<&str> = std::collections::HashSet::new();
        for region in self.hit_regions.iter().rev() {
            let b = region.bbox;
            // The test `near` makes of each subpath, on the whole path.
            if b[0] > px + 1.0 || b[2] < px || b[1] > py + 1.0 || b[3] < py {
                continue;
            }
            if found.contains(region.name.as_str()) {
                continue;
            }
            let (hit, _) = Self::path_inks(&region.path, region.rule, at, probe)?;
            if hit {
                // The name, and room for it in the list and the set.
                probe.check_alloc(region.name.len().saturating_add(64))?;
                found.insert(region.name.as_str());
                names.push(region.name.clone());
            }
        }
        Ok(names)
    }

    // --- shown text (#1563) -----------------------------------------------

    /// Turn recording of the page's shown text on or off. Turning it on keeps
    /// what is already recorded; turning it off drops it.
    pub(crate) fn set_text_recording(&mut self, on: bool) {
        match (on, self.shown_text.is_some()) {
            (true, false) => {
                // Pages emitted before recording began have no text, but keep
                // their place: the per-page list runs parallel to the pages.
                self.shown_text = Some(ShownTextLog {
                    // alloc-checked: 16 bytes for each page already held, each a pixmap.
                    pages: vec![(0, 0); self.completed.len()],
                    ..ShownTextLog::default()
                });
            }
            (false, true) => self.shown_text = None,
            _ => {}
        }
    }

    /// Whether a `show` now should record its glyphs: recording is on and
    /// the glyphs reach the page (not under `nulldevice`, in a metrics-only
    /// glyph run, inside a Type 3 glyph procedure, or in a pattern's
    /// `PaintProc`, whose device space is a tile's). Also not while an erase `showpage` armed is still pending:
    /// the glyph either paints (which does the erase first) or is blank and
    /// is dropped, as SVG and PDF text drop it.
    pub(crate) fn shown_text_wanted(&self) -> bool {
        self.shown_text.is_some()
            && !self.painting_off()
            && self.captures.is_empty()
            && self.glyph_procs_open == 0
    }

    /// A Type 3 glyph procedure starts (`true`) or is done with (`false`).
    pub(crate) fn glyph_proc_open(&mut self, open: bool) {
        self.glyph_procs_open = if open {
            self.glyph_procs_open.saturating_add(1)
        } else {
            self.glyph_procs_open.saturating_sub(1)
        };
    }

    /// Measure what the clip leaves visible, before a glyph paints (#1652):
    /// the page's rectangle cut to the tight box of the clip mask's nonzero
    /// pixels. A mask is scanned once, however many glyphs follow under it;
    /// the scan's bytes are added to `work` for the show to charge, and the
    /// glyph's own look at the limits follows. The mask is the exact clip, so
    /// a circular clip leaves its corners "visible" (the box is a box);
    /// a clip that leaves nothing leaves an empty box.
    pub(crate) fn shown_text_clip(
        &mut self,
        probe: &crate::limits::LimitProbe,
        work: &mut u64,
    ) -> Result<(), PsError> {
        let (w, h) = (self.pixmap.width(), self.pixmap.height());
        let page = [0.0, 0.0, f64::from(w), f64::from(h)];
        let mask = self
            .state
            .clip
            .as_ref()
            .map(|c| c.mask.clone())
            .filter(|m| m.width() == w && m.height() == h);
        let Some(log) = &mut self.shown_text else {
            return Ok(());
        };
        let Some(mask) = mask else {
            log.visible = page;
            log.measured = None;
            return Ok(());
        };
        if log
            .measured
            .as_ref()
            .and_then(std::rc::Weak::upgrade)
            .is_some_and(|m| std::rc::Rc::ptr_eq(&m, &mask))
        {
            return Ok(());
        }
        // The scan's cost is held against the step and time limits before it
        // is made, with the work the show already owes, so a glyph that would
        // pass the cap is refused before anything is scanned or painted.
        let scan = u64::from(w) * u64::from(h);
        probe.check(work.saturating_add(scan) / 1024)?;
        *work = work.saturating_add(scan);
        let width = w as usize;
        let (mut x0, mut x1, mut y0, mut y1) = (width, 0usize, usize::MAX, 0usize);
        for (y, row) in mask.data().chunks_exact(width.max(1)).enumerate() {
            if let Some(first) = row.iter().position(|&a| a != 0) {
                let last = row.iter().rposition(|&a| a != 0).unwrap_or(first);
                x0 = x0.min(first);
                x1 = x1.max(last + 1);
                y0 = y0.min(y);
                y1 = y + 1;
            }
        }
        log.visible = if y0 == usize::MAX {
            [0.0; 4]
        } else {
            [x0 as f64, y0 as f64, x1 as f64, y1 as f64]
        };
        log.measured = Some(std::rc::Rc::downgrade(&mask));
        Ok(())
    }

    /// Whether a glyph whose box is `b` reaches the page the clip leaves
    /// visible (as measured by [`shown_text_clip`](Self::shown_text_clip)).
    /// A box with no width or height still counts where it lies.
    pub(crate) fn shown_text_visible(&self, b: [f64; 4]) -> bool {
        let Some(log) = &self.shown_text else {
            return false;
        };
        let v = log.visible;
        v[0] < v[2] && v[1] < v[3] && b[0] < v[2] && b[2] >= v[0] && b[1] < v[3] && b[3] >= v[1]
    }

    /// Start a glyph's ink box afresh.
    pub(crate) fn shown_text_ink_reset(&mut self) {
        if let Some(log) = &mut self.shown_text {
            log.ink = None;
            log.glyph_paints = log.paints;
            log.glyph_page = None;
        }
    }

    /// The ink box of the glyph just painted, and forget it.
    pub(crate) fn shown_text_ink_take(&mut self) -> Option<[f64; 4]> {
        self.shown_text.as_mut().and_then(|log| log.ink.take())
    }

    /// A glyph outline was painted: grow the glyph's ink box by it. One pass
    /// over the segments of the path the rasteriser has just walked, which
    /// it charged for by the pixels it covered as well as the segments, so
    /// the pass is not charged again: it is a few operations a segment, the
    /// outline of one glyph, and only when text is recorded. Text a Type 3
    /// glyph procedure shows, and a pattern's tile, are not recorded, so
    /// they are not ink of the glyph either.
    fn note_glyph_ink(&mut self, path: &PsPath) {
        if !self.shown_text_wanted() {
            return;
        }
        let Some(b) = path.tight_bounds() else {
            return;
        };
        if let Some(log) = &mut self.shown_text {
            log.ink = Some(match log.ink {
                None => b,
                Some(a) => [
                    a[0].min(b[0]),
                    a[1].min(b[1]),
                    a[2].max(b[2]),
                    a[3].max(b[3]),
                ],
            });
        }
    }

    /// Whether the erase a `showpage` armed has not been done yet.
    pub(crate) fn erase_pending(&self) -> bool {
        self.pending_erase
    }

    /// The serial of the show that `id` names, a new one if `*id` is 0.
    pub(crate) fn shown_text_show(&mut self, id: &mut u64) {
        if *id == 0
            && let Some(log) = &mut self.shown_text
        {
            log.shows = log.shows.saturating_add(1);
            *id = log.shows;
        }
    }

    /// Ask the memory limit for what recording this glyph may take, before it
    /// is painted: when it continues the last entry, the string's new buffer
    /// if the character does not fit in the room it has; when it starts one,
    /// the entry's strings and the table's new buffer if the table is full.
    /// A glyph with room asks for little or nothing. A refusal changes nothing.
    ///
    /// What was asked for is then made: the table's and the string's room
    /// are reserved here, so the push after the paint never allocates them,
    /// even when a Type 3 glyph procedure runs in between and spends the
    /// room the look found.
    pub(crate) fn shown_text_reserve(
        &mut self,
        show: u64,
        font: (i64, usize),
        frame: [f64; 4],
        ch: char,
        runs_code: bool,
        probe: &crate::limits::LimitProbe,
    ) -> Result<(), PsError> {
        let Some(log) = &mut self.shown_text else {
            return Ok(());
        };
        let extends = log.extends(show, font, frame);
        let table = &mut log.entries;
        // What a string that grows needs, and what a table with no free slot
        // needs. A glyph that runs user code (`runs_code`: a Type 3 glyph
        // procedure) asks for both whichever way it goes: the procedure can
        // emit a page between this look and the push, which seals the log
        // (`extends` turns false), and the push then starts an entry the look
        // did not count. The slot is secured here, and the entry's small
        // strings are asked for, so the push stays inside what was looked at.
        // Any other glyph that continues a string asks for the string alone.
        let grow_string = match table.last() {
            Some(e) if extends => {
                let need = e.text.len() + ch.len_utf8();
                if need > e.text.capacity() {
                    e.text.capacity().saturating_mul(2).max(need).max(8)
                } else {
                    0
                }
            }
            _ => 0,
        };
        let grow_table = if (!extends || runs_code) && table.len() == table.capacity() {
            table
                .capacity()
                .saturating_mul(2)
                .max(4)
                .saturating_mul(std::mem::size_of::<ShownTextEntry>())
        } else {
            0
        };
        probe.check_alloc(grow_string.saturating_add(grow_table).saturating_add(
            if !extends || runs_code {
                SHOWN_TEXT_FONT_BYTES + 16
            } else {
                0
            },
        ))?;
        if !extends || runs_code {
            table.reserve(1);
        }
        if extends && let Some(e) = table.last_mut() {
            e.text.reserve(ch.len_utf8());
        }
        Ok(())
    }

    /// Record a glyph that was painted: extend the last entry when it is the
    /// same show, font and orientation, else start one named `font()`. The
    /// room was asked for by [`shown_text_reserve`](Self::shown_text_reserve),
    /// so this cannot fail. Returns the work to charge, in whole KiB of the
    /// bytes it added (the rest waits for the next glyph).
    pub(crate) fn shown_text_push(&mut self, g: &ShownGlyph, font: impl FnOnce() -> String) -> u64 {
        let Some(log) = &mut self.shown_text else {
            return 0;
        };
        let finite = |b: &[f64; 4]| b.iter().all(|v| v.is_finite());
        if !finite(&g.bbox) || !g.size.is_finite() || g.ink.as_ref().is_some_and(|b| !finite(b)) {
            return 0;
        }
        // The em is a product of matrices: keep its rounding noise
        // (`18.000000000000004`) out of what a host prints.
        let size = (g.size * 1e4).round() / 1e4;
        let union = |a: [f64; 4], b: [f64; 4]| {
            [
                a[0].min(b[0]),
                a[1].min(b[1]),
                a[2].max(b[2]),
                a[3].max(b[3]),
            ]
        };
        if log.extends(g.show, g.font, g.frame)
            && let Some(last) = log.entries.last_mut()
        {
            last.text.push(g.ch);
            last.bbox = union(last.bbox, g.bbox);
            last.ink = match (last.ink, g.ink) {
                (Some(a), Some(b)) => Some(union(a, b)),
                (a, b) => a.or(b),
            };
            last.visible |= g.visible;
            return log.take_work(g.ch.len_utf8());
        }
        // A string no glyph of which reached the page is not shown: the last
        // one, if it was such and no emitted page owns it, is dropped as the
        // next string starts, so a list scrolled far off the page holds one
        // dead string, not all of them.
        let owned = log.pages.last().map_or(0, |p| p.1);
        if log.entries.len() > owned && log.entries.last().is_some_and(|e| !e.visible) {
            log.entries.pop();
        }
        log.sealed = false;
        let mut text = String::new();
        text.push(g.ch);
        log.entries.push(ShownTextEntry {
            text,
            font: font(),
            size,
            bbox: g.bbox,
            ink: g.ink,
            visible: g.visible,
            show: g.show,
            font_key: g.font,
            frame: g.frame,
        });
        // A glyph procedure painted and then emitted a page (a Type 3
        // `copypage`): the page has the glyph's ink, so it owns the string,
        // and so does every page emitted after it. No later glyph joins it.
        if let Some(first) = log.glyph_page.take() {
            let end = log.entries.len();
            for page in log.pages.iter_mut().skip(first) {
                page.1 = end;
            }
            log.sealed = true;
        }
        log.take_work(std::mem::size_of::<ShownTextEntry>() + SHOWN_TEXT_FONT_BYTES)
    }

    /// Forget the current page's recorded text (recording stays as it was).
    /// What a page that was emitted drew stays with it.
    pub(crate) fn clear_shown_text(&mut self) {
        if let Some(log) = &mut self.shown_text {
            let keep = log.pages.last().map_or(0, |p| p.1);
            log.entries.truncate(keep);
            log.live_from = log.entries.len();
            log.ink = None;
            // What is left is owned by an emitted page: no glyph joins it.
            log.sealed = keep > 0;
        }
    }

    /// A page was emitted (`showpage`, `copypage`): it owns what the current
    /// page has drawn so far, and no later glyph joins its last string.
    fn note_page_text(&mut self) {
        if let Some(log) = &mut self.shown_text {
            if log.glyph_page.is_none() && log.paints != log.glyph_paints {
                log.glyph_page = Some(log.pages.len());
            }
            log.pages.push((log.live_from, log.entries.len()));
            log.sealed = true;
        }
    }

    /// How many strings the page holds.
    pub(crate) fn shown_text_count(&self) -> usize {
        self.shown_text.as_ref().map_or(0, |l| l.live().count())
    }

    /// The page's recorded strings, oldest first: a copy, asked of the memory
    /// limit first.
    pub(crate) fn shown_text(
        &self,
        probe: &crate::limits::LimitProbe,
    ) -> Result<Vec<crate::host::ShownText>, PsError> {
        let Some(log) = &self.shown_text else {
            return Ok(Vec::new());
        };
        probe.check_alloc(copy_bytes(log.live()))?;
        Ok(copy_list(log.live()))
    }

    /// The strings of every page the document has, parallel to
    /// `Interp::pages` (#1652): each page emitted, then the page being drawn
    /// if it holds art or is the only one. A copy, asked of the memory limit
    /// as it grows, so a refusal comes before the copy is made.
    pub(crate) fn shown_text_pages(
        &self,
        probe: &crate::limits::LimitProbe,
    ) -> Result<Vec<Vec<crate::host::ShownText>>, PsError> {
        let Some(log) = &self.shown_text else {
            let n = self.completed.len()
                + usize::from(self.completed.is_empty() || self.painted_since_page);
            probe.check_alloc(
                n.saturating_mul(std::mem::size_of::<Vec<crate::host::ShownText>>()),
            )?;
            return Ok(vec![Vec::new(); n]);
        };
        let page = |a: usize, b: usize| {
            let end = b.min(log.entries.len());
            log.entries[a.min(end)..end].iter().filter(|e| e.visible)
        };
        let trailing = self.completed.is_empty() || self.painted_since_page;
        let mut bytes =
            std::mem::size_of::<Vec<crate::host::ShownText>>().saturating_mul(log.pages.len() + 1);
        for &(a, b) in &log.pages {
            bytes = bytes.saturating_add(copy_bytes(page(a, b)));
            probe.check_alloc(bytes)?;
        }
        bytes = bytes.saturating_add(copy_bytes(log.live()));
        probe.check_alloc(bytes)?;
        // Made at the sizes that were asked for (a filtered iterator's
        // `collect` grows by doubling, and a push past the last page doubles
        // the outer list), so what is allocated is what `check_alloc` saw.
        let mut pages = Vec::with_capacity(log.pages.len() + usize::from(trailing));
        pages.extend(log.pages.iter().map(|&(a, b)| copy_list(page(a, b))));
        if trailing {
            pages.push(copy_list(log.live()));
        }
        Ok(pages)
    }

    /// What `Interp::shown_text_json` holds at once, asked of the memory
    /// limit as it is counted (so a document past the cap stops the count at
    /// the first page that passes it): the copy of every page, the copy of the
    /// live page, and the document. A string costs its copy once and its JSON
    /// twice (a `String` grows by doubling, so its peak is up to twice what
    /// it ends at), worst-cased at six bytes a character and its keys and
    /// numbers. The page in progress is in `pages` and again as the top-level
    /// `strings`, so with a trailing page it counts twice.
    pub(crate) fn shown_text_json_bytes(
        &self,
        probe: &crate::limits::LimitProbe,
    ) -> Result<usize, PsError> {
        let per = |entries: &mut dyn Iterator<Item = &ShownTextEntry>| {
            entries.fold(0usize, |n, e| {
                let text = e.text.len().saturating_add(e.font.len());
                n.saturating_add(std::mem::size_of::<crate::host::ShownText>())
                    .saturating_add(text)
                    .saturating_add(text.saturating_mul(12))
                    .saturating_add(700)
            })
        };
        let trailing = self.completed.is_empty() || self.painted_since_page;
        let n = self.completed.len() + 1;
        // A page costs its list, its size and its object's keys whether or
        // not any text was recorded for it (recording off still lists every
        // page).
        let mut bytes =
            (std::mem::size_of::<Vec<crate::host::ShownText>>() + 8 + 96).saturating_mul(n);
        if let Some(log) = &self.shown_text {
            for &(a, b) in &log.pages {
                let end = b.min(log.entries.len());
                let mut page = log.entries[a.min(end)..end].iter().filter(|e| e.visible);
                bytes = bytes.saturating_add(per(&mut page));
                probe.check_alloc(bytes)?;
            }
            let live = per(&mut log.live()).saturating_add(96);
            bytes = bytes.saturating_add(live);
            if trailing {
                bytes = bytes.saturating_add(live);
            }
        }
        probe.check_alloc(bytes)?;
        Ok(bytes)
    }

    /// Completed page snapshots, oldest first.
    pub fn pages(&self) -> &[Pixmap] {
        &self.completed
    }

    /// Parallel to [`pages`](Self::pages): whether each page actually
    /// got new ink since the page before it, rather than being an
    /// unchanged repeat of the previous snapshot (showpage's lazy
    /// erase means two showpages with nothing painted between them
    /// snapshot the same non-blank pixmap twice).
    pub(crate) fn pages_had_ink(&self) -> &[bool] {
        &self.completed_had_ink
    }

    /// Whether the live canvas holds art not yet emitted by showpage —
    /// i.e. whether it counts as a trailing page.
    pub fn has_trailing_art(&self) -> bool {
        self.painted_since_page
    }

    /// Turn on SVG recording (`--svg`).
    pub fn enable_svg(&mut self) {
        self.svg = Some(Box::new(crate::svg::SvgRecorder::new(
            self.pixmap.width(),
            self.pixmap.height(),
        )));
        if self.background.alpha() == 0.0 {
            self.svg_mut_transparent();
        }
    }

    fn svg_mut_transparent(&mut self) {
        if let Some(svg) = &mut self.svg {
            svg.set_transparent(true);
        }
    }

    /// Finished SVG page documents (None when recording is off).
    pub fn svg_pages(&self) -> Option<Vec<String>> {
        self.svg
            .as_ref()
            .map(|svg| svg.finish(self.painted_since_page, &self.metadata))
    }

    /// What SVG and PDF output records about where it came from (#1071).
    /// Takes effect when the document is read out, so it may be set before
    /// or after the program runs.
    pub fn set_metadata(&mut self, metadata: crate::metadata::Metadata) {
        if let Some(pdf) = self.pdf.as_mut() {
            pdf.set_metadata(metadata.clone());
        }
        self.metadata = metadata;
    }

    /// The metadata set with [`set_metadata`](Self::set_metadata).
    pub fn metadata(&self) -> &crate::metadata::Metadata {
        &self.metadata
    }

    pub(crate) fn svg_wanted(&self) -> bool {
        self.svg.is_some() && !self.painting_off()
    }

    /// How SVG output writes text set in the standard fonts (#1119):
    /// [`SvgText::Paths`](crate::svg::SvgText::Paths), the default, draws
    /// every glyph as its outline; [`SvgText::Text`](crate::svg::SvgText::Text)
    /// writes `<text>` elements instead (`pscat --svg-text`). Takes effect
    /// for glyphs shown after the call, whether recording is already on or
    /// is turned on later with [`enable_svg`](Self::enable_svg). PNG and
    /// PDF output are unaffected.
    pub fn set_svg_text(&mut self, mode: crate::svg::SvgText) {
        self.svg_text = mode;
    }

    /// Whether a glyph shown now should reach the SVG recorder as text.
    pub(crate) fn svg_text_wanted(&self) -> bool {
        self.svg_text == crate::svg::SvgText::Text && self.svg_wanted() && self.text_ink()
    }

    /// Text output writes glyphs in a solid colour: not under a pattern,
    /// nor while a pattern's tile is being captured (#1038), where glyphs
    /// keep their outlines.
    fn text_ink(&self) -> bool {
        self.captures.is_empty()
            && !matches!(self.state.colorspace, ColorSpace::Pattern { .. })
            && !self.marks_nothing()
    }

    /// Whether the colour is a Separation `/None` one, which gs never marks
    /// with (#1638): [`ink`](Self::ink) is `None`, as for the null pattern,
    /// and images paint nothing.
    pub(crate) fn marks_nothing(&self) -> bool {
        match &self.state.colorspace {
            ColorSpace::Separation {
                kind: crate::tint::SepKind::None,
                ..
            } => true,
            ColorSpace::Indexed { table, .. } => table.no_ink,
            _ => false,
        }
    }

    /// Turn on PDF recording (`--pdf`).
    pub fn enable_pdf(&mut self) {
        let mut pdf = crate::pdf::PdfRecorder::new(self.pixmap.width(), self.pixmap.height());
        pdf.set_metadata(self.metadata.clone());
        self.pdf = Some(Box::new(pdf));
    }

    /// The finished PDF document (None when recording is off).
    pub fn pdf_document(&self) -> Option<Vec<u8>> {
        self.pdf
            .as_ref()
            .map(|pdf| pdf.finish(self.painted_since_page))
    }

    /// The memory cap the PDF writer works under: the run's `--max-memory`
    /// plus [`WRITE_MARGIN`](crate::pdf::WRITE_MARGIN), because a run that a
    /// limit stopped is already at its cap and its page must still be
    /// written (#1107).
    fn pdf_write_probe(&self) -> crate::limits::LimitProbe {
        crate::limits::LimitProbe::memory_only(
            self.mem_budget
                .running_now()
                .with_margin(crate::pdf::WRITE_MARGIN),
        )
    }

    /// The finished PDF document under the run's `--max-memory` (None when
    /// recording is off), #1107: refused with
    /// [`PdfWriteError::Memory`](crate::pdf::PdfWriteError::Memory) before
    /// the output or a working buffer would pass the cap plus
    /// [`WRITE_MARGIN`](crate::pdf::WRITE_MARGIN). With no memory limit set
    /// it is [`pdf_document`](Self::pdf_document).
    pub fn pdf_document_limited(&self) -> Option<Result<Vec<u8>, crate::pdf::PdfWriteError>> {
        self.pdf
            .as_ref()
            .map(|pdf| pdf.finish_limited(self.painted_since_page, self.pdf_write_probe()))
    }

    /// Write the finished PDF document to `sink` as it is built (None when
    /// recording is off), under the run's `--max-memory`, #1107. The bytes
    /// are [`pdf_document`](Self::pdf_document)'s, but the document is not
    /// held: what is alive beside the recorded program is the largest
    /// compressed page or image stream. Refused with
    /// [`PdfWriteError::Memory`](crate::pdf::PdfWriteError::Memory) before
    /// a working buffer would pass the cap, leaving a partial file in the
    /// sink, which the caller should discard.
    pub fn write_pdf(
        &self,
        sink: &mut dyn std::io::Write,
    ) -> Option<Result<(), crate::pdf::PdfWriteError>> {
        self.pdf
            .as_ref()
            .map(|pdf| pdf.write_document(self.painted_since_page, self.pdf_write_probe(), sink))
    }

    /// Set the PDF document's `/Info` metadata (issue #8) — a no-op if
    /// PDF recording isn't enabled. Typically fed from
    /// `pdf::scan_document_info` on the source's DSC header comments.
    pub fn set_pdf_info(&mut self, title: Option<String>, author: Option<String>) {
        if let Some(pdf) = self.pdf.as_mut() {
            pdf.set_info(title, author);
        }
    }

    /// The PDF recorder, when `--pdf` is on (`pdfmark`, #1032).
    pub(crate) fn pdf_mut(&mut self) -> Option<&mut crate::pdf::PdfRecorder> {
        self.pdf.as_deref_mut()
    }

    /// How PDF output writes text (#1193):
    /// [`PdfText::Paths`](crate::pdf::PdfText::Paths), the default, draws
    /// every glyph as its outline; [`PdfText::Text`](crate::pdf::PdfText::Text)
    /// writes text objects in embedded subset fonts (`pscat --pdf-text`).
    /// Takes effect for glyphs shown after the call. PNG and SVG output are
    /// unaffected.
    pub fn set_pdf_text(&mut self, mode: crate::pdf::PdfText) {
        self.pdf_text = mode;
    }

    /// Whether a glyph shown now may reach the PDF recorder as text.
    pub(crate) fn pdf_text_wanted(&self) -> bool {
        self.pdf_text == crate::pdf::PdfText::Text && self.pdf_wanted() && self.text_ink()
    }

    /// Whether the PDF recorder needs a new embedded charstring for `g`
    /// (#1026): PDF text is on, `g` is eligible, and its font has not seen
    /// the glyph. The show engine then builds one from its outline walk.
    pub(crate) fn pdf_would_build(&self, g: &crate::textrun::GlyphText) -> bool {
        self.pdf_text_wanted()
            && crate::textrun::pdf_eligible(g)
            && self
                .pdf
                .as_ref()
                .is_some_and(|p| p.would_build(g.fid, g.gid, g.ch))
    }

    pub(crate) fn pdf_wanted(&self) -> bool {
        self.pdf.is_some() && !self.painting_off()
    }

    pub(crate) fn pdf_image(
        &mut self,
        w: usize,
        h: usize,
        data: crate::pdf::ImageData,
        t: [f32; 6],
        interpolate: bool,
    ) {
        // A stencil paints the current colour, a pattern included (#1299);
        // a colour image's own samples need no colour.
        let ink = match (&data, self.ink()) {
            (crate::pdf::ImageData::Mask { .. }, Some(ink)) => ink,
            _ => crate::pattern::Ink::Rgb(self.paint_rgb()),
        };
        let comp = self.composite();
        let chain = self.state.clip.as_ref().map(|c| c.node.clone());
        if let Some(pdf) = &mut self.pdf {
            pdf.image(w, h, data, t, &ink, interpolate, comp, &chain);
        }
    }

    /// An imagemask painted with a pattern, for SVG (#1299): `png` is the
    /// stencil, opaque white where it paints, under the device transform
    /// `t` (source pixels to device space).
    pub(crate) fn svg_stencil(&mut self, png: &[u8], w: usize, h: usize, t: [f32; 6]) {
        let Some(ink) = self.ink() else {
            return;
        };
        let comp = self.composite();
        let chain = self.state.clip.as_ref().map(|c| c.node.clone());
        if let Some(svg) = &mut self.svg {
            svg.stencil(png, w, h, t, &ink, comp, &chain);
        }
    }

    pub(crate) fn svg_image(
        &mut self,
        png: &[u8],
        w: usize,
        h: usize,
        t: [f32; 6],
        interpolate: bool,
    ) {
        let comp = self.composite();
        let chain = self.state.clip.as_ref().map(|c| c.node.clone());
        if let Some(svg) = &mut self.svg {
            svg.image(png, w, h, t, interpolate, comp, &chain);
        }
    }

    /// Where a host raster of `w` x `h` pixels lands under the current
    /// transformation (#1407): its first row along the unit square's top
    /// edge, as `w h 8 [w 0 0 -h 0 h] image` has it. `None` when it paints
    /// nothing: `nulldevice` or a metrics-only run, a transformation that is
    /// singular or not finite, or a footprint wholly off the canvas (or the
    /// band's rows). In an uncoloured pattern's `PaintProc` it paints as
    /// `image` does: the tile keeps the raster's coverage and the pattern's
    /// colour replaces its own.
    ///
    /// The footprint is a polygon in device space, cut to a guard rectangle
    /// around the canvas because tiny-skia's anti-aliased fill panics on
    /// corners around 1e9 pixels away, and to the band's rows. A footprint
    /// that covers the canvas whole is the canvas's own rectangle: the
    /// corners of a placement scaled by 1e20 are too far apart for cutting
    /// their edges to be exact, but whether it covers is decided in the
    /// raster's own unit coordinates, where it is.
    pub(crate) fn plan_raster(&self, w: u32, h: u32) -> Option<RasterPlan> {
        if self.painting_off() {
            return None;
        }
        let ctm = self.state.ctm;
        let [a, b, c, d, e, f] = [ctm.sx, ctm.ky, ctm.kx, ctm.sy, ctm.tx, ctm.ty].map(f64::from);
        let det = a * d - b * c;
        if ![a, b, c, d, e, f, det].iter().all(|v| v.is_finite()) || det == 0.0 {
            return None;
        }
        // Raster pixels to the unit square, then to the device.
        let to_unit = Transform::from_row(1.0 / w as f32, 0.0, 0.0, -1.0 / h as f32, 0.0, 1.0);
        let t = ctm.pre_concat(to_unit);
        let (cw, ch) = (
            f64::from(self.pixmap.width()),
            f64::from(self.pixmap.height()),
        );
        let (mut top, mut bottom) = (0.0_f64, ch);
        if let Some((band_top, band_bottom)) = self.band_rows() {
            top = top.max(f64::from(band_top));
            bottom = bottom.min(f64::from(band_bottom));
        }
        if bottom <= top {
            return None;
        }
        // Whether the unit square covers the rectangle `r`: each corner's
        // unit coordinates, which stay accurate where its device ones do not.
        let unit_of = |x: f64, y: f64| {
            let (dx, dy) = (x - e, y - f);
            ((d * dx - c * dy) / det, (a * dy - b * dx) / det)
        };
        let inside = |(u, v): (f64, f64)| (0.0..=1.0).contains(&u) && (0.0..=1.0).contains(&v);
        let canvas = (-1.0, top - 1.0, cw + 1.0, bottom + 1.0);
        let corners = [
            (canvas.0, canvas.1),
            (canvas.2, canvas.1),
            (canvas.2, canvas.3),
            (canvas.0, canvas.3),
        ];
        let poly = if corners.iter().all(|&(x, y)| inside(unit_of(x, y))) {
            corners.to_vec()
        } else {
            let quad = [(0.0, 0.0), (1.0, 0.0), (1.0, 1.0), (0.0, 1.0)]
                .map(|(u, v)| (a * u + c * v + e, b * u + d * v + f));
            if quad.iter().any(|p| !p.0.is_finite() || !p.1.is_finite()) {
                return None;
            }
            let guard = (-cw, top - ch, 2.0 * cw, bottom + ch);
            let cut = clip_polygon(&quad, guard);
            // Under `--bands` only the band's rows: the fill then does the
            // work charged, and a pixel row's coverage is the same cut at its
            // edge as whole.
            let cut = if top > 0.0 || bottom < ch {
                clip_polygon(&cut, (guard.0, top, guard.2, bottom))
            } else {
                cut
            };
            cut.into_iter()
                .map(|(x, y)| (x.clamp(guard.0, guard.2), y.clamp(top - 1.0, bottom + 1.0)))
                .collect()
        };
        if poly.len() < 3 {
            return None;
        }
        let (mut bx0, mut by0, mut bx1, mut by1) = (f64::MAX, f64::MAX, f64::MIN, f64::MIN);
        for &(x, y) in &poly {
            bx0 = bx0.min(x);
            by0 = by0.min(y);
            bx1 = bx1.max(x);
            by1 = by1.max(y);
        }
        let (x0, x1) = (bx0.max(0.0).floor(), bx1.min(cw).ceil());
        let (y0, y1) = (by0.max(top).floor(), by1.min(bottom).ceil());
        if x1 <= x0 || y1 <= y0 {
            return None;
        }
        Some(RasterPlan {
            t,
            poly,
            rows: (y0 as u32, y1 as u32),
            area: ((x1 - x0) * (y1 - y0)) as u64,
        })
    }

    /// Paint a host raster where [`plan_raster`](Self::plan_raster) put it,
    /// with the current clip, alpha and blend mode, and record it for SVG
    /// and PDF output as an image (#1407). The caller has charged the work.
    ///
    /// `poll`, when there are limits or an interrupt flag to honour, is
    /// called between the heavy steps: after the copies the recorders need
    /// are made (and every [`POLL_PIXELS`] of them), and between strips of
    /// the fill. A refusal leaves the canvas and the recorders as they were:
    /// the recorders are written only after every copy is made.
    ///
    /// In an uncoloured pattern's `PaintProc` the canvas keeps the raster's
    /// coverage in the pattern's colour, so the recorders get a stencil of
    /// it: an SVG `<mask>` of its alpha, and in PDF an image mask (one bit
    /// a pixel, set where the alpha is at least half).
    pub(crate) fn place_raster(
        &mut self,
        src: &Pixmap,
        plan: &RasterPlan,
        smooth: bool,
        mut poll: Option<&mut dyn FnMut() -> Result<(), PsError>>,
    ) -> Result<(), PsError> {
        let look = |poll: &mut Option<&mut dyn FnMut() -> Result<(), PsError>>| match poll {
            Some(p) => p(),
            None => Ok(()),
        };
        let (w, h) = (src.width() as usize, src.height() as usize);
        let uncolored = self.capturing_uncolored();
        let t = [
            plan.t.sx, plan.t.ky, plan.t.kx, plan.t.sy, plan.t.tx, plan.t.ty,
        ];
        let rows_per_poll = (POLL_PIXELS / w).max(1);
        // The recorders' copies, made first and polled as they go.
        look(&mut poll)?;
        let mut svg_png = None;
        if self.svg_wanted() {
            let png = if uncolored {
                // White where the raster has coverage, alpha as the coverage.
                let mut cover = Pixmap::new(w as u32, h as u32).ok_or(PsError::Limitcheck)?;
                for (y, (row, from)) in cover
                    .pixels_mut()
                    .chunks_mut(w)
                    .zip(src.pixels().chunks(w))
                    .enumerate()
                {
                    if y % rows_per_poll == 0 {
                        look(&mut poll)?;
                    }
                    for (px, s) in row.iter_mut().zip(from) {
                        let a = s.alpha();
                        *px = tiny_skia::PremultipliedColorU8::from_rgba(a, a, a, a).unwrap_or(*px);
                    }
                }
                look(&mut poll)?;
                // An image embedded in an SVG, not a file pscat writes: no resolution to record.
                #[allow(clippy::disallowed_methods)]
                cover.encode_png()
            } else {
                // An image embedded in an SVG, not a file pscat writes: no resolution to record.
                #[allow(clippy::disallowed_methods)]
                src.encode_png()
            };
            look(&mut poll)?;
            svg_png = png.ok();
        }
        let mut pdf_data = None;
        if self.pdf_wanted() {
            if uncolored {
                // An image mask, a bit a pixel, rows padded to bytes.
                let row_bytes = w.div_ceil(8);
                let mut bits = vec![0u8; row_bytes * h];
                for (y, from) in src.pixels().chunks(w).enumerate() {
                    if y % rows_per_poll == 0 {
                        look(&mut poll)?;
                    }
                    for (x, s) in from.iter().enumerate() {
                        if s.alpha() >= 128 {
                            bits[y * row_bytes + x / 8] |= 0x80 >> (x % 8);
                        }
                    }
                }
                pdf_data = Some(crate::pdf::ImageData::Mask {
                    bits,
                    paint_ones: true,
                });
            } else {
                let mut rgb = Vec::with_capacity(w * h * 3);
                let mut alpha = Vec::with_capacity(w * h);
                for (y, from) in src.pixels().chunks(w).enumerate() {
                    if y % rows_per_poll == 0 {
                        look(&mut poll)?;
                    }
                    for px in from {
                        let c = px.demultiply();
                        rgb.extend_from_slice(&[c.red(), c.green(), c.blue()]);
                        alpha.push(c.alpha());
                    }
                }
                // An opaque raster needs no soft mask.
                pdf_data = Some(if alpha.iter().all(|&a| a == 255) {
                    crate::pdf::ImageData::Rgb(rgb)
                } else {
                    crate::pdf::ImageData::RgbA { rgb, alpha }
                });
            }
            look(&mut poll)?;
        }
        // Nothing has changed yet: from here the raster is committed.
        self.prepare_paint();
        if let Some(png) = svg_png {
            if uncolored {
                self.svg_stencil(&png, w, h, t);
            } else {
                self.svg_image(&png, w, h, t, smooth);
            }
        }
        if let Some(data) = pdf_data {
            self.pdf_image(w, h, data, t, smooth && !uncolored);
        }
        let comp = self.composite();
        let opacity = if comp.alpha.is_nan() { 0.0 } else { comp.alpha };
        let quality = if smooth {
            tiny_skia::FilterQuality::Bilinear
        } else {
            tiny_skia::FilterQuality::Nearest
        };
        let paint = Paint {
            shader: tiny_skia::Pattern::new(
                src.as_ref(),
                SpreadMode::Pad,
                quality,
                opacity,
                plan.t,
            ),
            blend_mode: comp.blend.to_skia(),
            anti_alias: true,
            // As `paint()`: the f32 pipeline, so a stack of faint layers
            // rounds as a fill's does (#731).
            force_hq_pipeline: true,
            ..Default::default()
        };
        let mask = self.clip_mask_data();
        // With limits to honour the fill goes strip by strip, a strip being a
        // whole number of pixel rows: a row's coverage is the same cut at its
        // edge as whole, so the pixels come out as one fill's.
        let (first, last) = plan.rows;
        let strip = if poll.is_some() {
            (POLL_PIXELS / self.pixmap.width().max(1) as usize).max(1) as u32
        } else {
            last - first
        };
        let mut y = first;
        while y < last {
            let end = y.saturating_add(strip).min(last);
            let part = if (y, end) == (first, last) {
                plan.poly.clone()
            } else {
                let guard = (-1e12, f64::from(y), 1e12, f64::from(end));
                clip_polygon(&plan.poly, guard)
            };
            if part.len() >= 3 {
                let mut pb = PathBuilder::new();
                for (i, &(px, py)) in part.iter().enumerate() {
                    if i == 0 {
                        pb.move_to(px as f32, py as f32);
                    } else {
                        pb.line_to(px as f32, py as f32);
                    }
                }
                pb.close();
                if let Some(path) = pb.finish() {
                    self.pixmap.fill_path(
                        &path,
                        &paint,
                        FillRule::Winding,
                        Transform::identity(),
                        mask.as_deref(),
                    );
                    self.dirty = true;
                }
            }
            y = end;
            if y < last {
                look(&mut poll)?;
            }
        }
        Ok(())
    }

    /// Reset everything `initgraphics` resets, per the PLRM: CTM,
    /// path, clip, color (black, DeviceGray), line parameters. Not the
    /// font — gs keeps it, and so do we — nor the `clipsave` stack (gs
    /// keeps that too: a `cliprestore` after `initgraphics` still gives
    /// back what `clipsave` saved).
    pub fn init_graphics(&mut self) {
        let font = self.state.font.take();
        let clip_stack = std::mem::take(&mut self.state.clip_stack);
        let stroke_adjust = self.state.stroke_adjust;
        let overprint = self.state.overprint;
        let transfer = self.state.transfer.take();
        let black_generation = self.state.black_generation.take();
        let undercolor_removal = self.state.undercolor_removal.take();
        let color_rendering = self.state.color_rendering.take();
        let halftone = self.state.halftone.take();
        // The device is not part of what initgraphics resets (#739): under
        // `nulldevice` the default matrix is identity and stays so.
        let null_device = self.state.null_device;
        self.state = GraphicsState {
            font,
            clip_stack,
            stroke_adjust,
            overprint,
            transfer,
            black_generation,
            undercolor_removal,
            color_rendering,
            halftone,
            null_device,
            ..Self::initial_state(self.base_ctm(), self.device.clone())
        };
    }

    /// Leave `nulldevice` for the page device: `setpagedevice` (#909). The
    /// `clipsave` entries stay, as in gs, unless `resized`: their masks
    /// were made for the old canvas, so a new size drops them.
    pub(crate) fn leave_null_device(&mut self, resized: bool) {
        self.state.null_device = false;
        if resized {
            self.state.clip_stack.clear();
        }
    }

    /// The graphics state a job starts in: the device CTM, black
    /// DeviceGray, default line parameters, no font, no clip, no current
    /// path and no `clipsave` entries. `grestore` and `grestoreall` with
    /// nothing saved come back to it (#505).
    fn initial_state(ctm: Transform, device: std::rc::Rc<PageDevice>) -> GraphicsState {
        GraphicsState {
            ctm,
            rgb: (0.0, 0.0, 0.0),
            cmyk: None,
            ink: None,
            spot: 0.0,
            devn: None,
            stroke_adjust: true,
            overprint: false,
            transfer: None,
            black_generation: None,
            undercolor_removal: None,
            color_rendering: None,
            halftone: None,
            smoothness: 0.02,
            alpha: 1.0,
            blend: BlendMode::Normal,
            colorspace: ColorSpace::Gray,
            line_width: 1.0,
            flatness: 1.0,
            line_cap: LineCap::Butt,
            line_join: LineJoin::Miter,
            miter_limit: 10.0,
            dash: None,
            font: None,
            path: PsPath::default(),
            clip: None,
            clip_stack: Vec::new(),
            null_device: false,
            device,
            pattern: None,
            rec_stamp: 0,
        }
    }

    // --- state ----------------------------------------------------------

    pub fn gsave(&mut self) {
        self.saved.push(self.state.clone());
        // The new level starts with no `clipsave` entries; the pushed copy
        // keeps them for the matching `grestore` (gs: case 2 in
        // notes/494-clipsave-cliprestore.md).
        self.state.clip_stack.clear();
    }

    /// How many `gsave`s haven't been matched by a `grestore` yet
    /// (issue #17's lint mode: a nonzero count at program end usually
    /// means a forgotten `grestore`).
    pub(crate) fn gsave_depth(&self) -> usize {
        self.saved.len()
    }

    /// Pop the newest `gsave`. For pscat's own paired `gsave`/`grestore`
    /// (`rectfill` and the like); the `grestore` operator is
    /// [`grestore_at`](Self::grestore_at). With nothing saved it does
    /// nothing.
    pub fn grestore(&mut self) {
        if let Some(s) = self.saved.pop() {
            self.state = s;
            self.sync_device();
        }
    }

    /// The `grestore` operator, matching Ghostscript (#505). `save_boundary`
    /// is the innermost `save`'s gsave depth and state. With no `gsave` open
    /// since that `save`, the state the `save` took comes back and nothing
    /// is popped, so a second `grestore` does the same again. With no
    /// `gsave` open and no `save` live, the job's initial state comes back.
    /// Either way the level starts with an empty `clipsave` stack (gs's
    /// `grestore` there ends in a fresh `gsave`), even though the `save`'s
    /// snapshot holds the entries made before it.
    pub(crate) fn grestore_at(&mut self, save_boundary: Option<(usize, &GraphicsState)>) {
        // An open transparency group is a boundary too (#1406).
        if let Some(g) = self.group_boundary(save_boundary.map(|b| b.0))
            && self.saved.len() <= g.depth
        {
            self.state = (*g.state).clone();
            self.state.clip_stack.clear();
            self.sync_device();
            return;
        }
        match save_boundary {
            Some((depth, state)) if self.saved.len() <= depth => {
                self.state = state.clone();
                self.state.clip_stack.clear();
            }
            _ => match self.saved.pop() {
                Some(s) => self.state = s,
                None => self.state = self.job_initial_state(),
            },
        }
        self.sync_device();
    }

    /// `grestoreall` with no save active: pop everything and come back to
    /// the job's initial state, as gs does (#505), not to the oldest
    /// `gsave`'s copy.
    /// The innermost transparency group open at this level (#1406), if it
    /// began after the innermost `save` (at gsave depth `save_depth`): its
    /// level and starting state, which `grestore` and `grestoreall` stop at.
    fn group_boundary(&self, save_depth: Option<usize>) -> Option<&Group> {
        let g = self.groups.last()?;
        (g.captures == self.captures.len() && save_depth.is_none_or(|d| g.depth > d)).then_some(g)
    }

    /// `grestoreall` inside a transparency group that began after the
    /// innermost `save` (#1406): back to the group's starting state, the
    /// group's level kept. False, doing nothing, outside one.
    pub(crate) fn grestore_all_in_group(&mut self, save_depth: Option<usize>) -> bool {
        let Some(g) = self.group_boundary(save_depth) else {
            return false;
        };
        let (depth, state) = (g.depth, (*g.state).clone());
        self.saved.truncate(depth);
        self.state = state;
        self.sync_device();
        true
    }

    pub(crate) fn grestore_all_bottom(&mut self) {
        self.saved.clear();
        self.state = self.job_initial_state();
        self.sync_device();
    }

    /// The current colour as the device is driven with it: the colour the
    /// program set, through the transfer function if one is set (#1267).
    /// Every place a colour is painted or recorded reads this, never
    /// `state.rgb` (the colour as set, which the readbacks give).
    #[inline]
    pub(crate) fn paint_rgb(&self) -> (f32, f32, f32) {
        let rgb = self.state.ink.unwrap_or(self.state.rgb);
        match &self.state.transfer {
            None => rgb,
            Some(t) => t.apply(rgb),
        }
    }

    /// The transfer function in force, `None` for the initial identity.
    pub(crate) fn transfer(&self) -> Option<&std::rc::Rc<crate::transfer::Transfer>> {
        self.state.transfer.as_ref()
    }

    /// The black-generation function in force (#1269), `None` for `{pop 0}`.
    pub(crate) fn black_generation(&self) -> Option<&std::rc::Rc<crate::transfer::Table>> {
        self.state.black_generation.as_ref()
    }

    /// The undercolor-removal function in force (#1269), `None` for `{pop 0}`.
    pub(crate) fn undercolor_removal(&self) -> Option<&std::rc::Rc<crate::transfer::Table>> {
        self.state.undercolor_removal.as_ref()
    }

    /// `setblackgeneration` once its procedure is sampled.
    pub(crate) fn set_black_generation(&mut self, t: std::rc::Rc<crate::transfer::Table>) {
        self.state.black_generation = Some(t);
    }

    /// `setundercolorremoval` once its procedure is sampled.
    pub(crate) fn set_undercolor_removal(&mut self, t: std::rc::Rc<crate::transfer::Table>) {
        self.state.undercolor_removal = Some(t);
    }

    /// The colour rendering dictionary `setcolorrendering` set (#1269).
    pub(crate) fn color_rendering(&self) -> Option<&crate::object::Object> {
        self.state.color_rendering.as_ref()
    }

    pub(crate) fn set_color_rendering(&mut self, crd: crate::object::Object) {
        self.state.color_rendering = Some(crd);
    }

    /// The screen or halftone in force (#1268), `None` for the device default.
    pub(crate) fn halftone(&self) -> Option<&std::rc::Rc<crate::screen::Halftone>> {
        self.state.halftone.as_ref()
    }

    /// `setscreen`, `setcolorscreen` and `sethalftone` once their spot
    /// functions have been sampled; `setpagedevice` passes `None`.
    /// How DeviceCMYK colours become RGB (#1717).
    pub fn cmyk_model(&self) -> crate::cmyk::CmykModel {
        self.device.cmyk
    }

    /// Choose how DeviceCMYK colours become RGB (#1717), before the program
    /// runs (`--cmyk`): it describes the device the job starts on. A program
    /// chooses with `UseFastColor`, which installs a new device. Called
    /// mid-job it leaves the current colour and the colour spaces already
    /// made converting as they did.
    pub fn set_cmyk_model(&mut self, model: crate::cmyk::CmykModel) {
        self.describe_device(|d| d.cmyk = model);
    }

    pub(crate) fn set_halftone(&mut self, h: Option<std::rc::Rc<crate::screen::Halftone>>) {
        self.state.halftone = h;
    }

    /// The device resolution in dots per inch, read from the default matrix as
    /// a program reads it (`72 0 matrix defaultmatrix dtransform`): the
    /// default screen and the number of cells a spot function is sampled at
    /// follow it (#1268).
    pub(crate) fn device_dpi(&self) -> f64 {
        let m = self.base_ctm();
        // The matrix is f32: round off the noise, so 150 dpi is not 149.9999
        // on the far side of a threshold.
        (crate::fmath::hypot(f64::from(m.sx), f64::from(m.ky)) * 72.0 * 100.0).round() / 100.0
    }

    /// `settransfer`/`setcolortransfer` once their procedures are sampled.
    pub(crate) fn set_transfer(&mut self, t: std::rc::Rc<crate::transfer::Transfer>) {
        self.state.transfer = Some(t);
    }

    pub fn set_rgb(&mut self, r: f64, g: f64, b: f64) {
        self.state.rgb = (clamp01(r), clamp01(g), clamp01(b));
        self.state.cmyk = None;
        self.state.ink = None;
    }

    /// Record the Indexed index or Separation tint (`currentcolor`, #513).
    pub(crate) fn set_spot(&mut self, v: f64) {
        self.state.spot = v as f32;
    }

    /// The Indexed index or Separation tint last set.
    pub(crate) fn spot(&self) -> f32 {
        self.state.spot
    }

    /// Record the DeviceN components `setcolor` set (#1275).
    pub(crate) fn set_devn(&mut self, comps: std::rc::Rc<[f32]>) {
        self.state.devn = Some(comps);
    }

    /// The DeviceN components last set.
    pub(crate) fn devn(&self) -> Option<&std::rc::Rc<[f32]>> {
        self.state.devn.as_ref()
    }

    /// Record the native CMYK components of the current colour without
    /// changing what paints (`setcolorspace /DeviceCMYK`, an Indexed entry
    /// in a CMYK base: #513).
    pub(crate) fn set_native_cmyk(&mut self, cmyk: [f32; 4]) {
        self.state.cmyk = Some(cmyk);
    }

    /// Make entry `idx` of an Indexed `table` the current colour (#1717):
    /// the formula's RGB to read back, as gs reads it, and the table's own
    /// conversion to paint when that is the ink model.
    pub(crate) fn set_indexed(&mut self, table: &IndexedTable, idx: usize) {
        let (r, g, b) = table.rgb_at_by(idx, crate::cmyk::CmykModel::Formula);
        self.set_rgb(f64::from(r), f64::from(g), f64::from(b));
        if let Some(cmyk) = table.cmyk_at(idx) {
            self.set_native_cmyk(cmyk);
        }
        if table.cmyk == crate::cmyk::CmykModel::Ink && table.device_ncomp() == 4 {
            self.state.ink = Some(table.rgb_at(idx));
        }
    }

    /// Set the colour space. Any space, a pattern space included, starts
    /// with no pattern: in a pattern space that is the null pattern.
    pub(crate) fn set_colorspace(&mut self, cs: ColorSpace) {
        self.state.colorspace = cs;
        self.state.pattern = None;
    }

    /// The pattern a `/Pattern` space's `setcolor` chose (#1038).
    pub(crate) fn set_pattern(&mut self, p: PatternColor) {
        self.state.pattern = Some(p);
    }

    /// The pattern of the current colour, if it is one.
    pub(crate) fn pattern(&self) -> Option<&PatternColor> {
        self.state.pattern.as_ref()
    }

    /// The current colour's pattern when its `PaintProc` has not run yet
    /// (#1341): what a marking operator has to run before it paints.
    pub(crate) fn pending_pattern(
        &self,
    ) -> Option<(
        std::rc::Rc<crate::pattern::LazyPattern>,
        crate::object::Object,
    )> {
        if !matches!(self.state.colorspace, ColorSpace::Pattern { .. }) {
            return None;
        }
        let p = self.state.pattern.as_ref()?;
        // A shading pattern (#1298) has no `PaintProc`.
        let crate::pattern::PatternRef::Tile(lazy) = &p.pattern else {
            return None;
        };
        lazy.tile()
            .is_none()
            .then(|| (lazy.clone(), p.dict.clone()))
    }

    pub fn line_cap(&self) -> i64 {
        match self.state.line_cap {
            LineCap::Butt => 0,
            LineCap::Round => 1,
            LineCap::Square => 2,
        }
    }

    pub fn line_join(&self) -> i64 {
        match self.state.line_join {
            LineJoin::Miter => 0,
            LineJoin::Round => 1,
            LineJoin::Bevel => 2,
            // Never set by `setlinejoin`; only internal stroking uses it.
            LineJoin::MiterClip => 0,
        }
    }

    pub fn miter_limit(&self) -> f64 {
        f64::from(self.state.miter_limit)
    }

    pub fn set_line_width(&mut self, w: f64) {
        self.state.line_width = w.abs();
    }

    pub fn set_line_cap(&mut self, n: i64) -> Result<(), PsError> {
        self.state.line_cap = match n {
            0 => LineCap::Butt,
            1 => LineCap::Round,
            2 => LineCap::Square,
            _ => return Err(PsError::Rangecheck),
        };
        Ok(())
    }

    pub fn set_line_join(&mut self, n: i64) -> Result<(), PsError> {
        self.state.line_join = match n {
            0 => LineJoin::Miter,
            1 => LineJoin::Round,
            2 => LineJoin::Bevel,
            _ => return Err(PsError::Rangecheck),
        };
        Ok(())
    }

    pub fn set_miter_limit(&mut self, limit: f64) -> Result<(), PsError> {
        if limit.is_nan() || limit < 1.0 {
            return Err(PsError::Rangecheck);
        }
        // Past `f32` it is the biggest `f32` (a miter limit that nothing
        // exceeds), not `inf`, which the SVG and PDF would write as it is.
        self.state.miter_limit = limit.min(f64::from(f32::MAX)) as f32;
        Ok(())
    }

    /// Empty pattern = solid. Rangecheck on negatives or an all-zero
    /// pattern, per the PLRM.
    pub fn set_dash(&mut self, pattern: Vec<f64>, phase: f64) -> Result<(), PsError> {
        if pattern.is_empty() {
            self.state.dash = None;
            return Ok(());
        }
        if pattern.iter().any(|d| *d < 0.0) || pattern.iter().all(|d| *d == 0.0) {
            return Err(PsError::Rangecheck);
        }
        // A NaN or an infinite length or phase is no dash at all (#1522): the
        // stroker would drop the dash, and the SVG and PDF would write it.
        if !phase.is_finite() || pattern.iter().any(|d| !d.is_finite()) {
            return Err(PsError::Rangecheck);
        }
        self.state.dash = Some((pattern, phase));
        Ok(())
    }

    pub fn current_dash(&self) -> (Vec<f64>, f64) {
        match &self.state.dash {
            Some((p, ph)) => (p.clone(), *ph),
            None => (Vec::new(), 0.0),
        }
    }

    // --- text -------------------------------------------------------------

    pub fn set_font(&mut self, f: FontState) {
        self.state.font = Some(f);
    }

    /// The raw device-space current point — the show engine works in
    /// device space throughout (see `src/font.rs`).
    pub(crate) fn device_current_point(&self) -> Option<DevPoint> {
        self.state.path.current()
    }

    /// Advance the current point without touching the rest of the path —
    /// how `show` leaves the pen after the last glyph.
    pub(crate) fn move_to_device(&mut self, p: DevPoint) {
        self.state.path.move_to(p);
    }

    /// [`move_to_device`](Self::move_to_device) for `charpath`, which builds
    /// the path: a pen that leaves the `setbbox` box is a `rangecheck`, as in
    /// gs (#1264), where the glyph outlines themselves are not looked at.
    pub(crate) fn move_to_device_checked(&mut self, p: DevPoint) -> Result<(), PsError> {
        if !self.state.path.bbox_allows(p) {
            return Err(PsError::Rangecheck);
        }
        self.state.path.move_to(p);
        Ok(())
    }

    /// Whether `rectfill` or `rectstroke` of `rects` takes a path the way gs
    /// does (#1264): gs appends the rectangles to the current path itself,
    /// without a path of its own, when that path is empty and the call cannot
    /// be a plain rectangle fill (`rectstroke` always, `rectfill` under a CTM
    /// that is not rectilinear). The `setbbox` box then applies to every
    /// corner, a corner outside it is a `rangecheck`, and the box is gone
    /// after, whatever came of the call. With a current path, or with no box,
    /// or for a plain rectangle fill, nothing of the sort happens. Gives
    /// `true` when the box is in play, for the operator to
    /// [`forget_bbox`](Self::forget_bbox) when it has succeeded; an error
    /// forgets it here. The corners are looked at under the limits, a step per
    /// 256 rectangles.
    pub(crate) fn rects_in_box(
        &mut self,
        rects: &[[f64; 4]],
        always: bool,
        probe: &crate::limits::LimitProbe,
        scanned: &mut u64,
    ) -> Result<bool, PsError> {
        let m = self.state.ctm;
        // gs tests for exact zeros. A quarter turn leaves two off-diagonal
        // entries of rounding noise here (`90 rotate` a cosine of 4e-8, 360 of
        // 2e-7: `fmath::rotation` is single precision), where gs has exact
        // zeros, so a pair counts as zero when both are exactly zero or both
        // are noise, not when one is: a shear of 5e-7, 1e-6 or 1e-9 is not
        // rectilinear, in gs or here.
        let scale = m.sx.abs().max(m.sy.abs()).max(m.kx.abs()).max(m.ky.abs());
        let zero = |a: f32, b: f32| {
            (a == 0.0 && b == 0.0) || (a != 0.0 && b != 0.0 && a.abs().max(b.abs()) <= 3e-7 * scale)
        };
        let rectilinear = zero(m.kx, m.ky) || zero(m.sx, m.sy);
        if !self.state.path.segs.is_empty()
            || self.state.path.bbox.is_none()
            || (!always && rectilinear)
        {
            return Ok(false);
        }
        for (i, &[x, y, w, h]) in rects.iter().enumerate() {
            // The rectangles looked at so far, for the operator to charge
            // whether or not the call goes on (a caught `rangecheck` in a
            // loop is charged as well, Codex round 1 on PR #1520).
            *scanned = (i + 1) as u64;
            if i % 256 == 255 {
                probe.check((i / 256) as u64)?;
            }
            for (cx, cy) in [(x, y), (x + w, y), (x + w, y + h), (x, y + h)] {
                if !self.state.path.bbox_allows(self.user_to_device(cx, cy)) {
                    // A call over its budget is refused as that, not as the
                    // `rangecheck`, and leaves the box.
                    probe.check(*scanned / 256)?;
                    self.state.path.bbox = None;
                    return Err(PsError::Rangecheck);
                }
            }
        }
        probe.check((rects.len() / 256) as u64)?;
        Ok(true)
    }

    /// Forget the `setbbox` box (what `newpath` does).
    pub(crate) fn forget_bbox(&mut self) {
        self.state.path.bbox = None;
    }

    /// Fill a free-standing path (a glyph outline) with the current
    /// paint and clip, leaving the current path alone. TrueType outlines
    /// are wound for nonzero filling.
    ///
    /// Under the limits (#1332): `probe` is looked at, and the work (the
    /// rasteriser's, and the layout of a fractional TilingType 2 pattern's
    /// cells) is added to `work` for the operator to charge. A limit stops
    /// the glyph before anything is painted or recorded.
    pub(crate) fn fill_path_direct(
        &mut self,
        path: &PsPath,
        probe: &crate::limits::LimitProbe,
        work: &mut u64,
    ) -> Result<(), PsError> {
        if self.painting_off() {
            return Ok(());
        }
        let Some(ink) = self.ink() else {
            return Ok(());
        };
        if let Some(p) = path.to_skia() {
            *work =
                work.saturating_add(self.fill_coverage_limited(&p, FillRule::Winding, probe)?);
            let comp = self.composite();
            if self.svg.is_some() {
                let d = path.to_svg_data();
                let chain = self.state.clip.as_ref().map(|c| c.node.clone());
                if let Some(svg) = &mut self.svg {
                    svg.fill(&d, FillRule::Winding, &ink, comp, &chain);
                }
            }
            if self.pdf.is_some() {
                let chain = self.state.clip.as_ref().map(|c| c.node.clone());
                if let Some(pdf) = &mut self.pdf {
                    pdf.fill(path, FillRule::Winding, &ink, comp, &chain);
                }
            }
            self.dirty = true;
            self.note_glyph_ink(path);
        }
        Ok(())
    }

    /// [`fill_path_direct`](Self::fill_path_direct) in a colour of its own,
    /// not the current one: a colour emoji's layer (#1425). `alpha`
    /// multiplies the current alpha; the blend mode and clip are the
    /// state's. The current colour (and colour space, pattern and CMYK
    /// record) is put back before the result is returned, error or not.
    pub(crate) fn fill_path_rgb(
        &mut self,
        path: &PsPath,
        rgb: (f32, f32, f32),
        alpha: f32,
        probe: &crate::limits::LimitProbe,
        work: &mut u64,
    ) -> Result<(), PsError> {
        // A colour glyph shown in a Separation `/None` colour marks nothing,
        // as every other mark there (#1638).
        if self.marks_nothing() {
            return Ok(());
        }
        let rgb0 = std::mem::replace(&mut self.state.rgb, rgb);
        let cs0 = std::mem::replace(&mut self.state.colorspace, ColorSpace::Rgb);
        let pattern0 = self.state.pattern.take();
        let cmyk0 = self.state.cmyk.take();
        let ink0 = self.state.ink.take();
        let alpha0 = self.state.alpha;
        self.state.alpha = alpha0 * alpha.clamp(0.0, 1.0);
        let r = self.fill_path_direct(path, probe, work);
        self.state.rgb = rgb0;
        self.state.colorspace = cs0;
        self.state.pattern = pattern0;
        self.state.cmyk = cmyk0;
        self.state.ink = ink0;
        self.state.alpha = alpha0;
        r
    }

    /// [`fill_path_direct`](Self::fill_path_direct) for a glyph that a
    /// vector recorder may take as text: SVG (#1119) and PDF (#1193) each
    /// decide on their own (`textrun::svg_eligible`, `pdf_eligible`) and
    /// get the character or the outline; the raster always gets the
    /// outline. `path` may be empty (a space), which paints nothing but
    /// still places a character in the text.
    ///
    /// `built` is the embedded charstring the show engine made for a glyph
    /// the PDF font did not hold yet ([`pdf_would_build`](Self::pdf_would_build)),
    /// from the same outline walk as `path` (#1026).
    pub(crate) fn paint_glyph(
        &mut self,
        path: &PsPath,
        text: &crate::textrun::GlyphText,
        face: &ttf_parser::Face,
        built: crate::pdf_font::Built,
        probe: &crate::limits::LimitProbe,
        work: &mut u64,
    ) -> Result<(), PsError> {
        let svg_text =
            Some(text).filter(|g| self.svg_text_wanted() && crate::textrun::svg_eligible(g));
        let pdf_text =
            Some(text).filter(|g| self.pdf_text_wanted() && crate::textrun::pdf_eligible(g));
        if svg_text.is_none() && pdf_text.is_none() {
            if !path.is_empty() {
                self.fill_path_direct(path, probe, work)?;
            }
            return Ok(());
        }
        // Text is written in a colour (`svg_text_wanted`/`pdf_text_wanted`
        // turn it off under a pattern), so this ink is always one.
        let ink = crate::pattern::Ink::Rgb(self.paint_rgb());
        let skia = path.to_skia();
        if skia.is_none() && self.pending_erase {
            // A blank glyph opening a page would otherwise land on the old
            // page's SVG body, which the erase is about to clear, or start
            // a page that has no art. It draws nothing, so drop it.
            return Ok(());
        }
        if let Some(p) = &skia {
            // Text is written in a colour, so no pattern layout is made;
            // the rasteriser's own work is still held against the limits.
            *work = work.saturating_add(self.fill_coverage_limited(p, FillRule::Winding, probe)?);
        }
        let comp = self.composite();
        let rgb = self.paint_rgb();
        let chain = self.state.clip.as_ref().map(|c| c.node.clone());
        if let Some(svg) = &mut self.svg {
            match svg_text {
                Some(g) => svg.glyph(g, rgb, comp, &chain),
                None if skia.is_some() => {
                    svg.fill(&path.to_svg_data(), FillRule::Winding, &ink, comp, &chain)
                }
                None => {}
            }
        }
        if let Some(pdf) = &mut self.pdf {
            match pdf_text {
                // A glyph the font writer refuses keeps its outline. A new
                // glyph's charstring is charged as work, a step per KiB or
                // part of one (#1026): whole KiB, so the show's per-glyph
                // rounding down never drops it.
                Some(g) => match pdf.glyph(
                    g,
                    face,
                    self.document_fonts.font_name(g.fid),
                    built,
                    rgb,
                    comp,
                    &chain,
                ) {
                    Some(built) => {
                        let kib = built.div_ceil(1024) as u64;
                        *work = work.saturating_add(kib.saturating_mul(1024));
                    }
                    None if skia.is_some() => {
                        pdf.fill(path, FillRule::Winding, &ink, comp, &chain);
                    }
                    None => {}
                },
                None if skia.is_some() => pdf.fill(path, FillRule::Winding, &ink, comp, &chain),
                None => {}
            }
        }
        if skia.is_some() {
            self.dirty = true;
            self.note_glyph_ink(path);
        }
        Ok(())
    }

    /// Splice a glyph outline into the current path (`charpath`), under the limits
    /// (#1425, Codex round 1): the current path's growth is held against the
    /// memory cap before it is made (a `charpath` of a million glyphs grew
    /// it far past `--max-memory`), and the bytes appended are added to
    /// `work`, charged as a step per KiB.
    pub(crate) fn append_path_limited(
        &mut self,
        path: &PsPath,
        probe: &crate::limits::LimitProbe,
        work: &mut u64,
    ) -> Result<(), PsError> {
        // The heap's growth so far (the path's capacity included, however
        // it grew) plus this glyph's segments, against the cap, every time:
        // `advance`'s moveto often grows the Vec first, so a check only at
        // a reallocation here would rarely run.
        let bytes = path.segs.len().saturating_mul(std::mem::size_of::<Seg>());
        probe.check_alloc(bytes)?;
        *work = work.saturating_add(bytes as u64);
        // The outline is not held to a `setbbox` box, nor is it in gs: only
        // the pen's move to the next glyph is (`move_to_device_checked`).
        self.state.path.extend_from(path);
        Ok(())
    }

    /// Remember where the gsave stack is and what the state was, so a Type 3
    /// glyph (or a `save`) can be sealed off no matter what the procedure
    /// does (unbalanced gsave/grestore included).
    pub(crate) fn glyph_snapshot(&self) -> (usize, Box<GraphicsState>) {
        (self.saved.len(), Box::new(self.state.clone()))
    }

    /// Open a Type 3 glyph context: [`glyph_snapshot`](Self::glyph_snapshot)
    /// plus a `gsave` level, because Ghostscript runs a `BuildChar` or
    /// `BuildGlyph` inside a `gsave` (#500). The level starts with no
    /// `clipsave` entries, so a `cliprestore` with none of its own gives
    /// back the clip at `show`, and an unmatched `grestore` gives back the
    /// state at `show`. [`restore_glyph_snapshot`](Self::restore_glyph_snapshot)
    /// still seals the glyph, whatever the procedure did to the stack.
    pub(crate) fn glyph_enter(&mut self) -> (usize, Box<GraphicsState>) {
        let snapshot = self.glyph_snapshot();
        self.gsave();
        snapshot
    }

    pub(crate) fn restore_glyph_snapshot(&mut self, depth: usize, state: Box<GraphicsState>) {
        // A `restore`, or the end of a glyph, unwinds past a group opened
        // since: it ends there (#1406), its marks kept.
        while self
            .groups
            .last()
            .is_some_and(|g| g.depth > depth && g.captures == self.captures.len())
        {
            self.finish_group_uncharged(false);
        }
        self.saved.truncate(depth);
        self.state = *state;
        self.sync_device();
    }

    // --- patterns (#1038) -------------------------------------------------

    /// Refuse `bytes` more than `--max-memory` leaves room for.
    fn budget_allows(&mut self, bytes: usize) -> Result<(), PsError> {
        if self.mem_budget.exceeded_by(bytes) {
            self.mem_refused = true;
            return Err(PsError::MemoryExceeded);
        }
        Ok(())
    }

    /// `makepattern` (#1038, #1341): the tile's geometry is checked now,
    /// as gs checks the dictionary, and the pattern kept to run its
    /// `PaintProc` at first use, in the state and context it was made in.
    pub(crate) fn make_pattern(
        &mut self,
        spec: crate::pattern::TileSpec,
        proc_: crate::object::Object,
    ) -> Result<std::rc::Rc<crate::pattern::LazyPattern>, PsError> {
        let geom = crate::pattern::geometry(&spec)?;
        crate::pattern::check_fold(&geom)?;
        self.next_capture += 1;
        let origin = crate::pattern::Origin {
            context: self.context(),
            to_gs: self
                .captures
                .last()
                .map_or(Transform::identity(), |c| c.to_gs),
            to_default: self.pattern_default_space(),
        };
        // The `PaintProc` starts with no path, so none is kept (a large
        // current path would be copied for every pattern made).
        let mut made_in = self.state.clone();
        made_in.path = PsPath::default();
        Ok(std::rc::Rc::new(crate::pattern::LazyPattern::new(
            self.next_capture,
            spec,
            proc_,
            origin,
            Box::new(made_in),
        )))
    }

    /// Start capturing a tiling pattern's tile (its first use, #1038,
    /// #1341): from here until [`end_pattern`](Self::end_pattern) (or
    /// [`abort_pattern`](Self::abort_pattern)) every mark goes to a
    /// tile-sized canvas, a fresh SVG recorder and an empty PDF content
    /// stream instead of the page. The state is the one `makepattern` had,
    /// inside a `gsave` as for a Type 3 glyph, with the CTM the tile's
    /// capture matrix, no path, and the clip the pattern's `/BBox`.
    pub(crate) fn begin_pattern(
        &mut self,
        lazy: &crate::pattern::LazyPattern,
    ) -> Result<(), PsError> {
        self.refuse_recording(paint_record::Refusal::Pattern);
        let spec = lazy.spec.clone();
        let origin = lazy.origin;
        let geom = crate::pattern::geometry(&spec)?;
        crate::pattern::check_fold(&geom)?;
        let (cw, ch) = geom.content;
        if self.captures.len() >= crate::pattern::MAX_CAPTURE_DEPTH {
            return Err(PsError::ExecStackOverflow);
        }
        let open: u64 = self
            .captures
            .iter()
            .map(|c| crate::pattern::tile_pixels(&c.geom))
            .sum();
        if open + crate::pattern::tile_pixels(&geom) > crate::pattern::MAX_NESTED_PIXELS {
            return Err(PsError::Limitcheck);
        }
        self.budget_allows(crate::pattern::cell_bytes(&geom, true))?;
        let content = Pixmap::new(cw, ch).ok_or(PsError::Limitcheck)?;
        let to_gs = crate::pattern::capture_to_gs(&spec, &geom, origin.to_gs);
        let id = lazy.id;
        let context = origin.context;
        let svg = if self.svg.is_some() {
            let rec = crate::svg::SvgRecorder::capture(cw, ch, format!("t{id}_"), spec.uncolored);
            self.svg.replace(Box::new(rec))
        } else {
            None
        };
        let pdf = self
            .pdf
            .as_mut()
            .map(|p| p.begin_capture(spec.uncolored, geom.capture, spec.bbox));
        let uncolored = spec.uncolored;
        let snapshot = self.glyph_enter();
        let page = std::mem::replace(&mut self.pixmap, content);
        let bbox = spec.bbox;
        self.captures.push(crate::pattern::Capture {
            id,
            context,
            spec,
            geom,
            page,
            svg,
            pdf,
            pending_erase: std::mem::take(&mut self.pending_erase),
            painted_since_page: std::mem::take(&mut self.painted_since_page),
            dirty: self.dirty,
            band: self.band.take(),
            suppress_paint: std::mem::take(&mut self.suppress_paint),
            coverage: self.coverage.take(),
            snapshot,
            to_gs,
            origin,
        });
        // The coverage mask the first fill in the cell makes, made now
        // (#1505): `cell_bytes` held its room against the cap above, and made
        // here it is in the heap every check inside the `PaintProc` reads, so
        // the `PaintProc` cannot take the room before the fill needs it. A
        // zeroed mask, as the fill would have made; it costs no work, the
        // allocator hands out zeroed pages.
        self.coverage = tiny_skia::Mask::new(cw, ch);
        // The state `makepattern` had, not this use's (gs). The device and
        // the `clipsave` stack belong to the page being painted: a state
        // of another device would resize the canvas under the capture at
        // the first `grestore`.
        if let Some(mut made) = lazy.run_state() {
            made.device = self.state.device.clone();
            made.clip_stack = Vec::new();
            self.state = *made;
        }
        self.state.ctm = geom.capture;
        self.state.path = PsPath::default();
        self.state.clip = None;
        self.state.null_device = false;
        // An uncoloured cell is coverage only, so it paints in solid ink
        // whatever colour space `makepattern` ran in: a pattern space
        // inherited here would paint nothing (the null pattern, or a
        // pattern of another context), as gs does not.
        if uncolored {
            self.set_colorspace(ColorSpace::Gray);
            self.set_rgb(0.0, 0.0, 0.0);
        }
        let [x0, y0, x1, y1] = bbox;
        self.moveto(x0, y0);
        let clipped = self
            .lineto(x1, y0)
            .and_then(|()| self.lineto(x1, y1))
            .and_then(|()| self.lineto(x0, y1))
            .and_then(|()| {
                self.closepath();
                self.clip(FillRule::Winding)
            });
        self.newpath();
        if let Err(e) = clipped {
            self.abort_pattern();
            return Err(e);
        }
        self.snap_clip_to_pixels();
        Ok(())
    }

    /// Make the `/BBox` clip's mask whole pixels (#1375). The capture
    /// canvas is the `/BBox`'s pixel footprint, so its edge pixels are the
    /// tile's own: a shape that ends where the `/BBox` ends must paint
    /// them once. With the clip anti-aliased as well, an edge 0.65 into a
    /// pixel counted twice (the clip's 0.75 samples x the shape's 0.65 =
    /// 0.49, where the page paints 0.65), and a shape running past the
    /// `/BBox` was cut at a fraction of its edge pixel. gs's cells are
    /// aliased and paint the edge pixel solid; this keeps the shape's own
    /// anti-aliasing. Only the clip's mask changes: its path, which `clippath`
    /// and the exporters read, stays the `/BBox`. The work is the rectangle's
    /// perimeter (at most 2 x 16384 pixels a side), on the mask `clip`
    /// just made: bounded and allocation-free, whatever the `/BBox`.
    fn snap_clip_to_pixels(&mut self) {
        let [x0, y0, x1, y1] = match self.captures.last() {
            Some(c) => c.spec.bbox,
            None => return,
        };
        let m = self.state.ctm;
        let corners = [(x0, y0), (x1, y0), (x0, y1), (x1, y1)].map(|(x, y)| {
            let (x, y) = (x as f32, y as f32);
            (m.sx * x + m.kx * y + m.tx, m.ky * x + m.sy * y + m.ty)
        });
        let lo = |f: fn(&(f32, f32)) -> f32| corners.iter().map(f).fold(f32::INFINITY, f32::min);
        let hi =
            |f: fn(&(f32, f32)) -> f32| corners.iter().map(f).fold(f32::NEG_INFINITY, f32::max);
        // An edge within rounding noise of a pixel boundary is on it.
        const NOISE: f32 = 1e-3;
        let (w, h) = (
            i64::from(self.pixmap.width()),
            i64::from(self.pixmap.height()),
        );
        // Outward to whole pixels, inside the canvas. A footprint narrower
        // than the noise guard would collapse to nothing; it is still
        // non-empty (`hi > lo`), so it keeps the pixels it touches rather
        // than being left to the anti-aliased mask (#1470).
        let span = |lo: f32, hi: f32, limit: i64| -> (i64, i64) {
            let (a, b) = ((lo + NOISE).floor(), (hi - NOISE).ceil());
            let (a, b) = if a < b || hi <= lo {
                (a, b)
            } else {
                (lo.floor(), hi.ceil())
            };
            ((a as i64).clamp(0, limit), (b as i64).clamp(0, limit))
        };
        let (ix0, ix1) = span(lo(|c| c.0), hi(|c| c.0), w);
        let (iy0, iy1) = span(lo(|c| c.1), hi(|c| c.1), h);
        if ix0 >= ix1 || iy0 >= iy1 {
            return;
        }
        let Some(clip) = self.state.clip.as_mut() else {
            return;
        };
        let Some(mask) = std::rc::Rc::get_mut(&mut clip.mask) else {
            return;
        };
        // The mask changes below: a shape worked out for it is stale. The
        // clip was made one call ago, so its cache is this state's alone.
        if let Some(shape) = std::rc::Rc::get_mut(&mut clip.shape) {
            shape.take();
        }
        let stride = w as usize;
        let data = mask.data_mut();
        for y in [iy0, iy1 - 1] {
            data[y as usize * stride + ix0 as usize..y as usize * stride + ix1 as usize].fill(255);
        }
        for y in iy0..iy1 {
            data[y as usize * stride + ix0 as usize] = 255;
            data[y as usize * stride + ix1 as usize - 1] = 255;
        }
    }

    /// Put back what the innermost capture swapped out; its canvas, SVG
    /// recorder and PDF state come back to the caller.
    fn leave_capture(
        &mut self,
    ) -> (
        crate::pattern::Capture,
        Pixmap,
        Option<Box<crate::svg::SvgRecorder>>,
    ) {
        // Groups the `PaintProc` left open end on its canvas, before that
        // canvas is swapped back out (#1406).
        let level = self.captures.len();
        while self.groups.last().is_some_and(|g| g.captures == level) {
            self.finish_group_uncharged(false);
        }
        let mut cap = self.captures.pop().expect("a pattern capture is open");
        let content = std::mem::replace(
            &mut self.pixmap,
            std::mem::replace(&mut cap.page, Pixmap::new(1, 1).expect("1x1")),
        );
        let svg = match cap.svg.take() {
            Some(page) => self.svg.replace(page),
            None => None,
        };
        self.pending_erase = cap.pending_erase;
        self.painted_since_page = cap.painted_since_page;
        self.dirty = cap.dirty;
        self.band = cap.band;
        self.suppress_paint = cap.suppress_paint;
        self.coverage = cap.coverage.take();
        let (depth, state) =
            std::mem::replace(&mut cap.snapshot, (0, Box::new(self.state.clone())));
        self.restore_glyph_snapshot(depth, state);
        (cap, content, svg)
    }

    /// The `PaintProc` returned: make the tile from what it painted.
    ///
    /// The period (and a lattice's oriented cell) are made now, after the
    /// `PaintProc` has grown the heap since `begin_pattern` looked at it
    /// (#1477): the heap is looked at again before they are, while the
    /// capture is still open, and a refusal unwinds it as an error in the
    /// `PaintProc` does, so the page, the SVG and the PDF are as they were
    /// and the pattern runs again at its next use.
    pub(crate) fn end_pattern(
        &mut self,
    ) -> Result<std::rc::Rc<crate::pattern::PatternTile>, PsError> {
        let bytes = self
            .captures
            .last()
            .map(|cap| crate::pattern::cell_bytes(&cap.geom, false));
        if let Some(bytes) = bytes
            && let Err(e) = self.budget_allows(bytes)
        {
            self.abort_pattern();
            return Err(e);
        }
        let (mut cap, content, svg) = self.leave_capture();
        let svg = svg.map(|rec| rec.into_tile());
        // The period and the cell come before the PDF capture ends: a refusal
        // of either must find the capture still open, to abort it as an error
        // in the `PaintProc` does, not half ended (#1505). (A tile's sides are
        // 1 to 16384 and its area at most 2^26, so neither can fail for a
        // geometry `geometry` accepted; this keeps it that way if it could.)
        let made = crate::pattern::fold(&content, &cap.geom).and_then(|period| {
            let cell = match &cap.geom.lattice {
                Some(lat) => Some(crate::pattern::orient_cell(&content, lat)?),
                None => None,
            };
            Some((period, cell))
        });
        let Some((period, cell)) = made else {
            if let (Some(saved), Some(rec)) = (cap.pdf.take(), &mut self.pdf) {
                rec.abort_capture(saved);
            }
            return Err(PsError::Limitcheck);
        };
        // PDF's pattern matrix maps to the default space of the stream that
        // paints with it, here the one `makepattern` ran in.
        let to_default = cap.origin.to_default;
        let made_in_to_gs = cap.origin.to_gs;
        let pdf = match (cap.pdf.take(), &mut self.pdf) {
            (Some(saved), Some(rec)) => Some(rec.end_capture(
                saved,
                &cap.spec,
                to_default.pre_concat(cap.geom.matrix),
                cap.geom.capture.invert().unwrap_or_default(),
            )),
            _ => None,
        };
        Ok(std::rc::Rc::new(crate::pattern::PatternTile::new(
            cap.id,
            cap.context,
            cap.spec,
            cap.geom,
            period,
            cell,
            svg,
            pdf,
            made_in_to_gs,
        )))
    }

    /// `makepattern` of a shading pattern (#1298), made in the current
    /// context: `matrix` maps pattern space to its device space. Its SVG
    /// form when SVG is being recorded (a Type 1 shading's layer over the
    /// canvas, painted now) and its PDF pattern when PDF is. Returns the
    /// pattern and the work the SVG layer took, held against the step
    /// limit before it was painted.
    pub(crate) fn make_shading_pattern(
        &mut self,
        shading: crate::shading::ParsedShading,
        background: Option<(f32, f32, f32)>,
        matrix: Transform,
        probe: &crate::limits::LimitProbe,
    ) -> Result<(std::rc::Rc<crate::pattern::ShadingPattern>, u64), PsError> {
        use crate::shading::ParsedShading;
        let singular = matrix.invert().is_none();
        // The transfer function in force now is the pattern's, as in gs
        // (#1595): a pattern made under one and used under another paints
        // with the first, as a coloured tiling pattern does. A gradient's
        // stops and the background are mapped here, so the raster, the SVG
        // and the PDF all read the mapped colours; a Type 1 or mesh
        // shading's layer is mapped where it is made (`shading_layer`), and
        // its native PDF form where it is written.
        let transfer = self.state.transfer.clone();
        let (shading, background) = match &transfer {
            None => (shading, background),
            Some(t) => (
                match shading {
                    ParsedShading::Gradient(g) => {
                        ParsedShading::Gradient(crate::shading::Shading {
                            stops: t.apply_stops(&g.stops),
                            ..g
                        })
                    }
                    other => other,
                },
                background.map(|c| t.apply(c)),
            ),
        };
        // The axial or radial shading as `shfill` records it, under this
        // matrix: geometry, its own space to device, stops, Extend, rescale.
        let gradient = match &shading {
            ParsedShading::Gradient(g) => match vector_shading(g, matrix) {
                VectorShading::Shading {
                    kind,
                    ctm,
                    stops,
                    extend,
                    k,
                } => Some((
                    kind,
                    Transform::from_row(ctm[0], ctm[1], ctm[2], ctm[3], ctm[4], ctm[5]),
                    stops.into_owned(),
                    extend,
                    k,
                )),
                VectorShading::Nothing => None,
            },
            ParsedShading::Function(_) | ParsedShading::Mesh(_) => None,
        };
        // Where the raster paints no shading (an axis that collapses in
        // f32, as in gs), neither do the vector forms.
        let gradient = gradient.filter(|_| match &shading {
            ParsedShading::Gradient(g) => gradient_parts(g, matrix, g.extend).is_some(),
            ParsedShading::Function(_) | ParsedShading::Mesh(_) => true,
        });
        let bbox = match &shading {
            ParsedShading::Gradient(g) => g.bbox,
            ParsedShading::Function(f) => f.bbox,
            ParsedShading::Mesh(m) => m.bbox,
        };
        // A mesh's data (#1378), decoded once under the limits, for its box
        // here and its PDF stream; `mesh` counts the work, as for `shfill`.
        let mut work = 0;
        let mesh = match &shading {
            ParsedShading::Mesh(m) if !singular && (self.svg.is_some() || self.pdf.is_some()) => {
                Some(m.decode(probe)?)
            }
            _ => None,
        };
        let svg = if self.svg.is_some() && !singular {
            // The layer over the shading's box, cut by the BBox's and the
            // canvas, as `shfill` makes it: a Type 1 Domain's, or a mesh's.
            let shape = match (&shading, &mesh) {
                (ParsedShading::Function(f), _) => {
                    let t = function_to_device(f.matrix, matrix);
                    Some(corners_box(function_domain_quad(&t, f.domain)))
                }
                (ParsedShading::Mesh(_), Some(mesh)) => {
                    let t = [
                        matrix.sx, matrix.ky, matrix.kx, matrix.sy, matrix.tx, matrix.ty,
                    ]
                    .map(f64::from);
                    Some(mesh.device_box(&t).unwrap_or([0.0; 4]))
                }
                _ => None,
            };
            // The box a Type 1 or mesh shading paints, cut to the BBox's.
            let shape = shape.map(|mut b| {
                if let Some(q) = bbox.map(|q| bbox_quad(matrix, q)) {
                    let qb = corners_box(q);
                    b = [
                        b[0].max(qb[0]),
                        b[1].max(qb[1]),
                        b[2].min(qb[2]),
                        b[3].min(qb[3]),
                    ];
                }
                b
            });
            let canvas = (self.pixmap.width(), self.pixmap.height());
            let image = match shape.and_then(|b| canvas_rect(b, canvas)) {
                Some(rect) => {
                    let (layer, w) =
                        shading_layer(&shading, None, transfer.as_deref(), matrix, rect, probe)?;
                    work += w;
                    // The encoder copies the pixels and writes its output,
                    // which deflate bounds by about the input: both held
                    // against the cap while the layer is still live, and the
                    // encoding's work against the step limit, before it runs
                    // (#1477, as `svg_use_image` does).
                    let px = (rect.2 as usize).saturating_mul(rect.3 as usize);
                    let encode_work = (px as u64).saturating_mul(PNG_ENCODE_UNITS);
                    probe.check(work.saturating_add(encode_work) / 1024)?;
                    probe.check_alloc(png_encode_bytes(px))?;
                    // An image embedded in an SVG, not a file pscat writes: no
                    // resolution to record (as in `image.rs`).
                    #[allow(clippy::disallowed_methods)]
                    let png = layer.encode_png().map_err(|_| PsError::Limitcheck)?;
                    drop(layer);
                    // What the first mark that paints with it will write, and
                    // a look at the clock after the encoding, before the
                    // pattern is made.
                    let write = self
                        .svg
                        .as_ref()
                        .map_or(0, |svg| svg.made_write_bytes(png.len()));
                    probe.check_alloc(write)?;
                    work = work
                        .saturating_add(encode_work)
                        .saturating_add(write as u64);
                    probe.check(work / 1024)?;
                    Some((png, rect.2, rect.3, rect.0, rect.1))
                }
                None => None,
            };
            Some(crate::pattern::SvgShading {
                gradient: gradient
                    .as_ref()
                    .map(|(kind, ctm, stops, extend, _)| (*kind, *ctm, stops.clone(), *extend)),
                image,
                canvas,
                shape,
                bbox: bbox.map(|q| bbox_quad(matrix, q).map(|(x, y)| (x as f32, y as f32))),
                background,
            })
        } else {
            None
        };
        // A calculator function's PDF samples, under the limits (#1273).
        if self.pdf.is_some()
            && !singular
            && let ParsedShading::Function(f) = &shading
        {
            f.prepare_pdf(probe)?;
        }
        let pdf_ctm = gradient.as_ref().map_or(matrix, |g| g.1);
        let to_default = self.pattern_default_space();
        let pdf_matrix = to_default.pre_concat(pdf_ctm);
        let pdf = match &mut self.pdf {
            Some(rec) if !singular => {
                let k = gradient.as_ref().map_or(1.0, |g| f64::from(g.4));
                rec.shading_pattern(
                    &shading,
                    gradient
                        .as_ref()
                        .map(|(kind, _, stops, extend, _)| (kind, stops.as_slice(), *extend)),
                    bbox.map(|(a, b, c, d)| (a * k, b * k, c * k, d * k)),
                    background,
                    pdf_matrix,
                    mesh.as_ref(),
                    transfer.as_deref(),
                )
            }
            _ => None,
        };
        let sp = crate::pattern::ShadingPattern {
            context: self.context(),
            shading,
            background,
            transfer,
            matrix,
            to_gs: self
                .captures
                .last()
                .map_or(Transform::identity(), |c| c.to_gs),
            svg,
            svg_uses: std::cell::RefCell::default(),
            pdf,
            pdf_ctm,
            pdf_matrix,
        };
        Ok((std::rc::Rc::new(sp), work))
    }

    /// The `PaintProc` was unwound (an error, `stop`): drop the tile.
    pub(crate) fn abort_pattern(&mut self) {
        let (mut cap, _, _) = self.leave_capture();
        if let (Some(saved), Some(rec)) = (cap.pdf.take(), &mut self.pdf) {
            rec.abort_capture(saved);
        }
    }

    /// Whether an uncoloured pattern's tile is being captured: its
    /// `PaintProc` paints only coverage, so shadings (which PDF forbids
    /// there) are dropped.
    fn capturing_uncolored(&self) -> bool {
        self.captures.last().is_some_and(|c| c.spec.uncolored)
    }

    /// The page canvas, even while a pattern's tile is being captured
    /// into `pixmap` (#1038): what a live view should show.
    /// And while a transparency group draws into its layer (#1406): the
    /// page as it stands below the open groups.
    pub fn page_pixmap(&self) -> &Pixmap {
        // A group opened at the page's level came before every capture
        // open now, so the canvas it swapped out is the page.
        let group = self
            .groups
            .iter()
            .filter(|g| g.captures == 0)
            .find_map(|g| g.below.as_ref().map(|b| &b.0));
        group.unwrap_or_else(|| self.captures.first().map_or(&self.pixmap, |c| &c.page))
    }

    // --- transparency groups (#1406) ----------------------------------------

    /// `begingroup`: from here to [`end_group`](Self::end_group) marks go to
    /// a transparent layer of the canvas's size, which then composites
    /// onto the canvas with `currentalpha x alpha` and `blend` (the current
    /// blend mode when `None`), as a PDF transparency group XObject paints
    /// with the alpha and blend mode at its `Do`. The group is a `gsave`
    /// level whose content starts at alpha 1 and Normal, as a PDF group's
    /// does (PDF 32000-1, 11.6.6). Isolated, not knockout.
    ///
    /// The layer is asked of `--max-memory` and its pixels held against the
    /// step limit (`probe`) before it is made; the work is returned for the
    /// operator to charge. While nothing paints (`nulldevice`, a
    /// metrics-only glyph) no layer is made, and the group is only a level.
    pub(crate) fn begin_group(
        &mut self,
        alpha: Option<f32>,
        blend: Option<BlendMode>,
        probe: &crate::limits::LimitProbe,
    ) -> Result<u64, PsError> {
        self.refuse_recording(paint_record::Refusal::Group);
        if self.groups.len() >= MAX_GROUP_DEPTH {
            return Err(PsError::Limitcheck);
        }
        // Taken before anything changes, so a refusal leaves no trace; the
        // counter itself moves only when the group is pushed. `u64::MAX`
        // groups are out of reach in practice, and a serial is never reused, so
        // the last one is the end of the line.
        let serial = self
            .groups_opened
            .checked_add(1)
            .ok_or(PsError::Limitcheck)?;
        // A NaN alpha paints nothing, as `setalpha` with NaN does; so it is
        // 0 for every output.
        let a = self.state.alpha * alpha.unwrap_or(1.0);
        let comp = Composite {
            alpha: if a.is_nan() { 0.0 } else { a.clamp(0.0, 1.0) },
            blend: blend.unwrap_or(self.state.blend),
        };
        let live = !self.painting_off();
        let (w, h) = (self.pixmap.width(), self.pixmap.height());
        let pixels = if live { u64::from(w) * u64::from(h) } else { 0 };
        let mut below = None;
        if live {
            let open: u64 = self
                .groups
                .iter()
                .filter_map(|g| g.below.as_ref())
                .map(|b| u64::from(b.0.width()) * u64::from(b.0.height()))
                .sum();
            if open.saturating_add(pixels) > MAX_GROUP_PIXELS {
                return Err(PsError::Limitcheck);
            }
            probe.check(pixels / 1024)?;
            self.budget_allows(pixels as usize * 4)?;
            let layer = Pixmap::new(w, h).ok_or(PsError::Limitcheck)?;
            // The layer goes over the new page, not the shown one.
            self.consume_pending_erase();
            let page = std::mem::replace(&mut self.pixmap, layer);
            below = Some((page, std::mem::take(&mut self.deep)));
        }
        let recorded = live && (self.svg.is_some() || self.pdf.is_some());
        if recorded {
            let to_default = self.pattern_default_space();
            if let Some(svg) = &mut self.svg {
                svg.begin_group();
            }
            if let Some(pdf) = &mut self.pdf {
                pdf.begin_group(to_default);
            }
        }
        self.gsave();
        self.state.alpha = 1.0;
        self.state.blend = BlendMode::Normal;
        self.groups_opened = serial;
        self.groups.push(Group {
            below,
            comp,
            depth: self.saved.len(),
            state: Box::new(self.state.clone()),
            captures: self.captures.len(),
            recorded,
            serial,
        });
        Ok(pixels)
    }

    /// How many transparency groups are open at the page's level (#1494),
    /// as `begingroup` and `endgroup` count them. The groups of a pattern's
    /// `PaintProc` (`captures` above 0) are not the page's and are not
    /// counted, and `endgroup` inside the `PaintProc` cannot close one of
    /// these. A pure read.
    pub(crate) fn page_group_count(&self) -> usize {
        // Groups are pushed in order, so the page's come first.
        self.groups.iter().take_while(|g| g.captures == 0).count()
    }

    /// The serial of the innermost group open at the page's level
    /// (#1494), or `None` with none open.
    pub(crate) fn innermost_page_group_serial(&self) -> Option<u64> {
        self.groups
            .iter()
            .take_while(|g| g.captures == 0)
            .last()
            .map(|g| g.serial)
    }

    /// `endgroup`: composite the innermost group opened at this level (the
    /// page, or the pattern `PaintProc` running) and come back to the
    /// graphics state `begingroup` had. With none open here it does
    /// nothing, as `grestore` with nothing saved does. Returns the work, for
    /// the operator to charge, and a limit `probe` met while compositing:
    /// the group is closed either way (what was composited stays).
    pub(crate) fn end_group(
        &mut self,
        probe: &crate::limits::LimitProbe,
    ) -> (u64, Result<(), PsError>) {
        match self.groups.last() {
            Some(g) if g.captures == self.captures.len() => self.finish_group(true, probe),
            _ => (0, Ok(())),
        }
    }

    /// Close the innermost group where no operator charges the work: it
    /// goes to [`take_group_work`](Self::take_group_work), and the
    /// composite looks at the time and memory limits as it goes. A limit
    /// met here stops the composite (the group still closes); the
    /// interpreter's next look at its limits raises it (a memory refusal
    /// is latched for that look).
    fn finish_group_uncharged(&mut self, restore: bool) {
        let probe = self.group_probe;
        let (work, outcome) = self.finish_group(restore, &probe);
        self.group_work = self.group_work.saturating_add(work);
        // A time limit stays past on the interpreter's next look, but a
        // memory refusal does not: the layer is dropped, or the list of
        // painted rows was only asked for (#1421). Latch it, as for the PDF
        // recorder's, so the run stops as `endgroup` stops it.
        if outcome == Err(PsError::MemoryExceeded) {
            self.mem_refused = true;
        }
    }

    /// The limits for a group closed with no operator to charge it: time and
    /// memory only (the steps are taken afterwards, from
    /// [`take_group_work`](Self::take_group_work)).
    pub(crate) fn set_group_probe(&mut self, probe: crate::limits::LimitProbe) {
        self.group_probe = crate::limits::LimitProbe {
            steps_left: None,
            ..probe
        };
    }

    /// The work of the group closes since the last call, in steps (a step
    /// per 1024 pixels), for the interpreter to count.
    pub(crate) fn take_group_work(&mut self) -> u64 {
        let w = self.group_work / 1024;
        self.group_work %= 1024;
        w
    }

    /// End every group open at the page's level, innermost first: a page
    /// boundary (`showpage`, `copypage`, `erasepage`) or the end of the
    /// job, so no group's marks are lost (#1406).
    fn end_page_groups(&mut self) {
        while self.groups.last().is_some_and(|g| g.captures == 0) {
            self.finish_group_uncharged(true);
        }
    }

    /// Have the groups that end from now on drop their layers instead of
    /// compositing them, as when a time limit has fired: the host stopped
    /// the program (its interrupt flag), so its open groups go at once, not
    /// painted onto a page nobody will use. Returns the probe to give back
    /// to [`set_group_probe`](Self::set_group_probe) once the program is
    /// unwound.
    pub(crate) fn expire_group_probe(&mut self) -> crate::limits::LimitProbe {
        std::mem::replace(
            &mut self.group_probe,
            crate::limits::LimitProbe {
                deadline_ns: Some(0),
                ..crate::limits::LimitProbe::NONE
            },
        )
    }

    /// Whether the raster the program paints on is not the page: a
    /// transparency group's layer or a pattern's tile is current.
    pub(crate) fn page_is_displaced(&self) -> bool {
        !std::ptr::eq(self.page_pixmap(), &self.pixmap)
    }

    /// End every group still open (#1406): the program is over. The
    /// interpreter calls it when a program finishes, fails, quits or is
    /// stopped by a limit, so the canvas is the page again and every output
    /// holds the groups' marks. After a time limit has fired the composites
    /// stop at once and the layers are dropped: the state is whole, and the
    /// run ends with the marks it had composited.
    pub(crate) fn end_open_groups(&mut self) {
        while self
            .groups
            .last()
            .is_some_and(|g| g.captures == self.captures.len())
        {
            self.finish_group_uncharged(true);
        }
    }

    /// Close the innermost group: the recorders wrap what it recorded, the
    /// layer composites onto the canvas below, which comes back. With
    /// `restore`, the graphics state comes back to the one before
    /// `begingroup`; without, the caller is unwinding the state itself.
    /// Returns the work and the first limit met (`probe` while compositing,
    /// or the PDF recorder's memory check); whatever it meets, the group is
    /// closed and the canvas is the one below.
    fn finish_group(
        &mut self,
        restore: bool,
        probe: &crate::limits::LimitProbe,
    ) -> (u64, Result<(), PsError>) {
        if !self.groups.is_empty() {
            self.refuse_recording(paint_record::Refusal::Group);
        }
        let Some(g) = self.groups.pop() else {
            return (0, Ok(()));
        };
        let mut outcome = Ok(());
        if g.recorded {
            let (w, h) = (self.pixmap.width(), self.pixmap.height());
            let to_default = self.pattern_default_space();
            let memory = crate::limits::LimitProbe::memory_only(self.mem_budget);
            if let Some(svg) = &mut self.svg {
                svg.end_group(g.comp);
            }
            if let Some(pdf) = &mut self.pdf
                && let Err(e) = pdf.end_group(g.comp, to_default, w, h, &memory)
            {
                // The run stops at the interpreter's next look at its limits.
                self.mem_refused = true;
                outcome = Err(e);
            }
        }
        let mut work = 0;
        if let Some((page, deep)) = g.below {
            let layer = std::mem::replace(&mut self.pixmap, page);
            let layer_deep = std::mem::replace(&mut self.deep, deep);
            let (w, r) = self.composite_layer(&layer, &layer_deep, g.comp, probe);
            work = w;
            if outcome.is_ok() {
                outcome = r;
            }
            self.dirty = true;
        }
        if restore && self.saved.len() >= g.depth {
            self.saved.truncate(g.depth);
            self.grestore();
        }
        (work, outcome)
    }

    /// Composite a closed group's `layer` (and its 16-bit shadow) onto the
    /// canvas with `comp`. Only rows the layer painted, and under `--bands`
    /// only the band's rows. Through the canvas's 16-bit shadow, as a fill
    /// composites (#731), where the shadow may be used and its new rows fit
    /// the memory limit; else at 8 bits. Looks at `probe` every
    /// [`GROUP_POLL_ROWS`] rows, with the work so far as steps, and stops
    /// at a limit, leaving the rows done composited. Returns the work: the
    /// pixels scanned and composited.
    fn composite_layer(
        &mut self,
        layer: &Pixmap,
        layer_deep: &crate::deep::Deep,
        comp: Composite,
        probe: &crate::limits::LimitProbe,
    ) -> (u64, Result<(), PsError>) {
        let g = if comp.alpha.is_nan() {
            0.0
        } else {
            comp.alpha.clamp(0.0, 1.0)
        };
        let (w, h) = (self.pixmap.width(), self.pixmap.height());
        if g <= 0.0 || (layer.width(), layer.height()) != (w, h) {
            return (0, Ok(()));
        }
        let (y0, y1) = self.band_rows().unwrap_or((0, h));
        let (y0, y1) = (y0 as usize, (y1 as usize).min(h as usize));
        let stride = w as usize * 4;
        // The list of rows is asked of the cap before it is made (#1421).
        let rows = y1.saturating_sub(y0);
        if let Err(e) =
            probe.check_alloc(rows.saturating_mul(std::mem::size_of::<(usize, usize, usize)>()))
        {
            return (0, Err(e));
        }
        // A row the group painted, with the span of it that is painted: the
        // first to the last pixel not transparent, at 8 bits or (faint marks)
        // in its shadow. Only that span is composited (#1495): a pixel
        // outside it is transparent in both, which the composite skips
        // without writing. The scan reads every pixel of a blank layer, so it
        // looks at the limits as the composite below does (#1421), with the
        // pixels read so far as the work: a run stopped on a limit drops its
        // blank layers at once.
        let mut painted: Vec<(usize, usize, usize)> = Vec::with_capacity(rows);
        for (i, y) in (y0..y1).enumerate() {
            let read = (i * w as usize) as u64;
            if i % GROUP_POLL_ROWS == 0
                && let Err(e) = probe.check(read / 1024)
            {
                return (read, Err(e));
            }
            let row = layer.data()[y * stride..(y + 1) * stride]
                .as_chunks::<4>()
                .0;
            let row16 = layer_deep.row(layer, y).map(|r| r.as_chunks::<4>().0);
            let first = [
                row.iter().position(|p| p[3] != 0),
                row16.and_then(|r| r.iter().position(|p| p[3] != 0)),
            ]
            .into_iter()
            .flatten()
            .min();
            let Some(x0) = first else {
                continue;
            };
            let last = [
                row.iter().rposition(|p| p[3] != 0),
                row16.and_then(|r| r.iter().rposition(|p| p[3] != 0)),
            ]
            .into_iter()
            .flatten()
            .max();
            // A row with a first painted pixel has a last one.
            painted.push((y, x0, last.unwrap_or(x0) + 1));
        }
        let mut work = (rows * w as usize) as u64;
        let max_memory = self.mem_budget.tightest_max();
        let deep = self.captures.is_empty()
            && crate::deep::Deep::allowed(w, h, max_memory)
            && probe
                .check_alloc(self.deep.new_bytes(
                    w,
                    h,
                    false,
                    painted.iter().map(|&(y, _, _)| (y as u32, y as u32 + 1)),
                ))
                .is_ok();
        let multiply = comp.blend == BlendMode::Multiply;
        for (i, &(y, x0, x1)) in painted.iter().enumerate() {
            if i % GROUP_POLL_ROWS == 0
                && let Err(e) = probe.check(work / 1024)
            {
                return (work, Err(e));
            }
            let src = &layer.data()[y * stride..(y + 1) * stride];
            if deep {
                self.deep.composite_layer(
                    &mut self.pixmap,
                    y,
                    src,
                    layer_deep.row(layer, y),
                    g,
                    multiply,
                    (x0, x1),
                );
            } else {
                composite_row8(
                    &mut self.pixmap.data_mut()[y * stride + x0 * 4..y * stride + x1 * 4],
                    &src[x0 * 4..x1 * 4],
                    g,
                    comp.blend,
                );
            }
            // Charged a whole row, as before the span (#1495), so a run
            // under `--max-steps` stops where it did.
            work = work.saturating_add(w as u64);
        }
        (work, Ok(()))
    }

    /// True while marking operators must leave page and recorders alone:
    /// a metrics-only Type 3 run, or `nulldevice` (#739).
    pub(crate) fn painting_off(&self) -> bool {
        self.suppress_paint > 0 || self.state.null_device
    }

    /// Whether `nulldevice` is current (the image engine consults this).
    pub(crate) fn is_null_device(&self) -> bool {
        self.state.null_device
    }

    /// `nulldevice` (#739, Level 1): install a device that discards every
    /// mark. The CTM becomes the (identity) default matrix and the clip is
    /// reset, as `setdevice` does; the current path, color, font and the
    /// rest of the state stay. Scoped by `gsave`/`grestore` because the
    /// flag lives in the graphics state.
    pub(crate) fn nulldevice(&mut self) {
        self.state.null_device = true;
        self.state.ctm = Transform::identity();
        self.state.clip = None;
    }

    pub(crate) fn suppress_painting(&mut self) {
        self.suppress_paint += 1;
    }

    pub(crate) fn unsuppress_painting(&mut self) {
        self.suppress_paint = self.suppress_paint.saturating_sub(1);
    }

    // --- clipping ---------------------------------------------------------

    /// Intersect the clip with the current path. Unlike painting, `clip`
    /// leaves the current path in place, per the PLRM.
    pub fn clip(&mut self, rule: FillRule) -> Result<(), PsError> {
        // No limit to exceed, so it cannot fail but for the mask's size.
        self.clip_limited(rule, &crate::limits::LimitProbe::NONE)
            .map(|_| ())
    }

    /// [`clip`](Self::clip) under the limits (#1219), and the work it
    /// comes to, for the operator to charge (a step per 1024). The clip is
    /// replaced only once its mask is made, so a limit leaves it, and the
    /// current path, as they were.
    pub(crate) fn clip_limited(
        &mut self,
        rule: FillRule,
        probe: &crate::limits::LimitProbe,
    ) -> Result<u64, PsError> {
        let (w, h) = (self.pixmap.width(), self.pixmap.height());
        let (mut mask, work) = Self::clip_coverage(&self.state.path, rule, (w, h), probe)?;
        // A paint recording (#1738) keeps the path's own coverage, which
        // does not depend on the clip below it, so a replay need not
        // rasterise the path again.
        let kept = match self.recorder {
            Some(_) => paint_record::LinkCoverage::of(&mask, probe),
            None => None,
        };
        Self::multiply_clip(&mut mask, self.state.clip.as_ref());
        let parent = self.state.clip.as_ref().map(|c| c.node.clone());
        let node = std::rc::Rc::new(ClipNode {
            path: self.state.path.clone(),
            rule,
            parent,
        });
        if self.recorder.is_some() {
            self.note_recorded_clip(&node, kept);
        }
        self.state.clip = Some(ClipState::new(mask, node));
        Ok(work)
    }

    /// `mask` (a path's coverage) times the clip `prev`, `/255`, pixel by
    /// pixel: what `clip` makes. Empty coverage stays empty.
    fn multiply_clip(mask: &mut tiny_skia::Mask, prev: Option<&ClipState>) {
        if let Some(prev) = prev {
            let prev_data = prev.mask.data();
            for (m, p) in mask.data_mut().iter_mut().zip(prev_data) {
                *m = ((u16::from(*m) * u16::from(*p)) / 255) as u8;
            }
        }
    }

    /// The mask `clip` makes of `path` under the clip `prev`: the path's
    /// coverage times the clip's, `/255`, pixel by pixel. A replayed
    /// recording (#1738) makes its clips here too, so the product, which
    /// is not associative, is taken in the order the program took it.
    fn clip_onto(
        prev: Option<&ClipState>,
        path: &PsPath,
        rule: FillRule,
        size: (u32, u32),
        probe: &crate::limits::LimitProbe,
    ) -> Result<(tiny_skia::Mask, u64), PsError> {
        let (mut mask, work) = Self::clip_coverage(path, rule, size, probe)?;
        // An empty path clips everything away: the fresh mask is already
        // all-zero, which is exactly that.
        Self::multiply_clip(&mut mask, prev);
        Ok((mask, work))
    }

    /// The coverage of `path` alone, as a mask of `size` pixels (`clip`'s
    /// and `fit_clip`'s: one rasteriser for both, so a clip refitted to
    /// another canvas keeps the pixels it had), and the work it came to.
    ///
    /// tiny-skia's `Mask::fill_path` cannot be stopped, and costs about
    /// the sub-scanlines each edge crosses: 100,000 page-sized curves took
    /// 1.4 s at 72 dpi and 5.6 s at 300, whatever `--max-time` said. A
    /// path whose [`raster_work`](PsPath::raster_work) is under
    /// [`POLLED_CLIP_WORK`], which is every path of the gallery, the
    /// examples and the self-test, keeps `fill_path` and its pixels. A
    /// bigger one goes through [`crate::coverage`], which looks at the
    /// limits as it goes (and holds the step count against the limit
    /// before it makes the mask). It measures a pixel's coverage by area,
    /// where tiny-skia samples 4x4, so an edge's anti-aliasing differs by a
    /// shade (docs/dev/HANDOFF.md).
    fn clip_coverage(
        path: &PsPath,
        rule: FillRule,
        (w, h): (u32, u32),
        probe: &crate::limits::LimitProbe,
    ) -> Result<(tiny_skia::Mask, u64), PsError> {
        let mut mask = tiny_skia::Mask::new(w, h).ok_or(PsError::Limitcheck)?;
        let Some(skia) = path.to_skia() else {
            return Ok((mask, 0));
        };
        let work = path.raster_work(h as f32);
        probe.check(work / 1024)?;
        if work < POLLED_CLIP_WORK && !beyond_raster_range(&skia.bounds()) {
            mask.fill_path(&skia, rule, true, Transform::identity());
            return Ok((mask, work));
        }
        let done = Self::polled_mask(&skia, rule, &mut mask, probe)?;
        Ok((mask, work.max(done)))
    }

    /// `skia`'s coverage into the fresh, all-zero `mask` with the
    /// rasteriser that looks at the limits, and its work.
    fn polled_mask(
        skia: &tiny_skia::Path,
        rule: FillRule,
        mask: &mut tiny_skia::Mask,
        probe: &crate::limits::LimitProbe,
    ) -> Result<u64, PsError> {
        let (runs, done) =
            crate::coverage::rasterize_limited(skia, rule.into(), mask, None, probe)?;
        // A solid run is not written into the mask: it is full coverage.
        let stride = mask.width() as usize;
        for run in runs.iter().filter(|r| r.solid) {
            let r = run.rect;
            for y in r.y0 as usize..r.y1 as usize {
                mask.data_mut()[y * stride + r.x0 as usize..y * stride + r.x1 as usize].fill(255);
            }
        }
        Ok(done)
    }

    pub fn initclip(&mut self) {
        self.refuse_recording(paint_record::Refusal::ClipReset("initclip"));
        self.state.clip = None;
    }

    /// `clipsave` (#494): push the clip in force onto this `gsave`
    /// level's stack. Nothing else changes.
    pub fn clipsave(&mut self) {
        let clip = self.state.clip.clone();
        self.state.clip_stack.push(clip);
    }

    /// `cliprestore` (#494), matching Ghostscript: pop this level's newest
    /// `clipsave` entry and make it the clip. With none at this level, the
    /// clip becomes the one the level started with: the state the innermost
    /// `save` snapshotted, if no `gsave` is open since it (`save_boundary`
    /// is that save's gsave depth and state), else the newest `gsave`'s
    /// copy, else no clip at all. Only the clip changes, never the CTM,
    /// path or colour.
    pub(crate) fn cliprestore(
        &mut self,
        save_boundary: Option<(usize, &GraphicsState)>,
        probe: &crate::limits::LimitProbe,
    ) -> Result<u64, PsError> {
        self.recording_cliprestore();
        if let Some(clip) = self.state.clip_stack.pop() {
            self.state.clip = clip;
            return Ok(0);
        }
        let outer = match save_boundary {
            // `<=` only as a guard: since #505 the `grestore` operator stops
            // at a save's depth, so `==` is the case that happens.
            Some((depth, state)) if self.saved.len() <= depth => Some(state),
            _ => self.saved.last(),
        };
        let Some(outer) = outer else {
            // The bottom level: the job's initial state, with no clip, on
            // the device the job started on.
            let (clip, work) = self.fit_clip(None, self.initial_device.px, probe)?;
            self.state.clip = clip;
            return Ok(work);
        };
        // Under `nulldevice` the level's clip was empty whatever its `clip`
        // says: the null device has no area, a 0x0 page here.
        let from = if outer.null_device && !self.state.null_device {
            (0, 0)
        } else {
            outer.device.px
        };
        let clip = outer.clip.clone();
        // The level may have started on another page device (#909): the clip
        // it started with is then that device's, remade for this canvas. A
        // limit leaves the clip in force as it was (#1235).
        let (clip, work) = self.fit_clip(clip, from, probe)?;
        self.state.clip = clip;
        Ok(work)
    }

    /// A clip made on a canvas of `from` pixels, for the current canvas
    /// (#909). On the same size it is itself. Otherwise it is what gs
    /// keeps: the old page's rectangle (its implicit clip) intersected with
    /// the chain's device-space paths, rasterised again on this canvas.
    ///
    /// Under the limits (#1235): the masks are made where they are looked
    /// at, as `clip`'s is, and the work they come to is returned for the
    /// operator to charge. A limit is an error and nothing is changed here.
    /// A canvas too big to make a mask for is no clip, as before.
    fn fit_clip(
        &self,
        clip: Option<ClipState>,
        from: (u32, u32),
        probe: &crate::limits::LimitProbe,
    ) -> Result<(Option<ClipState>, u64), PsError> {
        let (w, h) = (self.pixmap.width(), self.pixmap.height());
        if from == (w, h) {
            return Ok((clip, 0));
        }
        let mut chain = Vec::new();
        let mut link = clip.as_ref().map(|c| &c.node);
        while let Some(node) = link {
            chain.push(node.clone());
            link = node.parent.as_ref();
        }
        let mut page = PsPath::default();
        let (fw, fh) = (from.0 as f32, from.1 as f32);
        page.move_to(DevPoint { x: 0.0, y: 0.0 });
        page.line_to(DevPoint { x: fw, y: 0.0 });
        page.line_to(DevPoint { x: fw, y: fh });
        page.line_to(DevPoint { x: 0.0, y: fh });
        page.close();
        let Some(mut mask) = tiny_skia::Mask::new(w, h) else {
            return Ok((None, 0));
        };
        let mut work = 0u64;
        let mut node = std::rc::Rc::new(ClipNode {
            path: page,
            rule: FillRule::Winding,
            parent: None,
        });
        // A chain of rectangles (the common case) becomes one rectangle: its
        // intersection with the old page, the clip gs keeps. As a single
        // clip, `clippath` reports it exactly, off this canvas or not, and
        // the exporters and a later refit get the same bounded geometry.
        // Any other chain keeps its paths under the old page as the root.
        if let Some(first) = chain.first()
            && let Some((x0, y0, x1, y1)) = Self::chain_rect_intersection(first, (fw, fh))
        {
            let path = if x0 < x1 && y0 < y1 {
                Self::rect_path(x0, y0, x1, y1)
            } else {
                PsPath::default()
            };
            let Some((one, done)) = Self::fitted_coverage(&path, FillRule::Winding, (w, h), probe)?
            else {
                return Ok((None, 0));
            };
            return Ok((
                Some(ClipState::new(
                    one,
                    std::rc::Rc::new(ClipNode {
                        path,
                        rule: FillRule::Winding,
                        parent: None,
                    }),
                )),
                done,
            ));
        }
        let mut first = true;
        for link in std::iter::once(node.clone()).chain(chain.iter().rev().cloned()) {
            // The links before this one have used steps the probe still
            // counts as left (#1235): a long chain must not get the whole
            // budget a link at a time.
            let mut rest = *probe;
            rest.steps_left = probe.steps_left.map(|s| s.saturating_sub(work / 1024));
            let Some((one, done)) = Self::fitted_coverage(&link.path, link.rule, (w, h), &rest)?
            else {
                return Ok((None, work));
            };
            work = work.saturating_add(done);
            if first {
                mask = one;
                first = false;
                continue;
            }
            for (m, p) in mask.data_mut().iter_mut().zip(one.data()) {
                *m = ((u16::from(*m) * u16::from(*p)) / 255) as u8;
            }
            node = std::rc::Rc::new(ClipNode {
                path: link.path.clone(),
                rule: link.rule,
                parent: Some(node),
            });
        }
        // The whole chain's work against the step limit before a clip is
        // returned: a refusal must come before the caller assigns it.
        probe.check(work / 1024)?;
        Ok((Some(ClipState::new(mask, node)), work))
    }

    /// [`clip_coverage`](Self::clip_coverage) for `fit_clip`: `None` when
    /// the mask cannot be made (a plain `limitcheck`: no clip, as before),
    /// an error for a limit.
    fn fitted_coverage(
        path: &PsPath,
        rule: FillRule,
        size: (u32, u32),
        probe: &crate::limits::LimitProbe,
    ) -> Result<Option<(tiny_skia::Mask, u64)>, PsError> {
        match Self::clip_coverage(path, rule, size, probe) {
            Ok(done) => Ok(Some(done)),
            Err(PsError::Limitcheck) => Ok(None),
            Err(e) => Err(e),
        }
    }

    /// `save` starts a new `clipsave` level (gs's `save` is a `gsave`);
    /// the snapshot it took keeps the entries for `restore`. `grestoreall`
    /// empties the stack too, as in gs.
    pub(crate) fn clear_clip_stack(&mut self) {
        self.state.clip_stack.clear();
    }

    /// Give the gsave level at `depth` back the `clipsave` entries a `save`
    /// taken there cleared (`entries`, from the save's snapshot), under the
    /// ones made since: a released save (#1762) leaves the stack as if it
    /// had never been taken. The level is the current one, or a `gsave`'s
    /// copy when gsaves were made on top of it since.
    pub(crate) fn restore_clip_entries_at(&mut self, depth: usize, state: &mut GraphicsState) {
        let target = match depth.cmp(&self.saved.len()) {
            std::cmp::Ordering::Equal => &mut self.state,
            std::cmp::Ordering::Less => &mut self.saved[depth],
            std::cmp::Ordering::Greater => return,
        };
        Self::move_clip_entries_under(state, target);
    }

    /// Move `from`'s `clipsave` entries under `to`'s (older first).
    pub(crate) fn move_clip_entries_under(from: &mut GraphicsState, to: &mut GraphicsState) {
        let mut entries = std::mem::take(&mut from.clip_stack);
        entries.append(&mut to.clip_stack);
        to.clip_stack = entries;
    }

    /// `clippath`: replace the current path with the clip boundary.
    ///
    /// A single clip (the overwhelmingly common case) reports the exact
    /// original path, bit-for-bit — untouched by anything below. A
    /// *nested* clip (issue #120: previously just the newest link,
    /// which can badly overreport the visible region — see the issue
    /// for a measured example against Ghostscript) computes the true
    /// intersection: exactly and DPI-invariantly when every clip in the
    /// chain is an axis-aligned rectangle (the dominant nested shape,
    /// since `rectclip` produces one), otherwise by tracing the boundary
    /// of the already-correct raster clip mask (any nonzero-coverage
    /// pixel counts — see `mask_boundary_path`'s own doc for why). That
    /// trace is pixel-accurate and a deliberate *superset*, not an
    /// analytically exact intersection, for a genuinely non-rectangular
    /// nested chain (a curved or rotated clip nested with anything else)
    /// — a documented residual approximation, not the unbounded
    /// "newest clip only" error this replaces.
    ///
    /// An empty clip region (#1197) is never an empty path: it is the
    /// lone device-origin `moveto` Ghostscript gives, or, for a zero-area
    /// rectangle that sits inside the region it was clipped to, that box.
    pub fn set_path_to_clip(&mut self) {
        self.refuse_recording(paint_record::Refusal::ClipRead("clippath"));
        if self.state.null_device {
            // The null device has no area: gs reports a degenerate clip at
            // the origin (`clippath pathbbox` is `0 0 0 0`), also after
            // `initclip` (#739).
            self.state.path = Self::rect_path(0.0, 0.0, 0.0, 0.0);
            return;
        }
        let page = (self.pixmap.width() as f32, self.pixmap.height() as f32);
        let path = match &self.state.clip {
            Some(c) if c.node.parent.is_none() => Self::single_clip_boundary(&c.node.path, page),
            Some(c) => match Self::chain_rect_intersection(&c.node, page) {
                Some((x0, y0, x1, y1)) if x1 > x0 && y1 > y0 => Self::rect_path(x0, y0, x1, y1),
                Some(_) => Self::degenerate_chain_boundary(&c.node, page),
                None => Self::mask_boundary_path(&c.mask),
            },
            None => self.page_clip_path(),
        };
        // An empty clip region is a path of its own, never an empty path
        // (#1197): `pathbbox` and `currentpoint` must still work on it.
        self.state.path = if path.has_drawing_segment() {
            path
        } else {
            Self::empty_clip_path()
        };
    }

    /// What Ghostscript's `clippath` gives for a clip with no area: one
    /// `moveto` at the device origin (`0 792` in default user space).
    fn empty_clip_path() -> PsPath {
        let mut p = PsPath::default();
        p.move_to(DevPoint { x: 0.0, y: 0.0 });
        p
    }

    /// `clippath` for a clip that is the only link in the chain: the path
    /// the program clipped with, exactly. A zero-area rectangle (a point or
    /// a line, as `rectclip` makes from a zero width or height) is the one
    /// exception, matching Ghostscript: it is an empty clip when it is not
    /// wholly on the page.
    fn single_clip_boundary(path: &PsPath, page: (f32, f32)) -> PsPath {
        match path.as_axis_aligned_rect() {
            Some((x0, y0, x1, y1))
                if (x0 >= x1 || y0 >= y1)
                    && !(x0 >= 0.0 && y0 >= 0.0 && x1 <= page.0 && y1 <= page.1) =>
            {
                PsPath::default()
            }
            _ => path.clone(),
        }
    }

    /// `clippath` for a chain of rectangles whose intersection has no area.
    /// Ghostscript keeps a zero-area *newest* clip as a box when it lies
    /// inside a parent region that has area; any other empty intersection
    /// (disjoint, merely touching, or a zero-area clip already in force)
    /// is an empty clip. Decided from the rectangles, never the mask.
    fn degenerate_chain_boundary(node: &ClipNode, page: (f32, f32)) -> PsPath {
        let newest = node.path.as_axis_aligned_rect();
        let parent = node
            .parent
            .as_deref()
            .and_then(|p| Self::chain_rect_intersection(p, page));
        match (newest, parent) {
            (Some((x0, y0, x1, y1)), Some((px0, py0, px1, py1)))
                if (x0 >= x1 || y0 >= y1)
                    && px1 > px0
                    && py1 > py0
                    && x0 >= px0
                    && y0 >= py0
                    && x1 <= px1
                    && y1 <= py1 =>
            {
                node.path.clone()
            }
            _ => PsPath::default(),
        }
    }

    /// The exact intersection of every clip in the chain, and the page
    /// rect (the implicit outermost clip), *if* every link is a plain
    /// axis-aligned rectangle — `None` the moment one isn't, so the
    /// caller can fall back to the mask trace instead of misreporting.
    fn chain_rect_intersection(node: &ClipNode, page: (f32, f32)) -> Option<(f32, f32, f32, f32)> {
        // The page is folded in as the implicit outermost clip here —
        // matching the unclipped branch's own page-rect answer — but
        // deliberately *not* in the single-clip passthrough above: that
        // branch exists specifically to preserve a single clip's
        // reported path bit-for-bit, page-extent-unaware, exactly as
        // it always has been (not this issue's bug to fix).
        let (mut x0, mut y0, mut x1, mut y1): (f32, f32, f32, f32) = (0.0, 0.0, page.0, page.1);
        let mut cur = Some(node);
        while let Some(n) = cur {
            let (rx0, ry0, rx1, ry1) = n.path.as_axis_aligned_rect()?;
            x0 = x0.max(rx0);
            y0 = y0.max(ry0);
            x1 = x1.min(rx1);
            y1 = y1.min(ry1);
            cur = n.parent.as_deref();
        }
        // May be empty or inverted (disjoint rects); the caller turns
        // that into an empty path.
        Some((x0, y0, x1, y1))
    }

    /// A device-space rectangle path — `chain_rect_intersection`'s
    /// exact-fast-path answer, and (via `page_rect_path`) the
    /// unclipped-`clippath` fallback and `shfill`'s paint region (which
    /// the current clip mask then bounds, same as `fill`).
    fn rect_path(x0: f32, y0: f32, x1: f32, y1: f32) -> PsPath {
        let mut p = PsPath::default();
        p.move_to(DevPoint { x: x0, y: y0 });
        p.line_to(DevPoint { x: x1, y: y0 });
        p.line_to(DevPoint { x: x1, y: y1 });
        p.line_to(DevPoint { x: x0, y: y1 });
        p.close();
        p
    }

    /// The page as `clippath` reports it with no clip: the corners in the
    /// order gs lists them, (0,0), (0,h), (w,h), (w,0) in device space.
    fn page_clip_path(&self) -> PsPath {
        let (w, h) = (self.pixmap.width() as f32, self.pixmap.height() as f32);
        let mut p = PsPath::default();
        p.move_to(DevPoint { x: 0.0, y: 0.0 });
        p.line_to(DevPoint { x: 0.0, y: h });
        p.line_to(DevPoint { x: w, y: h });
        p.line_to(DevPoint { x: w, y: 0.0 });
        p.close();
        p
    }

    /// The whole canvas as a device-space rectangle path.
    fn page_rect_path(&self) -> PsPath {
        Self::rect_path(
            0.0,
            0.0,
            self.pixmap.width() as f32,
            self.pixmap.height() as f32,
        )
    }

    /// Trace the boundary of a clip mask's covered region (any nonzero
    /// alpha) into a device-space path — one subpath per boundary loop,
    /// outer contours and holes automatically opposite-wound (so both
    /// nonzero and even-odd fill rules reconstruct the region
    /// correctly). This is the general fallback `clippath` uses for a
    /// nested clip chain that isn't all axis-aligned rectangles (see
    /// `set_path_to_clip`).
    ///
    /// Any-nonzero-alpha (not a 50%-coverage threshold) is a deliberate
    /// choice: it makes the trace a *superset* of the true region,
    /// matching `mask_bbox_path`'s contract below and, more
    /// importantly, `clippath`'s existing single-clip and unclipped
    /// answers (also unclamped to the true painted extent). A 50%
    /// threshold measured ~1px *under*-reporting at a sharp vertex on a
    /// diamond-nested-in-a-rect case — silently excluding area that
    /// should be scatterable is worse than the reverse for `clippath
    /// scpath`'s motivating use case (issue #48): an over-reported
    /// candidate is still rejected by the real clip mask when painted,
    /// just wastes a placement attempt; an under-reported one is never
    /// tried at all.
    ///
    /// Two adjacent filled cells touching only at a corner (a diagonal
    /// "checkerboard" — realistic at a clip boundary crossing near
    /// exactly 45°) leave that shared vertex with two valid outgoing
    /// edges, not one. Resolved by always preferring the sharpest
    /// clockwise turn available at a vertex, which — because the two
    /// diagonal cells' own edges already close into complete loops on
    /// their own — deterministically keeps them as separate touching
    /// loops instead of splicing them into one self-crossing path.
    fn mask_boundary_path(mask: &tiny_skia::Mask) -> PsPath {
        Self::try_mask_boundary_path(mask).unwrap_or_else(|| Self::mask_bbox_path(mask))
    }

    /// Safety-net fallback for `mask_boundary_path`: the mask's covered
    /// pixels' bounding rectangle. Never panics, always at least as
    /// permissive as the true region — used only if the boundary
    /// tracer's balanced-degree invariant is ever violated (untested
    /// mask shape, float edge case), so `clippath` degrades to a
    /// (looser) rectangle instead of crashing on program-influenced
    /// clip geometry.
    fn mask_bbox_path(mask: &tiny_skia::Mask) -> PsPath {
        let (w, h) = (mask.width() as i32, mask.height() as i32);
        let data = mask.data();
        let (mut x0, mut y0, mut x1, mut y1) = (w, h, 0, 0);
        for y in 0..h {
            for x in 0..w {
                if data[(y * w + x) as usize] > 0 {
                    x0 = x0.min(x);
                    y0 = y0.min(y);
                    x1 = x1.max(x + 1);
                    y1 = y1.max(y + 1);
                }
            }
        }
        if x0 >= x1 || y0 >= y1 {
            return PsPath::default();
        }
        Self::rect_path(x0 as f32, y0 as f32, x1 as f32, y1 as f32)
    }

    fn try_mask_boundary_path(mask: &tiny_skia::Mask) -> Option<PsPath> {
        let (w, h) = (mask.width() as i32, mask.height() as i32);
        let data = mask.data();
        let filled = |x: i32, y: i32| -> bool {
            if x < 0 || y < 0 || x >= w || y >= h {
                false
            } else {
                data[(y * w + x) as usize] > 0
            }
        };

        #[derive(Clone, Copy, PartialEq, Eq, Debug)]
        enum Dir {
            R,
            D,
            L,
            U,
        }
        impl Dir {
            fn delta(self) -> (i32, i32) {
                match self {
                    Dir::R => (1, 0),
                    Dir::D => (0, 1),
                    Dir::L => (-1, 0),
                    Dir::U => (0, -1),
                }
            }
            fn cw(self) -> Dir {
                match self {
                    Dir::R => Dir::D,
                    Dir::D => Dir::L,
                    Dir::L => Dir::U,
                    Dir::U => Dir::R,
                }
            }
        }

        // One directed unit edge per filled-cell side whose neighbor is
        // unfilled. A shared edge between two filled cells is never
        // emitted by either side, so it never appears at all — only
        // true boundary edges do, each exactly once with a fixed
        // direction (interior "filled" consistently on one side).
        let mut outgoing: std::collections::HashMap<(i32, i32), Vec<Dir>> =
            std::collections::HashMap::new();
        for y in 0..h {
            for x in 0..w {
                if !filled(x, y) {
                    continue;
                }
                if !filled(x, y - 1) {
                    outgoing.entry((x, y)).or_default().push(Dir::R);
                }
                if !filled(x, y + 1) {
                    outgoing.entry((x + 1, y + 1)).or_default().push(Dir::L);
                }
                if !filled(x - 1, y) {
                    outgoing.entry((x, y + 1)).or_default().push(Dir::U);
                }
                if !filled(x + 1, y) {
                    outgoing.entry((x + 1, y)).or_default().push(Dir::D);
                }
            }
        }

        let mut starts: Vec<(i32, i32)> = outgoing.keys().copied().collect();
        starts.sort_unstable();

        let mut out = PsPath::default();
        for start in starts {
            loop {
                let has_more = outgoing.get(&start).is_some_and(|v| !v.is_empty());
                if !has_more {
                    break;
                }
                let mut pts: Vec<(i32, i32)> = vec![start];
                let mut current = start;
                let mut d_in: Option<Dir> = None;
                loop {
                    // Every arrival vertex must have a matching departure
                    // (the boundary of a raster region is a union of
                    // closed, edge-disjoint loops) — but this is derived
                    // from program-influenced clip geometry, so bail to
                    // the bbox fallback rather than assume it can't fail.
                    let dirs = outgoing.get_mut(&current)?;
                    if dirs.is_empty() {
                        return None;
                    }
                    let priority = match d_in {
                        Some(d) => [d.cw(), d, d.cw().cw().cw(), d.cw().cw()],
                        None => [Dir::R, Dir::D, Dir::L, Dir::U],
                    };
                    // `priority` enumerates all 4 `Dir` values, and
                    // `dirs` is non-empty and drawn from the same type,
                    // so some entry always matches — this one truly
                    // can't fail.
                    let chosen = priority
                        .iter()
                        .find_map(|want| dirs.iter().position(|d| d == want))
                        .expect("priority covers every Dir value");
                    let dir = dirs.remove(chosen);
                    let (dx, dy) = dir.delta();
                    current = (current.0 + dx, current.1 + dy);
                    d_in = Some(dir);
                    if current == start {
                        break;
                    }
                    pts.push(current);
                }
                // Drop collinear interior points (straight-through
                // pass-throughs, common along any axis-aligned run).
                let n = pts.len();
                let mut corners: Vec<(i32, i32)> = Vec::with_capacity(n);
                for i in 0..n {
                    let prev = pts[(i + n - 1) % n];
                    let cur = pts[i];
                    let next = pts[(i + 1) % n];
                    let in_dir = (cur.0 - prev.0, cur.1 - prev.1);
                    let out_dir = (next.0 - cur.0, next.1 - cur.1);
                    if in_dir != out_dir {
                        corners.push(cur);
                    }
                }
                if let Some(&(fx, fy)) = corners.first() {
                    out.move_to(DevPoint {
                        x: fx as f32,
                        y: fy as f32,
                    });
                    for &(px, py) in &corners[1..] {
                        out.line_to(DevPoint {
                            x: px as f32,
                            y: py as f32,
                        });
                    }
                    out.close();
                }
            }
        }
        Some(out)
    }

    /// Whether the user-space point lies in the `setbbox` box (true with
    /// none): an encoded user path checks an absolute coordinate against it
    /// before it asks for a current point, as gs does (Codex, PR #1514).
    pub(crate) fn user_point_in_bbox(&self, x: f64, y: f64) -> bool {
        self.state.path.bbox_allows(self.user_to_device(x, y))
    }

    /// `setbbox` (PLRM 3rd ed., #1264): the box, in user space, that every
    /// point later added to the current path must lie in (a `rangecheck`
    /// otherwise). As in gs it is kept in device space, widened by
    /// [`BBOX_RIM`], and with `join_path` (the operator) joins whatever the
    /// path already has: the box a `setbbox` before it set, or else the
    /// path's own points. A user path's own `setbbox` does not join them:
    /// its box is exactly what it says. `pathbbox`
    /// answers it. A path property: `newpath` drops it, `grestore` gives
    /// back the one `gsave` kept. A box with `llx > urx` or `lly > ury` is
    /// a `rangecheck`.
    pub fn set_bbox(
        &mut self,
        llx: f64,
        lly: f64,
        urx: f64,
        ury: f64,
        join_path: bool,
    ) -> Result<(), PsError> {
        if !(llx <= urx && lly <= ury) {
            return Err(PsError::Rangecheck);
        }
        let corners = [(llx, lly), (urx, lly), (urx, ury), (llx, ury)]
            .map(|(x, y)| self.user_to_device(x, y));
        let mut b = [
            f32::INFINITY,
            f32::INFINITY,
            f32::NEG_INFINITY,
            f32::NEG_INFINITY,
        ];
        for p in corners {
            b = [b[0].min(p.x), b[1].min(p.y), b[2].max(p.x), b[3].max(p.y)];
        }
        // Onto gs's 1/256 grid, outward, then the rim (3/256) beyond that.
        let lo = |v: f32| (((f64::from(v) * 256.0).floor() - BBOX_RIM) / 256.0) as f32;
        let hi = |v: f32| (((f64::from(v) * 256.0).ceil() + BBOX_RIM) / 256.0) as f32;
        b = [lo(b[0]), lo(b[1]), hi(b[2]), hi(b[3])];
        // Only the operator joins the path's own box; a user path's does not
        // look at the path, which can be a million segments (Codex, PR #1514).
        let held = if join_path {
            self.state
                .path
                .bbox
                .or_else(|| self.state.path.device_bbox())
        } else {
            None
        };
        if let (true, Some(o)) = (join_path, held) {
            b = [
                b[0].min(o[0]),
                b[1].min(o[1]),
                b[2].max(o[2]),
                b[3].max(o[3]),
            ];
        }
        self.state.path.bbox = Some(b);
        Ok(())
    }

    /// `pathbbox`: the user-space box of the path's device-space bounding
    /// box, as Ghostscript computes it (issue #288). The device box is
    /// taken first (control points included), then its four corners are mapped back through the inverse CTM and
    /// min/maxed. Under a rotation or skew that is larger than the tight
    /// user-space box of the path; with an axis-aligned CTM the two agree.
    pub fn path_bbox(&self) -> Result<(f64, f64, f64, f64), PsError> {
        // The box `setbbox` set is what gs answers, rim and all (#1264).
        let [dlx, dly, dux, duy] = self
            .state
            .path
            .bbox
            .or_else(|| self.state.path.device_bbox())
            .ok_or(PsError::NoCurrentPoint)?;
        let (mut lx, mut ly, mut ux, mut uy) = (f64::MAX, f64::MAX, f64::MIN, f64::MIN);
        for (x, y) in [(dlx, dly), (dux, dly), (dux, duy), (dlx, duy)] {
            let (x, y) = self.device_to_user(DevPoint { x, y })?;
            lx = lx.min(x);
            ly = ly.min(y);
            ux = ux.max(x);
            uy = uy.max(y);
        }
        Ok((lx, ly, ux, uy))
    }

    // --- color ------------------------------------------------------------

    pub fn rgb(&self) -> (f64, f64, f64) {
        let (r, g, b) = self.state.rgb;
        (f64::from(r), f64::from(g), f64::from(b))
    }

    /// NTSC luminance weighting, per the PLRM's `currentgray`.
    pub fn gray(&self) -> f64 {
        let (r, g, b) = self.rgb();
        0.3 * r + 0.59 * g + 0.11 * b
    }

    pub fn set_hsb(&mut self, h: f64, s: f64, v: f64) {
        let (h, s, v) = (h.rem_euclid(1.0), s.clamp(0.0, 1.0), v.clamp(0.0, 1.0));
        let sector = (h * 6.0).floor();
        let f = h * 6.0 - sector;
        let p = v * (1.0 - s);
        let q = v * (1.0 - s * f);
        let t = v * (1.0 - s * (1.0 - f));
        let (r, g, b) = match sector as i32 {
            0 => (v, t, p),
            1 => (q, v, p),
            2 => (p, v, t),
            3 => (p, q, v),
            4 => (t, p, v),
            _ => (v, p, q),
        };
        self.set_rgb(r, g, b);
    }

    pub fn hsb(&self) -> (f64, f64, f64) {
        let (r, g, b) = self.rgb();
        let max = r.max(g).max(b);
        let min = r.min(g).min(b);
        let delta = max - min;
        let v = max;
        let s = if max > 0.0 { delta / max } else { 0.0 };
        let h = if delta == 0.0 {
            0.0
        } else if max == r {
            ((g - b) / delta).rem_euclid(6.0) / 6.0
        } else if max == g {
            ((b - r) / delta + 2.0) / 6.0
        } else {
            ((r - g) / delta + 4.0) / 6.0
        };
        (h, s, v)
    }

    pub fn set_cmyk(&mut self, c: f64, m: f64, y: f64, k: f64) {
        let k = k.clamp(0.0, 1.0);
        self.set_rgb(
            (1.0 - c.clamp(0.0, 1.0)) * (1.0 - k),
            (1.0 - m.clamp(0.0, 1.0)) * (1.0 - k),
            (1.0 - y.clamp(0.0, 1.0)) * (1.0 - k),
        );
        if self.cmyk_model() == crate::cmyk::CmykModel::Ink {
            let (r, g, b) = crate::cmyk::ink_rgb(c, m, y, k);
            self.state.ink = Some((clamp01(r), clamp01(g), clamp01(b)));
        }
        self.state.cmyk = Some([clamp01(c), clamp01(m), clamp01(y), clamp01(k)]);
    }

    /// The current colour as CMYK components, as `currentcmykcolor`
    /// reports it (#513, gs-pinned). In CMYK, Separation and Indexed spaces
    /// a colour set as CMYK reads back as set. Otherwise a one-component
    /// space (DeviceGray, or a Separation or Indexed space over DeviceGray)
    /// gives `0 0 0 1-g`, and RGB gives `1-r 1-g 1-b 0` with no black
    /// generation.
    pub fn cmyk(&self) -> [f64; 4] {
        let (r, g, b) = self.rgb();
        let (gray_like, native_ok) = match &self.state.colorspace {
            ColorSpace::Gray => (true, false),
            ColorSpace::Rgb => (false, false),
            ColorSpace::Cmyk => (false, true),
            ColorSpace::Indexed { table, .. } => (table.device_ncomp() == 1, true),
            ColorSpace::Separation { alt_ncomp, .. } => (*alt_ncomp == 1, true),
            ColorSpace::DeviceN { dn, .. } => (dn.alt_ncomp == 1, true),
            // `currentcmykcolor` reads black here (`ColorSpace::reads_black`).
            ColorSpace::Cie { .. } => (false, false),
            // An uncoloured pattern's components in its base space.
            ColorSpace::Pattern { base, .. } => match base.as_deref() {
                Some(ColorSpace::Cmyk) => (false, true),
                Some(ColorSpace::Rgb) => (false, false),
                Some(ColorSpace::DeviceN { dn, .. }) => (dn.alt_ncomp == 1, true),
                _ => (true, false),
            },
        };
        match self.state.cmyk {
            Some(c) if native_ok => c.map(f64::from),
            _ if gray_like => [0.0, 0.0, 0.0, 1.0 - r],
            _ => self.rgb_to_cmyk(r, g, b),
        }
    }

    /// RGB to CMYK as the PLRM does it (#1269), through the black-generation
    /// and undercolor-removal functions in force: `k = BG(min(c, m, y))`, and
    /// each of c, m, y is reduced by `UCR(min(c, m, y))` and clamped to 0..1
    /// (a negative removal adds ink). The initial `{pop 0}` for both gives
    /// `1-r, 1-g, 1-b, 0`, the only conversion there was before.
    fn rgb_to_cmyk(&self, r: f64, g: f64, b: f64) -> [f64; 4] {
        let (c, m, y) = (1.0 - r, 1.0 - g, 1.0 - b);
        if self.state.black_generation.is_none() && self.state.undercolor_removal.is_none() {
            return [c, m, y, 0.0];
        }
        let min = c.min(m).min(y).clamp(0.0, 1.0) as f32;
        let k = self
            .state
            .black_generation
            .as_ref()
            .map_or(0.0, |t| f64::from(t.lookup(min)));
        let ucr = self
            .state
            .undercolor_removal
            .as_ref()
            .map_or(0.0, |t| f64::from(t.lookup(min)));
        let [c, m, y] = [c, m, y].map(|v| (v - ucr).clamp(0.0, 1.0));
        [c, m, y, k]
    }

    pub fn line_width(&self) -> f64 {
        self.state.line_width
    }
}

fn clamp01(v: f64) -> f32 {
    v.clamp(0.0, 1.0) as f32
}

fn to_u8(v: f32) -> u8 {
    (v * 255.0).round() as u8
}

/// The raster's shader for the gradient `shading` under `ctm` (pattern or
/// user space to device), each end extending as `extend` says (#1040), as
/// `shfill` and a shading pattern (#1298) paint it: the shader, the
/// gradient of the smaller root for a radial whose circles are not nested
/// (`two_root_layer`), and the number of stops. `None` when it paints
/// nothing (an axis that collapses in f32, a degenerate radial gs leaves
/// empty, or geometry tiny-skia has no shader for).
fn gradient_parts(
    shading: &crate::shading::Shading,
    ctm: Transform,
    extend: [bool; 2],
) -> Option<(
    tiny_skia::Shader<'static>,
    Option<tiny_skia::Shader<'static>>,
    usize,
)> {
    // The raster's ramp with each end that does not extend closed by a
    // transparent stop at the same position (#1040). The stops always
    // run from 0 to 1, and with a zero-width step tiny-skia's gradient
    // takes the general (unclamped) stage: below 0 its first stop, from
    // 1 on its last, so past that end nothing is painted. Added after
    // `raster_stops`, whose resampling would blur the step.
    let ramp = extend_ramp(&shading.raster_stops(), extend);
    let nstops = ramp.len();
    // Coincident axial endpoints (Coords [x y x y]) are a no-op in
    // gs — nothing painted, even with Extend true. tiny-skia
    // 0.12's LinearGradient::new in Pad mode does *not* return
    // None for this, though: re-reading its source (a Codex
    // review's prompt to actually check, not the earlier read of
    // its doc comment that this file's design already rested on)
    // shows the degenerate-length branch returns
    // Some(SolidColor(last stop)) for Pad specifically — so
    // without this check the whole clip would have silently
    // filled with C1 instead of staying untouched. Checked before
    // construction rather than relying on the return value.
    //
    // Exact equality, not a small-but-nonzero epsilon: an earlier
    // draft used `< 1e-6` in *user* space, but that's scale-blind
    // — under a large CTM (`1e8 1e8 scale`), two Coords 1e-7 apart
    // (well under the threshold) still span 10 device units, a
    // visible near-hard transition this would have wrongly
    // skipped (a Codex review caught this). The one case actually
    // confirmed against gs is literal coincidence, which exact
    // equality catches precisely and is scale-invariant by
    // construction (equal points stay equal under any linear
    // transform); anything short of that renders as an ordinary,
    // if very sharp, gradient — exactly what gs would do too.
    //
    // Coincidence is decided on the f32 Coords tiny-skia is given
    // (#1041): `[250 0 250.000001 0]` is one point there, and gs 10.07.1
    // paints nothing for it, or for `[1000 0 1000.00001 0]`, under every
    // `/Extend`. pscat used to paint tiny-skia's solid last stop (and the
    // PDF recorded it, #1028), which only gs's picture of the f64-equal
    // case ruled out. `[0 0 1e-7 0]` stays a gradient: distinct in f32.
    if let crate::shading::ShadingKind::Axial { x0, y0, x1, y1 } = shading.kind
        && x0 as f32 == x1 as f32
        && y0 as f32 == y1 as f32
    {
        return None;
    }
    // A safety margin comfortably above tiny-skia's own internal
    // degenerate-length threshold (DEGENERATE_THRESHOLD =
    // 1/32768 ≈ 3e-5, checked against these *raw*, untransformed
    // points): if this shape's own characteristic length (axis
    // length for axial; the larger of the two radii or the
    // center-to-center distance for radial) is under `SAFE_LEN` in
    // raw user-space units, rescale the geometry *and* the
    // transform together so tiny-skia never sees a spuriously
    // short length — a pure reparametrization (the composed
    // mapping stays mathematically identical: `ctm.pre_scale(1/k,
    // 1/k)` undoes the `*k` on the points exactly), not an
    // approximation. Needed because raw user-space coordinates can
    // be any scale — found content sometimes authors geometry in
    // tiny units under a matching large CTM magnification — and
    // tiny-skia's fixed threshold has no way to know a "short" raw
    // length still spans real device pixels once the CTM is
    // applied. Confirmed concretely by a Codex review with
    // `/Coords [0 0 1e-7 0]` under `1e8 1e8 scale` (a visible
    // 10-device-pixel gradient, wrongly flattened to solid C1
    // without this).
    const SAFE_LEN: f32 = SHFILL_SAFE_LEN;
    // The gradient of the smaller root, for a radial whose larger root
    // can fall past an end that does not extend (`two_root_layer`).
    let mut smaller_root = None;
    let shader = match shading.kind {
        crate::shading::ShadingKind::Axial { x0, y0, x1, y1 } => {
            let (x0, y0, x1, y1) = (x0 as f32, y0 as f32, x1 as f32, y1 as f32);
            let len = fmath::hypotf(x1 - x0, y1 - y0);
            let k = if len > 0.0 && len < SAFE_LEN {
                SAFE_LEN / len
            } else {
                1.0
            };
            LinearGradient::new(
                Point::from_xy(x0 * k, y0 * k),
                Point::from_xy(x1 * k, y1 * k),
                gradient_stops(&ramp),
                SpreadMode::Pad,
                ctm.pre_scale(1.0 / k, 1.0 / k),
            )
        }
        crate::shading::ShadingKind::Radial {
            x0,
            y0,
            r0,
            x1,
            y1,
            r1,
        } => {
            let (x0, y0, r0, x1, y1, r1) = (
                x0 as f32, y0 as f32, r0 as f32, x1 as f32, y1 as f32, r1 as f32,
            );
            let char_len = r0.max(r1).max(fmath::hypotf(x1 - x0, y1 - y0));
            let k = if char_len > 0.0 && char_len < SAFE_LEN {
                SAFE_LEN / char_len
            } else {
                1.0
            };
            let (p0, p1) = (
                Point::from_xy(x0 * k, y0 * k),
                Point::from_xy(x1 * k, y1 * k),
            );
            let (r0, r1) = (r0 * k, r1 * k);
            let m = ctm.pre_scale(1.0 / k, 1.0 / k);
            let dist = fmath::hypotf(p1.x - p0.x, p1.y - p0.y);
            let stops = if degenerate_radial(dist, r0, r1) {
                // tiny-skia paints the first stop inside the circle and
                // the last outside; give it gs's picture (#1040).
                let c = degenerate_radial_inside(shading)?;
                vec![
                    GradientStop::new(0.0, c),
                    GradientStop::new(1.0, Color::TRANSPARENT),
                ]
            } else {
                // Circles neither inside the other (a cone): a point can
                // lie on two of them, and gs paints the larger t that
                // is in range. tiny-skia finds only the larger root, so
                // where that one is past an end that does not extend,
                // the smaller one is painted from a second gradient,
                // the same circles run backwards.
                if !extend[1] && dist > (r1 - r0).abs() {
                    let reversed: Vec<(f32, Color)> =
                        ramp.iter().rev().map(|&(t, c)| (1.0 - t, c)).collect();
                    smaller_root = RadialGradient::new(
                        p1,
                        r1,
                        p0,
                        r0,
                        gradient_stops(&reversed),
                        SpreadMode::Pad,
                        m,
                    );
                }
                gradient_stops(&ramp)
            };
            RadialGradient::new(p0, r0, p1, r1, stops, SpreadMode::Pad, m)
        }
    };
    // Degenerate geometry that genuinely has no shader (e.g. both
    // radii ~0) — tiny-skia returns None; treat as a no-op rather
    // than an error, consistent with how other geometric
    // degeneracies in this file (e.g. a singular CTM at
    // device_to_user) fail soft rather than raising. A coincident-
    // center, equal-*positive*-radius radial does *not* fall here:
    // tiny-skia paints it as its first stop inside the circle and its
    // last outside, and the stops handed to it above make that gs's
    // disk (`degenerate_radial_inside`, #1040).
    // Unlike `fill`/`stroke`, `shfill` never touches the current
    // path — it paints the clip region, per the PLRM — so both the
    // degenerate no-op below and the normal case leave it alone.
    Some((shader?, smaller_root, nstops))
}

/// A shading's raster ramp as tiny-skia colours, with a transparent stop
/// closing each end `extend` leaves off (#1040), at that end's own
/// position: a zero-width step, so the ramp itself is unchanged.
fn extend_ramp(stops: &[(f32, f32, f32, f32)], extend: [bool; 2]) -> Vec<(f32, Color)> {
    let mut ramp = Vec::with_capacity(stops.len() + 2);
    if !extend[0] {
        ramp.push((0.0, Color::TRANSPARENT));
    }
    ramp.extend(
        stops
            .iter()
            .map(|&(t, r, g, b)| (t, Color::from_rgba(r, g, b, 1.0).unwrap_or(Color::BLACK))),
    );
    if !extend[1] {
        ramp.push((1.0, Color::TRANSPARENT));
    }
    ramp
}

/// The bounding box `[llx, lly, urx, ury]` of four points.
/// The whole-pixel rectangle `(x, y, w, h)` of the box `[x0, y0, x1, y1]`
/// (device space) on a `canvas`, or `None` when none of it is there (or a
/// bound is not a number).
fn canvas_rect(b: [f64; 4], (pw, ph): (u32, u32)) -> Option<(i32, i32, u32, u32)> {
    let (x0, y0) = (b[0].floor().max(0.0), b[1].floor().max(0.0));
    let (x1, y1) = (
        b[2].ceil().min(f64::from(pw)),
        b[3].ceil().min(f64::from(ph)),
    );
    (x1 > x0 && y1 > y0).then_some((x0 as i32, y0 as i32, (x1 - x0) as u32, (y1 - y0) as u32))
}

fn corners_box(c: [(f64, f64); 4]) -> [f64; 4] {
    c.iter().fold(
        [
            f64::INFINITY,
            f64::INFINITY,
            f64::NEG_INFINITY,
            f64::NEG_INFINITY,
        ],
        |b, &(x, y)| [b[0].min(x), b[1].min(y), b[2].max(x), b[3].max(y)],
    )
}

fn gradient_stops(ramp: &[(f32, Color)]) -> Vec<GradientStop> {
    ramp.iter().map(|&(t, c)| GradientStop::new(t, c)).collect()
}

/// tiny-skia's degenerate radial (its `DEGENERATE_THRESHOLD`, 2^-15, on the
/// numbers it is given): (nearly) one circle twice, which it paints as its
/// first stop inside and its last outside.
const DEGENERATE: f32 = 1.0 / (1 << 15) as f32;

fn degenerate_radial(dist: f32, r0: f32, r1: f32) -> bool {
    dist <= DEGENERATE && (r0 - r1).abs() <= DEGENERATE && r1 > DEGENERATE
}

/// What gs paints inside a degenerate radial's circle (#1040): the start
/// colour if the start extends, but for circles that shrink the end colour
/// if the end extends. Outside, nothing, whatever `/Extend` says.
/// Confirmed with gs 10.07.1 on `[50 50 20 50 50 20]`, `20.00001 -> 20` and
/// `20 -> 20.00001` under each of the four `/Extend`s.
fn degenerate_radial_inside(shading: &crate::shading::Shading) -> Option<Color> {
    let crate::shading::ShadingKind::Radial { r0, r1, .. } = shading.kind else {
        return None;
    };
    let ((r, g, b), on) = if r0 > r1 {
        (
            shading.stops.last().map(|s| (s.1, s.2, s.3))?,
            shading.extend[1],
        )
    } else {
        (
            shading.stops.first().map(|s| (s.1, s.2, s.3))?,
            shading.extend[0],
        )
    };
    on.then(|| Color::from_rgba(r, g, b, 1.0).unwrap_or(Color::BLACK))
}

/// A `w` x `h` layer of a radial shading whose circles are not nested, so a
/// point can lie on two of them (#1040). gs paints the larger t in range;
/// tiny-skia's gradient knows only the larger root, which an end that does
/// not extend leaves transparent. `smaller` (the circles run backwards, so
/// its larger root is the smaller one) is painted first and `larger` over
/// it. Painted in strips under the limits, as `shfill` paints the page.
fn two_root_layer(
    smaller: tiny_skia::Shader<'static>,
    larger: tiny_skia::Shader<'static>,
    w: usize,
    h: usize,
    nstops: usize,
    probe: &crate::limits::LimitProbe,
) -> Result<Pixmap, PsError> {
    probe.check_alloc(w.saturating_mul(h).saturating_mul(4))?;
    let mut layer = Pixmap::new(w as u32, h as u32).ok_or(PsError::Limitcheck)?;
    let rows = if probe.is_none() {
        h
    } else {
        shfill_strip_rows(w, nstops)
    };
    for shader in [smaller, larger] {
        let paint = Paint {
            shader,
            force_hq_pipeline: true,
            ..Default::default()
        };
        let mut y = 0;
        while y < h {
            let y1 = (y + rows).min(h);
            probe.check(0)?;
            if let Some(strip) = tiny_skia::Rect::from_ltrb(0.0, y as f32, w as f32, y1 as f32) {
                layer.fill_rect(strip, &paint, Transform::identity(), None);
            }
            y = y1;
        }
    }
    Ok(layer)
}

/// The convex polygon `poly` clipped to the rectangle `(x0, y0, x1, y1)`
/// (Sutherland-Hodgman, one edge at a time).
pub(crate) fn clip_polygon(
    poly: &[(f64, f64)],
    (x0, y0, x1, y1): (f64, f64, f64, f64),
) -> Vec<(f64, f64)> {
    let mut out: Vec<(f64, f64)> = poly.to_vec();
    // (axis, bound, keep the side >= bound?)
    for (axis, bound, above) in [(0, x0, true), (0, x1, false), (1, y0, true), (1, y1, false)] {
        let input = std::mem::take(&mut out);
        let coord = |p: (f64, f64)| if axis == 0 { p.0 } else { p.1 };
        let inside = |p: (f64, f64)| {
            if above {
                coord(p) >= bound
            } else {
                coord(p) <= bound
            }
        };
        for (i, &cur) in input.iter().enumerate() {
            let prev = input[(i + input.len() - 1) % input.len()];
            if inside(cur) != inside(prev) {
                let t = (bound - coord(prev)) / (coord(cur) - coord(prev));
                out.push((prev.0 + t * (cur.0 - prev.0), prev.1 + t * (cur.1 - prev.1)));
            }
            if inside(cur) {
                out.push(cur);
            }
        }
    }
    out
}

/// The convex polygon `q` as a path, for a `w` x `h` layer's mask. It is
/// clipped to the layer (a pixel of margin) in f64 first: tiny-skia's
/// anti-aliased fill panics or drops a path whose corners lie around 1e9
/// device pixels away, which a crafted Matrix, Domain or BBox reaches (gs
/// paints those). The clipped polygon covers the same pixels.
fn quad_path(q: &[(f64, f64)], w: usize, h: usize) -> Option<tiny_skia::Path> {
    let q = clip_polygon(q, (-1.0, -1.0, w as f64 + 1.0, h as f64 + 1.0));
    if q.len() < 3 {
        return None;
    }
    let mut pb = tiny_skia::PathBuilder::new();
    pb.move_to(q[0].0 as f32, q[0].1 as f32);
    for &(x, y) in &q[1..] {
        pb.line_to(x as f32, y as f32);
    }
    pb.close();
    pb.finish()
}

/// A Type 1 shading's space to device space (#1039): its `/Matrix`, then
/// `ctm`, as `[a b c d tx ty]` in f64.
fn function_to_device(m: [f64; 6], ctm: Transform) -> [f64; 6] {
    let c = [ctm.sx, ctm.ky, ctm.kx, ctm.sy, ctm.tx, ctm.ty].map(f64::from);
    [
        m[0] * c[0] + m[1] * c[2],
        m[0] * c[1] + m[1] * c[3],
        m[2] * c[0] + m[3] * c[2],
        m[2] * c[1] + m[3] * c[3],
        m[4] * c[0] + m[5] * c[2] + c[4],
        m[4] * c[1] + m[5] * c[3] + c[5],
    ]
}

/// `t`'s inverse linear part and whether `t` is usable: finite with a
/// nonzero determinant.
fn function_inverse(t: &[f64; 6]) -> Option<[f64; 4]> {
    let det = t[0] * t[3] - t[1] * t[2];
    let fine = det != 0.0 && det.is_finite() && t.iter().all(|v| v.is_finite());
    fine.then(|| [t[3] / det, -t[1] / det, -t[2] / det, t[0] / det])
}

/// The four corners of the Domain `[x0 x1 y0 y1]` under `t`.
fn function_domain_quad(t: &[f64; 6], [x0, x1, y0, y1]: [f64; 4]) -> [(f64, f64); 4] {
    let map = |x: f64, y: f64| (t[0] * x + t[2] * y + t[4], t[1] * x + t[3] * y + t[5]);
    [map(x0, y0), map(x1, y0), map(x1, y1), map(x0, y1)]
}

/// A shading's raster layer through the transfer `t` (#1267, #1595), in
/// place. Returns the work done: a unit per pixel, held against the limits
/// before the first pixel changes (`spent` is the work the caller has
/// already counted), and looked at again after every [`POLL_PIXELS`] and
/// after the last.
fn map_layer(
    t: &crate::transfer::Transfer,
    layer: &mut Pixmap,
    spent: u64,
    probe: &crate::limits::LimitProbe,
) -> Result<u64, PsError> {
    let work = (layer.width() as u64).saturating_mul(layer.height() as u64);
    probe.check(spent.saturating_add(work) / 1024)?;
    let mut done = 0u64;
    for chunk in layer.pixels_mut().chunks_mut(POLL_PIXELS) {
        t.apply_pixels(chunk);
        done += chunk.len() as u64;
        // The look after the last chunk is the one after all of it.
        probe.check(spent.saturating_add(done) / 1024)?;
    }
    Ok(work)
}

/// The `/BBox` `(llx, lly, urx, ury)` corners under `t` (pattern or user
/// space to device), in f64.
fn bbox_quad(t: Transform, (llx, lly, urx, ury): (f64, f64, f64, f64)) -> [(f64, f64); 4] {
    let [a, b, c, d, e, f] = [t.sx, t.ky, t.kx, t.sy, t.tx, t.ty].map(f64::from);
    let map = |x: f64, y: f64| (a * x + c * y + e, b * x + d * y + f);
    [map(llx, lly), map(urx, lly), map(urx, ury), map(llx, ury)]
}

/// A shading pattern's raster (#1298): `shading` painted in pattern space,
/// which `matrix` maps to the device, into a transparent `w` x `h` layer
/// whose top-left is device pixel `(x0, y0)`. `background` is painted
/// first and the shading over it, both inside the `/BBox`; the ends extend
/// as `/Extend` says. The shading is what `shfill` paints with the CTM at
/// `matrix` and no clip, from the same pieces (`gradient_parts`,
/// `two_root_layer`, `function_layer`). A matrix that is not invertible
/// paints nothing. Returns the layer and its work, in `shfill`'s units,
/// held against the step limit before anything is painted.
///
/// `transfer` (#1595) is the transfer function the pattern was made under:
/// a Type 1 or mesh shading's own layer goes through it before it is laid
/// over the background. A gradient's stops are mapped when the pattern is
/// made, and `background` is given mapped, so neither goes through it again.
pub(crate) fn shading_layer(
    shading: &crate::shading::ParsedShading,
    background: Option<(f32, f32, f32)>,
    transfer: Option<&crate::transfer::Transfer>,
    matrix: Transform,
    (x0, y0, w, h): (i32, i32, u32, u32),
    probe: &crate::limits::LimitProbe,
) -> Result<(Pixmap, u64), PsError> {
    use crate::shading::ParsedShading;
    let (wu, hu) = (w as usize, h as usize);
    // The layer itself, whatever paints into it: allocated, the background
    // and the BBox mask painted over every pixel, then the mark composites
    // it. Charged on every path, a shading that paints nothing included,
    // and held against the step limit before anything is done (Codex round
    // 2 on PR #1367: a background-only layer ran uncharged).
    let base = shfill_work(wu, hu, 2);
    probe.check(base / 1024)?;
    // The layer, the BBox mask, and a two-root or Type 1 layer over it.
    probe.check_alloc(wu.saturating_mul(hu).saturating_mul(9))?;
    let mut layer = Pixmap::new(w, h).ok_or(PsError::Limitcheck)?;
    if matrix.invert().is_none() {
        return Ok((layer, base));
    }
    // Pattern space to the layer's pixels.
    let ctm = Transform::from_translate(-(x0 as f32), -(y0 as f32)).pre_concat(matrix);
    let bbox = match shading {
        ParsedShading::Gradient(g) => g.bbox,
        ParsedShading::Function(f) => f.bbox,
        ParsedShading::Mesh(m) => m.bbox,
    }
    .map(|b| bbox_quad(ctm, b));
    let mask = match &bbox {
        Some(q) => {
            let mut m = tiny_skia::Mask::new(w, h).ok_or(PsError::Limitcheck)?;
            if let Some(p) = quad_path(q, wu, hu) {
                m.fill_path(&p, FillRule::Winding, true, Transform::identity());
            }
            Some(m)
        }
        None => None,
    };
    let whole = tiny_skia::Rect::from_xywh(0.0, 0.0, w as f32, h as f32);
    if let (Some((r, g, b)), Some(rect)) = (background, whole) {
        let mut paint = Paint::default();
        paint.set_color_rgba8(to_u8(r), to_u8(g), to_u8(b), 255);
        layer.fill_rect(rect, &paint, Transform::identity(), mask.as_ref());
    }
    let work = match shading {
        ParsedShading::Gradient(g) => {
            let Some((shader, smaller, nstops)) = gradient_parts(g, ctm, g.extend) else {
                return Ok((layer, base));
            };
            let passes = if smaller.is_some() { 3 } else { 1 };
            let mut work = shfill_work(wu, hu, nstops)
                .saturating_mul(passes)
                .saturating_add(base);
            if smaller.is_some() {
                // The SVG then holds a second gradient of every stop (#1370),
                // charged on every mark though a page writes it once: on
                // purpose conservative.
                work = work.saturating_add(svg_second_gradient_work(g.stops.len()));
                probe.check_alloc(g.stops.len().saturating_mul(SVG_STOP_BYTES))?;
            }
            probe.check(work / 1024)?;
            match smaller {
                Some(smaller) => {
                    let top = two_root_layer(smaller, shader, wu, hu, nstops, probe)?;
                    layer.draw_pixmap(
                        0,
                        0,
                        top.as_ref(),
                        &tiny_skia::PixmapPaint::default(),
                        Transform::identity(),
                        mask.as_ref(),
                    );
                }
                None => {
                    let paint = Paint {
                        shader,
                        force_hq_pipeline: true,
                        ..Default::default()
                    };
                    let rows = if probe.is_none() {
                        hu
                    } else {
                        shfill_strip_rows(wu, nstops)
                    };
                    let mut y = 0;
                    while y < hu {
                        let y1 = (y + rows).min(hu);
                        probe.check(0)?;
                        if let Some(strip) =
                            tiny_skia::Rect::from_ltrb(0.0, y as f32, w as f32, y1 as f32)
                        {
                            layer.fill_rect(strip, &paint, Transform::identity(), mask.as_ref());
                        }
                        y = y1;
                    }
                }
            }
            work
        }
        ParsedShading::Function(f) => {
            let t = function_to_device(f.matrix, ctm);
            let [dx0, dx1, dy0, dy1] = f.domain;
            let Some(inv) = function_inverse(&t).filter(|_| dx0 != dx1 && dy0 != dy1) else {
                return Ok((layer, base));
            };
            let work = shfill_work(wu, hu, 64)
                .saturating_add(shfill_work(wu, hu, 2))
                .saturating_add(base);
            probe.check(work / 1024)?;
            let to_shading = |dx: f64, dy: f64| {
                let (u, v) = (dx - t[4], dy - t[5]);
                (inv[0] * u + inv[2] * v, inv[1] * u + inv[3] * v)
            };
            let domain = function_domain_quad(&t, f.domain);
            let mut top = function_layer(
                f,
                (0.0, 0.0, wu, hu),
                to_shading,
                domain.to_vec(),
                bbox.map(|q| q.to_vec()),
                probe,
            )?;
            let mapped = match transfer {
                Some(t) => map_layer(t, &mut top, work, probe)?,
                None => 0,
            };
            layer.draw_pixmap(
                0,
                0,
                top.as_ref(),
                &tiny_skia::PixmapPaint::default(),
                Transform::identity(),
                None,
            );
            work.saturating_add(mapped)
        }
        ParsedShading::Mesh(m) => {
            // A mesh pattern (#1378): decoded and painted as `shfill` paints
            // it, its work (each triangle and its box) and its coverage
            // buffers held against the limits before it is painted.
            // The decoding and the painting are counted by `mesh` as they
            // are done, and charged whatever happens.
            let mesh = m.decode(probe)?;
            let t = [ctm.sx, ctm.ky, ctm.kx, ctm.sy, ctm.tx, ctm.ty].map(f64::from);
            let before = shfill_work(wu, hu, 2).saturating_add(base);
            crate::mesh::check(probe, before)?;
            probe.check_alloc(wu.saturating_mul(hu).saturating_mul(8))?;
            // Mapped inside `mesh_layer`, where gs maps a mesh (#1649).
            let top = crate::mesh::mesh_layer(
                m,
                &mesh,
                &t,
                (0.0, 0.0, wu, hu),
                bbox.as_ref().map(|q| &q[..]),
                before,
                transfer,
                probe,
            )?;
            layer.draw_pixmap(
                0,
                0,
                top.as_ref(),
                &tiny_skia::PixmapPaint::default(),
                Transform::identity(),
                None,
            );
            before
        }
    };
    Ok((layer, work))
}

/// A Type 1 shading's layer (#1039): `w` x `h` device pixels from
/// `(x0, y0)`, each the function's colour at its centre (`to_shading` maps
/// a device point into shading space), multiplied by the coverage of the
/// Domain parallelogram `domain` and of the `/BBox` one, both given in the
/// layer's own pixels. Premultiplied, so outside them it is transparent.
fn function_layer(
    shading: &crate::shading::FunctionShading,
    (x0, y0, w, h): (f64, f64, usize, usize),
    to_shading: impl Fn(f64, f64) -> (f64, f64),
    domain: Vec<(f64, f64)>,
    bbox: Option<Vec<(f64, f64)>>,
    probe: &crate::limits::LimitProbe,
) -> Result<Pixmap, PsError> {
    let mut layer = Pixmap::new(w as u32, h as u32).ok_or(PsError::Limitcheck)?;
    let mut cover = tiny_skia::Mask::new(w as u32, h as u32).ok_or(PsError::Limitcheck)?;
    let quad = |q: &[(f64, f64)]| quad_path(q, w, h);
    if let Some(p) = quad(&domain) {
        cover.fill_path(&p, FillRule::Winding, true, Transform::identity());
    }
    if let Some(q) = bbox {
        let mut cut = tiny_skia::Mask::new(w as u32, h as u32).ok_or(PsError::Limitcheck)?;
        if let Some(p) = quad(&q) {
            cut.fill_path(&p, FillRule::Winding, true, Transform::identity());
        }
        for (c, k) in cover.data_mut().iter_mut().zip(cut.data()) {
            *c = ((u16::from(*c) * u16::from(*k)) / 255) as u8;
        }
    }
    let rows = shfill_strip_rows(w, 64);
    // A calculator function's operations are charged as they run (#1273),
    // up to thousands a pixel: the limits are looked at every row then.
    let calc = shading.has_calculator();
    let cov = cover.data();
    let px = layer.data_mut();
    for y in 0..h {
        if calc {
            crate::mesh::check(probe, 0)?;
        } else if y % rows == 0 {
            probe.check(0)?;
        }
        let dy = y0 + y as f64 + 0.5;
        for x in 0..w {
            // Within a wide row too, every 64 pixels (Codex round 3 on
            // #1273: 8000 pixels of a costly function ran far past a limit).
            if calc && x % 64 == 63 {
                crate::mesh::check(probe, 0)?;
            }
            let k = y * w + x;
            let a = cov[k];
            if a == 0 {
                continue;
            }
            let (u, v) = to_shading(x0 + x as f64 + 0.5, dy);
            let (r, g, b) = shading.rgb_at(u, v);
            let pm = |c: f32| ((u16::from(to_u8(c)) * u16::from(a) + 127) / 255) as u8;
            px[k * 4..k * 4 + 4].copy_from_slice(&[pm(r), pm(g), pm(b), a]);
        }
    }
    // The last row's operations too, before the layer is painted (Codex
    // round 1 on #1273).
    if calc {
        crate::mesh::check(probe, 0)?;
    }
    Ok(layer)
}

/// The characteristic length under which `shfill` rescales a shading's
/// geometry before tiny-skia sees it (`Gfx::shfill_limited`).
const SHFILL_SAFE_LEN: f32 = 1.0;

/// What the SVG and PDF recorders write for one `shfill`
/// (`vector_shading`).
enum VectorShading<'a> {
    /// Nothing painted.
    Nothing,
    /// A real gradient: geometry under `SHFILL_SAFE_LEN` rescaled, with the
    /// inverse folded into `ctm`.
    Shading {
        kind: crate::svg::ShKind,
        ctm: [f32; 6],
        stops: std::borrow::Cow<'a, [(f32, f32, f32, f32)]>,
        extend: [bool; 2],
        /// The rescale: `kind` is the shading's geometry times this.
        k: f32,
    },
}

/// The shading as the vector recorders write it, so a reader paints what
/// the raster painted (#1028 for PDF, #1041 for SVG).
///
/// Geometry whose characteristic length is under `SHFILL_SAFE_LEN` is
/// rescaled, with the inverse folded into the transform, exactly as for the
/// raster: the composed map is unchanged, and the numbers stay in a range
/// every reader holds precisely. resvg, for one, has tiny-skia's 2^-15
/// tolerance, and would flatten `/Coords [0 0 1e-7 0]` under `1e8 scale`.
/// The same k as the raster's (same f32 arithmetic), so the degenerate
/// tests below see the numbers tiny-skia saw.
///
/// Two (nearly) coincident circles of (nearly) one radius are tiny-skia's
/// degenerate case, and the raster paints gs's picture of it (#1040): a
/// disk of one colour, or nothing. Readers paint those circles otherwise
/// (CoreGraphics nothing, an SVG renderer the last colour everywhere), so
/// the disk is recorded: a radial from the centre out to the radius, one
/// colour, extending neither end (Codex reviews of #1028).
///
/// An axis that collapses in f32 never gets here: like gs, the raster
/// paints nothing for it (#1041).
fn vector_shading(shading: &crate::shading::Shading, ctm: Transform) -> VectorShading<'_> {
    use crate::shading::ShadingKind as K;
    let char_len = match shading.kind {
        K::Axial { x0, y0, x1, y1 } => {
            let (x0, y0, x1, y1) = (x0 as f32, y0 as f32, x1 as f32, y1 as f32);
            fmath::hypotf(x1 - x0, y1 - y0)
        }
        K::Radial {
            x0,
            y0,
            r0,
            x1,
            y1,
            r1,
        } => {
            let (x0, y0, r0, x1, y1, r1) = (
                x0 as f32, y0 as f32, r0 as f32, x1 as f32, y1 as f32, r1 as f32,
            );
            r0.max(r1).max(fmath::hypotf(x1 - x0, y1 - y0))
        }
    };
    let k = if char_len > 0.0 && char_len < SHFILL_SAFE_LEN {
        SHFILL_SAFE_LEN / char_len
    } else {
        1.0
    };
    let m = ctm.pre_scale(1.0 / k, 1.0 / k);
    let ctm = [m.sx, m.ky, m.kx, m.sy, m.tx, m.ty];
    match sh_kind(shading.kind, k) {
        crate::svg::ShKind::Radial {
            x0,
            y0,
            r0,
            x1,
            y1,
            r1,
        } if degenerate_radial(fmath::hypotf(x1 - x0, y1 - y0), r0, r1) => {
            let Some(c) = degenerate_radial_inside(shading) else {
                return VectorShading::Nothing;
            };
            let (r, g, b) = (c.red(), c.green(), c.blue());
            VectorShading::Shading {
                kind: crate::svg::ShKind::Radial {
                    x0,
                    y0,
                    r0: 0.0,
                    x1: x0,
                    y1: y0,
                    r1,
                },
                ctm,
                stops: std::borrow::Cow::Owned(vec![(0.0, r, g, b), (1.0, r, g, b)]),
                extend: [false, false],
                k,
            }
        }
        kind => VectorShading::Shading {
            kind,
            ctm,
            stops: std::borrow::Cow::Borrowed(&shading.stops),
            extend: shading.extend,
            k,
        },
    }
}

/// `shfill` geometry for the vector recorders, its lengths multiplied by
/// `k` (the SAFE_LEN rescale, `vector_shading`).
fn sh_kind(kind: crate::shading::ShadingKind, k: f32) -> crate::svg::ShKind {
    use crate::shading::ShadingKind as K;
    match kind {
        K::Axial { x0, y0, x1, y1 } => crate::svg::ShKind::Axial {
            x0: x0 as f32 * k,
            y0: y0 as f32 * k,
            x1: x1 as f32 * k,
            y1: y1 as f32 * k,
        },
        K::Radial {
            x0,
            y0,
            r0,
            x1,
            y1,
            r1,
        } => crate::svg::ShKind::Radial {
            x0: x0 as f32 * k,
            y0: y0 as f32 * k,
            r0: r0 as f32 * k,
            x1: x1 as f32 * k,
            y1: y1 as f32 * k,
            r1: r1 as f32 * k,
        },
    }
}

#[cfg(test)]
mod tests {
    /// `PsPath::tight_bounds` (#1652) is the curve's extremes, not its
    /// control points', and a `moveto` nothing leaves draws nothing.
    #[test]
    fn tight_bounds_are_the_extremes_of_a_curve() {
        let p = |x: f32, y: f32| DevPoint { x, y };
        let mut path = PsPath::default();
        path.move_to(p(0.0, 0.0));
        path.curve_to(p(0.0, 10.0), p(10.0, 10.0), p(10.0, 0.0));
        let b = path.tight_bounds().expect("a curve draws");
        assert!((b[0], b[1], b[2]) == (0.0, 0.0, 10.0), "{b:?}");
        // The curve peaks at 7.5 (t = 1/2), not at its control points' 10.
        assert!((b[3] - 7.5).abs() < 1e-9, "{b:?}");
        let mut lone = PsPath::default();
        lone.move_to(p(3.0, 4.0));
        assert_eq!(lone.tight_bounds(), None);
        lone.move_to(p(5.0, 6.0));
        lone.line_to(p(7.0, 6.5));
        assert_eq!(lone.tight_bounds(), Some([5.0, 6.0, 7.0, 6.5]));
    }

    use super::*;

    /// `ClipShape::of` (#1726) against a byte-at-a-time reading, on masks
    /// whose widths are and are not multiples of the eight-byte stride,
    /// with the odd pixel at each end of a word.
    #[test]
    fn clip_shape_matches_a_plain_scan() {
        fn plain(m: &tiny_skia::Mask) -> ClipShape {
            let (w, h) = (m.width() as usize, m.height() as usize);
            let at = |x: usize, y: usize| m.data()[y * w + x];
            let lit: Vec<(usize, usize)> = (0..h)
                .flat_map(|y| (0..w).map(move |x| (x, y)))
                .filter(|&(x, y)| at(x, y) != 0)
                .collect();
            if lit.is_empty() {
                return ClipShape::Rect([0; 4]);
            }
            let b = [
                lit.iter().map(|p| p.0).min().unwrap_or(0),
                lit.iter().map(|p| p.1).min().unwrap_or(0),
                lit.iter().map(|p| p.0).max().unwrap_or(0) + 1,
                lit.iter().map(|p| p.1).max().unwrap_or(0) + 1,
            ];
            let solid = (0..h).all(|y| {
                (0..w).all(|x| {
                    let inside = x >= b[0] && x < b[2] && y >= b[1] && y < b[3];
                    at(x, y) == if inside { 255 } else { 0 }
                })
            });
            let b32 = b.map(|v| v as u32);
            match (solid, b == [0, 0, w, h]) {
                (true, true) => ClipShape::Full,
                (true, false) => ClipShape::Rect(b32),
                (false, _) => ClipShape::Partial(b32),
            }
        }
        for w in [1u32, 7, 8, 9, 15, 16, 17, 23] {
            let h = 5u32;
            let mut cases: Vec<Vec<(u32, u32, u8)>> = vec![vec![]];
            for x in [0, w / 2, w - 1] {
                for v in [1u8, 128, 255] {
                    cases.push(vec![(x, 2, v)]);
                }
            }
            // A solid box, a box with a hole, a box with a gap row, two
            // rows of different spans, everything.
            let boxed = |x0: u32, x1: u32, rows: &[u32]| -> Vec<(u32, u32, u8)> {
                rows.iter()
                    .flat_map(|&y| (x0..x1).map(move |x| (x, y, 255)))
                    .collect()
            };
            cases.push(boxed(0, w, &[1, 2, 3]));
            cases.push(boxed(w / 3, w, &[0, 1]));
            cases.push(boxed(0, w, &[0, 1, 2, 3, 4]));
            cases.push(boxed(0, w, &[1, 3]));
            let mut ragged = boxed(0, w, &[1]);
            ragged.extend(boxed(0, w.div_ceil(2), &[2]));
            cases.push(ragged);
            let mut holed = boxed(0, w, &[1, 2, 3]);
            holed.push((w - 1, 2, 0));
            cases.push(holed);
            for case in cases {
                let mut m = tiny_skia::Mask::new(w, h).expect("mask");
                for &(x, y, v) in &case {
                    m.data_mut()[(y * w + x) as usize] = v;
                }
                assert_eq!(ClipShape::of(&m), plain(&m), "w {w}: {case:?}");
            }
        }
    }

    fn pt(x: f32, y: f32) -> DevPoint {
        DevPoint { x, y }
    }

    /// A transfer that inverts, in a graphics state.
    fn inverting() -> Gfx {
        let mut gfx = Gfx::new(8, 8).expect("pixmap");
        let mut map = [0.0f32; crate::transfer::SAMPLES];
        for (k, v) in map.iter_mut().enumerate() {
            *v = 1.0 - k as f32 / (crate::transfer::SAMPLES - 1) as f32;
        }
        let p = crate::object::Object::procedure(Vec::new());
        gfx.set_transfer(std::rc::Rc::new(crate::transfer::Transfer::new(
            [p.clone(), p.clone(), p.clone(), p],
            [map, map, map],
        )));
        gfx
    }

    #[test]
    fn a_shading_layer_through_the_transfer_is_held_against_the_limits() {
        // 2048 x 1536 pixels: three million, so a step per 1024 is 3072, and
        // three-odd chunks of POLL_PIXELS each followed by a look (#1267).
        let gfx = inverting();
        let mut layer = Pixmap::new(2048, 1536).expect("layer");
        let before = crate::limits::CHECKS.with(|c| c.get());
        let work = gfx
            .transfer_layer(&mut layer, 0, &crate::limits::LimitProbe::NONE)
            .expect("no limit");
        assert_eq!(work, 2048 * 1536);
        let looks = crate::limits::CHECKS.with(|c| c.get()) - before;
        assert!(looks >= 4, "one look ahead and one per chunk: {looks}");
        // The work already spent counts: 100 steps left, 3000 spent by the
        // shading, and the layer's own 3072 not yet done.
        let spent_probe = crate::limits::LimitProbe {
            steps_left: Some(4000),
            ..crate::limits::LimitProbe::NONE
        };
        let mut layer = Pixmap::new(2048, 1536).expect("layer");
        layer.fill(tiny_skia::Color::BLACK);
        assert_eq!(
            gfx.transfer_layer(&mut layer, 3_000_000, &spent_probe),
            Err(PsError::StepsExceeded)
        );
        assert_eq!(layer.pixels()[0].red(), 0, "untouched");
        // A step cap below that work refuses before a pixel changes.
        let probe = crate::limits::LimitProbe {
            steps_left: Some(100),
            ..crate::limits::LimitProbe::NONE
        };
        let mut layer = Pixmap::new(2048, 1536).expect("layer");
        layer.fill(tiny_skia::Color::BLACK);
        assert_eq!(
            gfx.transfer_layer(&mut layer, 0, &probe),
            Err(PsError::StepsExceeded)
        );
        assert_eq!(layer.pixels()[0].red(), 0, "untouched");
        // And with no transfer there is no work and no look.
        let plain = Gfx::new(8, 8).expect("pixmap");
        assert_eq!(plain.transfer_layer(&mut layer, 0, &probe), Ok(0));
    }

    /// One subpath of `n` lines, every point distinct.
    fn long_path(n: usize) -> PsPath {
        let mut p = PsPath::default();
        p.move_to(pt(0.0, 0.0));
        for i in 1..=n {
            p.line_to(pt(i as f32, 0.0));
        }
        p
    }

    #[test]
    fn reversed_limited_with_no_limit_gives_the_count_and_the_other_end() {
        let p = long_path(10_000);
        let (r, count) = p
            .reversed_limited(&crate::limits::LimitProbe::NONE)
            .expect("no limit");
        assert_eq!(count, 10_001);
        assert_eq!(r.current(), Some(pt(0.0, 0.0)));
        assert!(matches!(r.segs[0], Seg::Move(q) if q == pt(10_000.0, 0.0)));
    }

    /// #1266: a stop leaves the caller its path (the result is a new one),
    /// and comes from inside the copy, not after it.
    #[test]
    fn reversed_limited_stops_on_the_step_limit_inside_the_copy() {
        let p = long_path(20_000);
        let probe = crate::limits::LimitProbe {
            steps_left: Some(5),
            ..crate::limits::LimitProbe::NONE
        };
        assert_eq!(
            p.reversed_limited(&probe).err(),
            Some(PsError::StepsExceeded)
        );
        assert_eq!(p.segs.len(), 20_001);
        // 20,001 segments are 19 steps: a budget of 19 passes, 18 does not.
        let at = |steps_left| crate::limits::LimitProbe {
            steps_left: Some(steps_left),
            ..crate::limits::LimitProbe::NONE
        };
        assert!(p.reversed_limited(&at(19)).is_ok());
        assert_eq!(
            p.reversed_limited(&at(18)).err(),
            Some(PsError::StepsExceeded)
        );
    }

    #[test]
    fn reversed_limited_stops_on_the_time_limit() {
        let p = long_path(10_000);
        let probe = crate::limits::LimitProbe {
            deadline_ns: Some(0),
            ..crate::limits::LimitProbe::NONE
        };
        assert_eq!(
            p.reversed_limited(&probe).err(),
            Some(PsError::TimeExceeded)
        );
    }

    /// The copy is refused before it is made when it cannot fit.
    #[test]
    fn reversed_limited_refuses_a_copy_the_heap_cap_cannot_hold() {
        let p = long_path(10_000);
        let probe = crate::limits::LimitProbe::memory_only(Some((0, 1000)));
        assert_eq!(
            p.reversed_limited(&probe).err(),
            Some(PsError::MemoryExceeded)
        );
        let roomy = crate::limits::LimitProbe::memory_only(Some((0, 64 << 20)));
        assert!(p.reversed_limited(&roomy).is_ok());
    }

    /// Looks at the limits `reversed_limited` makes on `path`.
    fn polls_of(path: &PsPath) -> u64 {
        let before = crate::limits::CHECKS.with(std::cell::Cell::get);
        path.reversed_limited(&crate::limits::LimitProbe::NONE)
            .expect("no limit");
        crate::limits::CHECKS.with(std::cell::Cell::get) - before
    }

    /// #1266 round 1: a copy of move/close-only subpaths writes segments
    /// that no line or curve loop counts, and has to be polled and charged
    /// all the same. `newpath 1000000 { 0 0 moveto closepath } repeat` is
    /// this shape: 2,000,000 segments out, none of them a line.
    #[test]
    fn reversed_limited_polls_while_it_writes_moves_and_closes() {
        let mut empties = PsPath::default();
        for i in 0..10_000 {
            empties.move_to(pt(i as f32, 0.0));
            empties.close();
        }
        // 20,000 segments in, 20,000 out. Two passes over the input poll
        // every 4096 (4 each), the copy polls every 4096 written (4), and
        // one last look at the end.
        assert_eq!(polls_of(&empties), 4 + 4 + 4 + 1);
        // The same count of segments as lines polls the same.
        assert_eq!(polls_of(&long_path(19_999)), 4 + 4 + 4 + 1);
    }

    /// The step charge for that shape: the whole copy, a step per 1024.
    #[test]
    fn reversed_limited_charges_move_and_close_segments() {
        let mut empties = PsPath::default();
        for i in 0..10_000 {
            empties.move_to(pt(i as f32, 0.0));
            empties.close();
        }
        let at = |steps_left| crate::limits::LimitProbe {
            steps_left: Some(steps_left),
            ..crate::limits::LimitProbe::NONE
        };
        // 20,000 segments are 19 steps.
        assert!(empties.reversed_limited(&at(19)).is_ok());
        assert_eq!(
            empties.reversed_limited(&at(18)).err(),
            Some(PsError::StepsExceeded)
        );
    }

    /// Many one-segment subpaths: the subpath table is charged too.
    #[test]
    fn reversed_limited_handles_many_closed_subpaths() {
        let mut p = PsPath::default();
        for i in 0..5000 {
            p.move_to(pt(i as f32, 0.0));
            p.line_to(pt(i as f32, 1.0));
            p.close();
        }
        let (r, count) = p
            .reversed_limited(&crate::limits::LimitProbe::NONE)
            .expect("no limit");
        assert_eq!(count, 15_000);
        let (back, _) = r
            .reversed_limited(&crate::limits::LimitProbe::NONE)
            .expect("no limit");
        assert_eq!(back.to_svg_data(), p.to_svg_data());
    }

    fn at(steps_left: u64) -> crate::limits::LimitProbe {
        crate::limits::LimitProbe {
            steps_left: Some(steps_left),
            ..crate::limits::LimitProbe::NONE
        }
    }

    /// One subpath of `n` unit lines that starts with a zero-length one.
    fn leading_zero_path(n: usize) -> PsPath {
        let mut p = PsPath::default();
        p.move_to(pt(0.0, 0.0));
        p.line_to(pt(0.0, 0.0));
        for i in 1..=n {
            p.line_to(pt(i as f32, 0.0));
        }
        p
    }

    /// #1224, Codex round 1 on PR #1454: every walk over the path is polled
    /// every 4096 segments it looks at, and the segments looked at come back
    /// as the work to charge.
    #[test]
    fn the_degenerate_segment_walks_are_polled_every_4096_segments() {
        let p = leading_zero_path(100_000);
        let before = crate::limits::CHECKS.with(std::cell::Cell::get);
        let mut work = 0;
        let out = p
            .without_degenerate_segments(true, false, &crate::limits::LimitProbe::NONE, &mut work)
            .expect("no limit")
            .expect("a zero-length segment goes");
        let polls = crate::limits::CHECKS.with(std::cell::Cell::get) - before;
        assert_eq!(out.segs.len(), 100_001, "the leading line is gone");
        // The subpath is found, scanned and copied: at least a look at each
        // segment per walk, and a poll for each 4096 of them.
        assert!(work >= 3 * 100_000, "work {work}");
        assert_eq!(polls, work / 4096, "work {work}");
    }

    #[test]
    fn the_degenerate_segment_walks_are_charged_a_step_per_1024_segments() {
        let p = leading_zero_path(100_000);
        let mut work = 0;
        // A path with nothing to change is walked once, and a path with
        // something is walked three times: the count is the work.
        let clean = long_path(100_000);
        let mut once = 0;
        assert!(
            clean
                .without_degenerate_segments(
                    true,
                    false,
                    &crate::limits::LimitProbe::NONE,
                    &mut once
                )
                .expect("no limit")
                .is_none()
        );
        assert!(
            (2 * 100_000..3 * 100_000).contains(&once),
            "a clean path is walked to find that out: {once}"
        );
        p.without_degenerate_segments(true, false, &crate::limits::LimitProbe::NONE, &mut work)
            .expect("no limit");
        assert!(work > once, "{work} {once}");
        // A budget under the walk stops it; one over passes.
        assert_eq!(
            p.without_degenerate_segments(true, false, &at(10), &mut 0)
                .err(),
            Some(PsError::StepsExceeded)
        );
        assert!(
            p.without_degenerate_segments(true, false, &at(work / 1024 + 1), &mut 0)
                .is_ok()
        );
        // The walk over a path with nothing to change is polled too.
        assert_eq!(
            clean
                .without_degenerate_segments(true, false, &at(10), &mut 0)
                .err(),
            Some(PsError::StepsExceeded)
        );
    }

    /// The copy is held against the heap cap before it is made; a path with
    /// nothing to change makes none.
    #[test]
    fn the_degenerate_segment_copy_is_refused_before_it_is_made() {
        let p = leading_zero_path(10_000);
        let tight = crate::limits::LimitProbe::memory_only(Some((0, 1000)));
        assert_eq!(
            p.without_degenerate_segments(true, false, &tight, &mut 0)
                .err(),
            Some(PsError::MemoryExceeded)
        );
        let roomy = crate::limits::LimitProbe::memory_only(Some((0, 64 << 20)));
        assert!(
            p.without_degenerate_segments(true, false, &roomy, &mut 0)
                .is_ok()
        );
        assert!(
            long_path(10_000)
                .without_degenerate_segments(true, false, &tight, &mut 0)
                .expect("nothing is copied")
                .is_none()
        );
    }

    /// A path of which one segment is real, and one of two million
    /// one-point subpaths: both are walked in a time linear in the path and
    /// charged for it.
    #[test]
    fn degenerate_segment_walks_handle_the_extremes() {
        let mut p = PsPath::default();
        p.move_to(pt(0.0, 0.0));
        for _ in 0..300_000 {
            p.line_to(pt(0.0, 0.0));
        }
        p.line_to(pt(1.0, 0.0));
        let mut work = 0;
        let out = p
            .without_degenerate_segments(true, false, &crate::limits::LimitProbe::NONE, &mut work)
            .expect("no limit")
            .expect("changed");
        assert_eq!(out.segs.len(), 2, "the moveto and the one real line");
        assert!(work >= 3 * 300_000);

        let mut points = PsPath::default();
        for _ in 0..2_000_000 {
            points.move_to(pt(1.0, 1.0));
            points.close();
        }
        let none = crate::limits::LimitProbe::NONE;
        let mut work = 0;
        let out = points
            .without_degenerate_segments(true, true, &none, &mut work)
            .expect("no limit")
            .expect("changed");
        assert!(out.segs.is_empty(), "every point subpath is dropped");
        // Four million segments, walked at least twice, a step per 1024.
        assert!(work >= 8_000_000, "{work}");
        assert_eq!(
            points
                .without_degenerate_segments(true, true, &at(100), &mut 0)
                .err(),
            Some(PsError::StepsExceeded)
        );
        // Under round caps they are kept, and the walk finds nothing to do.
        assert!(
            points
                .without_degenerate_segments(true, false, &none, &mut 0)
                .expect("no limit")
                .is_none()
        );
    }

    /// Codex round 1 on PR #1454: a first control point a hair off the
    /// curve's start is the start (gs rounds both to one grid point), also
    /// once the segment before it is dropped.
    #[test]
    fn a_control_point_on_its_anchors_grid_point_becomes_the_anchor() {
        let mut p = PsPath::default();
        p.move_to(pt(25.0, 25.0));
        p.line_to(pt(25.001, 25.001));
        p.curve_to(pt(25.001, 25.0), pt(60.0, 60.0), pt(90.0, 40.0));
        let out = p
            .without_degenerate_segments(true, false, &crate::limits::LimitProbe::NONE, &mut 0)
            .expect("no limit")
            .expect("changed");
        assert_eq!(out.segs.len(), 2);
        assert!(matches!(out.segs[0], Seg::Move(q) if q == pt(25.0, 25.0)));
        assert!(
            matches!(out.segs[1], Seg::Curve(a, b, e)
                if a == pt(25.0, 25.0) && b == pt(60.0, 60.0) && e == pt(90.0, 40.0)),
            "the first control point is the curve's start"
        );
        // The second control point likewise, with no segment dropped.
        let mut q = PsPath::default();
        q.move_to(pt(0.0, 0.0));
        q.curve_to(pt(30.0, 10.0), pt(90.001, 40.0), pt(90.0, 40.0));
        let out = q
            .without_degenerate_segments(true, false, &crate::limits::LimitProbe::NONE, &mut 0)
            .expect("no limit")
            .expect("changed");
        assert!(
            matches!(out.segs[1], Seg::Curve(_, b, e) if b == e),
            "the second control point is the end"
        );
        // A real control point is left alone (the same path, nothing to do).
        let mut r = PsPath::default();
        r.move_to(pt(0.0, 0.0));
        r.curve_to(pt(0.5, 0.0), pt(60.0, 60.0), pt(90.0, 40.0));
        assert!(
            r.without_degenerate_segments(true, false, &crate::limits::LimitProbe::NONE, &mut 0)
                .expect("no limit")
                .is_none()
        );
    }

    // --- hit tests and `setbbox` (#1264) -------------------------------

    /// A path of `n` subpaths that are each a moveto and a closepath: two
    /// segments each, none of them a line or a curve.
    fn empties(n: usize) -> PsPath {
        let mut p = PsPath::default();
        for i in 0..n {
            p.move_to(pt(i as f32, 0.0));
            p.close();
        }
        p
    }

    /// Looks at the limits `near` makes on `path`.
    fn near_polls(path: &PsPath, rect: [f32; 4]) -> u64 {
        let before = crate::limits::CHECKS.with(std::cell::Cell::get);
        path.near(rect, &crate::limits::LimitProbe::NONE)
            .expect("no limit");
        crate::limits::CHECKS.with(std::cell::Cell::get) - before
    }

    #[test]
    fn near_polls_over_move_and_close_only_subpaths() {
        // 20,000 segments none of which is a line: looked at every 4096 and
        // once more at the end, as `reversed_limited` is.
        assert_eq!(near_polls(&empties(10_000), [0.0, 0.0, 1.0, 1.0]), 4 + 1);
        // A million segments of lines, in one subpath, are polled the same
        // way though nothing starts a subpath inside it.
        assert_eq!(near_polls(&long_path(19_999), [0.0, 0.0, 1.0, 1.0]), 4 + 1);
    }

    #[test]
    fn near_charges_every_segment_it_scans() {
        let p = empties(10_000);
        let at = |steps_left| crate::limits::LimitProbe {
            steps_left: Some(steps_left),
            ..crate::limits::LimitProbe::NONE
        };
        // 20,000 segments scanned are 19 steps, kept or not.
        assert!(p.near([1e6, 1e6, 1e6, 1e6], &at(19)).is_ok());
        assert_eq!(
            p.near([1e6, 1e6, 1e6, 1e6], &at(18)).err(),
            Some(PsError::StepsExceeded)
        );
    }

    #[test]
    fn near_keeps_the_subpaths_that_meet_the_rect_and_gives_each_a_moveto() {
        let mut p = PsPath::default();
        // A square at 0..10, closed, then a lineto after the close (a subpath
        // that starts where the square did), then a far triangle, then a
        // curve whose control point reaches the rect.
        for (x, y) in [(0.0, 0.0), (10.0, 0.0), (10.0, 10.0)] {
            if x == 0.0 {
                p.move_to(pt(x, y));
            } else {
                p.line_to(pt(x, y));
            }
        }
        p.close();
        p.line_to(pt(5.0, -20.0));
        p.move_to(pt(500.0, 500.0));
        p.line_to(pt(510.0, 500.0));
        p.move_to(pt(100.0, 100.0));
        p.curve_to(pt(0.0, 200.0), pt(120.0, 100.0), pt(100.0, 100.0));
        let kept = |rect: [f32; 4]| {
            let n = p
                .near(rect, &crate::limits::LimitProbe::NONE)
                .expect("near");
            n.segs
                .iter()
                .map(|s| match s {
                    Seg::Move(_) => 'm',
                    Seg::Line(_) => 'l',
                    Seg::Curve(..) => 'c',
                    Seg::Close => 'z',
                })
                .collect::<String>()
        };
        // The square, closed; the lineto after it is a subpath of its own,
        // from the corner at 0, 0 down to y = -20, which this rect misses.
        assert_eq!(kept([4.0, 4.0, 5.0, 5.0]), "mllz");
        // The corner's own pixel meets both, and the lineto comes with the
        // moveto it starts at put back.
        assert_eq!(kept([-1.0, -1.0, 1.0, 1.0]), "mllzml");
        // Only the one after the close.
        assert_eq!(kept([4.0, -15.0, 5.0, -14.0]), "ml");
        // Only the far line.
        assert_eq!(kept([505.0, 499.0, 506.0, 501.0]), "ml");
        // The curve's box includes its control points.
        assert_eq!(kept([0.0, 150.0, 1.0, 160.0]), "mc");
        assert_eq!(kept([-50.0, -50.0, -40.0, -40.0]), "");
    }

    #[test]
    fn groups_cut_between_subpaths_and_keep_every_segment() {
        let mut p = PsPath::default();
        for i in 0..10 {
            p.move_to(pt(i as f32, 0.0));
            p.line_to(pt(i as f32, 1.0));
            p.line_to(pt(i as f32 + 1.0, 1.0));
            p.close();
        }
        // A subpath is 24 units (two lines and a close, 8 each, the moveto
        // free); the third, at 72, is past 50.
        let pieces: Vec<PsPath> = p
            .groups(50, &crate::limits::LimitProbe::NONE)
            .map(|g| g.expect("no limit"))
            .collect();
        assert_eq!(
            pieces.iter().map(|g| g.segs.len()).collect::<Vec<_>>(),
            [12, 12, 12, 4]
        );
        assert!(
            pieces
                .iter()
                .all(|g| matches!(g.segs.first(), Some(Seg::Move(_))))
        );
        // One subpath longer than a piece is a piece of its own.
        let long = long_path(50);
        let pieces: Vec<PsPath> = long
            .groups(10, &crate::limits::LimitProbe::NONE)
            .map(|g| g.expect("no limit"))
            .collect();
        assert_eq!(pieces.len(), 1);
        assert_eq!(pieces[0].segs.len(), 51);
        assert_eq!(
            PsPath::default()
                .groups(10, &crate::limits::LimitProbe::NONE)
                .count(),
            0
        );
    }

    #[test]
    fn a_rolled_back_path_is_as_it_was_even_after_a_moveto_overwrote_its_end() {
        let mut p = PsPath::default();
        p.move_to(pt(1.0, 1.0));
        p.line_to(pt(2.0, 2.0));
        p.move_to(pt(3.0, 3.0));
        let before = p.to_svg_data();
        let mark = p.mark();
        // The moveto overwrites the trailing moveto in place.
        p.move_to(pt(9.0, 9.0));
        p.line_to(pt(8.0, 8.0));
        p.close();
        p.rollback(mark);
        assert_eq!(p.to_svg_data(), before);
        assert_eq!(p.current(), Some(pt(3.0, 3.0)));
        assert_eq!(p.subpath_start, Some(pt(3.0, 3.0)));
    }

    #[test]
    fn a_hit_test_looks_at_the_limits_and_refuses_before_it_works() {
        let mut gfx = Gfx::new(100, 100).expect("pixmap");
        gfx.moveto(0.0, 0.0);
        for i in 0..40_000 {
            gfx.lineto(f64::from(i % 90), f64::from(i % 70))
                .expect("lineto");
        }
        let at = |steps_left| crate::limits::LimitProbe {
            steps_left: Some(steps_left),
            ..crate::limits::LimitProbe::NONE
        };
        let here = DevPoint { x: 50.5, y: 50.5 };
        // 40,001 segments scanned are 39 steps before the rasteriser's own.
        assert_eq!(
            gfx.hit_fill(FillRule::Winding, here, &at(5)).err(),
            Some(PsError::StepsExceeded)
        );
        assert_eq!(
            gfx.hit_stroke(here, &at(5)).err(),
            Some(PsError::StepsExceeded)
        );
        assert!(
            gfx.hit_fill(FillRule::Winding, here, &at(1_000_000))
                .is_ok()
        );
        assert!(gfx.hit_stroke(here, &at(1_000_000)).is_ok());
        // The path was not touched.
        assert_eq!(gfx.state.path.seg_count(), 40_001);
    }

    #[test]
    fn a_stroke_is_priced_before_the_stroker_runs() {
        let mut gfx = Gfx::new(100, 100).expect("pixmap");
        gfx.moveto(0.0, 0.0);
        for i in 0..5000 {
            gfx.lineto(f64::from(i % 90), f64::from(i % 70))
                .expect("lineto");
        }
        let before = gfx.state.path.to_svg_data();
        // 5000 lines are 40,000 units, 39 steps; a heap cap under the
        // outline's estimate refuses it before the stroker is called.
        let tight = crate::limits::LimitProbe::memory_only(Some((0, 1000)));
        assert_eq!(
            gfx.stroke_path_limited(&tight).err(),
            Some(PsError::MemoryExceeded)
        );
        let few = crate::limits::LimitProbe {
            steps_left: Some(10),
            ..crate::limits::LimitProbe::NONE
        };
        assert_eq!(
            gfx.stroke_path_limited(&few).err(),
            Some(PsError::StepsExceeded)
        );
        assert_eq!(
            gfx.state.path.to_svg_data(),
            before,
            "refused, so unchanged"
        );
        assert!(
            gfx.stroke_path_limited(&crate::limits::LimitProbe::NONE)
                .is_ok()
        );
        assert_ne!(gfx.state.path.to_svg_data(), before);
    }

    #[test]
    fn a_dashed_stroke_is_priced_by_its_dashes() {
        // One line 100 px long dashed in 0.001 px pieces is a hundred
        // thousand dashes: more than any line count says.
        let mut gfx = Gfx::new(200, 200).expect("pixmap");
        gfx.moveto(0.0, 0.0);
        gfx.lineto(100.0, 0.0).expect("lineto");
        gfx.state.dash = Some((vec![0.001, 0.001], 0.0));
        let few = crate::limits::LimitProbe {
            steps_left: Some(100),
            ..crate::limits::LimitProbe::NONE
        };
        assert_eq!(
            gfx.stroke_path_limited(&few).err(),
            Some(PsError::StepsExceeded)
        );
        assert_eq!(
            gfx.hit_stroke(gfx.user_to_device(50.5, 0.25), &few).err(),
            Some(PsError::StepsExceeded)
        );
    }

    // --- Codex round 1 on #1264: the copies and the measured outline ----

    /// A path of `n` unit lines, all meeting the pixel at (5, 5) of a
    /// 100 x 100 page.
    fn page_of_lines(n: usize) -> Gfx {
        let mut gfx = Gfx::new(100, 100).expect("pixmap");
        gfx.moveto(1.0, 1.0);
        for i in 0..n {
            gfx.lineto(
                1.0 + f64::from((i % 2) as u32) * 8.0,
                2.0 + f64::from((i % 7) as u32),
            )
            .expect("lineto");
        }
        gfx
    }

    #[test]
    fn near_asks_the_heap_before_it_copies() {
        let p = long_path(10_000);
        let tight = crate::limits::LimitProbe::memory_only(Some((0, 100_000)));
        // The kept subpath is 280 KB: refused before it is copied.
        assert_eq!(
            p.near([0.0, -1.0, 1e9, 1.0], &tight).err(),
            Some(PsError::MemoryExceeded)
        );
        // A rect it does not meet keeps nothing, so asks for nothing.
        assert!(p.near([0.0, 50.0, 1e9, 60.0], &tight).is_ok());
        let roomy = crate::limits::LimitProbe::memory_only(Some((0, 64 << 20)));
        assert!(p.near([0.0, -1.0, 1e9, 1.0], &roomy).is_ok());
    }

    #[test]
    fn the_hit_tests_ask_the_heap_before_they_copy() {
        let gfx = page_of_lines(10_000);
        let here = gfx.user_to_device(5.0, 4.0);
        let tight = crate::limits::LimitProbe::memory_only(Some((0, 100_000)));
        assert_eq!(
            gfx.hit_fill(FillRule::Winding, here, &tight).err(),
            Some(PsError::MemoryExceeded)
        );
        assert_eq!(
            gfx.hit_stroke(here, &tight).err(),
            Some(PsError::MemoryExceeded)
        );
        assert_eq!(gfx.state.path.seg_count(), 10_001);
    }

    /// `1 setlinewidth [1e9 1e9] 0 setdash 0 0 moveto 0 1e6 1e6 -1e6 1e6 0
    /// curveto`: priced at about 68 units, an outline of 5,119 elements.
    fn long_dashed_curve() -> Gfx {
        let mut gfx = Gfx::new(100, 100).expect("pixmap");
        gfx.state.line_width = 1.0;
        gfx.state.dash = Some((vec![1e9, 1e9], 0.0));
        gfx.moveto(0.0, 0.0);
        gfx.curveto(0.0, 1e6, 1e6, -1e6, 1e6, 0.0).expect("curveto");
        gfx
    }

    /// `1e6 setlinewidth 0 0 moveto 0 1e8 1e8 -1e8 1e8 0 curveto`: priced at
    /// 64 units and a KiB, an outline of millions of elements.
    fn wide_pen_curve() -> Gfx {
        let mut gfx = Gfx::new(100, 100).expect("pixmap");
        gfx.state.line_width = 1e6;
        gfx.moveto(0.0, 0.0);
        gfx.curveto(0.0, 1e8, 1e8, -1e8, 1e8, 0.0).expect("curveto");
        gfx
    }

    #[test]
    fn a_stroke_is_charged_for_what_it_made_before_it_is_kept() {
        for (what, mut gfx, steps) in [
            ("dashed", long_dashed_curve(), 3),
            ("wide pen", wide_pen_curve(), 100),
        ] {
            let before = gfx.state.path.to_svg_data();
            let at = crate::limits::LimitProbe {
                steps_left: Some(steps),
                ..crate::limits::LimitProbe::NONE
            };
            assert_eq!(
                gfx.stroke_path_limited(&at).err(),
                Some(PsError::StepsExceeded),
                "{what}: the elements it made are steps"
            );
            assert_eq!(gfx.state.path.to_svg_data(), before, "{what}");
        }
        // The heap: the outline of the wide pen is millions of segments,
        // refused before they are made into a path.
        let mut gfx = wide_pen_curve();
        let before = gfx.state.path.to_svg_data();
        let tight = crate::limits::LimitProbe::memory_only(Some((0, 20 << 20)));
        assert_eq!(
            gfx.stroke_path_limited(&tight).err(),
            Some(PsError::MemoryExceeded)
        );
        assert_eq!(gfx.state.path.to_svg_data(), before);
    }

    /// The loop `turn_past` replaces (#1176), the reference it must match
    /// bit for bit.
    fn plain_turn(mut a2: f64, a1: f64) -> f64 {
        while a2 < a1 {
            a2 += std::f64::consts::TAU;
        }
        a2
    }

    #[test]
    fn turn_past_matches_the_plain_loop_bit_for_bit() {
        let mut cases: Vec<(f64, f64)> = Vec::new();
        // Whole turns and near-whole turns in degrees, both directions (the
        // `2160 -2520 arc` case Codex found drew a full circle).
        for a in -40i32..=40 {
            for b in -40i32..=40 {
                for (da, db) in [
                    (0.0, 0.0),
                    (1e-9, 0.0),
                    (0.0, 1e-9),
                    (-1e-9, 0.0),
                    (0.0, -1e-9),
                    (0.5, 0.0),
                ] {
                    let (x, y) = (f64::from(a) * 360.0 + da, f64::from(b) * 360.0 + db);
                    cases.push((x.to_radians(), y.to_radians()));
                    cases.push((y.to_radians(), x.to_radians()));
                }
            }
        }
        cases.push((2160f64.to_radians(), -2520f64.to_radians()));
        // Big gaps, many binades: up to a million turns from either sign.
        let mut seed: u64 = 0x1176;
        let mut next = || {
            seed = seed
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            (seed >> 11) as f64 / (1u64 << 53) as f64
        };
        for _ in 0..400 {
            let a1 = (next() - 0.5) * 2.0e4;
            let a2 = a1 - next() * 6.3e6;
            cases.push((a1, a2));
            let a1 = (next() - 0.5) * 1.0e3;
            let a2 = a1 - next().powi(4) * 6.3e6;
            cases.push((a1, a2));
        }
        for (a1, a2) in cases {
            for (from, to) in [(a1, a2), (a2, a1)] {
                let up = plain_turn(from, to);
                assert_eq!(
                    turn_past(from, to, true).to_bits(),
                    up.to_bits(),
                    "ccw {from:e} past {to:e}"
                );
                let mut down = from;
                while down > to {
                    down -= std::f64::consts::TAU;
                }
                assert_eq!(
                    turn_past(from, to, false).to_bits(),
                    down.to_bits(),
                    "cw {from:e} past {to:e}"
                );
            }
        }
    }

    /// Issue #46's watercolor architecture spike, Approach B: the
    /// same three-circle Venn scene as
    /// `docs/dev/design/watercolor_prototypes/common_gesture.ps`'s Circ1/Circ2/
    /// Circ3 and Color1/Color2/Color3 (transcribed by hand below --
    /// there's no shared build between Rust and PostScript here),
    /// rendered with real alpha compositing instead of Approach A's
    /// hand-averaged nested-clip blend colors. Kept as-is after issue
    /// #47 turned that prototype field into the public `setalpha`
    /// operator: it still regenerates the image `docs/dev/design/WATERCOLOR.md`
    /// embeds, and poking the field directly (rather than routing
    /// through the operator) is what keeps the sample a record of what
    /// the *spike* rendered. `#[ignore]`d because it writes a file as a
    /// side effect and exists to regenerate
    /// `docs/dev/design/watercolor_prototypes/approach_b_alpha_ext.png` on
    /// demand, not to run under ordinary `cargo test`:
    ///
    ///   cargo test --release watercolor_prototype_b_alpha_sample -- --ignored
    #[test]
    #[ignore = "writes docs/dev/design/watercolor_prototypes/approach_b_alpha_ext.png; issue #46 spike prototype, not a regression test"]
    #[allow(clippy::disallowed_methods)] // a design-doc image, not pscat output
    fn watercolor_prototype_b_alpha_sample() {
        let mut gfx = Gfx::new(620, 620).expect("620x620 pixmap");

        // (cx, cy, r, r, g, b) -- mirrors common_gesture.ps's
        // Circ1/Circ2/Circ3 and Color1/Color2/Color3.
        let circles: [[f64; 6]; 3] = [
            [260.0, 380.0, 150.0, 0.95, 0.85, 0.25],
            [380.0, 380.0, 150.0, 0.85, 0.20, 0.25],
            [320.0, 280.0, 150.0, 0.15, 0.35, 0.75],
        ];

        gfx.set_rgb(1.0, 1.0, 1.0);
        gfx.moveto(0.0, 0.0);
        gfx.lineto(620.0, 0.0).unwrap();
        gfx.lineto(620.0, 620.0).unwrap();
        gfx.lineto(0.0, 620.0).unwrap();
        gfx.closepath();
        gfx.fill(FillRule::Winding);

        for &[cx, cy, r, cr, cg, cb] in &circles {
            gfx.newpath();
            gfx.arc(cx, cy, r, 0.0, 360.0, true).expect("arc");
            gfx.closepath();
            gfx.set_rgb(cr, cg, cb);
            // Real alpha compositing -- tiny-skia (already a
            // dependency) does the overlap math here, unlike Approach
            // A's hand-averaged blend colors.
            gfx.state_mut().alpha = 0.55;
            gfx.fill(FillRule::Winding);
        }

        gfx.pixmap
            .save_png("docs/dev/design/watercolor_prototypes/approach_b_alpha_ext.png")
            .expect("save prototype png");
    }

    /// Paint one full-page rect and read back the pixel it produced.
    fn painted(alpha: f32, blend: BlendMode, rgb: (f32, f32, f32)) -> (u8, u8, u8) {
        let mut gfx = Gfx::new(8, 8).expect("pixmap");
        gfx.state_mut().alpha = alpha;
        gfx.state_mut().blend = blend;
        gfx.set_rgb(rgb.0 as f64, rgb.1 as f64, rgb.2 as f64);
        gfx.moveto(0.0, 0.0);
        gfx.lineto(8.0, 0.0).expect("lineto");
        gfx.lineto(8.0, 8.0).expect("lineto");
        gfx.lineto(0.0, 8.0).expect("lineto");
        gfx.closepath();
        gfx.fill(FillRule::Winding);
        let px = gfx.pixmap.pixel(4, 4).expect("pixel");
        (px.red(), px.green(), px.blue())
    }

    /// Issue #169: a tiny curve stroked wider than its diameter must
    /// paint a solid disc, not leave a hollow centre — with or without
    /// `closepath`, for every join and cap.
    #[test]
    fn wide_stroke_of_tiny_circle_is_solid() {
        for close in [false, true] {
            for join in [LineJoin::Miter, LineJoin::Round, LineJoin::Bevel] {
                for cap in [LineCap::Butt, LineCap::Round] {
                    let mut gfx = Gfx::new(60, 60).expect("pixmap");
                    gfx.set_rgb(0.0, 0.0, 0.0);
                    gfx.state_mut().line_width = 10.0;
                    gfx.state_mut().line_join = join;
                    gfx.state_mut().line_cap = cap;
                    gfx.arc(30.0, 30.0, 1.2, 0.0, 360.0, true).expect("arc");
                    if close {
                        gfx.closepath();
                    }
                    gfx.stroke();
                    for (x, y) in [(30, 30), (29, 29), (31, 31), (29, 31), (31, 29)] {
                        let px = gfx.pixmap.pixel(x, y).expect("pixel");
                        assert_eq!(
                            (px.red(), px.green(), px.blue()),
                            (0, 0, 0),
                            "hollow at ({x},{y}) close={close} join={join:?} cap={cap:?}"
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn alpha_composites_against_the_page() {
        // Black at 50% over the white page is mid grey, within the
        // one-count slop premultiplied 8-bit round-tripping costs.
        let (r, g, b) = painted(0.5, BlendMode::Normal, (0.0, 0.0, 0.0));
        for c in [r, g, b] {
            assert!(c.abs_diff(128) <= 2, "expected ~128, got {c}");
        }
        // The default is still fully opaque.
        assert_eq!(painted(1.0, BlendMode::Normal, (0.0, 0.0, 0.0)), (0, 0, 0));
    }

    #[test]
    fn multiply_is_order_independent_where_source_over_is_not() {
        // Two opaque washes, laid down in both orders. Under Multiply
        // the result is the same either way (the property `pkwash`'s
        // /Blend key exists to give a painter); under source-over the
        // last one laid down simply wins.
        let paint_pair = |blend: BlendMode, first: (f32, f32, f32), second: (f32, f32, f32)| {
            let mut gfx = Gfx::new(8, 8).expect("pixmap");
            for rgb in [first, second] {
                gfx.state_mut().blend = blend;
                gfx.set_rgb(rgb.0 as f64, rgb.1 as f64, rgb.2 as f64);
                gfx.newpath();
                gfx.moveto(0.0, 0.0);
                gfx.lineto(8.0, 0.0).expect("lineto");
                gfx.lineto(8.0, 8.0).expect("lineto");
                gfx.lineto(0.0, 8.0).expect("lineto");
                gfx.closepath();
                gfx.fill(FillRule::Winding);
            }
            let px = gfx.pixmap.pixel(4, 4).expect("pixel");
            (px.red(), px.green(), px.blue())
        };
        let a = (1.0, 0.5, 0.0);
        let b = (0.0, 0.5, 1.0);
        assert_eq!(
            paint_pair(BlendMode::Multiply, a, b),
            paint_pair(BlendMode::Multiply, b, a),
        );
        assert_ne!(
            paint_pair(BlendMode::Normal, a, b),
            paint_pair(BlendMode::Normal, b, a),
        );
    }

    /// White over black, `layers` fills of a 4x2 canvas at `alpha`: columns
    /// 0-1 fully covered, column 2 half covered.
    fn stack_white(gfx: &mut Gfx, alpha: f32, layers: u32) {
        stack_rect(gfx, 4.0);
        gfx.set_rgb(1.0, 1.0, 1.0);
        gfx.state_mut().alpha = alpha;
        for _ in 0..layers {
            stack_rect(gfx, 2.5);
        }
    }

    fn stack_rect(gfx: &mut Gfx, w: f64) {
        gfx.newpath();
        gfx.moveto(0.0, 0.0);
        gfx.lineto(w, 0.0).expect("lineto");
        gfx.lineto(w, 2.0).expect("lineto");
        gfx.lineto(0.0, 2.0).expect("lineto");
        gfx.closepath();
        gfx.fill(FillRule::Winding);
    }

    /// `255 (1 - (1 - a c)^n)`: what `layers` blends of white at `alpha`
    /// and coverage `c` over black come to with no rounding.
    fn float_stack(alpha: f32, coverage: f32, layers: u32) -> u8 {
        let a = f64::from(alpha * coverage);
        (255.0 * (1.0 - (1.0 - a).powi(layers as i32))).round() as u8
    }

    /// Issue #731: stacked faint `setalpha` fills reach the colour the
    /// arithmetic gives. The issue's rows: on the 8-bit page alone 0.002 x
    /// 1000 stalled at 128 and 0.01 x 200 at 213; the 16-bit shadow
    /// (`crate::deep`) brings them to 221. The half-covered column goes
    /// through the coverage mask, the path every anti-aliased edge and glyph
    /// takes since #692.
    #[test]
    fn stacked_low_alpha_reaches_the_float_value() {
        for (alpha, layers) in [(0.01_f32, 200_u32), (0.05, 40), (0.002, 1000)] {
            let mut gfx = Gfx::new(4, 2).expect("pixmap");
            gfx.set_rgb(0.0, 0.0, 0.0);
            stack_white(&mut gfx, alpha, layers);
            let full = gfx.pixmap.pixel(0, 0).expect("pixel").red();
            let half = gfx.pixmap.pixel(2, 0).expect("pixel").red();
            let (want_full, want_half) = (
                float_stack(alpha, 1.0, layers),
                float_stack(alpha, 0.5, layers),
            );
            assert!(
                full.abs_diff(want_full) <= 1,
                "alpha {alpha} x {layers}, full coverage: {full}, float {want_full}"
            );
            assert!(
                half.abs_diff(want_half) <= 2,
                "alpha {alpha} x {layers}, half coverage: {half}, float {want_half}"
            );
        }
    }

    /// An opaque shape thinner than a pixel composites by its coverage, so a
    /// stack of them climbs like a stack of faint fills: 200 rectangles
    /// 0.01 px wide reach the float value too.
    #[test]
    fn stacked_sub_pixel_shapes_reach_the_float_value() {
        let mut gfx = Gfx::new(4, 2).expect("pixmap");
        gfx.set_rgb(0.0, 0.0, 0.0);
        stack_rect(&mut gfx, 4.0);
        gfx.set_rgb(1.0, 1.0, 1.0);
        for _ in 0..200 {
            stack_rect(&mut gfx, 0.05);
        }
        let got = gfx.pixmap.pixel(0, 0).expect("pixel").red();
        // Coverage 0.05 is the byte 13 (0.051) in the mask.
        let want = float_stack(13.0 / 255.0, 1.0, 200);
        assert!(
            got.abs_diff(want) <= 1,
            "sub-pixel stack: {got}, float {want}"
        );
    }

    /// A NaN alpha (`setalpha` keeps it; PostScript can make one) paints
    /// nothing, as its alpha byte of 0 did before the 16-bit shadow, rather
    /// than a NaN blend cutting a transparent hole.
    #[test]
    fn a_nan_alpha_paints_nothing() {
        let mut gfx = Gfx::new(4, 2).expect("pixmap");
        gfx.set_rgb(1.0, 0.0, 0.0);
        stack_rect(&mut gfx, 4.0);
        gfx.set_rgb(0.0, 0.0, 1.0);
        gfx.state_mut().alpha = f32::NAN;
        stack_rect(&mut gfx, 2.5);
        for x in 0..4 {
            let p = gfx.pixmap.pixel(x, 0).expect("pixel");
            assert_eq!((p.red(), p.blue(), p.alpha()), (255, 0, 255), "pixel {x}");
        }
    }

    /// The shadow follows the page: a stroke (which writes the 8-bit page
    /// only) and a new page each start the stack again from what the page
    /// shows, not from the shadow's old value.
    #[test]
    fn the_shadow_follows_strokes_and_new_pages() {
        let mut gfx = Gfx::new(4, 2).expect("pixmap");
        gfx.set_rgb(0.0, 0.0, 0.0);
        stack_white(&mut gfx, 0.002, 1000);
        // A black opaque stroke over the stack.
        gfx.state_mut().alpha = 1.0;
        gfx.set_rgb(0.0, 0.0, 0.0);
        gfx.state_mut().line_width = 10.0;
        gfx.newpath();
        gfx.moveto(-5.0, 1.0);
        gfx.lineto(10.0, 1.0).expect("lineto");
        gfx.stroke();
        assert_eq!(gfx.pixmap.pixel(0, 0).expect("pixel").red(), 0);
        gfx.set_rgb(1.0, 1.0, 1.0);
        gfx.state_mut().alpha = 0.002;
        for _ in 0..1000 {
            stack_rect(&mut gfx, 2.5);
        }
        let again = gfx.pixmap.pixel(0, 0).expect("pixel").red();
        assert!(again.abs_diff(221) <= 1, "after the stroke: {again}");
        // Page 2 starts white and stacks black from there.
        gfx.showpage();
        gfx.set_rgb(0.0, 0.0, 0.0);
        gfx.state_mut().alpha = 0.01;
        for _ in 0..200 {
            stack_rect(&mut gfx, 4.0);
        }
        let page2 = gfx.pixmap.pixel(0, 0).expect("pixel").red();
        assert!(page2.abs_diff(255 - 221) <= 1, "page 2: {page2}");
    }

    #[test]
    fn alpha_and_blend_ride_the_gsave_stack() {
        let mut gfx = Gfx::new(8, 8).expect("pixmap");
        gfx.gsave();
        gfx.state_mut().alpha = 0.25;
        gfx.state_mut().blend = BlendMode::Multiply;
        gfx.grestore();
        assert_eq!(gfx.state().alpha, 1.0);
        assert_eq!(gfx.state().blend, BlendMode::Normal);
    }

    #[test]
    fn initgraphics_resets_alpha_and_blend() {
        let mut gfx = Gfx::new(8, 8).expect("pixmap");
        gfx.state_mut().alpha = 0.25;
        gfx.state_mut().blend = BlendMode::Multiply;
        gfx.init_graphics();
        assert_eq!(gfx.state().alpha, 1.0);
        assert_eq!(gfx.state().blend, BlendMode::Normal);
    }

    #[test]
    fn blend_mode_names_round_trip() {
        for mode in [BlendMode::Normal, BlendMode::Multiply] {
            assert_eq!(BlendMode::from_ps_name(mode.as_ps_name()), Some(mode));
        }
        assert_eq!(BlendMode::from_ps_name("Screen"), None);
        assert_eq!(BlendMode::from_ps_name("multiply"), None);
    }

    fn quad(pts: [(f32, f32); 4]) -> PsPath {
        let mut p = PsPath::default();
        p.move_to(DevPoint {
            x: pts[0].0,
            y: pts[0].1,
        });
        for q in &pts[1..] {
            p.line_to(DevPoint { x: q.0, y: q.1 });
        }
        p.close();
        p
    }

    #[test]
    fn raster_work_counts_edges_and_the_sub_scanlines_they_cross() {
        // 10 x 10 rectangle: two vertical edges of 10 rows, four sub-scanlines
        // a row, and two horizontal edges that cross none; closed implicitly.
        let r = quad([(5.0, 5.0), (15.0, 5.0), (15.0, 15.0), (5.0, 15.0)]);
        assert_eq!(r.raster_work(100.0), 4 * 16 + 2 * 40);
        // An edge past the canvas counts only the rows on it.
        let tall = quad([(0.0, -1e9), (1.0, -1e9), (1.0, 1e9), (0.0, 1e9)]);
        assert_eq!(tall.raster_work(100.0), 4 * 16 + 2 * 400);
        // A cubic is cut where it turns in y: up to 75 and back, 150 rows.
        let mut c = PsPath::default();
        c.move_to(DevPoint { x: 0.0, y: 0.0 });
        c.curve_to(
            DevPoint { x: 10.0, y: 100.0 },
            DevPoint { x: 20.0, y: 100.0 },
            DevPoint { x: 30.0, y: 0.0 },
        );
        // Two pieces, and the closing line along y = 0.
        assert_eq!(c.raster_work(200.0), 3 * 16 + 4 * 150);
        // No coordinate makes it panic or overflow.
        let nan = quad([
            (f32::NAN, 0.0),
            (1.0, f32::INFINITY),
            (f32::MAX, f32::MIN),
            (0.0, 0.0),
        ]);
        let _ = nan.raster_work(100.0);
        assert_eq!(PsPath::default().raster_work(100.0), 0);
    }

    #[test]
    fn the_polled_clip_mask_is_the_supersampled_one_to_within_a_shade() {
        // A huge clip goes through the area-coverage rasteriser instead of
        // tiny-skia's 4x4 sampler (#1219); the two differ on an edge pixel
        // by a few levels and agree everywhere else.
        let mut p = PsPath::default();
        p.move_to(DevPoint { x: 10.3, y: 7.1 });
        p.curve_to(
            DevPoint { x: 70.0, y: -20.0 },
            DevPoint { x: 90.2, y: 60.7 },
            DevPoint { x: 40.9, y: 85.4 },
        );
        p.line_to(DevPoint { x: 12.6, y: 50.2 });
        p.close();
        let skia = p.to_skia().expect("path");
        for rule in [FillRule::Winding, FillRule::EvenOdd] {
            let mut want = tiny_skia::Mask::new(96, 96).expect("mask");
            want.fill_path(&skia, rule, true, Transform::identity());
            let mut got = tiny_skia::Mask::new(96, 96).expect("mask");
            Gfx::polled_mask(&skia, rule, &mut got, &crate::limits::LimitProbe::NONE)
                .expect("no limit");
            let (mut worst, mut sum, mut full) = (0u32, 0u64, 0);
            for (a, b) in want.data().iter().zip(got.data()) {
                let d = u32::from(a.abs_diff(*b));
                worst = worst.max(d);
                sum += u64::from(d);
                full += usize::from(*a == 255 && *b == 255);
            }
            assert!(full > 1000, "an interior of full coverage: {full}");
            assert!(worst <= 48, "edge pixels within a shade: {worst}");
            assert!(sum < 96 * 96 * 2, "and on average much closer: {sum}");
        }
    }

    /// A tall, thin canvas: many rows to scan for a few bytes of heap.
    const TALL: (u32, u32) = (4, 100_000);

    /// A probe whose time limit has already fired, as the interpreter gives
    /// the groups of a run it stopped.
    fn expired() -> crate::limits::LimitProbe {
        crate::limits::LimitProbe {
            deadline_ns: Some(0),
            ..crate::limits::LimitProbe::NONE
        }
    }

    fn checks() -> u64 {
        crate::limits::CHECKS.with(std::cell::Cell::get)
    }

    fn fill_rect(gfx: &mut Gfx, rgb: (f64, f64, f64), x1: f64, y1: f64) {
        gfx.set_rgb(rgb.0, rgb.1, rgb.2);
        gfx.moveto(0.0, 0.0);
        gfx.lineto(x1, 0.0).expect("lineto");
        gfx.lineto(x1, y1).expect("lineto");
        gfx.lineto(0.0, y1).expect("lineto");
        gfx.closepath();
        gfx.fill(FillRule::Winding);
    }

    /// #1421: a run stopped on a limit with groups open drops their layers
    /// at once. A blank layer has no painted row, so the composite loop's
    /// first look never came and the scan for painted rows ran to its end:
    /// four nested blank 8000 x 8000 layers were a gigabyte read after the
    /// stop. The scan looks at the limits itself, so each group costs one
    /// look and no work.
    #[test]
    fn the_abort_cleanup_does_not_scan_the_blank_layers_of_open_groups() {
        let mut gfx = Gfx::new(TALL.0, TALL.1).expect("canvas");
        for _ in 0..4 {
            gfx.begin_group(None, None, &crate::limits::LimitProbe::NONE)
                .expect("group");
        }
        let _ = gfx.take_group_work();
        let live = gfx.expire_group_probe();
        let before = checks();
        gfx.end_open_groups();
        assert_eq!(checks() - before, 4, "one look at the limits per group");
        assert_eq!(gfx.take_group_work(), 0, "no layer was scanned");
        assert!(gfx.groups.is_empty());
        assert!(!gfx.page_is_displaced());
        assert_eq!((gfx.pixmap.width(), gfx.pixmap.height()), TALL);
        gfx.set_group_probe(live);
    }

    /// The scan for painted rows is polled every `GROUP_POLL_ROWS` rows and
    /// the pixels it reads are the work.
    #[test]
    fn the_painted_row_scan_is_polled_every_64_rows() {
        let mut gfx = Gfx::new(TALL.0, TALL.1).expect("canvas");
        gfx.begin_group(None, None, &crate::limits::LimitProbe::NONE)
            .expect("group");
        let before = checks();
        let (work, r) = gfx.end_group(&crate::limits::LimitProbe::NONE);
        assert!(r.is_ok());
        assert_eq!(checks() - before, u64::from(TALL.1).div_ceil(64));
        assert_eq!(work, u64::from(TALL.0) * u64::from(TALL.1));
    }

    /// A stop in the scan returns the work done so far, not the layer's
    /// whole size, and closes the group.
    #[test]
    fn a_limit_met_in_the_painted_row_scan_stops_it_at_once() {
        let mut gfx = Gfx::new(TALL.0, TALL.1).expect("canvas");
        gfx.begin_group(None, None, &crate::limits::LimitProbe::NONE)
            .expect("group");
        let (work, r) = gfx.end_group(&expired());
        assert_eq!(r, Err(PsError::TimeExceeded));
        assert_eq!(work, 0, "stopped at its first look");
        assert!(gfx.groups.is_empty() && !gfx.page_is_displaced());

        // Steps: a step per 1024 pixels read, charged as the scan goes.
        gfx.begin_group(None, None, &crate::limits::LimitProbe::NONE)
            .expect("group");
        let few = crate::limits::LimitProbe {
            steps_left: Some(10),
            ..crate::limits::LimitProbe::NONE
        };
        let (work, r) = gfx.end_group(&few);
        assert_eq!(r, Err(PsError::StepsExceeded));
        assert!(
            work > 0 && work < 20 * 1024 + 64 * u64::from(TALL.0),
            "work {work}"
        );
    }

    /// The list of painted rows is asked of `--max-memory` before it is
    /// made, and the group still closes.
    #[test]
    fn the_painted_row_list_is_refused_before_it_is_made_when_the_cap_cannot_hold_it() {
        let mut gfx = Gfx::new(TALL.0, TALL.1).expect("canvas");
        gfx.begin_group(None, None, &crate::limits::LimitProbe::NONE)
            .expect("group");
        let before = checks();
        let tight = crate::limits::LimitProbe::memory_only(Some((0, 1000)));
        let (work, r) = gfx.end_group(&tight);
        assert_eq!(r, Err(PsError::MemoryExceeded));
        assert_eq!(work, 0);
        assert_eq!(checks() - before, 0, "refused before any row is read");
        assert!(gfx.groups.is_empty() && !gfx.page_is_displaced());
    }

    /// A guard on the cleanup, not on the scan (it passes with the scan
    /// unpolled too: the composite loop's first look stops it): a stop
    /// leaves the page as it was before the group, with nothing of the
    /// group on it, and the graphics state (colour, line width, saved
    /// stack) restored to the one `begingroup` found.
    #[test]
    fn a_group_stopped_on_a_limit_leaves_the_page_and_the_state_as_they_were() {
        let mut gfx = Gfx::new(20, 20).expect("canvas");
        fill_rect(&mut gfx, (1.0, 0.0, 0.0), 10.0, 20.0);
        gfx.set_rgb(0.0, 1.0, 0.0);
        gfx.state.line_width = 3.0;
        let page = gfx.pixmap.data().to_vec();
        let saved = gfx.saved.len();
        gfx.begin_group(None, None, &crate::limits::LimitProbe::NONE)
            .expect("group");
        gfx.state.line_width = 7.0;
        fill_rect(&mut gfx, (0.0, 0.0, 1.0), 20.0, 10.0);
        let (_, r) = gfx.end_group(&expired());
        assert_eq!(r, Err(PsError::TimeExceeded));
        assert_eq!(gfx.pixmap.data(), &page[..], "no mark of the group");
        assert_eq!(gfx.saved.len(), saved);
        assert!(gfx.groups.is_empty());
        assert_eq!(
            gfx.state.rgb,
            (0.0, 1.0, 0.0),
            "the colour before the group"
        );
        assert_eq!(gfx.state.line_width, 3.0, "the line width before the group");
    }

    /// #1502: the group serial is checked. Serials count from 1, so
    /// `u64::MAX` groups can have one; the next `begingroup` is
    /// `limitcheck`, as at the depth cap, and stays so for the rest of the
    /// interpreter's life, so a serial is never reused and nothing wraps.
    /// A refused call changes nothing: the count, serial, `gsave` depth and
    /// the layer the program is painting on are as they were, and the page
    /// that comes out is the one a run with no refused call makes.
    #[test]
    fn an_exhausted_group_serial_refuses_begingroup_and_changes_nothing() {
        use std::{cell::RefCell, rc::Rc};
        const BODY: &str = "1 0 0 setrgbcolor 0 0 20 20 rectfill
             << /Alpha 0.5 >> begingroup probe
             << /Alpha 0.5 >> begingroup 0 1 0 setrgbcolor 5 5 10 10 rectfill probe
             ATTEMPT probe
             endgroup probe endgroup probe
             ATTEMPT probe";
        type Reading = (usize, Option<u64>, usize, Vec<u8>);
        let run = |first: u64, attempt: &str| -> (Vec<Reading>, Vec<u8>, Vec<bool>) {
            let mut it = crate::Interp::with_page(20, 20).expect("page");
            it.gfx.groups_opened = first;
            let seen: Rc<RefCell<Vec<Reading>>> = Rc::default();
            let log = seen.clone();
            it.register_operator("probe", move |i| {
                log.borrow_mut().push((
                    i.open_group_count(),
                    i.innermost_group_serial(),
                    i.gsave_depth(),
                    i.canvas_premultiplied_rgba8().to_vec(),
                ));
                Ok(())
            })
            .expect("registers");
            it.run_str(&BODY.replace("ATTEMPT", attempt))
                .expect("a refused begingroup is a caught limitcheck");
            // `stopped` leaves true for a refusal; the refused call's dict
            // stays on the stack too.
            let flags = it
                .operand_stack()
                .iter()
                .filter_map(|o| match o.value {
                    crate::object::Value::Boolean(b) => Some(b),
                    _ => None,
                })
                .collect();
            let page = it.canvas_premultiplied_rgba8().to_vec();
            let r = seen.borrow().clone();
            (r, page, flags)
        };
        // Two serials left: the groups are `u64::MAX - 1` and `u64::MAX`.
        let (r, page, refused) = run(u64::MAX - 2, "{ << >> begingroup } stopped");
        assert_eq!(
            refused,
            [true, true],
            "both attempts past the end are refused"
        );
        let serials: Vec<Option<u64>> = r.iter().map(|x| x.1).collect();
        assert_eq!(
            serials,
            [
                Some(u64::MAX - 1),
                Some(u64::MAX),
                Some(u64::MAX), // refused: the innermost is still the last group
                Some(u64::MAX - 1),
                None,
                None, // refused with the page clear: still no group
            ]
        );
        let counts: Vec<usize> = r.iter().map(|x| x.0).collect();
        assert_eq!(counts, [1, 2, 2, 1, 0, 0]);
        // The refusal pushed no `gsave` level, and the layer is the same one
        // with the paint on it (not a fresh blank one).
        assert_eq!(r[2].2, r[1].2, "no gsave level from the refused call");
        assert!(r[1].3.iter().any(|&b| b != 0), "something is painted on it");
        assert_eq!(
            r[2].3, r[1].3,
            "the layer the program paints on is the same"
        );
        assert_eq!(r[5].3, r[4].3);
        // The page is what a run with no refused call makes (a fresh counter,
        // so there both groups open and the attempts are left out).
        let (_, want, none) = run(0, "");
        assert!(none.is_empty());
        assert_eq!(page, want, "a refused begingroup left the page as it was");
    }

    // --- stroke in groups (#1264) ----------------------------------------

    /// The page after a stroke of a scene of many subpaths (lines, curves,
    /// a closed one, a dot) under `setup`, with `group_units` of stroker work
    /// a call.
    fn stroked(setup: impl Fn(&mut Gfx), group_units: u64) -> Vec<u8> {
        let mut gfx = Gfx::new(120, 120).expect("pixmap");
        gfx.set_rgb(0.0, 0.0, 0.0);
        gfx.state_mut().alpha = 0.6;
        setup(&mut gfx);
        gfx.newpath();
        for i in 0..14 {
            let o = f64::from(i) * 7.0;
            gfx.moveto(5.0 + o, 8.0);
            gfx.lineto(30.0 + o, 40.0 + o).expect("lineto");
            gfx.curveto(60.0, 20.0 + o, 20.0 + o, 90.0, 100.0 - o, 100.0)
                .expect("curveto");
            if i % 3 == 0 {
                gfx.closepath();
            }
        }
        gfx.moveto(50.0, 50.0);
        gfx.closepath();
        gfx.stroke_limited_in(&crate::limits::LimitProbe::NONE, group_units)
            .expect("no limit");
        gfx.pixmap.data().to_vec()
    }

    #[test]
    fn a_stroke_cut_into_groups_paints_what_one_call_paints() {
        // Translucent ink shows a stroke painted twice where two groups meet:
        // every pen, cap, join, dash and CTM has to paint the same pixels cut
        // into groups of a few segments as in one, and one group is what the
        // old call did.
        type Setup = fn(&mut Gfx);
        let cases: [(&str, Setup); 9] = [
            ("round pen", |g| g.state_mut().line_width = 6.0),
            ("miter pen", |g| {
                g.state_mut().line_width = 5.0;
                g.state_mut().line_join = LineJoin::Miter;
                g.state_mut().line_cap = LineCap::Square;
            }),
            ("dashed", |g| {
                g.state_mut().line_width = 4.0;
                g.set_dash(vec![5.0, 3.0, 1.0], 2.0).expect("dash");
            }),
            ("round dashed", |g| {
                g.state_mut().line_width = 4.0;
                g.state_mut().line_cap = LineCap::Round;
                g.set_dash(vec![0.5, 6.0], 0.0).expect("dash");
            }),
            ("hairline", |g| g.state_mut().line_width = 0.5),
            ("zero width", |g| g.state_mut().line_width = 0.0),
            ("hairline dashed", |g| {
                g.state_mut().line_width = 0.7;
                g.set_dash(vec![4.0, 2.0], 1.0).expect("dash");
            }),
            ("anisotropic pen", |g| {
                g.state_mut().line_width = 4.0;
                g.concat_ctm(Transform::from_scale(1.0, 0.3));
            }),
            ("sub-pixel pen, dashed", |g| {
                g.state_mut().line_width = 0.9;
                g.set_dash(vec![5.0, 2.0], 0.0).expect("dash");
                g.concat_ctm(Transform::from_scale(1.0, 0.3));
            }),
        ];
        for (what, setup) in cases {
            let whole = stroked(setup, u64::MAX);
            assert!(
                whole.iter().any(|b| *b != 255),
                "{what}: something is drawn"
            );
            for units in [1, 100, 400, 1500] {
                assert!(
                    stroked(setup, units) == whole,
                    "{what}: groups of {units} units differ from one call"
                );
            }
        }
    }

    #[test]
    fn a_stroke_in_one_group_is_what_tiny_skia_paints() {
        // The route a pen over a pixel takes (the dasher, the stroker, one
        // nonzero fill) is what `stroke_path` does inside: same pixels.
        for (width, dash) in [(3.0, None), (7.0, Some(vec![6.0, 2.0])), (1.5, None)] {
            let mut gfx = Gfx::new(120, 120).expect("pixmap");
            gfx.set_rgb(0.0, 0.0, 0.0);
            gfx.state_mut().line_width = width;
            gfx.state_mut().line_cap = LineCap::Round;
            if let Some(d) = &dash {
                gfx.set_dash(d.clone(), 0.0).expect("dash");
            }
            gfx.moveto(5.0, 5.0);
            gfx.curveto(90.0, 5.0, 5.0, 90.0, 100.0, 100.0).expect("c");
            gfx.lineto(10.0, 100.0).expect("l");
            let path = gfx.state.path.clone();
            let mut reference = tiny_skia::Pixmap::new(120, 120).expect("pixmap");
            reference.fill(tiny_skia::Color::WHITE);
            let mut paint = tiny_skia::Paint::default();
            paint.set_color_rgba8(0, 0, 0, 255);
            paint.anti_alias = true;
            let stroke = Stroke {
                width: width as f32,
                line_cap: LineCap::Round,
                dash: dash.and_then(|d| {
                    tiny_skia::StrokeDash::new(d.iter().map(|v| *v as f32).collect(), 0.0)
                }),
                ..Stroke::default()
            };
            reference.stroke_path(
                &path.to_skia_for_stroke(width as f32).expect("path"),
                &paint,
                &stroke,
                Transform::identity(),
                None,
            );
            gfx.stroke();
            assert!(
                gfx.pixmap.data() == reference.data(),
                "width {width}: differs from tiny-skia's own stroke"
            );
        }
    }

    #[test]
    fn the_scans_that_price_a_stroke_look_at_the_limits_as_they_go() {
        // `stroke_cost` and the walk that measures a dash's length each look
        // at the limits every FLATTEN_POLL segments: 10 polls' worth of a path
        // is 10 looks from each.
        let gfx = Gfx::new(10, 10).expect("pixmap");
        let mut p = PsPath::default();
        p.move_to(pt(0.0, 0.0));
        for i in 0..FLATTEN_POLL * 10 - 1 {
            p.line_to(pt((i % 7) as f32, (i % 5) as f32));
        }
        let looks = |f: &dyn Fn()| {
            crate::limits::CHECKS.with(|c| c.set(0));
            f();
            crate::limits::CHECKS.with(|c| c.get())
        };
        let probe = crate::limits::LimitProbe::NONE;
        assert_eq!(looks(&|| drop(gfx.stroke_cost(&p, &probe))), 10);
        assert_eq!(looks(&|| drop(p.device_length_limited(&probe))), 10);
    }

    #[test]
    fn the_corners_of_rectangles_are_looked_at_as_they_are_checked() {
        let mut gfx = Gfx::new(10, 10).expect("pixmap");
        gfx.moveto(1.0, 1.0);
        gfx.state.path.segs.clear();
        gfx.state.path.bbox = Some([-1e6, -1e6, 1e6, 1e6]);
        gfx.concat_ctm(crate::fmath::rotation(45.0));
        let rects = vec![[1.0, 1.0, 1.0, 1.0]; 256 * 10];
        crate::limits::CHECKS.with(|c| c.set(0));
        let boxed = gfx
            .rects_in_box(&rects, false, &crate::limits::LimitProbe::NONE, &mut 0)
            .expect("inside the box");
        assert!(boxed);
        // Ten inside the loop, one for the whole.
        assert_eq!(crate::limits::CHECKS.with(|c| c.get()), 11);
    }

    #[test]
    fn the_price_is_looked_at_before_anything_is_made() {
        // 5000 lines under a pen of 3 are a price of 40 steps; a limit of 20
        // refuses at the price's look: the scan's one poll and that look, two,
        // and none of the walks', the stroker's or the outline's after it.
        let mut gfx = Gfx::new(100, 100).expect("pixmap");
        gfx.state_mut().line_width = 3.0;
        gfx.moveto(1.0, 1.0);
        for i in 0..5000 {
            gfx.lineto(f64::from(i % 90), f64::from(i % 70))
                .expect("lineto");
        }
        let probe = crate::limits::LimitProbe {
            steps_left: Some(20),
            deadline_ns: None,
            memory: crate::limits::MemBudget::NONE,
        };
        crate::limits::CHECKS.with(|c| c.set(0));
        let r = gfx.stroke_limited(&probe);
        assert_eq!(r, Err(PsError::StepsExceeded));
        assert_eq!(crate::limits::CHECKS.with(|c| c.get()), 2);
        assert!(!gfx.state.path.is_empty(), "the path is as it was");
    }

    #[test]
    fn the_walk_over_a_sub_pixel_pens_segments_looks_at_the_limits() {
        // 10 polls' worth of dashed segments: the flattening looks 10 times
        // and the walk that groups them by width 10 more.
        let gfx = Gfx::new(10, 10).expect("pixmap");
        let pen = PenSpace {
            path: PsPath::default(),
            to_device: Transform::from_scale(2.0, 0.5),
            stretch: 2.0,
        };
        let mut pb = PathBuilder::new();
        pb.move_to(0.0, 0.0);
        for i in 0..FLATTEN_POLL * 10 - 1 {
            pb.line_to((i % 7) as f32, (i % 5) as f32 + 1.0);
        }
        let dashed = pb.finish().expect("path");
        let stroke = Stroke {
            width: 0.5,
            ..Stroke::default()
        };
        crate::limits::CHECKS.with(|c| c.set(0));
        let r = gfx.pen_hairlines(
            &pen,
            dashed,
            &stroke,
            &crate::limits::LimitProbe::NONE,
            &mut 0,
        );
        assert!(r.expect("no limit").is_some());
        let looks = crate::limits::CHECKS.with(|c| c.get());
        assert!(looks >= 20, "{looks} looks");
    }
}
