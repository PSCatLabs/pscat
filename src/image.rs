//! The sampled-image engine behind `image`, `imagemask`, and
//! `colorimage` (Stage 7 task 4).
//!
//! Like the show family, an image is an execution-stack frame: data
//! arrives incrementally (a file read, a string, or — the Level 1
//! classic — a procedure called repeatedly for more scanlines, which
//! the machine runs as an ordinary frame above this one). Once the
//! buffer is complete, rasterization is one pass: every device pixel
//! inside the image's unit-square footprint is inverse-mapped through
//! CTM⁻¹ and the ImageMatrix to a source sample (nearest neighbor —
//! found files at found sizes don't miss the interpolation), unless the
//! image dictionary asks for `/Interpolate true` (#730): then a magnified
//! axis is sampled bilinearly, see [`ImageCtx::interpolate`].
//!
//! Samples may be 1, 2, 4, 8, 12 or 16 bits (#781) and come from one
//! interleaved source or, for `colorimage` with `multi true` and
//! `/MultipleDataSources true`, from one source per component
//! ([`ImageCtx::planes`]). Whatever the depth, every output (the PNG
//! raster, the SVG `<image>` and the PDF image XObject) is 8-bit RGB:
//! `rgb_at` is the one place a sample becomes a colour, so a wide sample
//! is reduced to 8 bits the same way in all three.

use crate::error::PsError;
use crate::file::FileHandle;
use crate::gfx::{BlendMode, Gfx, IndexedTable};
use crate::object::Object;

/// How decoded samples become colors. `Direct` is the ncomp-driven
/// gray/RGB/CMYK interpretation; the other two come from the current
/// color space when the dict form starts.
pub(crate) enum ImageColor {
    Direct,
    /// Samples are indices into an Indexed lookup table.
    Indexed(std::rc::Rc<IndexedTable>),
    /// Samples are Separation `/All` tints, painted as `1 - tint` gray, as
    /// gs paints them (#1638). A spot Separation image goes through its
    /// tint transform's function, as [`ImageColor::DeviceN`].
    SeparationAll,
    /// A Separation `/None` image (#1638): its data is read, but gs marks
    /// nothing with it.
    NoMark,
    /// Samples are DeviceN components (#1275), through the tint transform's
    /// function to the alternate space. Every cell is converted once, before
    /// the image is painted ([`ImageCtx::convert_devicen`]), with the limits
    /// looked at as it goes; painting reads the colours from the table.
    /// Only the cells the data reached are in the table; every cell past it
    /// reads all-zero samples, so has the one colour kept beside it.
    DeviceN(
        std::rc::Rc<crate::tint::DeviceN>,
        Vec<(f32, f32, f32)>,
        (f32, f32, f32),
    ),
    /// Samples are CIE-based components (#1698), converted once a cell as
    /// DeviceN ones are, into a table painting reads.
    Cie(
        std::rc::Rc<crate::cie::Space>,
        Vec<(f32, f32, f32)>,
        (f32, f32, f32),
    ),
}

/// What converts an image cell's components to RGB, once a cell.
enum CellFn {
    DeviceN(std::rc::Rc<crate::tint::DeviceN>),
    Cie(std::rc::Rc<crate::cie::Space>),
}

impl CellFn {
    fn n(&self) -> usize {
        match self {
            CellFn::DeviceN(dn) => dn.n,
            CellFn::Cie(space) => space.n(),
        }
    }

    /// The colour and the operations it took (a CIE conversion: one).
    fn rgb_counted(&self, x: &[f64]) -> ((f64, f64, f64), usize) {
        match self {
            CellFn::DeviceN(dn) => dn.rgb_counted(x),
            CellFn::Cie(space) => (space.rgb(x), 1),
        }
    }
}

pub(crate) enum ImageSource {
    /// A procedure returning strings; empty string = end of data.
    Proc(Object),
    File(FileHandle),
    /// A string source (or already-complete data).
    Bytes(Vec<u8>),
}

/// What the machine should do after a step.
pub(crate) enum ImageStep {
    /// Run the data-source procedure; feed me its result next step.
    Exec(Object),
    /// Rasterized (or abandoned at EOD); pop the frame.
    Done,
}

/// Upper bounds on the stencil composite's expansion (#739): at most 64x
/// per axis and 16 Mpixel in all, so a tiny image under a huge mask cannot
/// blow up memory; past that the stencil is sampled at the image's cells.
const MAX_STENCIL_SCALE: f64 = 64.0;
const MAX_COMPOSITE_PIXELS: usize = 16 << 20;

/// The integer expansion actually used: `want`, lowered until the raster
/// fits `MAX_COMPOSITE_PIXELS`. The cap limits only the expansion: at 1 the
/// image is always emitted, as a plain image of that size would be.
fn expansion(width: usize, height: usize, want: usize) -> usize {
    let cells = |k: usize| {
        width
            .saturating_mul(k)
            .saturating_mul(height.saturating_mul(k))
    };
    let mut k = want.max(1);
    while k > 1 && cells(k) > MAX_COMPOSITE_PIXELS {
        k -= 1;
    }
    k
}

/// A stenciled image flattened to RGBA at `k`x the image's resolution.
struct Composite {
    w: usize,
    h: usize,
    k: usize,
    rgba: Vec<u8>,
}

impl Composite {
    /// Device transform for the composite's pixel coordinates, given the
    /// image-sample-to-device transform `t`.
    fn transform(&self, t: tiny_skia::Transform) -> [f32; 6] {
        let k = self.k as f32;
        [t.sx / k, t.ky / k, t.kx / k, t.sy / k, t.tx, t.ty]
    }
}

pub(crate) struct ImageCtx {
    pub width: usize,
    pub height: usize,
    pub bits: u32,
    pub ncomp: u32,
    /// Per-component [min, max] sample mapping, `2*ncomp` entries.
    pub decode: Vec<f32>,
    /// User-space unit square → image space (the ImageMatrix).
    pub matrix: [f64; 6],
    /// Some(paint_ones): imagemask stenciling the current color.
    pub mask: Option<bool>,
    pub color: ImageColor,
    pub source: ImageSource,
    pub data: Vec<u8>,
    /// `ImageType 3` (#739): the 1-bit stencil that gates this image's
    /// pixels, with its own source, resolution and ImageMatrix. Fed after
    /// this image's own data (InterleaveType 3: separate sources).
    pub stencil: Option<Box<ImageCtx>>,
    /// Separate per-component sources (`colorimage` with `multi true`, or
    /// `/MultipleDataSources true`; #781): one single-component plane per
    /// component, in component order (red before green before blue, cyan
    /// first). Empty for the usual interleaved single source. When set,
    /// this context's own `source` and `data` are unused and `sample`
    /// reads component `c` from plane `c`.
    pub planes: Vec<ImageCtx>,
    /// The files being executed when the image began (`currentfile` is the
    /// innermost). The drain that ends an image reads a filter chain on to
    /// its end so the program resumes after the encoded data, but never
    /// the executing file or what lies under it: that is the program,
    /// whose rest would be lost (#1603: an inline image inside a stream
    /// run through `SubFileDecode`, as a `ps2write` file's PDF reader does).
    pub executing: Vec<crate::file::FileHandle>,
    /// The plane to look at first when `planes` are procedures and one is
    /// to be called (#1576). See [`ImageCtx::fill_proc_planes`].
    plane_next: usize,
    /// `/Interpolate true` in the image dictionary (#730). A colour image
    /// (never an `imagemask`) is then smoothed where it is magnified:
    /// the PNG raster samples bilinearly, the PDF image carries
    /// `/Interpolate true` and the SVG `<image>` drops `pixelated`.
    /// Sample centres are at (i + 0.5, j + 0.5) in ImageMatrix space; a
    /// point outside the outermost centres takes the edge sample (clamp,
    /// no fade to the background). An axis shrunk to one device pixel per
    /// sample or fewer keeps the nearest sample, so only upscaling is
    /// smoothed (the PLRM treats the key as a hint; gs does the same).
    pub interpolate: bool,
    /// Decoded value of every possible sample, per component (#835):
    /// entry `(comp << bits) | v` is [`ImageCtx::decode_value`]`(comp, v)`.
    /// Built once the data is complete, for depths of 8 bits or fewer, so
    /// `decoded()` is a table lookup instead of float work per pixel. The
    /// entries are that same expression, so the output does not change.
    lut: Option<Vec<f32>>,
    waiting: bool,
    eod: bool,
    /// The operator that began the image (`image`, `imagemask`,
    /// `colorimage`), put back as the offending command each time the frame
    /// steps (#1188): a data procedure runs in between, and a limit the
    /// recorders find must blame the image, not the procedure's last
    /// operator. Held as the operator itself, not its name (#1242): a
    /// program that redefines `image` after the image began must not change
    /// which operator is blamed.
    pub(crate) op: Option<crate::object::Operator>,
    /// The limits when the image began, for the recorders (#1188).
    pub(crate) probe: crate::limits::LimitProbe,
    /// The work a shading pattern's layer took (#1298), held against the
    /// step limit when it was made, for the interpreter to charge once the
    /// image is done.
    pub(crate) layer_work: std::cell::Cell<u64>,
    /// The transfer function in force when the image is painted (#1267),
    /// set by `step` just before it rasterises and read by `rgb_at`, so
    /// every sample reaches the page, the SVG and the PDF through it. `None`
    /// (the initial identity) does no arithmetic.
    transfer: Option<std::rc::Rc<crate::transfer::Transfer>>,
    /// How CMYK samples become RGB (#1717), set with `transfer`.
    cmyk: crate::cmyk::CmykModel,
}

impl ImageCtx {
    // One argument per image parameter; a builder would be ceremony.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn new(
        width: usize,
        height: usize,
        bits: u32,
        ncomp: u32,
        decode: Vec<f32>,
        matrix: [f64; 6],
        mask: Option<bool>,
        color: ImageColor,
        source: ImageSource,
    ) -> Self {
        ImageCtx {
            width,
            height,
            bits,
            ncomp,
            decode,
            matrix,
            mask,
            color,
            source,
            data: Vec::new(),
            stencil: None,
            planes: Vec::new(),
            executing: Vec::new(),
            plane_next: 0,
            interpolate: false,
            lut: None,
            waiting: false,
            eod: false,
            op: None,
            probe: crate::limits::LimitProbe::NONE,
            layer_work: std::cell::Cell::new(0),
            transfer: None,
            cmyk: crate::cmyk::CmykModel::Formula,
        }
    }

    pub(crate) fn with_interpolate(mut self, on: bool) -> Self {
        self.interpolate = on;
        self
    }

    /// Read each component from its own source (#781). The planes share
    /// this image's size and depth; `sources` has one entry per component.
    pub(crate) fn with_planes(mut self, sources: Vec<ImageSource>) -> Self {
        self.planes = sources
            .into_iter()
            .map(|src| {
                ImageCtx::new(
                    self.width,
                    self.height,
                    self.bits,
                    1,
                    vec![0.0, 1.0],
                    self.matrix,
                    None,
                    ImageColor::Direct,
                    src,
                )
            })
            .collect();
        self.source = ImageSource::Bytes(Vec::new());
        self.eod = true;
        self
    }

    pub(crate) fn with_stencil(mut self, stencil: ImageCtx) -> Self {
        self.stencil = Some(Box::new(stencil));
        self
    }

    fn row_bytes(&self) -> usize {
        (self.width * self.ncomp as usize * self.bits as usize).div_ceil(8)
    }

    fn needed(&self) -> usize {
        self.row_bytes() * self.height
    }

    /// The bytes the SVG and PDF recorders build for this image, beyond its
    /// own samples (#1176: refused against a memory cap up front). SVG
    /// paints every kind into a w x h RGBA pixmap. PDF passes a mask's
    /// packed bits through (one copy of the samples) and decodes a colour
    /// image to RGB.
    ///
    /// A stenciled image is flattened to an RGBA composite first, at the
    /// expanded size [`composite`](Self::composite) builds (up to 64x per
    /// axis, #1188: counting it at the image's own size let a 64 x 64 image
    /// under a 4096 x 4096 mask build 200 MB under a 1 MiB cap), and it is
    /// counted with every buffer alive with it: for SVG the pixmap it is
    /// copied into and the copy `encode_png` demultiplies, 12 bytes a
    /// pixel; for PDF its split into RGB and alpha, 8.
    pub(crate) fn recorder_bytes(&self, svg: bool, pdf: bool) -> usize {
        let px = self.width.saturating_mul(self.height);
        let composite_px = match &self.stencil {
            Some(st) => self
                .composite_size(st)
                .map_or(0, |(w, h, _)| w.saturating_mul(h)),
            None => 0,
        };
        let mut bytes = 0usize;
        if svg {
            let svg_bytes = if self.stencil.is_some() {
                composite_px.saturating_mul(12)
            } else {
                px.saturating_mul(4)
            };
            bytes = bytes.saturating_add(svg_bytes);
        }
        if pdf {
            let pdf_bytes = if self.stencil.is_some() {
                composite_px.saturating_mul(8)
            } else if self.mask.is_some() {
                // One bit a sample: `row_bytes` for a mask, without its
                // product that could overflow for a hostile width.
                self.width.div_ceil(8).saturating_mul(self.height)
            } else {
                px.saturating_mul(3)
            };
            bytes = bytes.saturating_add(pdf_bytes);
        }
        bytes
    }

    pub(crate) fn waiting(&self) -> bool {
        self.waiting
            || self.stencil.as_ref().is_some_and(|s| s.waiting())
            || self.planes.iter().any(|p| p.waiting)
    }

    /// The data-source procedure's result, handed over by the machine
    /// (to whichever of the image and its stencil asked for it).
    pub(crate) fn supply(&mut self, obj: Object) -> Result<(), PsError> {
        if !self.waiting {
            if let Some(p) = self.planes.iter_mut().find(|p| p.waiting) {
                return p.supply(obj);
            }
            if let Some(st) = &mut self.stencil {
                return st.supply(obj);
            }
        }
        self.waiting = false;
        match &obj.value {
            crate::object::Value::String(s) => {
                if s.is_empty() {
                    self.eod = true;
                } else {
                    self.data.extend(s.to_vec());
                }
                Ok(())
            }
            _ => Err(PsError::Typecheck),
        }
    }

    pub(crate) fn step(&mut self, gfx: &mut Gfx) -> Result<ImageStep, PsError> {
        // gs reads the mask's source first, then the image's (probed with
        // two data procedures, #739), so a shared file or one procedure
        // counter sees the same order.
        if let Some(st) = &mut self.stencil {
            if let Some(exec) = st.fill()? {
                return Ok(exec);
            }
            // Finish the mask's filter chain before the image starts
            // reading, or the image would take the mask's EOD marker for
            // data (`currentfile /ASCIIHexDecode filter` ... `80>` then
            // the image bytes). Not when both planes read the very same
            // file object: they then share its position.
            let shared = matches!(
                (&st.source, &self.source),
                (ImageSource::File(a), ImageSource::File(b)) if std::rc::Rc::ptr_eq(a, b)
            );
            if !shared {
                st.drain_filters(&self.executing)?;
            }
        }
        if self.planes.is_empty() {
            if let Some(exec) = self.fill()? {
                return Ok(exec);
            }
        } else if let Some(exec) = self.fill_planes()? {
            return Ok(exec);
        }
        self.drain_filters(&self.executing)?;
        if let Some(st) = &mut self.stencil {
            st.drain_filters(&self.executing)?;
        }
        // Premature EOD renders what arrived; missing samples read as 0.
        self.build_decode_lut();
        // The SVG and PDF recorders look at the limits once a row (#1188).
        let probe = self.probe;
        self.transfer = gfx.transfer().cloned();
        self.cmyk = gfx.cmyk_model();
        // Nothing is painted under `nulldevice` or a singular CTM
        // (`rasterize` returns at once), so nothing is converted either.
        if !gfx.is_null_device() && gfx.ctm().invert().is_some() {
            self.convert_devicen(&probe)?;
        }
        self.rasterize(gfx, &probe)?;
        Ok(ImageStep::Done)
    }

    /// Read this plane's own source until it has all its samples (or
    /// hits EOD). `Some(Exec)` means a data procedure must run first.
    fn fill(&mut self) -> Result<Option<ImageStep>, PsError> {
        while self.data.len() < self.needed() && !self.eod {
            match &self.source {
                ImageSource::Bytes(_) => {
                    let ImageSource::Bytes(b) =
                        std::mem::replace(&mut self.source, ImageSource::Bytes(Vec::new()))
                    else {
                        unreachable!("matched above");
                    };
                    self.data.extend(b);
                    self.eod = true;
                }
                ImageSource::File(f) => {
                    // One bulk read (#896), the same bytes and file state
                    // as a `read_byte` per sample byte. A closed file reads
                    // as end of data here, as `read_byte` has it, where
                    // `read_into` would raise `ioerror`.
                    let want = self.needed() - self.data.len();
                    let mut f = f.borrow_mut();
                    if !f.is_open() || f.read_into(&mut self.data, want)? < want {
                        self.eod = true;
                    }
                }
                ImageSource::Proc(p) => {
                    self.waiting = true;
                    return Ok(Some(ImageStep::Exec(p.clone())));
                }
            }
        }
        Ok(None)
    }

    /// Read the per-component planes (#781). Each round asks the plane
    /// holding the fewest bytes (the lowest component on a tie), so row
    /// procedures are called red, green, blue, red, ... as gs calls them.
    /// A plane that completes has its filter chain drained at once, so the
    /// next plane's inline `currentfile` filter starts after its EOD marker.
    fn fill_planes(&mut self) -> Result<Option<ImageStep>, PsError> {
        if self
            .planes
            .iter()
            .all(|p| matches!(p.source, ImageSource::Proc(_)))
        {
            return self.fill_proc_planes();
        }
        loop {
            let open = |p: &ImageCtx| p.data.len() < p.needed() && !p.eod;
            let Some(i) = (0..self.planes.len())
                .filter(|&i| open(&self.planes[i]))
                .min_by_key(|&i| self.planes[i].data.len())
            else {
                // Every plane has its data: finish any filter chain left
                // undrained because planes shared one file object.
                for p in &mut self.planes {
                    p.drain_filters(&self.executing)?;
                }
                return Ok(None);
            };
            if let Some(exec) = self.planes[i].fill()? {
                return Ok(Some(exec));
            }
            // Planes reading the very same file object share its position.
            let shared = match &self.planes[i].source {
                ImageSource::File(f) => self.planes.iter().enumerate().any(|(j, q)| {
                    j != i && matches!(&q.source, ImageSource::File(g) if std::rc::Rc::ptr_eq(f, g))
                }),
                _ => false,
            };
            if !shared {
                self.planes[i].drain_filters(&self.executing)?;
            }
        }
    }

    /// Procedure sources, one per component, called the way gs calls them
    /// (#1576, probed with gs 10.07.1 on procedures that log each call).
    ///
    /// gs gives each plane a row buffer. A plane's string fills its buffer
    /// from where the last one stopped, up to one row; a row is drawn once
    /// every plane's buffer is full, and then the buffers start the next
    /// row from what is left of the strings. A plane whose string is used
    /// up and whose buffer is not full is asked for another string, one
    /// plane at a time, going round the components from the one after the
    /// plane asked last. With strings of one row each that is red, green,
    /// blue, red, green, blue; with unequal strings the calls come in the
    /// order gs makes them, which matters to procedures that read one file
    /// between them (GIMP's PostScript plug-in writes three that each take
    /// a row of one stream).
    ///
    /// Held as byte counts: a plane has `data.len()` bytes in all, and the
    /// buffers hold the first `rows + 1` rows' worth of it, `rows` being the
    /// rows every plane has in full. So a plane is asked while it has less
    /// than `rows + 1` rows. An empty string from any plane ends the image
    /// there, as in gs: what arrived is drawn.
    fn fill_proc_planes(&mut self) -> Result<Option<ImageStep>, PsError> {
        if self.planes.iter().any(|p| p.eod) {
            return Ok(None);
        }
        let rows = self
            .planes
            .iter()
            .map(|p| {
                p.data
                    .len()
                    .checked_div(p.row_bytes())
                    .unwrap_or(usize::MAX)
            })
            .min()
            .unwrap_or(usize::MAX);
        if rows >= self.height {
            return Ok(None);
        }
        let n = self.planes.len();
        let asked = (0..n)
            .map(|k| (self.plane_next + k) % n)
            .find(|&i| self.planes[i].data.len() < self.planes[i].row_bytes() * (rows + 1));
        // Some plane is short of the next row, since `rows` is the least.
        let Some(i) = asked else {
            return Ok(None);
        };
        self.plane_next = (i + 1) % n;
        let ImageSource::Proc(proc) = &self.planes[i].source else {
            unreachable!("every plane is a procedure here");
        };
        let exec = proc.clone();
        self.planes[i].waiting = true;
        Ok(Some(ImageStep::Exec(exec)))
    }

    /// A filter source is drained to its own EOD marker — every
    /// layer of the chain — so the underlying file (usually the
    /// program) resumes right after the encoded data. gs-pinned
    /// inline-image behavior. The drain stops at a file being executed
    /// (`executing`): that is the program itself, never encoded data.
    fn drain_filters(&self, executing: &[crate::file::FileHandle]) -> Result<(), PsError> {
        if let ImageSource::File(f) = &self.source {
            // A chain over a procedure has no program under it to leave
            // positioned: gs reads only the samples, and calls the procedure
            // no oftener (an endless one would never return) (#1697).
            if f.borrow().starves() {
                return Ok(());
            }
            let mut layer = f.clone();
            while layer.borrow().is_filter()
                && !executing.iter().any(|e| std::rc::Rc::ptr_eq(e, &layer))
            {
                while layer.borrow_mut().read_byte()?.is_some() {}
                let Some(next) = layer.borrow().filter_source() else {
                    break;
                };
                layer = next;
            }
        }
        Ok(())
    }

    /// The sample cell of this plane that user-space point (ux, uy) falls
    /// in (nearest neighbour: the cell containing the point), or None
    /// outside the source rectangle. The one place a point becomes a
    /// sample position; `/Interpolate` (#730) refines the colour of a
    /// cell this finds in `smooth_rgb`, it never changes which points
    /// are inside.
    fn cell_at(&self, ux: f64, uy: f64) -> Option<(usize, usize)> {
        let m = self.matrix;
        let ix = (m[0] * ux + m[2] * uy + m[4]).floor();
        let iy = (m[1] * ux + m[3] * uy + m[5]).floor();
        if ix < 0.0 || iy < 0.0 {
            return None;
        }
        let (ix, iy) = (ix as usize, iy as usize);
        (ix < self.width && iy < self.height).then_some((ix, iy))
    }

    /// Whether this stencil plane (an imagemask-style 1-bit plane) lets
    /// the point through: its cell exists and carries the paint polarity.
    fn stencil_passes(&self, ux: f64, uy: f64) -> bool {
        let paint_ones = self.mask.unwrap_or(true);
        self.cell_at(ux, uy)
            .is_some_and(|(ix, iy)| (self.sample(ix, iy, 0) != 0) == paint_ones)
    }

    /// One sample component, MSB-first within each byte, rows padded to
    /// byte boundaries.
    fn sample(&self, ix: usize, iy: usize, comp: usize) -> u32 {
        if let Some(plane) = self.planes.get(comp) {
            return plane.sample(ix, iy, 0);
        }
        // Byte-aligned depths (#793): the sample is one or two whole bytes,
        // so read them directly instead of bit by bit. Bytes past the end
        // of `data` read as 0, exactly as the general path does.
        if self.bits == 8 || self.bits == 16 {
            let nbytes = self.bits as usize / 8;
            let at = iy * self.row_bytes() + (ix * self.ncomp as usize + comp) * nbytes;
            let byte = |i: usize| u32::from(self.data.get(at + i).copied().unwrap_or(0));
            return if nbytes == 1 {
                byte(0)
            } else {
                (byte(0) << 8) | byte(1)
            };
        }
        let bitpos =
            iy * self.row_bytes() * 8 + (ix * self.ncomp as usize + comp) * self.bits as usize;
        let mut v: u32 = 0;
        for i in 0..self.bits as usize {
            let bit = bitpos + i;
            let byte = self.data.get(bit / 8).copied().unwrap_or(0);
            v = (v << 1) | u32::from((byte >> (7 - bit % 8)) & 1);
        }
        v
    }

    /// Sample value `v` of component `comp` through the Decode array,
    /// clamped to the unit range (a CIE-based component is clamped to its
    /// own range by the conversion instead). The one definition of a decoded
    /// sample: the lookup table holds exactly these values.
    fn decode_value(&self, comp: usize, v: u32) -> f32 {
        let maxval = ((1u32 << self.bits) - 1) as f32;
        let v = v as f32 / maxval;
        let d0 = self.decode.get(comp * 2).copied().unwrap_or(0.0);
        let d1 = self.decode.get(comp * 2 + 1).copied().unwrap_or(1.0);
        let d = d0 + v * (d1 - d0);
        if matches!(self.color, ImageColor::Cie(..)) {
            return d;
        }
        d.clamp(0.0, 1.0)
    }

    /// A DeviceN image's cells through the tint transform's function, each
    /// once (#1275), into the table painting reads: only the cells the data
    /// reached, so the table and the work follow the data, not the size the
    /// image declares. Its size is asked of the memory limit first; the
    /// function's work (a calculator function's operations, a sampled one's
    /// corners) is held against the step limit and the clock every 1024
    /// cells, and added to the work the interpreter charges when the image
    /// is done.
    /// A CIE-based image's cells (#1698) go the same way.
    fn convert_devicen(&mut self, probe: &crate::limits::LimitProbe) -> Result<(), PsError> {
        let (dn, cells) = match &self.color {
            ImageColor::DeviceN(dn, cells, _) => (CellFn::DeviceN(dn.clone()), cells),
            ImageColor::Cie(space, cells, _) => (CellFn::Cie(space.clone()), cells),
            _ => return Ok(()),
        };
        let total = self.width.saturating_mul(self.height);
        if !cells.is_empty() || total == 0 {
            return Ok(());
        }
        let n = dn.n();
        // The colour of a cell no data reached: every sample 0.
        let mut v = [0f64; crate::tint::MAX_COLORANTS];
        for (comp, slot) in v.iter_mut().enumerate().take(n) {
            *slot = f64::from(self.decode_value(comp, 0));
        }
        let ((r, g, b), work) = dn.rgb_counted(&v[..n]);
        let zero = (r as f32, g as f32, b as f32);
        // The cells the data reached, in row-major order: so the table is
        // as large as the data, however large the image says it is.
        let reached = if self.planes.is_empty() {
            self.cells_reached(self.data.len(), n)
        } else {
            self.planes
                .iter()
                .map(|p| p.cells_reached(p.data.len(), 1))
                .max()
                .unwrap_or(0)
        }
        .min(total);
        probe.check_alloc(reached.saturating_mul(std::mem::size_of::<(f32, f32, f32)>()))?;
        let mut out = Vec::new();
        out.try_reserve_exact(reached)
            .map_err(|_| PsError::Limitcheck)?;
        let mut work = work as u64;
        let (mut ix, mut iy) = (0, 0);
        for k in 0..reached {
            for (comp, slot) in v.iter_mut().enumerate().take(n) {
                *slot = f64::from(match self.lut.as_deref() {
                    Some(lut) => self.decoded_by(lut, ix, iy, comp),
                    None => self.decoded(ix, iy, comp),
                });
            }
            let ((r, g, b), ops) = dn.rgb_counted(&v[..n]);
            work = work.saturating_add(ops as u64 + 1);
            out.push((r as f32, g as f32, b as f32));
            ix += 1;
            if ix == self.width {
                ix = 0;
                iy += 1;
            }
            // The limits, every 1024 cells (a row can be millions long).
            if k % 1024 == 1023 {
                probe.check(work)?;
            }
        }
        probe.check(work)?;
        self.layer_work.set(
            self.layer_work
                .get()
                .saturating_add(work.saturating_mul(1024)),
        );
        self.color = match dn {
            CellFn::DeviceN(dn) => ImageColor::DeviceN(dn, out, zero),
            CellFn::Cie(space) => ImageColor::Cie(space, out, zero),
        };
        Ok(())
    }

    /// How many cells, in row-major order, `bytes` of interleaved data with
    /// `comps` components a cell reach (a cell partly reached counts).
    fn cells_reached(&self, bytes: usize, comps: usize) -> usize {
        let row = (self.width * comps * self.bits as usize).div_ceil(8);
        if row == 0 {
            return 0;
        }
        let cell_bits = (comps * self.bits as usize).max(1);
        let rest = (bytes % row).saturating_mul(8).div_ceil(cell_bits);
        (bytes / row)
            .saturating_mul(self.width)
            .saturating_add(rest.min(self.width))
    }

    /// Fill [`ImageCtx::lut`] (#835) for a colour image of 8 bits or fewer
    /// per sample. Built whatever the image's size: the per-pixel cost
    /// scales with the device pixels painted, not the samples, so even a
    /// 2x2 image stretched over a page pays for its table at once, and the
    /// table is at most 64 x 256 entries (a DeviceN image's 64 components,
    /// #1275; 4 x 256 for a device space): 64 KiB, a fixed bound.
    fn build_decode_lut(&mut self) {
        let entries = 1usize << self.bits;
        if self.bits > 8 || self.mask.is_some() || matches!(self.color, ImageColor::Indexed(_)) {
            return;
        }
        let lut = (0..self.ncomp as usize)
            .flat_map(|comp| (0..entries as u32).map(move |v| (comp, v)))
            .map(|(comp, v)| self.decode_value(comp, v))
            .collect();
        self.lut = Some(lut);
    }

    fn decoded(&self, ix: usize, iy: usize, comp: usize) -> f32 {
        self.decode_value(comp, self.sample(ix, iy, comp))
    }

    /// `decoded()` through the table: the same value, looked up.
    fn decoded_by(&self, lut: &[f32], ix: usize, iy: usize, comp: usize) -> f32 {
        if comp >= self.ncomp as usize {
            return self.decoded(ix, iy, comp);
        }
        // The sample has `bits` bits, so it indexes within its component.
        lut[(comp << self.bits) | self.sample(ix, iy, comp) as usize]
    }

    /// The decoded components of an 8-bit interleaved image's cell (#835),
    /// read with one offset computation and table lookups: `None` unless
    /// the table is built, the image has one source and 1, 3 or 4
    /// components, and the whole cell lies inside the data (a short
    /// source takes the general path, where missing bytes read as 0).
    fn fast_components(&self, lut: &[f32], ix: usize, iy: usize) -> Option<[f32; 4]> {
        let n = self.ncomp as usize;
        if self.bits != 8 || !self.planes.is_empty() || !matches!(n, 1 | 3 | 4) {
            return None;
        }
        let at = iy * self.row_bytes() + ix * n;
        let px = self.data.get(at..at + n)?;
        let mut c = [0.0f32; 4];
        for (i, (out, &v)) in c.iter_mut().zip(px).enumerate() {
            *out = lut[(i << 8) | usize::from(v)];
        }
        Some(c)
    }

    /// Device pixels per source sample along the image's x and y axes,
    /// for the sample-to-device transform `t`. Smoothing applies to an
    /// axis where this exceeds 1 (the image is magnified).
    fn magnified(&self, t: tiny_skia::Transform) -> (bool, bool) {
        (
            crate::fmath::hypotf(t.sx, t.ky) > 1.0,
            crate::fmath::hypotf(t.kx, t.sy) > 1.0,
        )
    }

    /// The `/Interpolate` colour at image-space point (fx, fy), which lies
    /// in cell (ix, iy): bilinear between the four nearest sample centres
    /// (i + 0.5, j + 0.5) on each magnified axis, the cell's own sample on
    /// an axis that is not. Positions past the outermost centres clamp to
    /// the edge samples.
    fn smooth_rgb(
        &self,
        (fx, fy): (f64, f64),
        (ix, iy): (usize, usize),
        (mx, my): (bool, bool),
    ) -> (f32, f32, f32) {
        let axis = |on: bool, f: f64, cell: usize, n: usize| {
            if !on {
                return (cell, cell, 0.0f32);
            }
            let g = (f - 0.5).clamp(0.0, (n - 1) as f64);
            let i0 = g.floor() as usize;
            (i0, (i0 + 1).min(n - 1), (g - i0 as f64) as f32)
        };
        let (x0, x1, tx) = axis(mx, fx, ix, self.width);
        let (y0, y1, ty) = axis(my, fy, iy, self.height);
        let lerp = |a: (f32, f32, f32), b: (f32, f32, f32), t: f32| {
            (
                a.0 + (b.0 - a.0) * t,
                a.1 + (b.1 - a.1) * t,
                a.2 + (b.2 - a.2) * t,
            )
        };
        let top = lerp(self.rgb_at(x0, y0), self.rgb_at(x1, y0), tx);
        let bottom = lerp(self.rgb_at(x0, y1), self.rgb_at(x1, y1), tx);
        lerp(top, bottom, ty)
    }

    /// The colour of sample cell `(ix, iy)` as the device is driven with it:
    /// the decoded sample through the transfer function, if one is set.
    #[inline]
    fn rgb_at(&self, ix: usize, iy: usize) -> (f32, f32, f32) {
        let c = self.rgb_at_untransferred(ix, iy);
        match &self.transfer {
            None => c,
            Some(t) => t.apply(c),
        }
    }

    fn rgb_at_untransferred(&self, ix: usize, iy: usize) -> (f32, f32, f32) {
        match &self.color {
            ImageColor::Indexed(t) => {
                // Decode maps the sample straight to an index (default
                // [0, 2^bits-1]) — deliberately not the unit-clamped
                // `decoded()` path.
                let maxval = ((1u32 << self.bits) - 1) as f32;
                let v = self.sample(ix, iy, 0) as f32 / maxval;
                let d0 = self.decode.first().copied().unwrap_or(0.0);
                let d1 = self.decode.get(1).copied().unwrap_or(maxval);
                let idx = (d0 + v * (d1 - d0)).round().max(0.0) as u32;
                return t.rgb_at(idx.min(t.hival) as usize);
            }
            ImageColor::SeparationAll => {
                let g = 1.0
                    - match self.lut.as_deref() {
                        Some(lut) => self.decoded_by(lut, ix, iy, 0),
                        None => self.decoded(ix, iy, 0),
                    };
                return (g, g, g);
            }
            ImageColor::DeviceN(_, cells, zero) | ImageColor::Cie(_, cells, zero) => {
                return cells.get(iy * self.width + ix).copied().unwrap_or(*zero);
            }
            // Never painted (`rasterize` returns first).
            ImageColor::NoMark => return (0.0, 0.0, 0.0),
            ImageColor::Direct => {}
        }
        // Tested once per cell, so a depth without a table (12 or 16
        // bits) runs exactly the direct code.
        match self.lut.as_deref() {
            Some(lut) => match self.fast_components(lut, ix, iy) {
                Some(d) => self.direct_rgb(|c| d[c]),
                None => self.direct_rgb(|c| self.decoded_by(lut, ix, iy, c)),
            },
            None => self.direct_rgb(|c| self.decoded(ix, iy, c)),
        }
    }

    /// Gray, RGB or (any other count) CMYK components as RGB, from the
    /// decoded component `dec(c)`.
    #[inline(always)]
    fn direct_rgb(&self, dec: impl Fn(usize) -> f32) -> (f32, f32, f32) {
        match self.ncomp {
            1 => {
                let g = dec(0);
                (g, g, g)
            }
            3 => (dec(0), dec(1), dec(2)),
            _ if self.cmyk == crate::cmyk::CmykModel::Ink => {
                crate::cmyk::ink_rgb_f32(dec(0), dec(1), dec(2), dec(3))
            }
            _ => cmyk_rgb(dec(0), dec(1), dec(2), dec(3)),
        }
    }

    /// The composite's raster, `(w, h, k)`: the image expanded `k` times
    /// per axis, enough for the stencil's own resolution and, off its grid,
    /// quarter-cell accuracy. `None` when the ImageMatrix is singular or the
    /// raster empty. One helper, so the memory estimate
    /// ([`recorder_bytes`](Self::recorder_bytes)) and the composite cannot
    /// drift apart.
    fn composite_size(&self, st: &ImageCtx) -> Option<(usize, usize, usize)> {
        let inv = invert6(self.matrix)?;
        // Samples per user unit along each axis, image vs stencil.
        let axes = |m: &[f64; 6]| {
            (
                crate::fmath::hypot(m[0], m[1]),
                crate::fmath::hypot(m[2], m[3]),
            )
        };
        let ((dx, dy), (sx, sy)) = (axes(&self.matrix), axes(&st.matrix));
        let ratio = |s: f64, d: f64| if d > 0.0 { (s / d - 1e-6).ceil() } else { 1.0 };
        let mut want = ratio(sx, dx)
            .max(ratio(sy, dy))
            .clamp(1.0, MAX_STENCIL_SCALE);
        // Where the stencil's cell grid does not sit on the image's (a
        // rotation, or an offset that is not a whole number of mask
        // cells), mask edges fall inside image cells: expand enough to
        // keep them, to quarter-cell accuracy.
        let (m, i) = (&st.matrix, &inv);
        let rel = [
            m[0] * i[0] + m[2] * i[1],
            m[1] * i[0] + m[3] * i[1],
            m[0] * i[2] + m[2] * i[3],
            m[1] * i[2] + m[3] * i[3],
            m[0] * i[4] + m[2] * i[5] + m[4],
            m[1] * i[4] + m[3] * i[5] + m[5],
        ];
        let off_grid = |v: f64| (v - v.round()).abs() > 1e-6;
        if rel[1].abs() > 1e-9 || rel[2].abs() > 1e-9 || off_grid(rel[4]) || off_grid(rel[5]) {
            want = want.max(4.0);
        }
        let k = expansion(self.width, self.height, want as usize);
        let (w, h) = (self.width * k, self.height * k);
        if w == 0 || h == 0 {
            return None;
        }
        Some((w, h, k))
    }

    /// The masked image as one straight-alpha RGBA raster (#739), the
    /// form the SVG and PDF backends take (a PNG alpha channel, a PDF
    /// /SMask). The image's samples are expanded by an integer factor
    /// large enough for the stencil's own resolution, and every cell is
    /// gated by the stencil exactly as the rasterizer gates a pixel, so
    /// mask and image may differ in size and ImageMatrix.
    ///
    /// The limits are looked at once a row (#1188): the raster can be 16
    /// Mpixel for a tiny image.
    fn composite(
        &self,
        st: &ImageCtx,
        probe: &crate::limits::LimitProbe,
    ) -> Result<Option<Composite>, PsError> {
        let Some(inv) = invert6(self.matrix) else {
            return Ok(None);
        };
        let Some((w, h, k)) = self.composite_size(st) else {
            return Ok(None);
        };
        let mut rgba = Vec::with_capacity(w * h * 4);
        for cy in 0..h {
            probe.check(0)?;
            for cx in 0..w {
                // Centre of this raster cell in image space, then user space.
                let (px, py) = ((cx as f64 + 0.5) / k as f64, (cy as f64 + 0.5) / k as f64);
                let cell = (cx / k, cy / k);
                // `/Interpolate`: the cell's colour is the bilinear one at
                // its centre, as the PNG raster computes it.
                let (r, g, b) = if self.interpolate {
                    self.smooth_rgb((px, py), cell, (true, true))
                } else {
                    self.rgb_at(cell.0, cell.1)
                };
                let ux = inv[0] * px + inv[2] * py + inv[4];
                let uy = inv[1] * px + inv[3] * py + inv[5];
                let a = if st.stencil_passes(ux, uy) { 255 } else { 0 };
                rgba.extend([
                    (r * 255.0).round() as u8,
                    (g * 255.0).round() as u8,
                    (b * 255.0).round() as u8,
                    a,
                ]);
            }
        }
        Ok(Some(Composite { w, h, k, rgba }))
    }

    fn record_svg_stenciled(
        &self,
        gfx: &mut Gfx,
        st: &ImageCtx,
        t: tiny_skia::Transform,
        probe: &crate::limits::LimitProbe,
    ) -> Result<(), PsError> {
        let Some(c) = self.composite(st, probe)? else {
            return Ok(());
        };
        let Some(mut pm) = tiny_skia::Pixmap::new(c.w as u32, c.h as u32) else {
            return Ok(());
        };
        for (dst, px) in pm
            .pixels_mut()
            .iter_mut()
            .zip(c.rgba.as_chunks::<4>().0.iter())
        {
            let a = u32::from(px[3]);
            let pre = |v: u8| ((u32::from(v) * a + 127) / 255) as u8;
            if let Some(p) = tiny_skia::PremultipliedColorU8::from_rgba(
                pre(px[0]),
                pre(px[1]),
                pre(px[2]),
                px[3],
            ) {
                *dst = p;
            }
        }
        // An image embedded in an SVG, not a file pscat writes: no resolution to record.
        #[allow(clippy::disallowed_methods)]
        let encoded = pm.encode_png();
        if let Ok(png) = encoded {
            gfx.svg_image(&png, c.w, c.h, c.transform(t), self.interpolate);
        }
        Ok(())
    }

    /// Mirror this image into the SVG recorder: the source samples as
    /// an embedded PNG plus the exact device transform the rasterizer
    /// applies (CTM ∘ ImageMatrix⁻¹, mapping sample coordinates to
    /// device space).
    fn record_svg(
        &self,
        gfx: &mut Gfx,
        ctm: tiny_skia::Transform,
        probe: &crate::limits::LimitProbe,
    ) -> Result<(), PsError> {
        let m = self.matrix;
        let img = tiny_skia::Transform::from_row(
            m[0] as f32,
            m[1] as f32,
            m[2] as f32,
            m[3] as f32,
            m[4] as f32,
            m[5] as f32,
        );
        let Some(inv) = img.invert() else {
            return Ok(());
        };
        let t = inv.post_concat(ctm);
        if let Some(st) = &self.stencil {
            return self.record_svg_stenciled(gfx, st, t, probe);
        }
        let Some(mut pm) =
            tiny_skia::Pixmap::new(self.width.max(1) as u32, self.height.max(1) as u32)
        else {
            return Ok(());
        };
        // Under a pattern (#1299) the samples are the stencil alone, opaque
        // white where it paints, for a `<mask>` over the patterned footprint.
        let patterned = self.mask.is_some() && gfx.ink().is_some_and(|ink| ink.is_pattern());
        let paint_rgb = if patterned {
            (1.0, 1.0, 1.0)
        } else {
            let (r, g, b) = gfx.paint_rgb();
            (f64::from(r), f64::from(g), f64::from(b))
        };
        for iy in 0..self.height {
            probe.check(0)?;
            for ix in 0..self.width {
                let (r, g, b, a) = match self.mask {
                    Some(paint_ones) => {
                        if (self.sample(ix, iy, 0) != 0) != paint_ones {
                            (0.0, 0.0, 0.0, 0.0)
                        } else {
                            (
                                paint_rgb.0 as f32,
                                paint_rgb.1 as f32,
                                paint_rgb.2 as f32,
                                1.0,
                            )
                        }
                    }
                    None => {
                        let (r, g, b) = self.rgb_at(ix, iy);
                        (r, g, b, 1.0)
                    }
                };
                let px = tiny_skia::PremultipliedColorU8::from_rgba(
                    (r * a * 255.0).round() as u8,
                    (g * a * 255.0).round() as u8,
                    (b * a * 255.0).round() as u8,
                    (a * 255.0).round() as u8,
                );
                if let Some(px) = px {
                    pm.pixels_mut()[iy * self.width + ix] = px;
                }
            }
        }
        // An image embedded in an SVG, not a file pscat writes: no resolution to record.
        #[allow(clippy::disallowed_methods)]
        let encoded = pm.encode_png();
        if let Ok(png) = encoded {
            let t = [t.sx, t.ky, t.kx, t.sy, t.tx, t.ty];
            if patterned {
                gfx.svg_stencil(&png, self.width, self.height, t);
            } else {
                gfx.svg_image(
                    &png,
                    self.width,
                    self.height,
                    t,
                    self.interpolate && self.mask.is_none(),
                );
            }
        }
        Ok(())
    }

    /// Mirror into the PDF recorder: masks pass their packed 1-bit
    /// rows straight through (that's already our wire format); color
    /// images decode to interleaved RGB.
    fn record_pdf(
        &self,
        gfx: &mut Gfx,
        ctm: tiny_skia::Transform,
        probe: &crate::limits::LimitProbe,
    ) -> Result<(), PsError> {
        let m = self.matrix;
        let img = tiny_skia::Transform::from_row(
            m[0] as f32,
            m[1] as f32,
            m[2] as f32,
            m[3] as f32,
            m[4] as f32,
            m[5] as f32,
        );
        let Some(inv) = img.invert() else {
            return Ok(());
        };
        let t = inv.post_concat(ctm);
        if let Some(st) = &self.stencil {
            if let Some(c) = self.composite(st, probe)? {
                let mut rgb = Vec::with_capacity(c.w * c.h * 3);
                let mut alpha = Vec::with_capacity(c.w * c.h);
                for px in c.rgba.as_chunks::<4>().0.iter() {
                    rgb.extend_from_slice(&px[..3]);
                    alpha.push(px[3]);
                }
                gfx.pdf_image(
                    c.w,
                    c.h,
                    crate::pdf::ImageData::RgbA { rgb, alpha },
                    c.transform(t),
                    self.interpolate,
                );
            }
            return Ok(());
        }
        let data = match self.mask {
            Some(paint_ones) => crate::pdf::ImageData::Mask {
                bits: self.data.clone(),
                paint_ones,
            },
            None => {
                let mut rgb = Vec::with_capacity(self.width * self.height * 3);
                for iy in 0..self.height {
                    probe.check(0)?;
                    for ix in 0..self.width {
                        let (r, g, b) = self.rgb_at(ix, iy);
                        rgb.push((r * 255.0).round() as u8);
                        rgb.push((g * 255.0).round() as u8);
                        rgb.push((b * 255.0).round() as u8);
                    }
                }
                crate::pdf::ImageData::Rgb(rgb)
            }
        };
        gfx.pdf_image(
            self.width,
            self.height,
            data,
            [t.sx, t.ky, t.kx, t.sy, t.tx, t.ty],
            self.interpolate && self.mask.is_none(),
        );
        Ok(())
    }

    /// True when the ImageMatrix maps the user-space unit square's
    /// corners exactly onto the source rectangle's corners: the usual
    /// `[w 0 0 ±h …]` idiom (or a transposed/mirrored one). An
    /// invertible affine map sending four corners into the rectangle's
    /// four corners is onto them, so this is "footprint = unit square".
    fn unit_footprint(&self) -> bool {
        let m = self.matrix;
        let (w, h) = (self.width as f64, self.height as f64);
        [(0.0, 0.0), (1.0, 0.0), (0.0, 1.0), (1.0, 1.0)]
            .into_iter()
            .all(|(ux, uy)| {
                let ix = m[0] * ux + m[2] * uy + m[4];
                let iy = m[1] * ux + m[3] * uy + m[5];
                (ix == 0.0 || ix == w) && (iy == 0.0 || iy == h)
            })
    }

    // Kept out of `step` (#835): inlined there, the per-pixel loop came out
    // a few percent slower on depths without a decode table (16-bit, Indexed).
    #[inline(never)]
    fn rasterize(&self, gfx: &mut Gfx, probe: &crate::limits::LimitProbe) -> Result<(), PsError> {
        if self.width == 0 || self.height == 0 || self.bits == 0 || gfx.is_null_device() {
            return Ok(()); // nothing to paint, or `nulldevice` discards it (#739)
        }
        if matches!(self.color, ImageColor::NoMark) {
            return Ok(()); // a Separation `/None` image marks nothing (#1638)
        }
        let ctm = gfx.ctm();
        let Some(inv) = ctm.invert() else {
            return Ok(()); // singular CTM: the image has no area
        };
        // An imagemask paints the current colour, a pattern included
        // (#1299). With no pattern to paint (the null pattern a pattern
        // space starts with) it paints and records nothing, as a fill does. Other images paint their own
        // samples whatever the colour.
        let patterned = match self.mask {
            Some(_) => match gfx.ink() {
                None => return Ok(()),
                Some(ink) => ink.is_pattern(),
            },
            None => false,
        };
        // The image's footprint in user space is ImageMatrix⁻¹ of the
        // source rectangle [0,w]×[0,h] (PLRM 4.10.3): the unit square
        // only for the usual `w h scale` + `[w 0 0 ±h …]` idiom. That
        // idiom keeps its historical unit-square clip below, so its
        // edge pixels stay exactly as before (#534); any other
        // invertible matrix clips by the source rectangle alone.
        let m = self.matrix;
        let unit = self.unit_footprint();
        let corners: [(f32, f32); 4] = if unit {
            [(0.0, 0.0), (1.0, 0.0), (1.0, 1.0), (0.0, 1.0)]
        } else {
            let Some(mi) = invert6(m) else {
                return Ok(()); // singular: refused at the operator, never here
            };
            let (w, h) = (self.width as f64, self.height as f64);
            [(0.0, 0.0), (w, 0.0), (w, h), (0.0, h)].map(|(ix, iy)| {
                (
                    (mi[0] * ix + mi[2] * iy + mi[4]) as f32,
                    (mi[1] * ix + mi[3] * iy + mi[5]) as f32,
                )
            })
        };
        // Device bounding box of that footprint.
        let (pw, ph) = (gfx.pixmap.width() as i64, gfx.pixmap.height() as i64);
        let mut x0 = f32::MAX;
        let mut y0 = f32::MAX;
        let mut x1 = f32::MIN;
        let mut y1 = f32::MIN;
        for (ux, uy) in corners {
            let dx = ctm.sx * ux + ctm.kx * uy + ctm.tx;
            let dy = ctm.ky * ux + ctm.sy * uy + ctm.ty;
            x0 = x0.min(dx);
            y0 = y0.min(dy);
            x1 = x1.max(dx);
            y1 = y1.max(dy);
        }
        let px0 = (x0.floor() as i64).max(0);
        let mut py0 = (y0.floor() as i64).max(0);
        let px1 = (x1.ceil() as i64).min(pw);
        let mut py1 = (y1.ceil() as i64).min(ph);
        // `pscat --bands` (#736): rows outside the band are thrown away, and
        // every pixel below is computed on its own, so skipping them leaves
        // the band's rows exactly as a full render paints them.
        if let Some((top, bottom)) = gfx.band_rows() {
            py0 = py0.max(i64::from(top));
            py1 = py1.min(i64::from(bottom));
        }
        // A pattern's raster source over the footprint, made before anything
        // is recorded or painted, under the image's limits: a shading
        // pattern's layer (#1298) can be page-sized, and a limit must stop
        // the image whole, as it stops `fill`.
        let rect = [px0, py0, px1.max(px0), py1.max(py0)].map(|v| v as u32);
        let src = if patterned {
            let region = rect.map(i64::from);
            let mut lay_work = 0;
            gfx.lay_pattern(probe, &mut lay_work)?;
            let (src, work) = gfx.pattern_source(region, None, probe)?;
            // The stencil's coverage mask, asked of the cap before the
            // recorders take the image: `fill_pattern_stencil` makes it after
            // them, and a refusal there would leave a mark in the SVG and PDF
            // the page does not have (#1505).
            if src.is_some() {
                gfx.coverage_room(probe)?;
            }
            self.layer_work.set(
                self.layer_work
                    .get()
                    .saturating_add(work)
                    .saturating_add(lay_work),
            );
            src
        } else {
            None
        };
        gfx.prepare_paint();
        if gfx.svg_wanted() {
            self.record_svg(gfx, ctm, probe)?;
        }
        if gfx.pdf_wanted() {
            self.record_pdf(gfx, ctm, probe)?;
        }

        // `/Interpolate true` on a colour image (#730): which axes are
        // magnified, i.e. get bilinear sampling. None keeps nearest.
        let magnified = tiny_skia::Transform::from_row(
            m[0] as f32,
            m[1] as f32,
            m[2] as f32,
            m[3] as f32,
            m[4] as f32,
            m[5] as f32,
        )
        .invert()
        .map(|i| self.magnified(i.post_concat(ctm)))
        .filter(|&(mx, my)| mx || my);
        let smooth = magnified.filter(|_| self.interpolate && self.mask.is_none());
        if patterned {
            return self.rasterize_patterned(gfx, inv, unit, rect, src);
        }
        let paint_rgb = {
            let (r, g, b) = gfx.paint_rgb();
            (f64::from(r), f64::from(g), f64::from(b))
        };
        let comp = gfx.composite();
        let mask_data = gfx.clip_mask_data();
        let width = gfx.pixmap.width() as usize;
        let data = gfx.pixmap.data_mut();
        let mut painted = false;
        // The nearest-sample colour of the last cell looked up (#835): a
        // magnified image covers each cell with a run of device pixels,
        // and `rgb_at` is a pure function of the cell. Not kept at one
        // sample per device pixel or fewer, where it would never hit.
        let memo = magnified.is_some();
        // No cell has these coordinates (both are below the image's size).
        let mut last_cell = (usize::MAX, usize::MAX);
        let mut last_rgb = (0.0f32, 0.0f32, 0.0f32);
        for py in py0..py1 {
            for px in px0..px1 {
                // Device pixel center → user space → image space.
                let (cx, cy) = (px as f32 + 0.5, py as f32 + 0.5);
                let ux = inv.sx * cx + inv.kx * cy + inv.tx;
                let uy = inv.ky * cx + inv.sy * cy + inv.ty;
                if unit && (!(0.0..1.0).contains(&ux) || !(0.0..1.0).contains(&uy)) {
                    continue;
                }
                let (ux, uy) = (f64::from(ux), f64::from(uy));
                let Some((ix, iy)) = self.cell_at(ux, uy) else {
                    continue;
                };
                if let Some(st) = &self.stencil
                    && !st.stencil_passes(ux, uy)
                {
                    continue;
                }
                let rgb = match self.mask {
                    Some(paint_ones) => {
                        let one = self.sample(ix, iy, 0) != 0;
                        if one != paint_ones {
                            continue;
                        }
                        (paint_rgb.0 as f32, paint_rgb.1 as f32, paint_rgb.2 as f32)
                    }
                    None => match smooth {
                        Some(axes) => {
                            let fx = m[0] * ux + m[2] * uy + m[4];
                            let fy = m[1] * ux + m[3] * uy + m[5];
                            self.smooth_rgb((fx, fy), (ix, iy), axes)
                        }
                        None if !memo => self.rgb_at(ix, iy),
                        None => {
                            if last_cell != (ix, iy) {
                                last_cell = (ix, iy);
                                last_rgb = self.rgb_at(ix, iy);
                            }
                            last_rgb
                        }
                    },
                };
                let clip = mask_data
                    .as_ref()
                    .map_or(255, |m| m.data()[py as usize * width + px as usize]);
                if clip == 0 {
                    continue;
                }
                let a = f32::from(clip) / 255.0;
                let idx = (py as usize * width + px as usize) * 4;
                if !comp.is_default() {
                    // `setalpha` / `setblendmode` (#766): composite in
                    // premultiplied space, with a real alpha channel.
                    blend_pixel(&mut data[idx..idx + 4], rgb, a * comp.alpha, comp.blend);
                    painted = true;
                    continue;
                }
                for (ch, v) in [rgb.0, rgb.1, rgb.2].into_iter().enumerate() {
                    let src = v * 255.0;
                    let dst = f32::from(data[idx + ch]);
                    data[idx + ch] = (src * a + dst * (1.0 - a)).round() as u8;
                }
                data[idx + 3] = 255;
                painted = true;
            }
        }
        if painted {
            gfx.dirty = true;
        }
        Ok(())
    }

    /// [`rasterize`](Self::rasterize) for an imagemask painted with a
    /// pattern (#1299): the stencil's device coverage, sampled exactly as
    /// the solid-colour loop samples it and with the clip folded in, goes
    /// to [`Gfx::fill_pattern_stencil`], which fills `rect` (device
    /// pixels, already cut to the page and the band) with the pattern
    /// through it, as a fill paints its coverage. Like the solid-colour
    /// loop it checks no limit: the SVG and PDF recorders have already
    /// taken the stencil, and stopping here would leave the PNG without it.
    fn rasterize_patterned(
        &self,
        gfx: &mut Gfx,
        inv: tiny_skia::Transform,
        unit: bool,
        rect: [u32; 4],
        src: Option<crate::gfx::PatternSource>,
    ) -> Result<(), PsError> {
        let paint_ones = self.mask.unwrap_or(true);
        let clip = gfx.clip_mask_data();
        let [px0, py0, px1, py1] = rect;
        let painted = gfx.fill_pattern_stencil(rect, src, |cov, width| {
            let mut marked = false;
            for py in py0..py1 {
                for px in px0..px1 {
                    let (cx, cy) = (px as f32 + 0.5, py as f32 + 0.5);
                    let ux = inv.sx * cx + inv.kx * cy + inv.tx;
                    let uy = inv.ky * cx + inv.sy * cy + inv.ty;
                    if unit && (!(0.0..1.0).contains(&ux) || !(0.0..1.0).contains(&uy)) {
                        continue;
                    }
                    let Some((ix, iy)) = self.cell_at(f64::from(ux), f64::from(uy)) else {
                        continue;
                    };
                    if (self.sample(ix, iy, 0) != 0) != paint_ones {
                        continue;
                    }
                    let at = py as usize * width + px as usize;
                    let c = clip.as_ref().map_or(255, |m| m.data()[at]);
                    if c != 0 {
                        cov[at] = c;
                        marked = true;
                    }
                }
            }
            Ok(marked)
        })?;
        if painted {
            gfx.dirty = true;
        }
        Ok(())
    }
}

/// Decoded CMYK components as RGB: each ink times the black, inverted.
fn cmyk_rgb(c: f32, m: f32, y: f32, k: f32) -> (f32, f32, f32) {
    (
        (1.0 - c) * (1.0 - k),
        (1.0 - m) * (1.0 - k),
        (1.0 - y) * (1.0 - k),
    )
}

/// Composite one source colour (straight RGB, 0..1) at coverage `sa` onto a
/// premultiplied RGBA8 pixel, with tiny-skia's formulas for the two blend
/// modes, so an image and a fill of the same colour agree (#766).
/// Normal: `out = s*sa + d*(1-sa)`. Multiply: `out = s*sa*(1-da) +
/// d*(1-sa) + s*sa*d`. Either way `out_a = sa + da*(1-sa)`.
fn blend_pixel(px: &mut [u8], rgb: (f32, f32, f32), sa: f32, blend: BlendMode) {
    let sa = sa.clamp(0.0, 1.0);
    let da = f32::from(px[3]) / 255.0;
    for (ch, v) in [rgb.0, rgb.1, rgb.2].into_iter().enumerate() {
        let s = v * sa; // premultiplied source, 0..1
        let d = f32::from(px[ch]) / 255.0;
        let out = match blend {
            BlendMode::Normal => s + d * (1.0 - sa),
            BlendMode::Multiply => s * (1.0 - da) + d * (1.0 - sa) + s * d,
        };
        px[ch] = (out.clamp(0.0, 1.0) * 255.0).round() as u8;
    }
    px[3] = ((sa + da * (1.0 - sa)).clamp(0.0, 1.0) * 255.0).round() as u8;
}

/// The inverse of a PostScript matrix `[a b c d tx ty]`, or None when
/// it is singular (determinant exactly zero, as gs tests it).
pub(crate) fn invert6(m: [f64; 6]) -> Option<[f64; 6]> {
    let det = m[0] * m[3] - m[1] * m[2];
    if det == 0.0 || !det.is_finite() {
        return None;
    }
    let (a, b, c, d) = (m[3] / det, -m[1] / det, -m[2] / det, m[0] / det);
    Some([a, b, c, d, -(m[4] * a + m[5] * c), -(m[4] * b + m[5] * d)])
}

#[cfg(test)]
mod tests {
    use super::{ImageColor, ImageCtx, ImageSource, blend_pixel, expansion};
    use crate::gfx::BlendMode;

    /// An image pixel must composite as a fill of the same colour does
    /// (#766): same ground, same alpha, same blend, within one level.
    #[test]
    fn blend_pixel_matches_a_tiny_skia_fill() {
        for blend in [BlendMode::Normal, BlendMode::Multiply] {
            for alpha in [0.25_f32, 0.5, 0.8] {
                for ground in [255_u8, 128] {
                    let mut pm = tiny_skia::Pixmap::new(1, 1).unwrap();
                    pm.fill(tiny_skia::Color::from_rgba8(30, 200, 90, ground));
                    let mut mine = [0u8; 4];
                    mine.copy_from_slice(pm.data());
                    let (r, g, b) = (0.9_f32, 0.3_f32, 0.6_f32);
                    let to_u8 = |v: f32| (v * 255.0).round() as u8;
                    let mut paint = tiny_skia::Paint::default();
                    paint.set_color_rgba8(to_u8(r), to_u8(g), to_u8(b), to_u8(alpha));
                    // As `Gfx::paint` builds it: the f32 pipeline (#731).
                    paint.force_hq_pipeline = true;
                    paint.blend_mode = match blend {
                        BlendMode::Normal => tiny_skia::BlendMode::SourceOver,
                        BlendMode::Multiply => tiny_skia::BlendMode::Multiply,
                    };
                    let rect = tiny_skia::Rect::from_xywh(0.0, 0.0, 1.0, 1.0).unwrap();
                    pm.fill_rect(rect, &paint, tiny_skia::Transform::identity(), None);
                    blend_pixel(&mut mine, (r, g, b), alpha, blend);
                    for (a, b) in mine.iter().zip(pm.data()) {
                        assert!(
                            a.abs_diff(*b) <= 1,
                            "{blend:?} alpha {alpha} ground {ground}: {mine:?} vs {:?}",
                            pm.data()
                        );
                    }
                }
            }
        }
    }

    /// The byte-aligned fast path in `sample()` (#793) must agree with the
    /// bit-by-bit definition at every sample, including past the end of a
    /// short buffer (missing bytes read as 0) and with odd row padding.
    #[test]
    fn sample_fast_path_matches_the_bitwise_read() {
        for bits in [1u32, 2, 4, 8, 12, 16] {
            for ncomp in [1u32, 3, 4] {
                let (w, h) = (5usize, 4usize);
                let mut img = ImageCtx::new(
                    w,
                    h,
                    bits,
                    ncomp,
                    vec![],
                    [1.0, 0.0, 0.0, 1.0, 0.0, 0.0],
                    None,
                    ImageColor::Direct,
                    ImageSource::Bytes(vec![]),
                );
                let full = img.row_bytes() * h;
                // Longer than needed, exact, and cut short mid-row.
                for len in [full + 3, full, full * 2 / 3, 1, 0] {
                    img.data = (0..len).map(|i| (i * 37 + 11) as u8).collect();
                    for iy in 0..h + 1 {
                        for ix in 0..w + 1 {
                            for comp in 0..ncomp as usize {
                                let bitpos = iy * img.row_bytes() * 8
                                    + (ix * ncomp as usize + comp) * bits as usize;
                                let mut want = 0u32;
                                for i in 0..bits as usize {
                                    let bit = bitpos + i;
                                    let byte = img.data.get(bit / 8).copied().unwrap_or(0);
                                    want = (want << 1) | u32::from((byte >> (7 - bit % 8)) & 1);
                                }
                                assert_eq!(
                                    img.sample(ix, iy, comp),
                                    want,
                                    "{bits} bits, {ncomp} comps, len {len}, ({ix},{iy}) c{comp}"
                                );
                            }
                        }
                    }
                }
            }
        }
    }

    /// The decode table and the 8-bit fast path in `rgb_at` (#835) must
    /// give bit-for-bit the colours of the direct computation: every
    /// depth up to 8, 1 to 4 components, odd Decode arrays (inverted,
    /// clamped, short), short data, separate planes, and Separation tints.
    #[test]
    fn decode_table_matches_the_direct_decode_bit_for_bit() {
        let decodes: [&[f32]; 5] = [
            &[],
            &[1.0, 0.0, 1.0, 0.0, 1.0, 0.0, 1.0, 0.0],
            &[-0.5, 2.0, 0.25, 0.75, 0.0, 3.0, 1.5, -1.0],
            &[0.3, 0.9],
            &[0.0, 1.0, 0.0, 1.0, 0.0, 1.0, 0.0, 1.0],
        ];
        for bits in [1u32, 2, 4, 8] {
            for ncomp in [1u32, 2, 3, 4] {
                for decode in decodes {
                    for planes in [false, true] {
                        for sep in [false, true] {
                            let (w, h) = (17usize, 16usize);
                            let mk = || {
                                let color = if sep {
                                    ImageColor::SeparationAll
                                } else {
                                    ImageColor::Direct
                                };
                                let mut img = ImageCtx::new(
                                    w,
                                    h,
                                    bits,
                                    ncomp,
                                    decode.to_vec(),
                                    [1.0, 0.0, 0.0, 1.0, 0.0, 0.0],
                                    None,
                                    color,
                                    ImageSource::Bytes(vec![]),
                                );
                                if planes {
                                    let srcs = (0..ncomp).map(|_| ImageSource::Bytes(vec![]));
                                    img = img.with_planes(srcs.collect());
                                }
                                img
                            };
                            let (mut direct, mut table) = (mk(), mk());
                            let full = direct.row_bytes() * h;
                            for len in [full, full * 2 / 3 + 1, 0] {
                                let bytes = |salt: usize| -> Vec<u8> {
                                    (0..len).map(|i| (i * 37 + 11 + salt * 5) as u8).collect()
                                };
                                for img in [&mut direct, &mut table] {
                                    img.data = bytes(0);
                                    for (c, p) in img.planes.iter_mut().enumerate() {
                                        p.data = bytes(c + 1);
                                    }
                                }
                                table.build_decode_lut();
                                assert!(table.lut.is_some(), "{bits} bits: table built");
                                let tag = format!(
                                    "{bits} bits, {ncomp} comps, decode {decode:?}, \
                                     planes {planes}, sep {sep}, len {len}"
                                );
                                for iy in 0..h {
                                    for ix in 0..w {
                                        let (a, b) = (direct.rgb_at(ix, iy), table.rgb_at(ix, iy));
                                        let bits_of = |c: (f32, f32, f32)| {
                                            [c.0.to_bits(), c.1.to_bits(), c.2.to_bits()]
                                        };
                                        assert_eq!(bits_of(a), bits_of(b), "{tag} ({ix},{iy})");
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn expansion_is_capped_but_never_below_one() {
        assert_eq!(expansion(2, 2, 8), 8);
        assert_eq!(expansion(2000, 2000, 64), 2, "16 Mpixel cap");
        assert_eq!(expansion(5000, 4000, 8), 1, "over the cap still emits");
        assert_eq!(expansion(usize::MAX, usize::MAX, 8), 1, "no overflow");
        assert_eq!(expansion(0, 0, 8), 8);
    }
}
