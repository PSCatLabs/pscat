//! Analytic area-coverage rasteriser for fills (issue #692).
//!
//! tiny-skia 0.12's anti-aliased path fill (`scan::path_aa`) supersamples
//! 4x4: each device pixel is sampled on four sub-scanlines. A filled shape
//! thinner than a quarter pixel can miss every sub-scanline and vanish,
//! and anything between a quarter and half a pixel hits exactly one, so
//! a ramp of thin rules collapses into one or two grays. Strokes don't
//! suffer: tiny-skia draws a sub-pixel stroke as a hairline whose alpha
//! is scaled by the width.
//!
//! This module computes each pixel's coverage as the exact area of the
//! pixel the path covers, the way font rasterisers do (font-rs, stb_truetype
//! v2, FreeType's "smooth" rasteriser). Every edge adds its signed area,
//! winding included, into an accumulation buffer; a running sum along
//! each row then gives each pixel's winding-weighted coverage, and the
//! fill rule maps that to opacity:
//!
//! * nonzero: `min(|v|, 1)`;
//! * even-odd: `v` folded modulo 2 (0 → 0, 1 → 1, 2 → 0, ...).
//!
//! That is the same quantity FreeType's rasteriser applies its fill rule
//! to, so it is exact wherever only one region's edges cross a pixel and
//! the usual approximation where edges of two overlapping subpaths share
//! one, whatever their windings: two coincident half-pixel rectangles sum
//! to 1, which even-odd paints opaque where the true answer is 0 (the 4x4
//! supersampler resolved that case at sample resolution).
//!
//! The result is written into a page-sized [`tiny_skia::Mask`] over the
//! path's pixel bounds (times the clip mask, if any). The caller
//! composites it with `fill_rect`, so colour, alpha and blend modes keep
//! going through tiny-skia's pipeline exactly as before.

use crate::error::PsError;
use crate::limits::LimitProbe;
use tiny_skia::{Mask, Path, PathSegment};

/// Flattening tolerance for curves, in device pixels.
const TOLERANCE: f32 = 0.05;
/// Upper bound on chords per curve, so a huge curve can't stall a fill.
const MAX_CHORDS: usize = 1024;
/// Accumulation floats per band: bounds the scratch buffer for a
/// page-sized fill to about a megabyte, whatever the page size.
const BAND_FLOATS: usize = 1 << 18;

/// Fill rule, mirroring `tiny_skia::FillRule`.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Rule {
    NonZero,
    EvenOdd,
}

impl From<tiny_skia::FillRule> for Rule {
    fn from(r: tiny_skia::FillRule) -> Self {
        match r {
            tiny_skia::FillRule::Winding => Rule::NonZero,
            tiny_skia::FillRule::EvenOdd => Rule::EvenOdd,
        }
    }
}

/// Pixel rectangle `[x0, x1) x [y0, y1)` inside the mask.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) struct PixRect {
    pub x0: u32,
    pub y0: u32,
    pub x1: u32,
    pub y1: u32,
}

/// One edge, endpoints in device pixels (y down).
#[derive(Clone, Copy)]
struct Line {
    x0: f32,
    y0: f32,
    x1: f32,
    y1: f32,
}

/// A rectangle of the mask to composite: `solid` means every pixel in it
/// has full coverage, so it is painted without the mask; otherwise the
/// mask holds each pixel's coverage.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) struct Run {
    pub rect: PixRect,
    pub solid: bool,
}

/// Shortest run of full coverage worth painting on its own; shorter ones
/// join the neighbouring masked run.
const MIN_SOLID: u32 = 16;
/// A path whose pixel bounds are at most this many pixels comes back as
/// one masked run over its bounds: for a small shape one compositing call
/// beats several.
const SMALL_AREA: usize = 4096;

/// Rasterise `path` (device coordinates) and return the rectangles to
/// composite, which never overlap and cover every pixel with nonzero
/// coverage. The mask bytes of every masked run are written; nothing else
/// in `mask` is touched (a small path's whole bounds count as one masked
/// run, uncovered pixels zeroed). Coverage is multiplied by `clip` (same size as
/// `mask`) when given, and then no run is solid.
///
/// Work is proportional to the path's edges and its partly covered
/// pixels, not its area: between two cells an edge touched, a row's
/// coverage is constant, so a big interior becomes one solid span (and,
/// merged with the identical spans of the rows below, one rectangle).
#[cfg(test)]
pub(crate) fn rasterize(path: &Path, rule: Rule, mask: &mut Mask, clip: Option<&Mask>) -> Vec<Run> {
    match rasterize_limited(path, rule, mask, clip, &LimitProbe::NONE) {
        Ok((runs, _)) => runs,
        Err(_) => unreachable!("no limit to exceed"),
    }
}

/// [`rasterize`] under the limits (#1188), and the work it did, in units of
/// one chord made (kept or not) or one edge laid into one band: the operator charges a
/// step per 1024. A path of 100,000 huge curves comes to 10^8 edges (up to
/// [`MAX_CHORDS`] a curve, 16 bytes each), so the probe, its heap cap
/// included, is looked at every [`POLL_WORK`] units while the path is
/// flattened and while its edges are laid into bands. The whole work count
/// is checked against the step limit before the first band, and nothing is
/// painted here (the caller composites the runs after this returns), so a
/// fill a limit stops paints nothing.
///
/// With no limit (every glyph of an ordinary render) the body is compiled
/// without any of that, as before #1188: the counting and the band walk,
/// even skipped at run time, cost 4% of a fill-heavy render's instructions.
pub(crate) fn rasterize_limited(
    path: &Path,
    rule: Rule,
    mask: &mut Mask,
    clip: Option<&Mask>,
    probe: &LimitProbe,
) -> Result<(Vec<Run>, u64), PsError> {
    if *probe == LimitProbe::NONE {
        rasterize_body::<false>(path, rule, mask, clip, probe, Stream::Never)
    } else {
        rasterize_body::<true>(path, rule, mask, clip, probe, Stream::Auto)
    }
}

/// When a limited rasterisation stops keeping its edges (#1235).
#[derive(Clone, Copy)]
enum Stream {
    Never,
    /// Once the edge list is bigger than the accumulator that would take its
    /// place (and at least [`STREAM_MIN_EDGES`] long).
    Auto,
    /// Once the list has this many edges (tests).
    #[cfg(test)]
    At(usize),
}

/// Fewest edges worth the switch: no ordinary shape comes near it.
const STREAM_MIN_EDGES: usize = 1 << 16;
/// Most cells (4 + 1 bytes of accumulator and 4 of touched-cell list each)
/// a page-sized accumulator may have.
const STREAM_MAX_CELLS: usize = 1 << 25;

/// [`rasterize_limited`]'s body; `LIMITED` false compiles out every look at
/// the limits and the band walk (every edge then visits every band).
fn rasterize_body<const LIMITED: bool>(
    path: &Path,
    rule: Rule,
    mask: &mut Mask,
    clip: Option<&Mask>,
    probe: &LimitProbe,
    stream: Stream,
) -> Result<(Vec<Run>, u64), PsError> {
    let mut out = Vec::new();
    let (mw, mh) = (mask.width(), mask.height());
    let b = path.bounds();
    let x0 = b.left().floor().max(0.0);
    let y0 = b.top().floor().max(0.0);
    let x1 = b.right().ceil().min(mw as f32);
    let y1 = b.bottom().ceil().min(mh as f32);
    if !(x0 < x1 && y0 < y1) {
        return Ok((out, 0));
    }
    let (ox, oy) = (x0 as u32, y0 as u32);
    let w = (x1 - x0) as usize;
    let h = (y1 - y0) as usize;

    // Edges relative to the rectangle's origin, x clipped to [0, w]: an
    // edge left of the rectangle still adds its winding to every pixel
    // right of it, so it collapses onto x = 0; one right of it affects
    // nothing visible and collapses onto x = w.
    let mut lines = Vec::new();
    let stride = w + 2;
    let band = (BAND_FLOATS / stride).clamp(1, h);
    // Under limits (#1235) a path of very many edges stops keeping them.
    // 100,000 page-sized curves are 32 million edges at 16 bytes, and the
    // band walk takes 8 more an edge: 830 MiB at 300 dpi, where the page-sized
    // accumulator that sums them is 41 MB. Past a point (`stream_at`) the
    // edges so far are laid into that accumulator, and every later one as
    // it is made. Each edge is cut at the same band boundaries and laid
    // into all its bands before the next, so a cell sums its edges in the
    // same order with the same arithmetic: the coverage is bit for bit the
    // banded walk's.
    let cells = stride * h;
    let mut stream_at = match stream {
        _ if !LIMITED || cells > STREAM_MAX_CELLS => usize::MAX,
        Stream::Never => usize::MAX,
        Stream::Auto => STREAM_MIN_EDGES.max(cells * 5 / std::mem::size_of::<Line>() + 1),
        #[cfg(test)]
        Stream::At(n) => n,
    };
    let mut streamed: Option<Acc> = None;
    let mut scratch: Vec<Line> = Vec::new();
    // The work so far (a chord made, kept or not; an edge laid in a band):
    // looked at every `POLL_WORK` of them.
    let mut units = 0u64;
    let mut poll_at = POLL_WORK;
    let mut chords = 0usize;
    let mut stopped = None;
    let stop = std::cell::Cell::new(false);
    if !LIMITED {
        flatten(path, x0, y0, &stop, |l| {
            push_clipped(&mut lines, l, w as f32, h as f32)
        });
    } else {
        flatten(path, x0, y0, &stop, |l| {
            if stop.get() {
                return;
            }
            // Every chord made counts, kept or not: a horizontal one is
            // dropped below, and a path of flat curves is all of those
            // (Codex, PR #1217: 512M chords, none kept, ran unpolled).
            chords += 1;
            units += 1;
            if let Some(acc) = &mut streamed {
                scratch.clear();
                push_clipped(&mut scratch, l, w as f32, h as f32);
                for e in &scratch {
                    units += lay_edge(acc, stride, band, h, e);
                }
            } else {
                push_clipped(&mut lines, l, w as f32, h as f32);
                if lines.len() >= stream_at {
                    stream_at = usize::MAX;
                    // Asked first: a refusal keeps the edges, which the
                    // limits then stop as before.
                    if probe.check_alloc(cells.saturating_mul(9)).is_ok() {
                        let mut acc = Acc {
                            vals: vec![0.0; cells],
                            hit: vec![false; cells],
                            list: Vec::new(),
                        };
                        for (n, e) in lines.iter().enumerate() {
                            units += lay_edge(&mut acc, stride, band, h, e);
                            if n % 4096 == 4095 && units >= poll_at {
                                poll_at = units + POLL_WORK;
                                if let Err(e) = probe.check(units / 1024) {
                                    stopped = Some(e);
                                    stop.set(true);
                                    return;
                                }
                            }
                        }
                        lines = Vec::new();
                        streamed = Some(acc);
                    }
                }
            }
            if units < poll_at {
                return;
            }
            poll_at = units + POLL_WORK;
            if let Err(e) = probe.check(units / 1024) {
                stopped = Some(e);
                stop.set(true);
            }
        });
    }
    if let Some(e) = stopped {
        return Err(e);
    }
    if streamed.is_none() && lines.is_empty() {
        if LIMITED {
            probe.check(chords as u64 / 1024)?;
        }
        return Ok((out, chords as u64));
    }

    let small = w * h <= SMALL_AREA;
    if small {
        let mstride = mw as usize;
        for py in oy as usize..oy as usize + h {
            mask.data_mut()[py * mstride + ox as usize..][..w].fill(0);
        }
    }
    // A streamed run has laid every edge: its one accumulator covers the
    // page and is read back in one pass.
    let laid = streamed.is_some();
    let read_band = if laid { h } else { band };
    let mut acc = streamed.take().unwrap_or_else(|| Acc {
        vals: vec![0.0; stride * band],
        hit: vec![false; stride * band],
        list: Vec::new(),
    });
    let mut merger = Merger::default();
    let mut spans: Vec<(u32, u32, bool)> = Vec::new();
    let mstride = mw as usize;
    let mut bands = if LIMITED && !laid {
        BandWalk::new(&lines, band, h)
    } else {
        None
    };
    // The whole work is known before any band is laid: the edges, and each
    // edge once per band it reaches. A step limit it would pass stops the
    // fill here, before anything is painted (#1188). A streamed run knows
    // it only now, and its edges are laid already: nothing is painted
    // before it either.
    let visits = bands.as_ref().map_or(lines.len() as u64, |b| b.visits);
    let total = if laid { units } else { chords as u64 + visits };
    if LIMITED {
        probe.check(total / 1024)?;
    }
    let mut work = Work {
        done: if laid { total } else { chords as u64 },
        next_poll: if laid {
            total + POLL_WORK
        } else {
            chords as u64 + POLL_WORK
        },
        probe,
    };
    let mut by = 0;
    while by < h {
        let bh = read_band.min(h - by);
        if !laid {
            match &mut bands {
                Some(walk) => {
                    let mine = walk.band(by / band).iter().map(|&i| &lines[i as usize]);
                    lay(&mut acc, stride, by, bh, mine, &mut work)?;
                }
                None if !LIMITED => {
                    for l in &lines {
                        accumulate(&mut acc, stride, by, bh, l);
                    }
                }
                None => lay(&mut acc, stride, by, bh, lines.iter(), &mut work)?,
            }
        }
        acc.list.sort_unstable();
        let mut cells = std::mem::take(&mut acc.list);
        let mut k = 0;
        for row in 0..bh {
            let py = oy as usize + by + row;
            let line = &mut mask.data_mut()[py * mstride..][..mstride];
            let cl = clip.map(|c| &c.data()[py * mstride..][..mstride]);
            spans.clear();
            // Paint pixels [a, b) of this row (rectangle-relative) at `alpha`.
            let mut span = |a: usize, b: usize, alpha: u8| {
                if a >= b || alpha == 0 {
                    return;
                }
                let (pa, pb) = (ox + a as u32, ox + b as u32);
                let solid = alpha == 255 && cl.is_none() && !small;
                if !solid {
                    let dst = &mut line[pa as usize..pb as usize];
                    match cl {
                        Some(c) => {
                            for (d, c) in dst.iter_mut().zip(&c[pa as usize..pb as usize]) {
                                *d = mul255(alpha, *c);
                            }
                        }
                        None => dst.fill(alpha),
                    }
                }
                match spans.last_mut() {
                    Some(last) if last.1 == pa && last.2 == solid => last.1 = pb,
                    _ => spans.push((pa, pb, solid)),
                }
            };
            let row_start = row * stride;
            let mut sum = 0.0f32;
            let mut prev = 0usize;
            while k < cells.len() && (cells[k] as usize) < row_start + stride {
                let i = cells[k] as usize;
                k += 1;
                let x = i - row_start;
                let v = acc.vals[i];
                acc.vals[i] = 0.0;
                acc.hit[i] = false;
                if x >= w {
                    continue;
                }
                span(prev, x, to_alpha(sum, rule));
                sum += v;
                span(x, x + 1, to_alpha(sum, rule));
                prev = x + 1;
            }
            span(prev, w, to_alpha(sum, rule));
            // Short solid spans aren't worth a call of their own: write
            // their coverage and fold them into the masked neighbours.
            let mut merged: Vec<(u32, u32, bool)> = Vec::with_capacity(spans.len());
            for &(a, b, solid) in &spans {
                let short = solid && b - a < MIN_SOLID;
                if short {
                    line[a as usize..b as usize].fill(255);
                }
                let solid = solid && !short;
                match merged.last_mut() {
                    Some(last) if last.1 == a && last.2 == solid => last.1 = b,
                    _ => merged.push((a, b, solid)),
                }
            }
            merger.row(oy + (by + row) as u32, &merged, &mut out);
        }
        cells.clear();
        acc.list = cells;
        by += bh;
    }
    merger.finish(oy + h as u32, &mut out);
    if small && !out.is_empty() {
        out.clear();
        out.push(Run {
            rect: PixRect {
                x0: ox,
                y0: oy,
                x1: ox + w as u32,
                y1: oy + h as u32,
            },
            solid: false,
        });
    }
    Ok((out, total))
}

/// Work units between looks at the limits in [`rasterize_limited`].
const POLL_WORK: u64 = 1 << 16;

/// The work count of one [`rasterize_limited`] call and its probe.
struct Work<'a> {
    done: u64,
    next_poll: u64,
    probe: &'a LimitProbe,
}

impl Work<'_> {
    /// Count `n` units, looking at the limits each time the count passes
    /// another [`POLL_WORK`].
    #[inline]
    fn add(&mut self, n: u64) -> Result<(), PsError> {
        self.done += n;
        if self.done >= self.next_poll {
            self.next_poll = self.done + POLL_WORK;
            self.probe.check(self.done / 1024)?;
        }
        Ok(())
    }
}

/// Lay `lines` into the band at rows `[by, by + bh)`, counting each as a
/// unit of work.
fn lay<'a>(
    acc: &mut Acc,
    stride: usize,
    by: usize,
    bh: usize,
    lines: impl Iterator<Item = &'a Line>,
    work: &mut Work,
) -> Result<(), PsError> {
    let mut n = 0u64;
    for l in lines {
        accumulate(acc, stride, by, bh, l);
        n += 1;
        if n == 4096 {
            work.add(n)?;
            n = 0;
        }
    }
    if n > 0 {
        work.add(n)?;
    }
    Ok(())
}

/// Which edges each band needs (#1188). Laying every edge into every band
/// made a fill cost edges x bands: 100,000 curves took 5 s at 300 dpi, a
/// page of 33 bands. Each band gets the edges whose y range reaches it, in
/// the edges' own order, so it adds the same areas in the same order as
/// before and the coverage is bit for bit the same; the range is a superset
/// of the bands `accumulate` keeps an edge for, and it drops the rest.
///
/// The bands are walked top to bottom with an active list: the edges that
/// start in a band are merged into the ones still reaching it, both in edge
/// order, so a band costs the edges it gets and the walk holds a few words
/// an edge, not one per edge per band (an index of every edge for every
/// band it crosses was 130 bytes an edge for page-tall ones at 300 dpi). A
/// path that fits one band (every glyph) is not walked this way: `None`.
struct BandWalk {
    /// The edges that start in band `k` are `order[start[k]..start[k + 1]]`.
    start: Vec<usize>,
    order: Vec<u32>,
    /// The last band each edge reaches.
    last: Vec<u32>,
    /// The edges reaching the current band, and scratch for the next.
    active: Vec<u32>,
    next: Vec<u32>,
    /// Edge visits the whole walk makes: each edge once per band it reaches.
    visits: u64,
}

impl BandWalk {
    fn new(lines: &[Line], band: usize, h: usize) -> Option<BandWalk> {
        let nb = h.div_ceil(band);
        if nb <= 1 || u32::try_from(lines.len()).is_err() || u32::try_from(nb).is_err() {
            return None;
        }
        let top = nb - 1;
        let range = |l: &Line| band_range(l, band, top);
        let mut start = vec![0usize; nb + 1];
        let mut last = vec![0u32; lines.len()];
        let mut visits = 0u64;
        for (l, end) in lines.iter().zip(&mut last) {
            if let Some((k0, k1)) = range(l) {
                start[k0 + 1] += 1;
                *end = k1 as u32;
                visits += (k1 - k0 + 1) as u64;
            }
        }
        for k in 0..nb {
            start[k + 1] += start[k];
        }
        let mut fill = start.clone();
        let mut order = vec![0u32; start[nb]];
        for (i, l) in lines.iter().enumerate() {
            if let Some((k0, _)) = range(l) {
                order[fill[k0]] = i as u32;
                fill[k0] += 1;
            }
        }
        Some(BandWalk {
            start,
            order,
            last,
            active: Vec::new(),
            next: Vec::new(),
            visits,
        })
    }

    /// Band `k`'s edges, by index into the edge list, in order. Called for
    /// `k = 0, 1, 2, ...` in turn.
    fn band(&mut self, k: usize) -> &[u32] {
        let starting = &self.order[self.start[k]..self.start[k + 1]];
        let last = &self.last;
        self.next.clear();
        let mut kept = self
            .active
            .iter()
            .copied()
            .filter(|&i| last[i as usize] as usize >= k);
        let mut new = starting.iter().copied();
        let (mut a, mut b) = (kept.next(), new.next());
        loop {
            match (a, b) {
                (Some(x), Some(y)) if x < y => {
                    self.next.push(x);
                    a = kept.next();
                }
                (Some(x), None) => {
                    self.next.push(x);
                    a = kept.next();
                }
                (_, Some(y)) => {
                    self.next.push(y);
                    b = new.next();
                }
                (None, None) => break,
            }
        }
        std::mem::swap(&mut self.active, &mut self.next);
        &self.active
    }
}

/// The accumulation buffer for one band, with the cells touched so far:
/// only those are read back and reset, so a band costs its edges, not
/// its area.
struct Acc {
    vals: Vec<f32>,
    hit: Vec<bool>,
    list: Vec<u32>,
}

impl Acc {
    #[inline]
    fn add(&mut self, i: usize, v: f32) {
        self.vals[i] += v;
        if !self.hit[i] {
            self.hit[i] = true;
            self.list.push(i as u32);
        }
    }
}

/// Merges identical spans on consecutive rows into taller rectangles.
#[derive(Default)]
struct Merger {
    /// Open rectangles: (x0, x1, solid, first row).
    open: Vec<(u32, u32, bool, u32)>,
    next: Vec<(u32, u32, bool, u32)>,
}

impl Merger {
    /// `spans` are this row's, left to right and disjoint; `open` is kept in
    /// the same order, so one merge walk pairs them (a row of a hatch fill
    /// can hold thousands of spans).
    fn row(&mut self, y: u32, spans: &[(u32, u32, bool)], out: &mut Vec<Run>) {
        self.next.clear();
        let mut j = 0;
        for &(a, b, solid) in spans {
            while j < self.open.len() && self.open[j].0 < a {
                let (x0, x1, s, y0) = self.open[j];
                out.push(Run {
                    rect: PixRect { x0, y0, x1, y1: y },
                    solid: s,
                });
                j += 1;
            }
            let y0 = match self.open.get(j) {
                Some(&(oa, ob, os, oy0)) if oa == a && ob == b && os == solid => {
                    j += 1;
                    oy0
                }
                _ => y,
            };
            self.next.push((a, b, solid, y0));
        }
        self.open.drain(..j);
        self.finish(y, out);
        std::mem::swap(&mut self.open, &mut self.next);
    }

    fn finish(&mut self, y: u32, out: &mut Vec<Run>) {
        for (x0, x1, solid, y0) in self.open.drain(..) {
            out.push(Run {
                rect: PixRect { x0, y0, x1, y1: y },
                solid,
            });
        }
    }
}

/// Winding-weighted coverage to an 8-bit alpha under `rule`.
fn to_alpha(v: f32, rule: Rule) -> u8 {
    let c = match rule {
        Rule::NonZero => v.abs().min(1.0),
        Rule::EvenOdd => {
            let m = v.abs() % 2.0;
            if m > 1.0 { 2.0 - m } else { m }
        }
    };
    (c * 255.0 + 0.5) as u8
}

/// `a * b / 255`, rounded.
fn mul255(a: u8, b: u8) -> u8 {
    let p = a as u32 * b as u32 + 128;
    ((p + (p >> 8)) >> 8) as u8
}

/// Walk `path` as straight edges relative to `(ox, oy)`, closing every
/// subpath (a fill closes open subpaths implicitly).
///
/// The walk ends at the next segment once `stop` is set (by `emit`).
fn flatten(
    path: &Path,
    ox: f32,
    oy: f32,
    stop: &std::cell::Cell<bool>,
    mut emit: impl FnMut(Line),
) {
    let mut start = (0.0f32, 0.0f32);
    let mut cur = start;
    let mut edge = |from: (f32, f32), to: (f32, f32)| {
        emit(Line {
            x0: from.0 - ox,
            y0: from.1 - oy,
            x1: to.0 - ox,
            y1: to.1 - oy,
        })
    };
    for seg in path.segments() {
        if stop.get() {
            return;
        }
        match seg {
            PathSegment::MoveTo(p) => {
                edge(cur, start);
                start = (p.x, p.y);
                cur = start;
            }
            PathSegment::LineTo(p) => {
                edge(cur, (p.x, p.y));
                cur = (p.x, p.y);
            }
            PathSegment::QuadTo(c, p) => {
                // Degree-elevate to a cubic: one flattening routine.
                let c1 = (
                    cur.0 + 2.0 / 3.0 * (c.x - cur.0),
                    cur.1 + 2.0 / 3.0 * (c.y - cur.1),
                );
                let c2 = (p.x + 2.0 / 3.0 * (c.x - p.x), p.y + 2.0 / 3.0 * (c.y - p.y));
                cubic(cur, c1, c2, (p.x, p.y), &mut |q| {
                    edge(cur, q);
                    cur = q;
                });
            }
            PathSegment::CubicTo(c1, c2, p) => {
                cubic(cur, (c1.x, c1.y), (c2.x, c2.y), (p.x, p.y), &mut |q| {
                    edge(cur, q);
                    cur = q;
                });
            }
            PathSegment::Close => {
                edge(cur, start);
                cur = start;
            }
        }
    }
    edge(cur, start);
}

/// Emit the chord endpoints of the cubic `p0 c1 c2 p3` (excluding `p0`),
/// enough chords that each stays within [`TOLERANCE`] of the curve.
fn cubic(
    p0: (f32, f32),
    c1: (f32, f32),
    c2: (f32, f32),
    p3: (f32, f32),
    point: &mut dyn FnMut((f32, f32)),
) {
    let dd = |a: (f32, f32), b: (f32, f32), c: (f32, f32)| {
        let x = a.0 - 2.0 * b.0 + c.0;
        let y = a.1 - 2.0 * b.1 + c.1;
        (x * x + y * y).sqrt()
    };
    let d = dd(p0, c1, c2).max(dd(c1, c2, p3));
    // A chord over parameter step 1/n deviates by at most
    // 3/4 * d / n^2 from the cubic (d = largest second difference).
    let n = ((0.75 * d / TOLERANCE).sqrt().ceil() as usize).clamp(1, MAX_CHORDS);
    for i in 1..n {
        let t = i as f32 / n as f32;
        let mt = 1.0 - t;
        let (a, b, c, e) = (mt * mt * mt, 3.0 * mt * mt * t, 3.0 * mt * t * t, t * t * t);
        point((
            a * p0.0 + b * c1.0 + c * c2.0 + e * p3.0,
            a * p0.1 + b * c1.1 + c * c2.1 + e * p3.1,
        ));
    }
    point(p3);
}

/// An edge with a coordinate this far from the rectangle is cut to it in
/// `f64` ([`push_clipped_far`]); `f32` cannot place a point on a page along a
/// line a million pixels long (#1522). Every ordinary edge is inside, and
/// goes the route it always did, so its pixels do not change.
const FAR_EDGE: f32 = 1_048_576.0;

/// Split `l` where it crosses x = 0 and x = `w`, clamp the pieces to
/// `[0, w]`, and keep the non-horizontal ones. An edge past [`FAR_EDGE`] is
/// also cut to the rows `[0, h]`.
fn push_clipped(out: &mut Vec<Line>, l: Line, w: f32, h: f32) {
    if l.y0 == l.y1
        || !(l.x0.is_finite() && l.x1.is_finite() && l.y0.is_finite() && l.y1.is_finite())
    {
        return;
    }
    if [l.x0, l.x1, l.y0, l.y1].iter().any(|c| c.abs() >= FAR_EDGE) {
        return push_clipped_far(out, l, w, h);
    }
    let mut ts = [0.0f32, 1.0, 1.0, 1.0];
    let mut n = 1;
    for edge in [0.0, w] {
        if (l.x0 - edge) * (l.x1 - edge) < 0.0 {
            ts[n] = (edge - l.x0) / (l.x1 - l.x0);
            n += 1;
        }
    }
    ts[n] = 1.0;
    ts[1..n].sort_by(|a, b| a.total_cmp(b));
    let at = |t: f32| {
        (
            (l.x0 + (l.x1 - l.x0) * t).clamp(0.0, w),
            l.y0 + (l.y1 - l.y0) * t,
        )
    };
    for i in 0..n {
        let (ax, ay) = if i == 0 {
            (l.x0.clamp(0.0, w), l.y0)
        } else {
            at(ts[i])
        };
        let (bx, by) = if i + 1 == n {
            (l.x1.clamp(0.0, w), l.y1)
        } else {
            at(ts[i + 1])
        };
        if ay != by {
            out.push(Line {
                x0: ax,
                y0: ay,
                x1: bx,
                y1: by,
            });
        }
    }
}

/// [`push_clipped`] for an edge reaching [`FAR_EDGE`] or more from the
/// rectangle: the same cuts, made in `f64` and also at the rows `0` and `h`
/// (an edge above or below them touches no pixel), so the pieces kept are
/// placed to the precision of the numbers, not of an `f32` over a billion
/// pixels. The cuts are made on the edge, so the pieces lie on it.
fn push_clipped_far(out: &mut Vec<Line>, l: Line, w: f32, h: f32) {
    let (x0, y0, x1, y1) = (l.x0 as f64, l.y0 as f64, l.x1 as f64, l.y1 as f64);
    let (w, h) = (w as f64, h as f64);
    // An edge wholly above or below the rows touches no pixel.
    if (y0 <= 0.0 && y1 <= 0.0) || (y0 >= h && y1 >= h) {
        return;
    }
    // The part on the rows, ends found by `y` (which a `t` over a billion
    // pixels could not tell apart), the `x` of a cut end by the slope.
    let dxdy = (x1 - x0) / (y1 - y0);
    let end = |y: f64, x: f64| {
        let yc = y.clamp(0.0, h);
        (if yc == y { x } else { x0 + dxdy * (yc - y0) }, yc)
    };
    let (ax, ay) = end(y0, x0);
    let (bx, by) = end(y1, x1);
    // Where that part crosses the columns 0 and w.
    let mut ts = vec![0.0];
    if ax != bx {
        let mut cross: Vec<f64> = [0.0, w]
            .iter()
            .map(|edge| (edge - ax) / (bx - ax))
            .filter(|t| *t > 0.0 && *t < 1.0)
            .collect();
        cross.sort_by(|a, b| a.total_cmp(b));
        ts.extend(cross);
    }
    ts.push(1.0);
    let at = |t: f64| (ax + (bx - ax) * t, ay + (by - ay) * t);
    for pair in ts.windows(2) {
        let (p, q) = (at(pair[0]), at(pair[1]));
        let (px, qx) = (p.0.clamp(0.0, w) as f32, q.0.clamp(0.0, w) as f32);
        let (py, qy) = (p.1.clamp(0.0, h) as f32, q.1.clamp(0.0, h) as f32);
        if py != qy {
            out.push(Line {
                x0: px,
                y0: py,
                x1: qx,
                y1: qy,
            });
        }
    }
}

/// Lay `l` into a page-sized accumulator (#1235), cut at the same band
/// boundaries a banded run would cut it at (`accumulate` restarts its x at
/// each band's top, so one walk down the page would round differently), and
/// the work it came to: one a band it reaches.
fn lay_edge(acc: &mut Acc, stride: usize, band: usize, h: usize, l: &Line) -> u64 {
    let nb = h.div_ceil(band);
    if nb <= 1 {
        accumulate(acc, stride, 0, h, l);
        return 1;
    }
    let Some((k0, k1)) = band_range(l, band, nb - 1) else {
        return 0;
    };
    for k in k0..=k1 {
        let by = k * band;
        let bh = band.min(h - by);
        accumulate_at(acc, stride, by, bh, by * stride, l);
    }
    (k1 - k0 + 1) as u64
}

/// The bands `[floor(ymin / band), floor(ymax / band)]` of `0..=top` that
/// edge `l` reaches: below the first, a band ends at or above ymin; past
/// the last, one starts above ymax; `accumulate` keeps an edge for neither.
/// Not a number: every band.
fn band_range(l: &Line, band: usize, top: usize) -> Option<(usize, usize)> {
    // `f32::min` drops a NaN operand, so look at the ends first.
    if l.y0.is_nan() || l.y1.is_nan() {
        return Some((0, top));
    }
    let (lo, hi) = (l.y0.min(l.y1), l.y0.max(l.y1));
    let q = |y: f32| (f64::from(y) / band as f64).floor();
    let (k0, k1) = (q(lo).max(0.0), q(hi).min(top as f64));
    (k0 <= k1).then_some((k0 as usize, k1 as usize))
}

/// Add the signed area of edge `l` to the rows `[by, by + bh)` of the
/// accumulation buffer (`acc` row 0 is row `by`). x is already in
/// `[0, stride - 2]`. After a running sum along a row, each cell holds
/// the winding-weighted area of its pixel the path covers. The per-row
/// arithmetic is font-rs's (Raph Levien, Apache-2.0/MIT).
#[inline(always)]
fn accumulate(acc: &mut Acc, stride: usize, by: usize, bh: usize, l: &Line) {
    accumulate_at(acc, stride, by, bh, 0, l);
}

/// [`accumulate`] with row `by` of the page at cell `row0` of `acc`: a
/// page-sized accumulator takes each band's rows where they lie.
#[inline(always)]
fn accumulate_at(acc: &mut Acc, stride: usize, by: usize, bh: usize, row0: usize, l: &Line) {
    let (dir, a, b) = if l.y0 < l.y1 {
        (1.0f32, (l.x0, l.y0), (l.x1, l.y1))
    } else {
        (-1.0f32, (l.x1, l.y1), (l.x0, l.y0))
    };
    let top = by as f32;
    let bot = (by + bh) as f32;
    if b.1 <= top || a.1 >= bot {
        return;
    }
    let dxdy = (b.0 - a.0) / (b.1 - a.1);
    let ys = a.1.max(top);
    let ye = b.1.min(bot);
    let mut x = a.0 + (ys - a.1) * dxdy;
    let xmax = (stride - 2) as f32;
    let first = ys.floor() as usize;
    let last = (ye.ceil() as usize).min(by + bh);
    for y in first..last {
        let row = row0 + (y - by) * stride;
        let fy = y as f32;
        let dy = (fy + 1.0).min(ye) - fy.max(ys);
        if dy <= 0.0 {
            continue;
        }
        let xnext = (x + dxdy * dy).clamp(0.0, xmax);
        let d = dy * dir;
        let (x0, x1) = if x < xnext { (x, xnext) } else { (xnext, x) };
        let x0floor = x0.floor();
        let x0i = x0floor as usize;
        let x1ceil = x1.ceil();
        let x1i = x1ceil as usize;
        if x1i <= x0i + 1 {
            let xmf = 0.5 * (x + xnext) - x0floor;
            acc.add(row + x0i, d - d * xmf);
            acc.add(row + x0i + 1, d * xmf);
        } else {
            let s = 1.0 / (x1 - x0);
            let x0f = x0 - x0floor;
            let a0 = 0.5 * s * (1.0 - x0f) * (1.0 - x0f);
            let x1f = x1 - x1ceil + 1.0;
            let am = 0.5 * s * x1f * x1f;
            acc.add(row + x0i, d * a0);
            if x1i == x0i + 2 {
                acc.add(row + x0i + 1, d * (1.0 - a0 - am));
            } else {
                let a1 = s * (1.5 - x0f);
                acc.add(row + x0i + 1, d * (a1 - a0));
                for xi in x0i + 2..x1i - 1 {
                    acc.add(row + xi, d * s);
                }
                let a2 = a1 + (x1i - x0i - 3) as f32 * s;
                acc.add(row + x1i - 1, d * (1.0 - a2 - am));
            }
            acc.add(row + x1i, d * am);
        }
        x = xnext;
    }
}

#[cfg(test)]
mod tests {
    /// An edge a billion pixels long is cut to the rectangle in `f64` (#1522):
    /// the pieces lie on the edge, where `f32` put them tens of pixels off.
    #[test]
    fn a_far_edge_is_cut_to_the_rectangle_on_the_edge() {
        let cut = |l: Line| {
            let mut out = Vec::new();
            push_clipped(&mut out, l, 100.0, 80.0);
            out
        };
        let diag = cut(Line {
            x0: 0.0,
            y0: 0.0,
            x1: 1e9,
            y1: 1e9,
        });
        assert_eq!(diag.len(), 1);
        let d = diag[0];
        assert_eq!((d.x0, d.y0, d.x1, d.y1), (0.0, 0.0, 80.0, 80.0));
        // Down the page from far above to far below, one column from its left
        // edge: the whole height, nothing else.
        let down = cut(Line {
            x0: 1.0,
            y0: -1e12,
            x1: 1.0,
            y1: 1e12,
        });
        assert_eq!(down.len(), 1);
        assert_eq!((down[0].y0, down[0].y1), (0.0, 80.0));
        // Left of the page, then right: it collapses onto the columns 0 and w.
        let across = cut(Line {
            x0: -1e9,
            y0: 40.0,
            x1: 1e9,
            y1: 41.0,
        });
        assert_eq!(across.len(), 2);
        assert_eq!(across[0].x0, 0.0);
        assert_eq!(across[1].x1, 100.0);
        // Above the page: nothing.
        assert!(
            cut(Line {
                x0: 5.0,
                y0: -2e9,
                x1: 6.0,
                y1: -1e9,
            })
            .is_empty()
        );
    }

    use super::*;
    use tiny_skia::{PathBuilder, Rect};

    /// What the caller composites: solid runs at full coverage, masked
    /// runs from the working mask (pre-filled with junk, which no run may
    /// show), each pixel at most once.
    fn render_clipped(path: &Path, rule: Rule, w: u32, h: u32, clip: Option<&Mask>) -> Mask {
        let mut work = Mask::new(w, h).unwrap();
        work.data_mut().fill(77);
        let runs = rasterize(path, rule, &mut work, clip);
        let mut out = Mask::new(w, h).unwrap();
        let mut seen = vec![false; (w * h) as usize];
        for r in &runs {
            assert!(r.rect.x0 < r.rect.x1 && r.rect.y0 < r.rect.y1, "{r:?}");
            for y in r.rect.y0..r.rect.y1 {
                for x in r.rect.x0..r.rect.x1 {
                    let i = (y * w + x) as usize;
                    assert!(!seen[i], "pixel {x},{y} painted twice");
                    seen[i] = true;
                    out.data_mut()[i] = if r.solid { 255 } else { work.data()[i] };
                }
            }
        }
        out
    }

    fn render(path: &Path, rule: Rule, w: u32, h: u32) -> Mask {
        render_clipped(path, rule, w, h, None)
    }

    fn mean(m: &Mask) -> f64 {
        m.data().iter().map(|&v| v as f64).sum::<f64>() / m.data().len() as f64 / 255.0
    }

    fn rect(x: f32, y: f32, w: f32, h: f32) -> Path {
        PathBuilder::from_rect(Rect::from_xywh(x, y, w, h).unwrap())
    }

    #[test]
    fn thin_rule_coverage_tracks_its_area() {
        // The issue's ramp: rules 0.04 .. 0.56 px tall, each on its own
        // canvas, so coverage is area / canvas area.
        for &h in &[0.04f32, 0.1, 0.15, 0.25, 0.38, 0.56] {
            let m = render(&rect(0.0, 3.3, 16.0, h), Rule::NonZero, 16, 8);
            let expected = (h * 16.0 / 128.0) as f64;
            assert!(
                (mean(&m) - expected).abs() < 0.004,
                "h={h}: mean {} vs {expected}",
                mean(&m)
            );
        }
    }

    #[test]
    fn diagonal_sliver_keeps_its_area() {
        // A 0.1 px wide parallelogram at a slant: area 0.1 * 10.
        let mut pb = PathBuilder::new();
        pb.move_to(1.0, 1.0);
        pb.line_to(1.1, 1.0);
        pb.line_to(9.1, 11.0);
        pb.line_to(9.0, 11.0);
        pb.close();
        let m = render(&pb.finish().unwrap(), Rule::NonZero, 12, 12);
        let total: f64 = m.data().iter().map(|&v| v as f64 / 255.0).sum();
        assert!((total - 1.0).abs() < 0.05, "total {total}");
    }

    #[test]
    fn fill_rules_on_overlaps() {
        // Same-wound overlap stays at full coverage under nonzero.
        let mut pb = PathBuilder::new();
        pb.push_rect(Rect::from_xywh(0.0, 0.0, 6.0, 6.0).unwrap());
        pb.push_rect(Rect::from_xywh(2.0, 2.0, 6.0, 6.0).unwrap());
        let same = pb.finish().unwrap();
        let m = render(&same, Rule::NonZero, 8, 8);
        assert_eq!(m.data()[3 * 8 + 3], 255);
        // ... and drops out under even-odd.
        let m = render(&same, Rule::EvenOdd, 8, 8);
        assert_eq!(m.data()[3 * 8 + 3], 0);
        assert_eq!(m.data()[8 + 1], 255);

        // Opposite-wound overlap cancels under nonzero.
        let mut pb = PathBuilder::new();
        pb.push_rect(Rect::from_xywh(0.0, 0.0, 6.0, 6.0).unwrap());
        pb.move_to(2.0, 2.0);
        pb.line_to(2.0, 8.0);
        pb.line_to(8.0, 8.0);
        pb.line_to(8.0, 2.0);
        pb.close();
        let m = render(&pb.finish().unwrap(), Rule::NonZero, 8, 8);
        assert_eq!(m.data()[3 * 8 + 3], 0);
        assert_eq!(m.data()[8 + 1], 255);
        assert_eq!(m.data()[7 * 8 + 7], 255);
    }

    #[test]
    fn half_pixel_edges_and_off_canvas_parts() {
        // Spans x -5 .. 2.5: the part off the left edge still fills.
        let m = render(&rect(-5.0, 0.0, 7.5, 2.0), Rule::NonZero, 4, 2);
        assert_eq!(&m.data()[..4], &[255, 255, 128, 0]);
    }

    #[test]
    fn circle_area_and_banding() {
        // A disc big enough to need several bands on a wide canvas.
        let r = 300.0;
        let pb = PathBuilder::from_circle(400.0, 400.0, r).unwrap();
        let m = render(&pb, Rule::NonZero, 2000, 800);
        let total: f64 = m.data().iter().map(|&v| v as f64 / 255.0).sum();
        let expected = std::f64::consts::PI * (r as f64) * (r as f64);
        assert!(
            (total / expected - 1.0).abs() < 0.002,
            "{total} vs {expected}"
        );
    }

    #[test]
    fn big_shapes_become_few_runs() {
        let mut m = Mask::new(90, 70).unwrap();
        let runs = rasterize(&rect(2.5, 3.5, 80.0, 60.0), Rule::NonZero, &mut m, None);
        assert!(
            runs.len() <= 6,
            "{} runs for a rectangle: {runs:?}",
            runs.len()
        );
        assert!(runs.iter().any(|r| r.solid));
        let disc = PathBuilder::from_circle(40.0, 30.0, 25.3).unwrap();
        let runs = rasterize(&disc, Rule::NonZero, &mut m, None);
        assert!(runs.len() < 200, "{} runs for a disc", runs.len());
        let total: f64 = render(&disc, Rule::NonZero, 90, 70)
            .data()
            .iter()
            .map(|&v| v as f64 / 255.0)
            .sum();
        let expected = std::f64::consts::PI * 25.3f64 * 25.3;
        assert!(
            (total / expected - 1.0).abs() < 0.003,
            "{total} vs {expected}"
        );
    }

    #[test]
    fn many_spans_per_row_merge_cleanly() {
        // One path, 300 slanted 0.3 px hatch lines plus solid blocks that
        // come and go row by row: the merge walk must pair spans exactly.
        let mut pb = PathBuilder::new();
        for i in 0..300 {
            let x = i as f32 * 2.0 + 0.4;
            pb.move_to(x, 0.0);
            pb.line_to(x + 0.3, 0.0);
            pb.line_to(x + 0.3 + 0.01 * i as f32, 100.0);
            pb.line_to(x + 0.01 * i as f32, 100.0);
            pb.close();
        }
        for k in 0..10 {
            pb.push_rect(Rect::from_xywh(k as f32 * 60.0, k as f32 * 9.0, 40.0, 30.0).unwrap());
        }
        let path = pb.finish().unwrap();
        let m = render(&path, Rule::NonZero, 620, 100);
        let total: f64 = m.data().iter().map(|&v| v as f64 / 255.0).sum();
        // Hatch area 300 * 30 plus 10 blocks of 1200, less their overlap
        // (each block covers 20 lines over its 30 rows): within a few percent.
        let expected = 300.0 * 30.0 + 10.0 * 1200.0 - 10.0 * 20.0 * 0.3 * 30.0;
        assert!(
            (total / expected - 1.0).abs() < 0.03,
            "{total} vs {expected}"
        );
    }

    #[test]
    fn clip_scales_coverage() {
        let mut clip = Mask::new(20, 1).unwrap();
        clip.data_mut().fill(255);
        clip.data_mut()[..4].copy_from_slice(&[255, 128, 0, 255]);
        let m = render_clipped(
            &rect(0.0, 0.0, 20.0, 1.0),
            Rule::NonZero,
            20,
            1,
            Some(&clip),
        );
        assert_eq!(m.data(), clip.data());
    }

    /// The band walk (#1188) gives an edge to every band `accumulate`
    /// adds anything to it in: a superset, so each band sums the same areas
    /// in the same order as when every edge visited every band. Edges with
    /// ends on, just off and between band boundaries, reversed, outside the
    /// rows, and not finite in y.
    #[test]
    fn the_band_walk_covers_every_band_an_edge_reaches() {
        let (band, h, w) = (7usize, 50usize, 16usize);
        let stride = w + 2;
        let ys = [
            -3.0f32,
            -0.0,
            0.0,
            0.25,
            6.999,
            7.0,
            7.0001,
            13.5,
            14.0,
            20.9999,
            21.0,
            48.0,
            49.5,
            50.0,
            51.0,
            f32::NAN,
            f32::INFINITY,
            f32::NEG_INFINITY,
        ];
        let mut lines = Vec::new();
        for &a in &ys {
            for &b in &ys {
                if a != b {
                    lines.push(Line {
                        x0: 1.5,
                        y0: a,
                        x1: 9.25,
                        y1: b,
                    });
                }
            }
        }
        let mut walk = BandWalk::new(&lines, band, h).expect("several bands");
        let nb = h.div_ceil(band);
        for k in 0..nb {
            let by = k * band;
            let bh = band.min(h - by);
            let listed = walk.band(k).to_vec();
            for (i, l) in lines.iter().enumerate() {
                let mut acc = Acc {
                    vals: vec![0.0; stride * band],
                    hit: vec![false; stride * band],
                    list: Vec::new(),
                };
                accumulate(&mut acc, stride, by, bh, l);
                if !acc.list.is_empty() {
                    assert!(
                        listed.contains(&(i as u32)),
                        "band {k} misses edge y {} .. {}",
                        l.y0,
                        l.y1
                    );
                }
            }
            assert!(
                listed.windows(2).all(|p| p[0] < p[1]),
                "band {k} keeps edge order"
            );
        }
        assert!(BandWalk::new(&lines, h, h).is_none(), "one band: no walk");
    }

    /// #1188: the limited body (band walk, polls) and the unlimited one
    /// (every edge visits every band) give the same runs and the same mask
    /// bytes, on a canvas of many bands: edges that start, end and turn on
    /// band boundaries, edges far off the canvas, tall and short curves,
    /// both fill rules, with and without a clip. (Coordinates that are not
    /// finite never get here: tiny-skia refuses to build such a path.)
    #[test]
    fn the_band_walk_paints_exactly_what_every_band_visiting_every_edge_does() {
        let (w, h) = (1200u32, 900u32);
        let band = BAND_FLOATS / (w as usize + 2);
        assert!((h as usize).div_ceil(band) > 4, "several bands");
        let b = band as f32;
        let mut pb = PathBuilder::new();
        // Zigzags whose corners sit on, just above and just below band edges.
        for (k, dy) in [0.0f32, -0.001, 0.001, 0.5].into_iter().enumerate() {
            let x = 50.0 + 250.0 * k as f32;
            pb.move_to(x, 0.0);
            for i in 1..=(h as usize / band) {
                let xi = x + if i % 2 == 0 { 0.0 } else { 120.0 };
                pb.line_to(xi, i as f32 * b + dy);
            }
            pb.line_to(x, h as f32);
            pb.close();
        }
        // Huge edges far off the canvas, and curves of every height.
        pb.move_to(-1e30, -1e30);
        pb.line_to(1e30, 450.0);
        pb.line_to(600.0, 1e30);
        pb.close();
        for i in 0..40 {
            let f = i as f32;
            pb.move_to(30.0 + f * 28.0, 10.0 + f * 21.0);
            pb.cubic_to(
                900.0 - f * 5.0,
                f * 3.0,
                -200.0 + f * 9.0,
                880.0 - f,
                600.0,
                5.0 + f * 7.0,
            );
            pb.close();
        }
        // Thin slivers straddling band edges.
        for i in 1..5 {
            let y = i as f32 * b;
            pb.push_rect(Rect::from_xywh(5.0, y - 0.3, 1100.0, 0.6).unwrap());
        }
        let path = pb.finish().unwrap();
        let mut clip = Mask::new(w, h).unwrap();
        for (i, v) in clip.data_mut().iter_mut().enumerate() {
            *v = (i * 37 % 256) as u8;
        }
        let probe = LimitProbe {
            steps_left: Some(u64::MAX),
            deadline_ns: None,
            memory: crate::limits::MemBudget::NONE,
        };
        let mut kept = Vec::new();
        flatten(&path, 0.0, 0.0, &std::cell::Cell::new(false), |l| {
            push_clipped(&mut kept, l, w as f32, h as f32)
        });
        assert!(kept.len() > 3000, "{} edges", kept.len());
        for rule in [Rule::NonZero, Rule::EvenOdd] {
            for c in [None, Some(&clip)] {
                let mut a = Mask::new(w, h).unwrap();
                let mut z = Mask::new(w, h).unwrap();
                let (ra, wa) =
                    rasterize_body::<true>(&path, rule, &mut a, c, &probe, Stream::Never).unwrap();
                let (rz, _) =
                    rasterize_body::<false>(&path, rule, &mut z, c, &probe, Stream::Never).unwrap();
                assert_eq!(ra, rz, "{rule:?} clip {}", c.is_some());
                for r in &ra {
                    for y in r.rect.y0..r.rect.y1 {
                        let row = (y * w) as usize;
                        let span = row + r.rect.x0 as usize..row + r.rect.x1 as usize;
                        if !r.solid {
                            assert_eq!(a.data()[span.clone()], z.data()[span], "row {y}");
                        }
                    }
                }
                assert!(wa > 0);
                // #1235: the edges laid into one page-sized accumulator, from
                // the first edge, from the 500th, and from the last few
                // (the edges kept so far are laid first): the same runs, the
                // same mask bytes, the same work.
                // (The path keeps well over 1500 edges: asserted above.)
                for at in [0, 1, 500, 1500] {
                    let mut m = Mask::new(w, h).unwrap();
                    let (rm, wm) =
                        rasterize_body::<true>(&path, rule, &mut m, c, &probe, Stream::At(at))
                            .unwrap();
                    assert_eq!(rm, ra, "{rule:?} streamed at {at}");
                    assert_eq!(wm, wa, "{rule:?} streamed at {at}: the work");
                    assert!(m.data() == a.data(), "{rule:?} streamed at {at}: the mask");
                }
            }
        }
    }
}
