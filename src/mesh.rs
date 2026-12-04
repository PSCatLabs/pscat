//! Mesh shadings for `shfill` (#1325, PLRM 4.9.3): `ShadingType` 4
//! (free-form Gouraud triangles), 5 (lattice-form Gouraud triangles), 6
//! (Coons patches) and 7 (tensor-product patches).
//!
//! `parse` reads and checks the dictionary, and keeps the vertex data as
//! numbers (an array `/DataSource`) or bytes (a string, or a file read to
//! its end). `MeshShading::decode` turns that into triangles or patches when
//! the shading is painted, under the limits. `mesh_layer` paints them into
//! a layer the way `shfill`'s Type 1 path paints its function, so the same
//! paint path, SVG image and PDF hook serve both.
//!
//! **Painting.** Every shape becomes triangles: a patch is tessellated on
//! its surface S(u,v), finely enough for its device size, with its colour
//! bilinear in (u,v). A pixel takes the colour of the last triangle that
//! holds its centre (later data paints over earlier, and a folded patch's
//! larger v, then larger u, wins, as the PDF spec has it). The colour is
//! interpolated in the shading's own components, or as `t` through the
//! `/Function`, never in converted RGB, except under a transfer function
//! (#1649), where a Gray or RGB triangle, or a patch whose colour is a
//! plane, is mapped at its vertices and blended in RGB, as gs does. Coverage is a 4x4 grid of samples
//! per pixel, OR-ed over all triangles, so shared edges have no seams and
//! only the mesh's outer edge is anti-aliased.
//!
//! gs 10.07.1 is the reference for every rule below (png16m renders and
//! `stopped` probes on a real device; `nullpage` skips mesh decoding, so it
//! reports no data errors).

use std::rc::Rc;

use crate::error::PsError;
use crate::object::{Dict, Value};
use crate::shading::CsKind;

/// The most bytes a file `/DataSource` is read for (limitcheck past it).
const MAX_FILE_BYTES: usize = 1 << 28;

/// Coverage samples per pixel side: 4x4, one bit each in a `u16`.
const SUB: usize = 4;

/// The longest a patch's tessellation step may be, in device pixels.
const PATCH_STEP: f64 = 2.0;

/// The most steps a patch is cut into along u or v.
const MAX_PATCH_STEPS: usize = 256;

/// Work units (`shfill`'s, ~16 a plain painted pixel) a pixel inside a
/// triangle's box costs, and a triangle itself.
const PIXEL_WORK: u64 = 32;
const TRIANGLE_WORK: u64 = 64;

/// Work units decoding a vertex or patch costs, the bounds scan over it
/// included, and how many are decoded between looks at the limits.
const DECODE_WORK: u64 = 64;

/// Work units converting one number of an array `/DataSource` costs.
const ARRAY_NUMBER_WORK: u64 = 8;
const DECODE_POLL: u64 = 4096;

thread_local! {
    /// Mesh work done and not yet charged as steps: the DataSource copied,
    /// the data decoded, the layer painted, added as each is done. The
    /// interpreter takes it, a step a KiB, wherever it takes its decode
    /// filters' bytes (`Interp::sync_decode_budget`), so it is charged
    /// whether the operator that did it succeeds or fails (Codex re-check
    /// of round 2 on #1376: a caught error after a large copy was free).
    static PENDING: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

/// Count `n` units of mesh work just done.
fn spend(n: u64) {
    PENDING.with(|p| p.set(p.get().saturating_add(n)));
}

/// Count `n` units of other shading work into the same pool (#1273: a
/// sampled function's table copied, a work unit a byte), so it is charged
/// as mesh work is, whether the operator succeeds or fails.
pub(crate) fn spend_units(n: u64) {
    spend(n);
}

/// Count `n` whole steps of shading work (#1273: a calculator function's
/// operations, a step each, and its compiling).
pub(crate) fn spend_steps(n: u64) {
    spend(n.saturating_mul(1024));
}

/// The mesh work not yet charged.
fn pending() -> u64 {
    PENDING.with(std::cell::Cell::get)
}

/// The step limit against everything not yet charged, plus `more` units
/// the caller is about to do.
pub(crate) fn check(probe: &crate::limits::LimitProbe, more: u64) -> Result<(), PsError> {
    probe.check(pending().saturating_add(more) / 1024)
}

/// The whole KiB of pending mesh work, as steps, keeping the rest: for
/// the interpreter to charge.
pub(crate) fn take_pending_steps() -> u64 {
    PENDING.with(|p| {
        let v = p.get();
        p.set(v % 1024);
        v / 1024
    })
}

/// Forget the pending work: a new program.
pub(crate) fn reset_pending() {
    PENDING.with(|p| p.set(0));
}

/// Work units painted into a mesh layer between looks at the limits.
const LAYER_POLL: u64 = 1 << 20;

/// A vertex: its point in shading (user) space and its colour values,
/// `n` components or, with a `/Function`, one `t`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Vertex {
    pub(crate) x: f64,
    pub(crate) y: f64,
    pub(crate) c: [f32; 4],
}

/// A patch in tensor form (a Coons patch gets its four interior points
/// from the PDF spec's formula): `p[i][j]`, i along u and j along v, and
/// the corner colours `c00, c03, c33, c30`.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Patch {
    pub(crate) p: [[(f64, f64); 4]; 4],
    pub(crate) c: [[f32; 4]; 4],
}

impl Patch {
    /// The colour is affine in (u, v) across the patch: the corners' fourth
    /// is the sum of the other two minus the opposite one, in every
    /// component. A patch with no cross term in its colour is shaded as a
    /// plane, which gs maps at the corners (#1649).
    fn affine(&self) -> bool {
        let [c0, c1, c2, c3] = [self.c[0], self.c[1], self.c[2], self.c[3]];
        (0..4).all(|k| (c0[k] + c2[k] - c1[k] - c3[k]).abs() <= AFFINE_TOLERANCE)
    }
}

/// How far a patch's corner colours may stray from a plane and still count
/// as one (`Patch::affine`), in `c0 + c2 - c1 - c3`: half an 8-bit level.
/// gs cuts a patch finer where its colour leaves a plane by more than a
/// tolerance of its own, between a corner sum of 0.001 off (gray `0 0 1
/// 0.999` is still shaded as a plane) and 0.005 off (cut in places, which
/// is neither); this is between the two. A patch that gs cuts only in
/// places is not modelled.
const AFFINE_TOLERANCE: f32 = 0.002;

/// A decoded mesh.
pub(crate) enum Mesh {
    /// Type 4: triangles, in data order.
    Triangles(Vec<[Vertex; 3]>),
    /// Type 5: rows of `per_row` vertices.
    Lattice { verts: Vec<Vertex>, per_row: usize },
    /// Types 6 and 7.
    Patches(Vec<Patch>),
}

/// Packed vertex data (a string or file `/DataSource`).
#[derive(Clone)]
struct Packed {
    data: Rc<[u8]>,
    flag_bits: u32,
    coord_bits: u32,
    comp_bits: u32,
    /// `[x y v1 v2 ...]` ranges; `None` when the dictionary has no
    /// `/Decode`, which gs accepts and paints nothing for.
    decode: Option<Vec<(f64, f64)>>,
}

#[derive(Clone)]
enum Source {
    Numbers(Vec<f64>),
    Packed(Packed),
}

/// A parsed mesh shading, its data not yet decoded.
#[derive(Clone)]
pub(crate) struct MeshShading {
    /// 4 to 7.
    pub(crate) ty: u8,
    cs: CsKind,
    /// With a `/Function`: its colour ramp as RGB stops over its Domain
    /// (`build_stops`, as an axial shading's), and that Domain.
    pub(crate) ramp: Option<Ramp>,
    /// An Indexed space's table (#1273): a vertex carries one index, looked
    /// up as it is read, and `cs` is the base the mesh blends in.
    index: Option<Rc<crate::shading::Indexed>>,
    per_row: usize,
    source: Source,
    pub(crate) bbox: Option<(f64, f64, f64, f64)>,
}

/// A mesh's `/Function` as RGB stops over `domain`, positions 0 to 1.
#[derive(Clone)]
pub(crate) struct Ramp {
    pub(crate) stops: Vec<(f32, f32, f32, f32)>,
    pub(crate) domain: (f64, f64),
}

impl MeshShading {
    /// Colour values a vertex carries: one `t` with a Function, else the
    /// colour space's components.
    fn nvals(&self) -> usize {
        if self.ramp.is_some() || self.index.is_some() {
            1
        } else {
            self.cs.ncomp()
        }
    }

    /// The RGB colour of a vertex's values.
    pub(crate) fn rgb(&self, c: &[f32; 4]) -> (f32, f32, f32) {
        match &self.ramp {
            Some(r) => r.at(c[0]),
            None => {
                let mut v = [0.0f64; 4];
                for (o, &x) in v.iter_mut().zip(c) {
                    *o = f64::from(x);
                }
                let (r, g, b) = self.cs.to_rgb(&v[..self.cs.ncomp()]);
                (r as f32, g as f32, b as f32)
            }
        }
    }
}

impl Ramp {
    /// The ramp's position for `t`, 0 to 1 over the Domain.
    /// `t`'s position over the Domain, not clamped: what the PDF stream
    /// carries, so a reader interpolates before its function clips, as the
    /// raster does (Codex round 1 on #1376).
    pub(crate) fn unclamped(&self, t: f32) -> f64 {
        let (d0, d1) = self.domain;
        if d1 > d0 {
            (f64::from(t) - d0) / (d1 - d0)
        } else {
            0.0
        }
    }

    pub(crate) fn pos(&self, t: f32) -> f32 {
        let (d0, d1) = self.domain;
        if d1 > d0 {
            ((f64::from(t) - d0) / (d1 - d0)).clamp(0.0, 1.0) as f32
        } else {
            0.0
        }
    }

    fn at(&self, t: f32) -> (f32, f32, f32) {
        let pos = self.pos(t);
        let s = &self.stops;
        // The first stop past `pos`; a run of stops at one position (a
        // hard edge) reads as its last, as tiny-skia reads a ramp.
        let i = s.partition_point(|st| st.0 <= pos);
        match (i.checked_sub(1).map(|k| s[k]), s.get(i)) {
            (Some(a), Some(&b)) if b.0 > a.0 => {
                let f = (pos - a.0) / (b.0 - a.0);
                let mix = |x: f32, y: f32| x + (y - x) * f;
                (mix(a.1, b.1), mix(a.2, b.2), mix(a.3, b.3))
            }
            (Some(a), _) => (a.1, a.2, a.3),
            (None, Some(b)) => (b.1, b.2, b.3),
            (None, None) => (0.0, 0.0, 0.0),
        }
    }
}

/// An integral number of bits from `key`, one of `allowed` (rangecheck
/// otherwise; gs takes `8.0`). Missing is `undefined`, as in gs.
fn bits_key(d: &Dict, key: &str, allowed: &[u32]) -> Result<u32, PsError> {
    let v = match d.get(key).map(|o| o.value) {
        None => return Err(PsError::Undefined(key.to_string())),
        Some(Value::Integer(n)) => n as f64,
        Some(Value::Real(r)) => r,
        Some(_) => return Err(PsError::Typecheck),
    };
    if v.fract() == 0.0 && allowed.iter().any(|&a| f64::from(a) == v) {
        Ok(v as u32)
    } else {
        Err(PsError::Rangecheck)
    }
}

/// Bytes read from a file `/DataSource` per poll of the limits.
const READ_CHUNK: usize = 1 << 16;

/// A file's bytes to its end (EOF, or a filter's EOD), at most
/// `MAX_FILE_BYTES`, and the bytes read from it (the data, and any left in
/// a filter chain), which `shfill` charges as steps, one a KiB, as a
/// filter charges what it decodes. A filter chain is then drained layer by
/// layer to each one's own EOD, as an image's is (`image.rs`), so the
/// program resumes right after the encoded data (an ASCII85 layer's `~>` is
/// not left unread under a Flate one).
///
/// Under the limits (Codex round 1 on #1376) each chunk's growth of the
/// buffer is held against the memory limit before it is read, and each
/// chunk read is counted (`spend`) and the limits looked at.
fn read_file(
    f: &crate::file::FileHandle,
    probe: &crate::limits::LimitProbe,
) -> Result<Vec<u8>, PsError> {
    // A procedure source cannot be served half way through: `ioerror`.
    read_file_whole(f, probe).map_err(PsError::without_feed)
}

fn read_file_whole(
    f: &crate::file::FileHandle,
    probe: &crate::limits::LimitProbe,
) -> Result<Vec<u8>, PsError> {
    let mut out = Vec::new();
    {
        let mut top = f.borrow_mut();
        if !top.is_open() {
            return Ok(out);
        }
        loop {
            // Room for the next chunk, grown geometrically but each real
            // growth (the old buffer is live while it is copied) held
            // against the memory limit first (Codex round 2 on #1376).
            if out.capacity() - out.len() < READ_CHUNK {
                let want = (out.capacity() * 2).max(out.len() + READ_CHUNK);
                probe.check_alloc(want)?;
                out.try_reserve_exact(want - out.len())
                    .map_err(|_| PsError::Limitcheck)?;
            }
            let got = top.read_into(&mut out, READ_CHUNK)?;
            spend(got as u64);
            check(probe, 0)?;
            if got < READ_CHUNK {
                break;
            }
            if out.len() > MAX_FILE_BYTES {
                return Err(PsError::Limitcheck);
            }
        }
    }
    let mut layer = f.clone();
    while layer.borrow().is_filter() {
        let mut drained = 0u64;
        while layer.borrow_mut().read_byte()?.is_some() {
            drained += 1;
            if drained.is_multiple_of(READ_CHUNK as u64) {
                spend(READ_CHUNK as u64);
                check(probe, 0)?;
            }
        }
        spend(drained % READ_CHUNK as u64);
        // A `SubFileDecode` ends the chain: under it is the program (often
        // a filter being executed), which a drain must not read on to its
        // end. An image knows the files being executed and stops exactly
        // there; a shading has no access to them yet (#1603).
        if layer.borrow().is_subfile() {
            break;
        }
        let Some(next) = layer.borrow().filter_source() else {
            break;
        };
        layer = next;
    }
    Ok(out)
}

/// `ShadingType` 4 to 7 (#1325), as gs 10.07.1 checks them:
/// - `/DataSource` is required (rangecheck), an array of numbers, a string
///   or a file; another type is a typecheck, a non-number in the array too.
/// - A string or file needs `/BitsPerCoordinate` (1, 2, 4, 8, 12, 16, 24 or
///   32), `/BitsPerComponent` (1, 2, 4, 8, 12 or 16) and, but for Type 5,
///   `/BitsPerFlag` (2, 4 or 8): missing is `undefined`, another value
///   rangecheck. `/Decode` must have `4 + 2n` numbers (n values a vertex:
///   one with a `/Function`), rangecheck otherwise; without it gs paints
///   nothing. An array's numbers are used as they are.
/// - Type 5 needs `/VerticesPerRow` (`undefined`), an integer of at least 2
///   (rangecheck; `2.0` is taken).
/// - `/Function` is optional, takes one input and gives the colour space's
///   components (rangecheck otherwise).
///
/// The data is copied (an array's numbers, a string's or a file's bytes)
/// under the memory limit, checked before each copy is taken.
pub(crate) fn parse(
    d: &Dict,
    ty: u8,
    cs: CsKind,
    probe: &crate::limits::LimitProbe,
) -> Result<MeshShading, PsError> {
    // An Indexed space (#1273): the mesh blends the entries' base-space
    // components, as gs does.
    let (cs, index) = match cs {
        CsKind::Indexed(ix) => (ix.base.clone(), Some(ix)),
        cs => (cs, None),
    };
    let ramp = match d.get("Function") {
        None => None,
        Some(func_obj) => {
            let function = crate::shading::parse_shading_function(&func_obj, &cs, 1, probe)?;
            let range = crate::shading::parse_function_range(&func_obj, function.ncomp())?;
            let domain = function.domain1();
            let stops =
                crate::shading::build_stops(&cs, &function, range.as_deref(), domain, probe)?;
            Some(Ramp { stops, domain })
        }
    };
    let per_row = if ty == 5 {
        let v = match d.get("VerticesPerRow").map(|o| o.value) {
            None => return Err(PsError::Undefined("VerticesPerRow".into())),
            Some(Value::Integer(n)) => n as f64,
            Some(Value::Real(r)) => r,
            Some(_) => return Err(PsError::Typecheck),
        };
        if v.fract() != 0.0 || !(2.0..=f64::from(u32::MAX)).contains(&v) {
            return Err(PsError::Rangecheck);
        }
        v as usize
    } else {
        0
    };
    let nvals = if ramp.is_some() || index.is_some() {
        1
    } else {
        cs.ncomp()
    };
    let src = d.get("DataSource").ok_or(PsError::Rangecheck)?;
    let bytes = match &src.value {
        Value::Array(a) => {
            // The conversion is charged up front and its vector allocated
            // once, at its size, after the memory check.
            spend((a.len() as u64).saturating_mul(ARRAY_NUMBER_WORK));
            check(probe, 0)?;
            probe.check_alloc(a.len().saturating_mul(std::mem::size_of::<f64>()))?;
            let mut nums = Vec::new();
            nums.try_reserve_exact(a.len())
                .map_err(|_| PsError::Limitcheck)?;
            for i in 0..a.len() {
                nums.push(match a.get(i).map(|o| o.value) {
                    Some(Value::Integer(n)) => n as f64,
                    Some(Value::Real(r)) if r.is_finite() => r,
                    Some(Value::Real(_)) => return Err(PsError::Rangecheck),
                    _ => return Err(PsError::Typecheck),
                });
            }
            return Ok(MeshShading {
                ty,
                cs,
                ramp,
                index,
                per_row,
                source: Source::Numbers(nums),
                bbox: crate::shading::parse_bbox(d)?,
            });
        }
        Value::String(s) => {
            let b = s.borrow_bytes();
            spend(b.len() as u64);
            check(probe, 0)?;
            probe.check_alloc(b.len())?;
            Rc::from(&*b)
        }
        Value::File(f) => {
            let v = read_file(f, probe)?;
            // `Rc::from` copies the buffer.
            spend(v.len() as u64);
            check(probe, 0)?;
            probe.check_alloc(v.len())?;
            Rc::from(v)
        }
        _ => return Err(PsError::Typecheck),
    };
    let flag_bits = if ty == 5 {
        0
    } else {
        bits_key(d, "BitsPerFlag", &[2, 4, 8])?
    };
    let coord_bits = bits_key(d, "BitsPerCoordinate", &[1, 2, 4, 8, 12, 16, 24, 32])?;
    let comp_bits = bits_key(d, "BitsPerComponent", &[1, 2, 4, 8, 12, 16])?;
    let decode = match d.get("Decode") {
        None => None,
        Some(_) => {
            let flat = crate::shading::get_farray(d, "Decode")?;
            if flat.len() != 4 + 2 * nvals {
                return Err(PsError::Rangecheck);
            }
            Some(flat.chunks(2).map(|c| (c[0], c[1])).collect())
        }
    };
    Ok(MeshShading {
        ty,
        cs,
        ramp,
        index,
        per_row,
        source: Source::Packed(Packed {
            data: bytes,
            flag_bits,
            coord_bits,
            comp_bits,
            decode,
        }),
        bbox: crate::shading::parse_bbox(d)?,
    })
}

/// Reads vertex data in order. Running out inside a vertex or patch is a
/// rangecheck, as in gs.
struct Reader<'a> {
    src: &'a Source,
    /// The next number, or the next bit.
    pos: usize,
    nvals: usize,
    /// An Indexed space's table: the one value read is an index.
    index: Option<&'a crate::shading::Indexed>,
}

impl Reader<'_> {
    fn at_end(&self) -> bool {
        match self.src {
            Source::Numbers(n) => self.pos >= n.len(),
            Source::Packed(p) => self.pos >= p.data.len() * 8,
        }
    }

    fn bits(&mut self, p: &Packed, n: u32) -> Result<u64, PsError> {
        let end = self.pos + n as usize;
        if end > p.data.len() * 8 {
            return Err(PsError::Rangecheck);
        }
        let mut v = 0u64;
        for k in self.pos..end {
            v = v << 1 | u64::from(p.data[k / 8] >> (7 - k % 8) & 1);
        }
        self.pos = end;
        Ok(v)
    }

    fn number(&mut self, n: &[f64]) -> Result<f64, PsError> {
        let v = n.get(self.pos).copied().ok_or(PsError::Rangecheck)?;
        self.pos += 1;
        Ok(v)
    }

    /// A flag: in an array, a non-negative integer (gs: 0.5 is a
    /// rangecheck).
    fn flag(&mut self) -> Result<u64, PsError> {
        match self.src {
            Source::Numbers(n) => {
                let v = self.number(n)?;
                if v.fract() != 0.0 || v < 0.0 {
                    return Err(PsError::Rangecheck);
                }
                Ok(v as u64)
            }
            Source::Packed(p) => self.bits(p, p.flag_bits),
        }
    }

    /// The value at Decode pair `k` (0 x, 1 y, then the colour values).
    fn decoded(&mut self, k: usize, coord: bool) -> Result<f64, PsError> {
        match self.src {
            Source::Numbers(n) => self.number(n),
            Source::Packed(p) => {
                let bits = if coord { p.coord_bits } else { p.comp_bits };
                let raw = self.bits(p, bits)? as f64;
                let (lo, hi) = p.decode.as_ref().map_or((0.0, 1.0), |d| d[k]);
                Ok(lo + raw * (hi - lo) / ((1u64 << bits) - 1) as f64)
            }
        }
    }

    fn point(&mut self) -> Result<(f64, f64), PsError> {
        Ok((self.decoded(0, true)?, self.decoded(1, true)?))
    }

    fn colour(&mut self) -> Result<[f32; 4], PsError> {
        if let Some(ix) = self.index {
            let v = self.decoded(2, false)?;
            return ix.entry(v);
        }
        let mut c = [0.0f32; 4];
        for (k, v) in c.iter_mut().enumerate().take(self.nvals) {
            *v = self.decoded(2 + k, false)? as f32;
        }
        Ok(c)
    }

    fn vertex(&mut self) -> Result<Vertex, PsError> {
        let (x, y) = self.point()?;
        let c = self.colour()?;
        Ok(Vertex { x, y, c })
    }

    /// Packed vertices and patches each start on a byte.
    fn align(&mut self) {
        if matches!(self.src, Source::Packed(_)) {
            self.pos = self.pos.div_ceil(8) * 8;
        }
    }
}

/// A patch's 12 boundary points in data order, then a tensor patch's four
/// interior ones.
pub(crate) const BOUNDARY: [(usize, usize); 12] = [
    (0, 0),
    (0, 1),
    (0, 2),
    (0, 3),
    (1, 3),
    (2, 3),
    (3, 3),
    (3, 2),
    (3, 1),
    (3, 0),
    (2, 0),
    (1, 0),
];
pub(crate) const INTERIOR: [(usize, usize); 4] = [(1, 1), (1, 2), (2, 2), (2, 1)];

impl MeshShading {
    /// The data's triangles or patches. A data error is a rangecheck: a
    /// vertex, triangle, row or patch cut short; a Type 4 flag over 2 or a
    /// patch flag over 3; a patch flagged to continue with no patch before
    /// it; a Type 5 lattice with no vertices. Memory is held against the
    /// limit before it is taken.
    ///
    /// The decoding is counted as it goes (`spend`), so it is charged on
    /// every path, painting or not, an error included (Codex rounds 1 and 2
    /// on #1376: an off-page mesh cost nothing). The count covers the later
    /// bounds scan, which is as long as the decoding, and the limits are
    /// looked at every `DECODE_POLL` vertices or patches.
    pub(crate) fn decode(&self, probe: &crate::limits::LimitProbe) -> Result<Mesh, PsError> {
        let units = std::cell::Cell::new(0u64);
        let tick = || {
            let n = units.get() + 1;
            units.set(n);
            spend(DECODE_WORK);
            if n.is_multiple_of(DECODE_POLL) {
                check(probe, 0)
            } else {
                Ok(())
            }
        };
        let nvals = self.nvals();
        let mut r = Reader {
            src: &self.source,
            pos: 0,
            nvals,
            index: self.index.as_deref(),
        };
        // The most units (vertices, or patches) the data can hold, from the
        // smallest one: a continued patch gives 8 or 12 points and two colours.
        let points = match self.ty {
            4 | 5 => 1,
            6 => 8,
            _ => 12,
        };
        let colours = if self.ty >= 6 { 2 } else { 1 };
        let flags = usize::from(self.ty != 5);
        let most = match &self.source {
            Source::Numbers(n) => n.len() / (flags + 2 * points + colours * nvals),
            Source::Packed(p) if p.decode.is_none() => return Ok(Mesh::Triangles(Vec::new())),
            Source::Packed(p) => {
                let bits = p.flag_bits as usize
                    + 2 * points * p.coord_bits as usize
                    + colours * nvals * p.comp_bits as usize;
                p.data.len() / bits.div_ceil(8)
            }
        };
        match self.ty {
            4 => {
                let mut tris: Vec<[Vertex; 3]> = reserved(most, probe)?;
                while !r.at_end() {
                    tick()?;
                    let flag = r.flag()?;
                    let v = r.vertex()?;
                    r.align();
                    if flag > 2 {
                        return Err(PsError::Rangecheck);
                    }
                    let tri = match (flag, tris.last()) {
                        (1, Some(&[_, b, c])) => [b, c, v],
                        (2, Some(&[a, _, c])) => [a, c, v],
                        // A new triangle; gs starts one on a first vertex
                        // flagged 1 or 2 too. The next two flags are not
                        // used, but must be 0 to 2.
                        _ => {
                            let mut more = [v; 2];
                            for m in &mut more {
                                if r.flag()? > 2 {
                                    return Err(PsError::Rangecheck);
                                }
                                *m = r.vertex()?;
                                r.align();
                            }
                            [v, more[0], more[1]]
                        }
                    };
                    tris.push(tri);
                }
                Ok(Mesh::Triangles(tris))
            }
            5 => {
                let mut verts: Vec<Vertex> = reserved(most, probe)?;
                while !r.at_end() {
                    tick()?;
                    verts.push(r.vertex()?);
                    r.align();
                }
                if verts.is_empty() || !verts.len().is_multiple_of(self.per_row) {
                    return Err(PsError::Rangecheck);
                }
                Ok(Mesh::Lattice {
                    verts,
                    per_row: self.per_row,
                })
            }
            _ => {
                let mut patches: Vec<Patch> = reserved(most, probe)?;
                while !r.at_end() {
                    tick()?;
                    let flag = r.flag()? as usize;
                    let prev = patches.last();
                    if flag > 3 || (flag != 0 && prev.is_none()) {
                        return Err(PsError::Rangecheck);
                    }
                    let mut p = [[(0.0, 0.0); 4]; 4];
                    let mut c = [[0.0f32; 4]; 4];
                    // Points and colours given here; with a flag, the
                    // first edge and two colours are the previous patch's
                    // edge `flag` (its boundary points 3 flag to 3 flag + 3).
                    let (first_point, first_colour) = match prev {
                        Some(q) if flag != 0 => {
                            for (k, &(i, j)) in BOUNDARY[..4].iter().enumerate() {
                                let (a, b) = BOUNDARY[(3 * flag + k) % 12];
                                p[i][j] = q.p[a][b];
                            }
                            c[0] = q.c[flag];
                            c[1] = q.c[(flag + 1) % 4];
                            (4, 2)
                        }
                        _ => (0, 0),
                    };
                    for &(i, j) in &BOUNDARY[first_point..] {
                        p[i][j] = r.point()?;
                    }
                    if self.ty == 7 {
                        for &(i, j) in &INTERIOR {
                            p[i][j] = r.point()?;
                        }
                    } else {
                        coons_interior(&mut p);
                    }
                    for col in &mut c[first_colour..] {
                        *col = r.colour()?;
                    }
                    r.align();
                    patches.push(Patch { p, c });
                }
                Ok(Mesh::Patches(patches))
            }
        }
    }
}

/// An empty vector with room for exactly `most` elements, the most the data
/// can hold, taken once after the memory check: pushing no more than that
/// never grows it, so no doubling can pass the allowance unchecked (Codex
/// round 2 on #1376).
fn reserved<T>(most: usize, probe: &crate::limits::LimitProbe) -> Result<Vec<T>, PsError> {
    probe.check_alloc(most.saturating_mul(std::mem::size_of::<T>()))?;
    let mut v = Vec::new();
    v.try_reserve_exact(most).map_err(|_| PsError::Limitcheck)?;
    Ok(v)
}

/// A Coons patch's interior control points, which make it the tensor
/// patch it is (PDF 1.7, 8.7.4.5.7).
fn coons_interior(p: &mut [[(f64, f64); 4]; 4]) {
    let f = |a: [(usize, usize); 8], p: &[[(f64, f64); 4]; 4]| {
        let g = |k: usize| p[a[k].0][a[k].1];
        let w = [-4.0, 6.0, 6.0, -2.0, -2.0, 3.0, 3.0, -1.0];
        let mut s = (0.0, 0.0);
        for (k, &wk) in w.iter().enumerate() {
            s.0 += wk * g(k).0;
            s.1 += wk * g(k).1;
        }
        (s.0 / 9.0, s.1 / 9.0)
    };
    // p11 = (-4 p00 + 6 (p01 + p10) - 2 (p03 + p30) + 3 (p31 + p13) - p33) / 9,
    // and its three mirror images.
    p[1][1] = f(
        [
            (0, 0),
            (0, 1),
            (1, 0),
            (0, 3),
            (3, 0),
            (3, 1),
            (1, 3),
            (3, 3),
        ],
        p,
    );
    p[1][2] = f(
        [
            (0, 3),
            (0, 2),
            (1, 3),
            (0, 0),
            (3, 3),
            (3, 2),
            (1, 0),
            (3, 0),
        ],
        p,
    );
    p[2][1] = f(
        [
            (3, 0),
            (3, 1),
            (2, 0),
            (3, 3),
            (0, 0),
            (0, 1),
            (2, 3),
            (0, 3),
        ],
        p,
    );
    p[2][2] = f(
        [
            (3, 3),
            (3, 2),
            (2, 3),
            (3, 0),
            (0, 3),
            (0, 2),
            (2, 0),
            (0, 0),
        ],
        p,
    );
}

/// The cubic Bernstein weights at `t`.
fn bernstein(t: f64) -> [f64; 4] {
    let s = 1.0 - t;
    [s * s * s, 3.0 * t * s * s, 3.0 * t * t * s, t * t * t]
}

/// `[a b c d tx ty]` applied to a point.
fn apply(t: &[f64; 6], (x, y): (f64, f64)) -> (f64, f64) {
    (t[0] * x + t[2] * y + t[4], t[1] * x + t[3] * y + t[5])
}

/// A patch in device space, cut into a grid of `nu` x `nv` steps: its
/// control points under `t` and how finely to tessellate it.
struct DevicePatch {
    p: [[(f64, f64); 4]; 4],
    nu: usize,
    nv: usize,
}

fn device_patch(patch: &Patch, t: &[f64; 6]) -> DevicePatch {
    let mut p = patch.p;
    for row in &mut p {
        for pt in row.iter_mut() {
            *pt = apply(t, *pt);
        }
    }
    let len = |a: (f64, f64), b: (f64, f64)| crate::fmath::hypot(b.0 - a.0, b.1 - a.1);
    // The longest control polygon along each parameter bounds its curves.
    let (mut lu, mut lv) = (0.0f64, 0.0f64);
    for (k, row) in p.iter().enumerate() {
        lu = lu.max((0..3).map(|i| len(p[i][k], p[i + 1][k])).sum());
        lv = lv.max(row.windows(2).map(|w| len(w[0], w[1])).sum());
    }
    let steps = |l: f64| {
        if l.is_finite() {
            ((l / PATCH_STEP).ceil() as usize).clamp(1, MAX_PATCH_STEPS)
        } else {
            1
        }
    };
    DevicePatch {
        p,
        nu: steps(lu),
        nv: steps(lv),
    }
}

/// The patch surface at `(u, v)`, and its colour there: bilinear in the
/// four corners, or, with `planar`, over the two triangles gs fills a patch
/// whose corner colours were mapped at the corners with (#1649): `c0 c1 c3`
/// where `u + v <= 1` and `c1 c2 c3` past it. The two agree when the
/// corners are a plane, which mapped corners are not under a curved table.
fn surface(
    p: &[[(f64, f64); 4]; 4],
    c: &[[f32; 4]; 4],
    planar: bool,
    u: f64,
    v: f64,
) -> ((f64, f64), [f32; 4]) {
    let (bu, bv) = (bernstein(u), bernstein(v));
    let mut s = (0.0, 0.0);
    for i in 0..4 {
        for j in 0..4 {
            let w = bu[i] * bv[j];
            s.0 += w * p[i][j].0;
            s.1 += w * p[i][j].1;
        }
    }
    let (u, v) = (u as f32, v as f32);
    let w = if !planar {
        [(1.0 - u) * (1.0 - v), (1.0 - u) * v, u * v, u * (1.0 - v)]
    } else if u + v <= 1.0 {
        [1.0 - u - v, v, 0.0, u]
    } else {
        [0.0, 1.0 - u, u + v - 1.0, 1.0 - v]
    };
    let mut col = [0.0f32; 4];
    for (k, o) in col.iter_mut().enumerate() {
        *o = (0..4).map(|q| w[q] * c[q][k]).sum();
    }
    (s, col)
}

impl Mesh {
    /// Every triangle of the mesh in device space (`t`), in paint order,
    /// to `f`; patches are tessellated (`device_patch`) on the way. Stops
    /// at `f`'s first error.
    ///
    /// `vertex` (#1649) maps a vertex's colour values to device RGB (in
    /// its first three components), for the pieces a transfer function is
    /// applied to at their vertices: a triangle's, and a patch's corners
    /// when its colour is a plane (`Patch::affine`), so that the colour
    /// is blended between the mapped corners and not mapped where the
    /// patch is cut. `f` is told whether the colours it gets are such
    /// device colours; otherwise they are colour values.
    fn for_each_triangle(
        &self,
        t: &[f64; 6],
        vertex: Option<VertexMap>,
        mut f: impl FnMut([(f64, f64); 3], [[f32; 4]; 3], bool) -> Result<(), PsError>,
    ) -> Result<(), PsError> {
        let device = vertex.is_some();
        let dev = |v: &Vertex| {
            let c = vertex.map_or(v.c, |m| m(&v.c));
            (apply(t, (v.x, v.y)), c)
        };
        match self {
            Mesh::Triangles(tris) => {
                for tri in tris {
                    let [a, b, c] = tri.each_ref().map(dev);
                    f([a.0, b.0, c.0], [a.1, b.1, c.1], device)?;
                }
            }
            Mesh::Lattice { verts, per_row } => {
                let rows = verts.len() / per_row;
                for row in 1..rows {
                    for i in 1..*per_row {
                        let at = |r: usize, k: usize| dev(&verts[r * per_row + k]);
                        let (a, b) = (at(row - 1, i - 1), at(row - 1, i));
                        let (c, d) = (at(row, i - 1), at(row, i));
                        f([a.0, b.0, c.0], [a.1, b.1, c.1], device)?;
                        f([b.0, c.0, d.0], [b.1, c.1, d.1], device)?;
                    }
                }
            }
            Mesh::Patches(patches) => {
                for patch in patches {
                    let dp = device_patch(patch, t);
                    // A plane of colour is mapped at the corners and the
                    // mapped colours are blended; any other is cut finely
                    // and mapped where it is read.
                    let (corners, device) = match vertex {
                        Some(m) if patch.affine() => (patch.c.map(|c| m(&c)), true),
                        _ => (patch.c, false),
                    };
                    let at = |i: usize, j: usize| {
                        surface(
                            &dp.p,
                            &corners,
                            device,
                            i as f64 / dp.nu as f64,
                            j as f64 / dp.nv as f64,
                        )
                    };
                    // Larger v paints over smaller, then larger u.
                    let mut below: Vec<_> = (0..=dp.nu).map(|i| at(i, 0)).collect();
                    for j in 1..=dp.nv {
                        let above: Vec<_> = (0..=dp.nu).map(|i| at(i, j)).collect();
                        for i in 1..=dp.nu {
                            let (a, b) = (below[i - 1], below[i]);
                            let (c, d) = (above[i - 1], above[i]);
                            f([a.0, b.0, c.0], [a.1, b.1, c.1], device)?;
                            f([b.0, d.0, c.0], [b.1, d.1, c.1], device)?;
                        }
                        below = above;
                    }
                }
            }
        }
        Ok(())
    }

    /// Every colour value the mesh carries, its vertices' (or corners').
    pub(crate) fn colours(&self) -> Box<dyn Iterator<Item = &[f32; 4]> + '_> {
        match self {
            Mesh::Triangles(tris) => Box::new(tris.iter().flatten().map(|v| &v.c)),
            Mesh::Lattice { verts, .. } => Box::new(verts.iter().map(|v| &v.c)),
            Mesh::Patches(p) => Box::new(p.iter().flat_map(|q| q.c.iter())),
        }
    }

    /// Every point that bounds the mesh, in shading space: vertices and
    /// patch control points (a patch lies inside their hull).
    fn points(&self) -> Box<dyn Iterator<Item = (f64, f64)> + '_> {
        match self {
            Mesh::Triangles(tris) => Box::new(tris.iter().flatten().map(|v| (v.x, v.y))),
            Mesh::Lattice { verts, .. } => Box::new(verts.iter().map(|v| (v.x, v.y))),
            Mesh::Patches(p) => Box::new(p.iter().flat_map(|q| q.p.iter().flatten().copied())),
        }
    }

    /// The device-space box of the mesh under `t`, `[x0 y0 x1 y1]`, from its
    /// finite points; `None` when there are none.
    pub(crate) fn device_box(&self, t: &[f64; 6]) -> Option<[f64; 4]> {
        let mut b: Option<[f64; 4]> = None;
        for pt in self.points() {
            let (x, y) = apply(t, pt);
            if !(x.is_finite() && y.is_finite()) {
                continue;
            }
            b = Some(match b {
                None => [x, y, x, y],
                Some(b) => [b[0].min(x), b[1].min(y), b[2].max(x), b[3].max(y)],
            });
        }
        b
    }
}

/// A triangle's pixel box, clipped to the layer.
struct TriBox {
    x0: usize,
    y0: usize,
    x1: usize,
    y1: usize,
}

impl TriBox {
    fn of(p: &[(f64, f64); 3], w: usize, h: usize) -> Option<TriBox> {
        Self::of_points(p, w, h)
    }

    fn of_points(p: &[(f64, f64)], w: usize, h: usize) -> Option<TriBox> {
        let lo = |k: fn(&(f64, f64)) -> f64| p.iter().map(k).fold(f64::INFINITY, f64::min);
        let hi = |k: fn(&(f64, f64)) -> f64| p.iter().map(k).fold(f64::NEG_INFINITY, f64::max);
        let (x0, x1) = (lo(|q| q.0), hi(|q| q.0));
        let (y0, y1) = (lo(|q| q.1), hi(|q| q.1));
        if !(x0.is_finite() && x1.is_finite() && y0.is_finite() && y1.is_finite()) {
            return None;
        }
        let clampw = |v: f64| v.clamp(0.0, w as f64) as usize;
        let clamph = |v: f64| v.clamp(0.0, h as f64) as usize;
        let b = TriBox {
            x0: clampw(x0.floor()),
            y0: clamph(y0.floor()),
            x1: clampw(x1.ceil()),
            y1: clamph(y1.ceil()),
        };
        (b.x1 > b.x0 && b.y1 > b.y0).then_some(b)
    }

    fn area(&self) -> u64 {
        ((self.x1 - self.x0) as u64).saturating_mul((self.y1 - self.y0) as u64)
    }
}

/// A mesh painted into a `w` x `h` layer whose top-left is device pixel
/// `(x0, y0)`, `t` mapping shading space to the device (#1325).
/// Premultiplied; transparent outside the mesh and outside `bbox` (the
/// `/BBox` in the layer's own pixels), which is anti-aliased as a fill.
///
/// The painting is counted (`spend`) as it is done: each triangle, and
/// each pixel of its box inside the layer, before it is painted. It is
/// held against the step limit with the rest not yet charged and `before`
/// (work the caller is about to do) every `LAYER_POLL` units, so a hostile mesh (a patch whose tessellation's
/// boxes overlap many times over, Codex round 2 on #1376/#1377) stops at
/// the limit, before the page is touched, not after.
///
/// `transfer` is the transfer function the colours go through (#1267),
/// where gs applies it (#1649), once each: a `/Function`'s ramp is mapped at
/// its stops and read straight between them (`Colouring::ramp`); a
/// triangle of a Gray or RGB mesh, or a patch whose colour is a plane, has
/// its three vertices mapped and the colour blended linearly between them
/// (`Colouring::vertex_colours`); anything else, a patch with a cross term
/// in its colour or a CMYK or DeviceN mesh, is mapped at every pixel
/// (`Colouring::pixel`). So the caller never maps the layer again.
#[allow(clippy::too_many_arguments)]
pub(crate) fn mesh_layer(
    shading: &MeshShading,
    mesh: &Mesh,
    t: &[f64; 6],
    (x0, y0, w, h): (f64, f64, usize, usize),
    bbox: Option<&[(f64, f64)]>,
    before: u64,
    transfer: Option<&crate::transfer::Transfer>,
    probe: &crate::limits::LimitProbe,
) -> Result<tiny_skia::Pixmap, PsError> {
    // A mapped copy of the ramp: its stops only, never the shading's data.
    let mapped_ramp = match (transfer, &shading.ramp) {
        (Some(tr), Some(r)) => {
            probe.check_alloc(r.stops.len().saturating_mul(STOP_BYTES))?;
            Some(Ramp {
                stops: tr.apply_stops(&r.stops),
                domain: r.domain,
            })
        }
        _ => None,
    };
    let colouring = Colouring {
        shading,
        ramp: mapped_ramp.as_ref(),
        transfer: transfer.filter(|_| shading.ramp.is_none()),
    };
    let mut layer = tiny_skia::Pixmap::new(w as u32, h as u32).ok_or(PsError::Limitcheck)?;
    let mut cover = vec![0u16; w * h];
    let mut owned = vec![false; w * h];
    // Shading space to the layer's pixels.
    let t = [t[0], t[1], t[2], t[3], t[4] - x0, t[5] - y0];
    let px = layer.data_mut();
    let mut since = 0u64;
    let vertex_transfer = colouring.vertex_transfer();
    let vertex = |v: &[f32; 4]| {
        let (r, g, b) = vertex_transfer.map_or((0.0, 0.0, 0.0), |t| t.apply(shading.rgb(v)));
        [r, g, b, 0.0]
    };
    let vertex_map: Option<VertexMap> = vertex_transfer.map(|_| &vertex as _);
    mesh.for_each_triangle(&t, vertex_map, |p, c, device| {
        let pixels = TriBox::of(&p, w, h).map_or(0, |b| b.area());
        let work = TRIANGLE_WORK.saturating_add(pixels.saturating_mul(PIXEL_WORK));
        spend(work);
        since = since.saturating_add(work);
        if since >= LAYER_POLL {
            since = 0;
            check(probe, before)?;
        }
        raster_triangle(&colouring, device, p, c, w, h, px, &mut cover, &mut owned);
        Ok(())
    })?;
    check(probe, before)?;
    let cut = match bbox {
        Some(q) => {
            let mut m = tiny_skia::Mask::new(w as u32, h as u32).ok_or(PsError::Limitcheck)?;
            let q = crate::gfx::clip_polygon(q, (-1.0, -1.0, w as f64 + 1.0, h as f64 + 1.0));
            if q.len() >= 3 {
                let mut pb = tiny_skia::PathBuilder::new();
                pb.move_to(q[0].0 as f32, q[0].1 as f32);
                for &(x, y) in &q[1..] {
                    pb.line_to(x as f32, y as f32);
                }
                pb.close();
                if let Some(path) = pb.finish() {
                    m.fill_path(
                        &path,
                        tiny_skia::FillRule::Winding,
                        true,
                        tiny_skia::Transform::identity(),
                    );
                }
            }
            Some(m)
        }
        None => None,
    };
    for (k, (&bits, chunk)) in cover.iter().zip(px.as_chunks_mut::<4>().0).enumerate() {
        let mut a = (bits.count_ones() * 255 + 8) / 16;
        if let Some(m) = &cut {
            a = (a * u32::from(m.data()[k]) + 127) / 255;
        }
        for v in &mut chunk[..3] {
            *v = ((u32::from(*v) * a + 127) / 255) as u8;
        }
        chunk[3] = a as u8;
    }
    Ok(layer)
}

/// What maps a vertex's colour values to device RGB (in the first three
/// components) for `Mesh::for_each_triangle`.
type VertexMap<'a> = &'a dyn Fn(&[f32; 4]) -> [f32; 4];

/// Bytes a ramp stop costs, for the allocation check.
const STOP_BYTES: usize = std::mem::size_of::<(f32, f32, f32, f32)>();

/// How one `mesh_layer` turns interpolated colour values into RGB, with
/// the transfer function's say in it (#1649).
struct Colouring<'a> {
    shading: &'a MeshShading,
    /// The shading's ramp with the transfer already applied to its stops;
    /// the colour is read from it straight, never mapped again.
    ramp: Option<&'a Ramp>,
    /// The transfer to map with: only without a ramp.
    transfer: Option<&'a crate::transfer::Transfer>,
}

impl Colouring<'_> {
    /// The transfer that maps a vertex's colour values to device RGB, when
    /// one is set and the colour is RGB's own components (Gray or RGB: a
    /// CMYK or DeviceN mesh converts, and neither is linear, so it is
    /// mapped at each pixel instead). gs maps the vertices and blends them
    /// linearly (gs 10.07.1, #1649).
    fn vertex_transfer(&self) -> Option<&crate::transfer::Transfer> {
        self.transfer.filter(|_| self.shading.cs.is_rgb_linear())
    }

    /// The colour of interpolated values `val` at one pixel: through the
    /// mapped ramp, or mapped here, at the pixel.
    fn pixel(&self, val: &[f32; 4]) -> (f32, f32, f32) {
        match (self.ramp, self.transfer) {
            (Some(r), _) => r.at(val[0]),
            (None, Some(t)) => t.apply(self.shading.rgb(val)),
            (None, None) => self.shading.rgb(val),
        }
    }
}

/// One triangle into the layer: its coverage samples OR-ed into `cover`,
/// and its colour into every pixel whose centre it holds (`owned` from
/// then on) or, at an edge, into a pixel no triangle's centre holds yet,
/// from the nearest point of the triangle.
#[allow(clippy::too_many_arguments)]
fn raster_triangle(
    colouring: &Colouring,
    device: bool,
    mut p: [(f64, f64); 3],
    mut c: [[f32; 4]; 3],
    w: usize,
    h: usize,
    px: &mut [u8],
    cover: &mut [u16],
    owned: &mut [bool],
) {
    // Edge k runs from p[k] to p[k + 1]; E_k(x, y) = A x + B y + C is
    // positive on the inside once the triangle is turned the right way.
    let edge = |p: &[(f64, f64); 3], k: usize| {
        let (a, b) = (p[k], p[(k + 1) % 3]);
        let (ea, eb) = (-(b.1 - a.1), b.0 - a.0);
        (ea, eb, -(ea * a.0 + eb * a.1))
    };
    let eval = |e: (f64, f64, f64), x: f64, y: f64| e.0 * x + e.1 * y + e.2;
    let mut area = eval(edge(&p, 0), p[2].0, p[2].1);
    if area < 0.0 {
        p.swap(1, 2);
        c.swap(1, 2);
        area = -area;
    }
    if !(area > 1e-12 && area.is_finite()) {
        return;
    }
    let Some(b) = TriBox::of(&p, w, h) else {
        return;
    };
    let e = [edge(&p, 0), edge(&p, 1), edge(&p, 2)];
    for y in b.y0..b.y1 {
        let (fy0, fy1) = (y as f64, y as f64 + 1.0);
        for x in b.x0..b.x1 {
            let (fx0, fx1) = (x as f64, x as f64 + 1.0);
            // Each edge's least and greatest value over the pixel square.
            let mut outside = false;
            let mut full = true;
            for &ek in &e {
                let lo = ek.2
                    + ek.0 * if ek.0 < 0.0 { fx1 } else { fx0 }
                    + ek.1 * if ek.1 < 0.0 { fy1 } else { fy0 };
                let hi = ek.2
                    + ek.0 * if ek.0 < 0.0 { fx0 } else { fx1 }
                    + ek.1 * if ek.1 < 0.0 { fy0 } else { fy1 };
                outside |= hi < 0.0;
                full &= lo >= 0.0;
            }
            if outside {
                continue;
            }
            let mask = if full {
                u16::MAX
            } else {
                let mut m = 0u16;
                for sy in 0..SUB {
                    let qy = fy0 + (sy as f64 + 0.5) / SUB as f64;
                    for sx in 0..SUB {
                        let qx = fx0 + (sx as f64 + 0.5) / SUB as f64;
                        if e.iter().all(|&ek| eval(ek, qx, qy) >= 0.0) {
                            m |= 1 << (sy * SUB + sx);
                        }
                    }
                }
                m
            };
            if mask == 0 {
                continue;
            }
            let k = y * w + x;
            cover[k] |= mask;
            let (cx, cy) = (fx0 + 0.5, fy0 + 0.5);
            // Barycentric weights: vertex k's is the edge opposite it.
            let mut l = [
                eval(e[1], cx, cy) / area,
                eval(e[2], cx, cy) / area,
                eval(e[0], cx, cy) / area,
            ];
            let inside = l.iter().all(|&v| v >= 0.0);
            if !inside {
                if owned[k] {
                    continue;
                }
                for v in &mut l {
                    *v = v.max(0.0);
                }
                let s: f64 = l.iter().sum();
                if s > 0.0 {
                    for v in &mut l {
                        *v /= s;
                    }
                }
            }
            owned[k] |= inside;
            let mut val = [0.0f32; 4];
            for (j, o) in val.iter_mut().enumerate() {
                *o = (l[0] * f64::from(c[0][j])
                    + l[1] * f64::from(c[1][j])
                    + l[2] * f64::from(c[2][j])) as f32;
            }
            // Device colours (already mapped at the vertices) are read as
            // they are; colour values are converted, and mapped here.
            let (r, g, bl) = if device {
                (val[0], val[1], val[2])
            } else {
                colouring.pixel(&val)
            };
            let to8 = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
            px[k * 4..k * 4 + 3].copy_from_slice(&[to8(r), to8(g), to8(bl)]);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mesh(src: &str) -> MeshShading {
        let mut it = crate::Interp::new();
        it.run_str(src).expect("builds the dict");
        let obj = it.pop().expect("the dict");
        let Value::Dict(d) = &obj.value else {
            panic!("a dict");
        };
        let d = d.borrow();
        let ty = match d.get("ShadingType").map(|o| o.value) {
            Some(Value::Integer(n)) => n as u8,
            _ => panic!("a type"),
        };
        parse(&d, ty, CsKind::Rgb, &crate::limits::LimitProbe::NONE).expect("parses")
    }

    #[test]
    fn a_patch_colour_is_a_plane_when_the_corners_sum_across() {
        // Corners in the order c00, c03, c33, c30 (`surface`'s): a gray
        // 0 0 1 1 is a plane, 0 1 0 1 is a saddle, and a nearly flat one
        // within the tolerance still counts.
        let patch = |c: [f32; 4]| Patch {
            p: [[(0.0, 0.0); 4]; 4],
            c: c.map(|g| [g, g, g, 0.0]),
        };
        assert!(patch([0.0, 0.0, 1.0, 1.0]).affine());
        assert!(patch([0.2, 0.5, 0.9, 0.6]).affine());
        assert!(!patch([0.0, 1.0, 0.0, 1.0]).affine());
        assert!(patch([0.0, 0.0, 1.0, 1.0 + AFFINE_TOLERANCE / 2.0]).affine());
        assert!(!patch([0.0, 0.0, 1.0, 1.0 + AFFINE_TOLERANCE * 4.0]).affine());
    }

    #[test]
    fn coons_interior_of_a_flat_square_is_its_thirds() {
        let mut p = [[(0.0, 0.0); 4]; 4];
        for (i, row) in p.iter_mut().enumerate() {
            for (j, pt) in row.iter_mut().enumerate() {
                *pt = (i as f64 * 10.0, j as f64 * 10.0);
            }
        }
        let want = p;
        for &(i, j) in &INTERIOR {
            p[i][j] = (0.0, 0.0);
        }
        coons_interior(&mut p);
        for &(i, j) in &INTERIOR {
            assert!((p[i][j].0 - want[i][j].0).abs() < 1e-9, "{i}{j}");
            assert!((p[i][j].1 - want[i][j].1).abs() < 1e-9, "{i}{j}");
        }
    }

    /// Packed Type 4 vertices start on a byte (gs: the unaligned packing
    /// paints garbage, the aligned one the triangle).
    #[test]
    fn packed_vertices_are_byte_aligned() {
        // Flag 2 bits, coordinates and components 4: 22 bits a vertex,
        // three bytes each.
        let m = mesh(
            "<< /ShadingType 4 /ColorSpace /DeviceRGB /BitsPerFlag 2 \
             /BitsPerCoordinate 4 /BitsPerComponent 4 \
             /Decode [0 150 0 150 0 1 0 1 0 1] /DataSource <047c003843c01f803c> >>",
        );
        let Mesh::Triangles(t) = m.decode(&crate::limits::LimitProbe::NONE).expect("decodes")
        else {
            panic!("triangles");
        };
        assert_eq!(t.len(), 1);
        assert_eq!((t[0][0].x, t[0][0].y), (10.0, 10.0));
        assert_eq!((t[0][1].x, t[0][1].y), (140.0, 10.0));
        assert_eq!((t[0][2].x, t[0][2].y), (70.0, 140.0));
        assert_eq!(t[0][2].c[..3], [0.0, 0.0, 1.0]);
    }

    /// A patch flagged 1, 2 or 3 takes the previous patch's edge of that
    /// number and its two corner colours (pinned against gs renders).
    #[test]
    fn continued_patches_share_the_flagged_edge() {
        let square = "10 50 10 60 10 70 10 80 20 80 30 80 40 80 40 70 40 60 40 50 30 50 20 50 \
                      0 0 0  0.4 0.4 0.4  0.7 0.7 0.7  1 1 1";
        for (flag, edge, colours) in [
            (
                1,
                [(10.0, 80.0), (20.0, 80.0), (30.0, 80.0), (40.0, 80.0)],
                [0.4, 0.7],
            ),
            (
                2,
                [(40.0, 80.0), (40.0, 70.0), (40.0, 60.0), (40.0, 50.0)],
                [0.7, 1.0],
            ),
            (
                3,
                [(40.0, 50.0), (30.0, 50.0), (20.0, 50.0), (10.0, 50.0)],
                [1.0, 0.0],
            ),
        ] {
            let m = mesh(&format!(
                "<< /ShadingType 6 /ColorSpace /DeviceRGB /DataSource [0 {square} \
                 {flag} 1 1 2 2 3 3 4 4 5 5 6 6 7 7 8 8  0 0 0  1 1 1] >>"
            ));
            let Mesh::Patches(p) = m.decode(&crate::limits::LimitProbe::NONE).expect("decodes")
            else {
                panic!("patches");
            };
            assert_eq!(p.len(), 2);
            for (k, &(i, j)) in BOUNDARY[..4].iter().enumerate() {
                assert_eq!(p[1].p[i][j], edge[k], "flag {flag}, point {k}");
            }
            assert_eq!([p[1].c[0][0], p[1].c[1][0]], colours, "flag {flag}");
        }
    }

    #[test]
    fn a_ramp_reads_a_hard_edge_as_its_later_colour() {
        let r = Ramp {
            stops: vec![
                (0.0, 0.0, 0.0, 0.0),
                (0.5, 0.0, 0.0, 0.0),
                (0.5, 1.0, 1.0, 1.0),
                (1.0, 1.0, 1.0, 1.0),
            ],
            domain: (0.0, 2.0),
        };
        assert_eq!(r.at(0.5).0, 0.0);
        assert_eq!(r.at(1.0).0, 1.0);
        assert_eq!(r.at(-3.0).0, 0.0);
        assert_eq!(r.at(9.0).0, 1.0);
    }

    /// Decoding takes the vectors' room once, exactly the most the data can
    /// hold, so pushing never doubles past what the memory check allowed
    /// (Codex round 2 on #1376: 8,194 lattice vertices took room for
    /// 16,384).
    #[test]
    fn decoding_reserves_exactly_what_the_data_can_hold() {
        let m = mesh(
            "<< /ShadingType 5 /ColorSpace /DeviceRGB /VerticesPerRow 2 \
             /DataSource [ 8194 { 0 0 0 0 0 } repeat ] >>",
        );
        let Mesh::Lattice { verts, .. } =
            m.decode(&crate::limits::LimitProbe::NONE).expect("decodes")
        else {
            panic!("a lattice");
        };
        assert_eq!(verts.len(), 8194);
        assert_eq!(verts.capacity(), 8194);
        let m = mesh(
            "<< /ShadingType 4 /ColorSpace /DeviceRGB \
             /DataSource [ 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 4097 { 2 0 0 0 0 0 } repeat ] >>",
        );
        let Mesh::Triangles(t) = m.decode(&crate::limits::LimitProbe::NONE).expect("decodes")
        else {
            panic!("triangles");
        };
        assert_eq!(t.len(), 4098);
        assert_eq!(t.capacity(), 4100, "one a vertex at most, never doubled");
    }
}
