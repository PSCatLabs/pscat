//! Paint recording (#1738): the device-space marks a procedure makes, kept
//! so a host can paint them again on a later frame without running the
//! procedure, through the same rasteriser and so to the same pixels.
//!
//! While a [`Recorder`] is open, every `fill` and `stroke` (the
//! [`Gfx::fill_limited`] and [`Gfx::stroke_limited_in`] entry points, so
//! `eofill`, `rectfill` and `rectstroke` too) is painted as usual and also
//! kept as a [`RecMark`]: what kind of mark it was, a copy of the graphics
//! state it was painted under (its device-space path, CTM, colour, alpha,
//! blend, line parameters), and the clip links the procedure added on top of
//! the clip in force when the recording began (the *base* clip). A copy
//! keeps no clip mask, only paths.
//!
//! A replay ([`Gfx::replay_mark`]) puts each mark's state back with, in
//! place of its clip, the clip in force now with the mark's own links
//! intersected onto it, link by link, in the order the program took them
//! (`Gfx::clip_onto`, `clip`'s own arithmetic), and runs the same
//! `fill_limited_now` or `stroke_limited_now` the program's operator ran.
//! The pixels are therefore those of the procedure run again under the
//! clip in force now. Everything that would break that is refused
//! ([`Refusal`]); the recording still paints normally, only its end fails.
//!
//! The design and its rules are in `notes/1738-paint-recording.md`.

use std::collections::HashMap;
use std::rc::Rc;

use super::{ClipNode, ClipState, FillRule, Gfx, GraphicsState};
use crate::error::PsError;
use crate::host::PaintRecordError;

/// Recording ids, never reused, so a stamp left on a state by an earlier
/// recording never matches a later one. 0 is "no recording".
static NEXT_ID: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);

/// Why a recording cannot be replayed faithfully: the first thing the
/// procedure did that a replay could not reproduce.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Refusal {
    /// A mark other than a fill or a stroke: a glyph, an image, `shfill`,
    /// a host raster.
    OtherPainting,
    /// A fill or stroke in a pattern colour.
    PatternColour,
    /// A pattern's `PaintProc` began.
    Pattern,
    /// The clip was set to something other than the base clip plus the
    /// procedure's own clips (`initclip`, `cliprestore` of an older clip).
    ClipReset(&'static str),
    /// The procedure read the clip, so its marks may depend on it.
    ClipRead(&'static str),
    /// The graphics state was replaced by one from before the recording.
    StateFromBefore,
    /// A mark was painted under a clip that does not grow from the base.
    ClipNotLocal,
    /// The page device changed.
    Device,
    /// A transparency group began or ended.
    Group,
    /// The page or canvas changed by other means.
    Page(&'static str),
    /// `hitregion` tagged a region.
    HitRegion,
    /// A recording was replayed inside this one.
    Replay,
}

impl Refusal {
    pub(crate) fn reason(self) -> &'static str {
        match self {
            Refusal::OtherPainting => {
                "the procedure painted something other than a fill or a stroke \
                 (text, an image, shfill or a host raster)"
            }
            Refusal::PatternColour => "the procedure filled or stroked in a pattern colour",
            Refusal::Pattern => "the procedure ran a pattern's PaintProc",
            Refusal::ClipReset("initclip") => "the procedure used initclip",
            Refusal::ClipReset(_) => "the procedure restored a clip saved before the recording",
            Refusal::ClipRead("clippath") => "the procedure read the clip with clippath",
            Refusal::ClipRead(_) => {
                "the procedure compared the clip with a gstate made before the recording"
            }
            Refusal::StateFromBefore => {
                "the procedure put back a graphics state from before the recording \
                 (grestore or restore out of its level, setgstate, initgraphics)"
            }
            Refusal::ClipNotLocal => {
                "the procedure painted under a clip that is not the recording's clip \
                 plus its own clips"
            }
            Refusal::Device => "the procedure changed the page device",
            Refusal::Group => "the procedure began or ended a transparency group",
            Refusal::Page("showpage") => "the procedure ran showpage",
            Refusal::Page("copypage") => "the procedure ran copypage",
            Refusal::Page("erasepage") => "the procedure ran erasepage",
            Refusal::Page(_) => "the canvas was exchanged or its fill shadow dropped",
            Refusal::HitRegion => "the procedure tagged a hit region",
            Refusal::Replay => "a recording was replayed inside the recording",
        }
    }
}

/// What kind of mark a [`RecMark`] is.
#[derive(Clone, Copy)]
pub(crate) enum Mark {
    Fill(FillRule),
    /// A stroke, with the stroker's group size it was painted with.
    Stroke(u64),
}

/// One recorded mark.
pub(crate) struct RecMark {
    kind: Mark,
    /// The state it was painted under, without its clip
    /// ([`strip_for_mark`]).
    state: GraphicsState,
    /// The clip links the procedure added on top of the base clip, oldest
    /// first.
    links: Vec<Link>,
}

/// One clip the procedure set: the program's own chain node (shared, not
/// copied) and the coverage of its path alone, kept when it was made.
pub(crate) struct Link {
    node: Rc<ClipNode>,
    coverage: Option<Rc<LinkCoverage>>,
}

/// The coverage a clip path alone gives (`Gfx::clip_coverage`'s mask,
/// before the product with the clip below it), kept row by row from each
/// row's first to its last covered pixel. It does not depend on the clip
/// the path was intersected onto, so a replay under another clip multiplies
/// it onto that clip and gets the mask `clip` would make there, without
/// rasterising the path again (90% of replaying a chalk stroke otherwise:
/// its catch is a clip of thousands of ellipses).
pub(crate) struct LinkCoverage {
    width: u32,
    height: u32,
    /// The first row with any coverage; `spans[i]` is row `y0 + i`.
    y0: u32,
    /// Each row's covered columns `[x0, x1)` (empty for a row with none),
    /// and where its bytes start in `data`.
    spans: Vec<(u32, u32, usize)>,
    data: Vec<u8>,
}

impl LinkCoverage {
    /// Keep `mask`'s coverage, if the memory limit allows the copy (else
    /// `None`: the replay rasterises the path instead).
    pub(crate) fn of(
        mask: &tiny_skia::Mask,
        probe: &crate::limits::LimitProbe,
    ) -> Option<LinkCoverage> {
        let (w, h) = (mask.width() as usize, mask.height() as usize);
        let rows = mask.data().chunks_exact(w.max(1));
        let mut first = None;
        let mut last = 0usize;
        let mut total = 0usize;
        for (y, row) in rows.clone().enumerate().take(h) {
            if let Some(x0) = super::first_nonzero(row) {
                let x1 = super::last_nonzero(row).unwrap_or(x0) + 1;
                total += x1 - x0;
                first.get_or_insert(y);
                last = y + 1;
            }
        }
        let y0 = first.unwrap_or(0);
        let count = last.saturating_sub(y0);
        let bytes = count
            .saturating_mul(std::mem::size_of::<(u32, u32, usize)>())
            .saturating_add(total);
        probe.check_alloc(bytes).ok()?;
        // alloc-checked: both buffers are held to the cap just above.
        let mut spans = Vec::with_capacity(count);
        let mut data = Vec::with_capacity(total);
        for row in rows.skip(y0).take(count) {
            match super::first_nonzero(row) {
                Some(x0) => {
                    let x1 = super::last_nonzero(row).unwrap_or(x0) + 1;
                    spans.push((x0 as u32, x1 as u32, data.len()));
                    data.extend_from_slice(&row[x0..x1]);
                }
                None => spans.push((0, 0, data.len())),
            }
        }
        Some(LinkCoverage {
            width: mask.width(),
            height: mask.height(),
            y0: y0 as u32,
            spans,
            data,
        })
    }

    /// The heap it holds.
    pub(crate) fn bytes(&self) -> usize {
        self.spans
            .len()
            .saturating_mul(std::mem::size_of::<(u32, u32, usize)>())
            .saturating_add(self.data.len())
    }

    /// The mask `clip` makes of this coverage under `below`: the coverage
    /// times the clip's, `/255` (`Gfx::multiply_clip`'s arithmetic), and 0
    /// wherever the coverage is. `None` if the mask cannot be made. Also
    /// the work, a unit per covered pixel and per row.
    fn mask_onto(&self, below: Option<&ClipState>) -> Option<(tiny_skia::Mask, u64)> {
        let mut mask = tiny_skia::Mask::new(self.width, self.height)?;
        let w = self.width as usize;
        let below = below.map(|c| c.mask.data());
        let out = mask.data_mut();
        for (i, &(x0, x1, at)) in self.spans.iter().enumerate() {
            let start = (self.y0 as usize + i) * w;
            let (x0, x1) = (x0 as usize, x1 as usize);
            let src = &self.data[at..at + (x1 - x0)];
            let dst = &mut out[start + x0..start + x1];
            match below {
                Some(b) => {
                    for ((d, &c), &p) in dst.iter_mut().zip(src).zip(&b[start + x0..start + x1]) {
                        *d = ((u16::from(c) * u16::from(p)) / 255) as u8;
                    }
                }
                None => dst.copy_from_slice(src),
            }
        }
        let work = (self.data.len() as u64).saturating_add(self.spans.len() as u64);
        Some((mask, work))
    }
}

/// A finished recording, as [`crate::host::PaintRecording`] holds it.
pub(crate) struct Recording {
    /// The graphics state the procedure inherited (path included, clip
    /// not), which a replay requires again.
    base: GraphicsState,
    base_font: Option<FontKey>,
    /// Whether the procedure read the font; if not, any font will do.
    font_read: bool,
    /// Whether it read the colour space; if not, any of the same kind will.
    space_read: bool,
    /// Whether it read the colour as CMYK.
    cmyk_read: bool,
    base_inks: Inks,
    marks: Vec<RecMark>,
    /// The heap the marks hold, as charged when they were made.
    bytes: usize,
}

impl Recording {
    pub(crate) fn mark_count(&self) -> usize {
        self.marks.len()
    }

    pub(crate) fn bytes(&self) -> usize {
        self.bytes
    }
}

/// An open recording.
pub(crate) struct Recorder {
    id: u64,
    base: GraphicsState,
    base_font: Option<FontKey>,
    base_clip: Option<Rc<ClipNode>>,
    /// The `gsave` depth the recording began at.
    base_depth: usize,
    /// The `clipsave` entries the recording's own level held when it began.
    base_clip_stack: usize,
    marks: Vec<RecMark>,
    /// Every clip made during the recording, by its node's address (the
    /// node is held, so the address is not reused), with the coverage kept
    /// for it (`None` when the memory cap refused the copy).
    made_clips: MadeClips,
    bytes: usize,
    refused: Option<Refusal>,
    /// A recorded mark is painting now: its `prepare_paint` is its own.
    in_mark: bool,
    /// The procedure read the current font (`show`'s machinery, `charpath`,
    /// `stringwidth`, `currentfont`): a replay then needs the same font.
    font_read: std::cell::Cell<bool>,
    /// The procedure read the colour space (`setcolor`, `currentcolor`,
    /// `currentcolorspace`): a replay then needs the very same space.
    space_read: std::cell::Cell<bool>,
    /// The procedure read the colour as CMYK (`currentcmykcolor`), which
    /// goes through black generation and undercolor removal.
    cmyk_read: std::cell::Cell<bool>,
    /// The `clipsave` entries of the recording's level when it began, by
    /// identity: a procedure must leave them as they were.
    base_clip_saves: Vec<Option<Rc<ClipNode>>>,
    base_inks: Inks,
}

/// What the inherited state does to colour beyond its value: whether the
/// colour marks at all (a Separation `/None`, an Indexed space over one),
/// and the black generation and undercolor removal `currentcmykcolor` goes
/// through.
pub(crate) struct Inks {
    marks_nothing: bool,
    black_generation: Option<Rc<crate::transfer::Table>>,
    undercolor_removal: Option<Rc<crate::transfer::Table>>,
}

impl Inks {
    fn of(g: &Gfx) -> Inks {
        Inks {
            marks_nothing: g.marks_nothing(),
            black_generation: g.state.black_generation.clone(),
            undercolor_removal: g.state.undercolor_removal.clone(),
        }
    }
}

impl Recorder {
    pub(crate) fn in_mark(&self) -> bool {
        self.in_mark
    }
}

/// The clip masks a replay has made, for the links of the mark it painted
/// last, oldest first: the next mark shares the masks of the links it has
/// in common with it (a catch's clip under all its fills), and the rest are
/// dropped, so a replay holds no more masks than one clip chain is long.
#[derive(Default)]
pub(crate) struct ReplayClips {
    made: Vec<(Rc<ClipNode>, ClipState)>,
}

/// A copy of `state` for a mark or a recording's base: no clip, no
/// `clipsave` entries, no stamp, and none of what painting a fill or
/// stroke never reads but which would keep program objects alive in the
/// host's hands (the font, the colour rendering dictionary, black
/// generation, undercolor removal, the halftone). The current path is kept:
/// it is what the mark paints. Keeps `colorspace` (a Separation `/None`
/// marks nothing) and `transfer` (it drives the colour).
fn strip_for_mark(state: &GraphicsState) -> GraphicsState {
    let mut s = state.clone();
    s.clip = None;
    s.clip_stack = Vec::new();
    s.rec_stamp = 0;
    s.font = None;
    s.color_rendering = None;
    s.black_generation = None;
    s.undercolor_removal = None;
    s.halftone = None;
    s
}

/// The first painting difference between two states, by name, ignoring the
/// clip (a replay brings its own) and what painting a fill or stroke never
/// reads. Every field is named, so a new one fails to build here until it
/// is classed.
fn first_difference(a: &GraphicsState, b: &GraphicsState) -> Option<&'static str> {
    let GraphicsState {
        ctm,
        rgb,
        cmyk,
        ink,
        spot,
        devn,
        stroke_adjust,
        overprint,
        transfer,
        // Not painted with: they apply where a colour is read back as CMYK
        // (#1269), and nothing paints through the halftone (#1268) or the
        // colour rendering dictionary (#1274).
        black_generation: _,
        undercolor_removal: _,
        color_rendering: _,
        halftone: _,
        smoothness,
        alpha,
        blend,
        colorspace,
        line_width,
        flatness,
        line_cap,
        line_join,
        miter_limit,
        dash,
        // Compared apart ([`FontKey`]): a recording keeps no font.
        font: _,
        path,
        clip: _,
        clip_stack: _,
        null_device,
        device,
        pattern,
        rec_stamp: _,
    } = a;
    let checks: [(&'static str, bool); 21] = [
        ("the CTM", *ctm == b.ctm),
        (
            "the colour",
            *rgb == b.rgb && *cmyk == b.cmyk && *ink == b.ink,
        ),
        ("the colour", *spot == b.spot),
        (
            "the colour",
            match (devn, &b.devn) {
                (None, None) => true,
                (Some(x), Some(y)) => x[..] == y[..],
                _ => false,
            },
        ),
        ("the stroke adjustment", *stroke_adjust == b.stroke_adjust),
        ("the overprint flag", *overprint == b.overprint),
        ("the transfer function", same_rc(transfer, &b.transfer)),
        ("the smoothness", *smoothness == b.smoothness),
        ("the alpha", *alpha == b.alpha),
        ("the blend mode", *blend == b.blend),
        (
            "the colour space",
            std::mem::discriminant(colorspace) == std::mem::discriminant(&b.colorspace),
        ),
        ("the line width", *line_width == b.line_width),
        ("the flatness", *flatness == b.flatness),
        ("the line cap", *line_cap == b.line_cap),
        ("the line join", *line_join == b.line_join),
        ("the miter limit", *miter_limit == b.miter_limit),
        ("the dash", *dash == b.dash),
        ("the current path", *path == b.path),
        ("the null device", *null_device == b.null_device),
        (
            "the page device",
            Rc::ptr_eq(device, &b.device) || **device == *b.device,
        ),
        (
            "the pattern colour",
            pattern.is_none() && b.pattern.is_none(),
        ),
    ];
    checks.iter().find(|(_, same)| !same).map(|(what, _)| *what)
}

/// Which font was current, without keeping it alive: a weak pointer to its
/// dictionary (which keeps the address from being reused while it lives),
/// its id and its matrix. The procedure may have read it (`charpath`, glyph
/// widths), so a replay asks for the same one.
pub(crate) struct FontKey {
    dict: std::rc::Weak<std::cell::RefCell<crate::object::Dict>>,
    fid: i64,
    matrix: [f64; 6],
}

impl FontKey {
    fn of(state: &GraphicsState) -> Option<FontKey> {
        state.font.as_ref().map(|f| FontKey {
            dict: Rc::downgrade(&f.dict),
            fid: f.fid,
            matrix: f.matrix,
        })
    }

    /// Whether `state`'s font is the one `key` names.
    fn matches(key: &Option<FontKey>, state: &GraphicsState) -> bool {
        match (key, &state.font) {
            (None, None) => true,
            (Some(k), Some(f)) => {
                std::rc::Weak::as_ptr(&k.dict) == Rc::as_ptr(&f.dict)
                    && k.fid == f.fid
                    && k.matrix == f.matrix
            }
            _ => false,
        }
    }
}

/// The `clipsave` entries of `state`'s level, by chain identity (compared
/// by node address, the nodes held alive).
fn clip_saves(state: &GraphicsState) -> Vec<Option<Rc<ClipNode>>> {
    // A short list of pointers, its length the program's own clipsaves.
    state
        .clip_stack
        .iter()
        .map(|c| c.as_ref().map(|c| c.node.clone()))
        .collect()
}

/// Whether `state`'s level holds exactly the `clipsave` entries `saves`.
fn same_clip_saves(state: &GraphicsState, saves: &[Option<Rc<ClipNode>>]) -> bool {
    state.clip_stack.len() == saves.len()
        && state
            .clip_stack
            .iter()
            .zip(saves)
            .all(|(c, s)| match (c, s) {
                (None, None) => true,
                (Some(c), Some(s)) => Rc::ptr_eq(&c.node, s),
                _ => false,
            })
}

/// Whether two colour spaces are the very same one: the device spaces by
/// kind, the others by the shared tables and transforms they were made with
/// (a new `setcolorspace` makes new ones). A Separation or a pattern space is
/// never taken as the same: it is compared by objects a recording cannot hold.
fn same_space(a: &super::ColorSpace, b: &super::ColorSpace) -> bool {
    use super::ColorSpace as C;
    match (a, b) {
        (C::Gray, C::Gray) | (C::Rgb, C::Rgb) | (C::Cmyk, C::Cmyk) => true,
        (C::Indexed { table: x, .. }, C::Indexed { table: y, .. }) => Rc::ptr_eq(x, y),
        (C::DeviceN { dn: x, .. }, C::DeviceN { dn: y, .. }) => Rc::ptr_eq(x, y),
        (C::Cie { space: x, .. }, C::Cie { space: y, .. }) => Rc::ptr_eq(x, y),
        _ => false,
    }
}

/// Both `None`, or the very same object.
fn same_rc<T: ?Sized>(x: &Option<Rc<T>>, y: &Option<Rc<T>>) -> bool {
    match (x, y) {
        (None, None) => true,
        (Some(x), Some(y)) => Rc::ptr_eq(x, y),
        _ => false,
    }
}

/// The clips a recording saw made, by node address.
type MadeClips = HashMap<*const ClipNode, (Rc<ClipNode>, Option<Rc<LinkCoverage>>)>;

/// How many links `state`'s clip adds on top of `base`, or `None` when its
/// chain does not grow from `base` by clips made during the recording
/// (`made`): a link from before it (a chain put back from older state)
/// is not the procedure's own, whatever the base.
fn local_link_count(
    state: &GraphicsState,
    base: Option<&Rc<ClipNode>>,
    made: &MadeClips,
) -> Option<usize> {
    let mut n = 0usize;
    let mut node = state.clip.as_ref().map(|c| &c.node);
    loop {
        match (node, base) {
            (Some(l), Some(b)) if Rc::ptr_eq(l, b) => return Some(n),
            (None, None) => return Some(n),
            (None, Some(_)) => return None,
            (Some(l), _) => {
                if !made.contains_key(&Rc::as_ptr(l)) {
                    return None;
                }
                n += 1;
                node = l.parent.as_ref();
            }
        }
    }
}

/// The newest `count` links of `state`'s clip, oldest first, each with the
/// coverage kept for it.
fn local_links(state: &GraphicsState, count: usize, made: &MadeClips) -> Vec<Link> {
    // alloc-checked: `record_mark` holds `count` links to the cap first.
    let mut links = Vec::with_capacity(count);
    let mut node = state.clip.as_ref().map(|c| &c.node);
    while links.len() < count {
        let Some(l) = node else { break };
        let coverage = made.get(&Rc::as_ptr(l)).and_then(|(_, c)| c.clone());
        links.push(Link {
            node: l.clone(),
            coverage,
        });
        node = l.parent.as_ref();
    }
    links.reverse();
    links
}

impl Gfx {
    /// Note that the open recording, if any, cannot be replayed. The first
    /// reason is the one reported.
    pub(crate) fn refuse_recording(&mut self, why: Refusal) {
        if let Some(r) = &mut self.recorder
            && r.refused.is_none()
        {
            r.refused = Some(why);
        }
    }

    /// `cliprestore` while recording: at the recording's own level, an
    /// entry `clipsave` made before the recording (or, with none, the clip
    /// the level started with) is a clip the procedure did not make.
    pub(crate) fn recording_cliprestore(&mut self) {
        if let Some(r) = &self.recorder
            && self.saved.len() <= r.base_depth
            && self.state.clip_stack.len() <= r.base_clip_stack
        {
            self.refuse_recording(Refusal::ClipReset("cliprestore"));
        }
    }

    /// Note the clip `node` the procedure just made, with its coverage kept
    /// for a replay (`None` if the memory cap refused the copy).
    pub(crate) fn note_recorded_clip(
        &mut self,
        node: &Rc<ClipNode>,
        coverage: Option<LinkCoverage>,
    ) {
        if let Some(r) = &mut self.recorder {
            let coverage = coverage.map(|c| {
                r.bytes = r.bytes.saturating_add(c.bytes());
                Rc::new(c)
            });
            // A table entry is a few words: not worth a look at the cap.
            r.made_clips
                .insert(Rc::as_ptr(node), (node.clone(), coverage));
        }
    }

    /// The program read the current font (`show`'s machinery, `charpath`,
    /// `stringwidth`, `currentfont`): a recording open now then needs the
    /// same font again to be replayed.
    pub(crate) fn note_font_read(&self) {
        if let Some(r) = &self.recorder {
            r.font_read.set(true);
        }
    }

    /// The program read the colour as CMYK (`currentcmykcolor`), through
    /// black generation and undercolor removal: a recording open now then
    /// needs the same two functions again to be replayed.
    pub(crate) fn note_cmyk_read(&self) {
        if let Some(r) = &self.recorder {
            r.cmyk_read.set(true);
        }
    }

    /// The program read the colour space (`setcolor` takes its operands in
    /// it, `currentcolor` and `currentcolorspace` hand it back): a
    /// recording open now then needs the same space again to be replayed.
    pub(crate) fn note_colour_space_read(&self) {
        if let Some(r) = &self.recorder {
            r.space_read.set(true);
        }
    }

    /// `.sameclip` while recording: comparing the clip with a gstate the
    /// recording did not make reads the clip the recording began under.
    pub(crate) fn recording_sameclip(&mut self, other: &GraphicsState) {
        if let Some(r) = &self.recorder
            && other.rec_stamp != r.id
        {
            self.refuse_recording(Refusal::ClipRead(".sameclip"));
        }
    }

    /// Open a recording on the state in force now (its base).
    pub(crate) fn begin_recording(
        &mut self,
        probe: &crate::limits::LimitProbe,
    ) -> Result<(), PaintRecordError> {
        if self.recorder.is_some() {
            return Err(PaintRecordError::AlreadyRecording);
        }
        if self.svg.is_some() || self.pdf.is_some() {
            return Err(PaintRecordError::Unrecordable(
                "paint is recorded for the raster only, and SVG or PDF output is on",
            ));
        }
        if !self.captures.is_empty() {
            return Err(PaintRecordError::Unrecordable(
                "a pattern's PaintProc is running",
            ));
        }
        let bytes = self.state.copy_bytes();
        probe.check_alloc(bytes).map_err(PaintRecordError::Limit)?;
        // alloc-checked: the base copy is held to the cap just above.
        let base = strip_for_mark(&self.state);
        let id = NEXT_ID.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        self.state.rec_stamp = id;
        self.recorder = Some(Box::new(Recorder {
            id,
            base,
            base_font: FontKey::of(&self.state),
            base_clip: self.state.clip.as_ref().map(|c| c.node.clone()),
            base_depth: self.saved.len(),
            base_clip_stack: self.state.clip_stack.len(),
            marks: Vec::new(),
            made_clips: HashMap::new(),
            bytes,
            refused: None,
            in_mark: false,
            font_read: std::cell::Cell::new(false),
            space_read: std::cell::Cell::new(false),
            cmyk_read: std::cell::Cell::new(false),
            base_inks: Inks::of(self),
            base_clip_saves: clip_saves(&self.state),
        }));
        Ok(())
    }

    /// Close the open recording and hand it over, or say why it cannot be
    /// replayed. Either way no recording is open after it.
    pub(crate) fn end_recording(&mut self) -> Result<Recording, PaintRecordError> {
        let r = self.recorder.take().ok_or(PaintRecordError::NotRecording)?;
        if let Some(why) = r.refused {
            return Err(PaintRecordError::Unrecordable(why.reason()));
        }
        if self.state.rec_stamp != r.id {
            return Err(PaintRecordError::Unrecordable(
                Refusal::StateFromBefore.reason(),
            ));
        }
        let same_clip = match (&self.state.clip, &r.base_clip) {
            (None, None) => true,
            (Some(c), Some(b)) => Rc::ptr_eq(&c.node, b),
            _ => false,
        };
        if self.saved.len() != r.base_depth
            || !same_clip
            || !same_clip_saves(&self.state, &r.base_clip_saves)
            || first_difference(&self.state, &r.base).is_some()
            || !same_space(&self.state.colorspace, &r.base.colorspace)
            || !FontKey::matches(&r.base_font, &self.state)
        {
            return Err(PaintRecordError::Unrecordable(
                "the procedure left the graphics state changed (wrap it in gsave ... grestore)",
            ));
        }
        Ok(Recording {
            base: r.base,
            base_font: r.base_font,
            font_read: r.font_read.get(),
            space_read: r.space_read.get(),
            cmyk_read: r.cmyk_read.get(),
            base_inks: r.base_inks,
            marks: r.marks,
            bytes: r.bytes,
        })
    }

    /// A fill or stroke while recording: painted as always, and kept.
    pub(super) fn record_mark(
        &mut self,
        kind: Mark,
        probe: &crate::limits::LimitProbe,
    ) -> Result<u64, PsError> {
        let paint = |g: &mut Gfx| match kind {
            Mark::Fill(rule) => g.fill_limited_now(rule, probe),
            Mark::Stroke(units) => g.stroke_limited_now(probe, units),
        };
        // A mark that paints nothing needs no replay: the null device, a
        // metrics-only glyph procedure, the null pattern or a Separation
        // `/None` colour. `paint` still consumes the path.
        if self.painting_off() || self.ink().is_none() {
            return paint(self);
        }
        let Some(r) = self.recorder.as_ref() else {
            return paint(self);
        };
        let refusal = if self.glyph_procs_open > 0 {
            // A Type 3 glyph's own fills: the text is not recorded.
            Some(Refusal::OtherPainting)
        } else if self.state.rec_stamp != r.id {
            Some(Refusal::StateFromBefore)
        } else if self.state.pattern.is_some() {
            Some(Refusal::PatternColour)
        } else if !(Rc::ptr_eq(&self.state.device, &r.base.device)
            || *self.state.device == *r.base.device)
        {
            Some(Refusal::Device)
        } else {
            None
        };
        let count = match refusal {
            Some(_) => None,
            None => local_link_count(&self.state, r.base_clip.as_ref(), &r.made_clips),
        };
        let refused = r.refused.is_some();
        let Some(count) = count.filter(|_| !refused) else {
            self.refuse_recording(refusal.unwrap_or(Refusal::ClipNotLocal));
            return paint(self);
        };
        let bytes = self
            .state
            .copy_bytes()
            .saturating_add(count.saturating_mul(std::mem::size_of::<Link>()))
            .saturating_add(std::mem::size_of::<RecMark>());
        probe.check_alloc(bytes)?;
        let links = local_links(&self.state, count, &r.made_clips);
        // alloc-checked: the mark's copy is held to the cap just above.
        let state = strip_for_mark(&self.state);
        if let Some(r) = &mut self.recorder {
            r.in_mark = true;
        }
        let done = paint(self);
        if let Some(r) = &mut self.recorder {
            r.in_mark = false;
            if done.is_ok() {
                r.marks.push(RecMark { kind, state, links });
                r.bytes = r.bytes.saturating_add(bytes);
            }
        }
        // The walk over the mark's clip links is charged with the mark: a
        // step a link, as the fill operator charges a step per 1024 units.
        done.map(|work| work.saturating_add((count as u64).saturating_mul(1024)))
    }

    /// Whether `rec` may be replayed on the state in force now: `None`
    /// when it may, else what differs from the state it was recorded
    /// under. The clip is the one thing allowed to differ.
    pub(crate) fn replay_mismatch(&self, rec: &Recording) -> Option<&'static str> {
        if !self.captures.is_empty() {
            return Some("a pattern's PaintProc is running");
        }
        if !(Rc::ptr_eq(&self.device, &rec.base.device) || *self.device == *rec.base.device) {
            return Some("the page device");
        }
        if self.svg.is_some() || self.pdf.is_some() {
            return Some("the output (SVG or PDF is on)");
        }
        if rec.font_read && !FontKey::matches(&rec.base_font, &self.state) {
            return Some("the current font");
        }
        if rec.space_read && !same_space(&self.state.colorspace, &rec.base.colorspace) {
            return Some("the colour space");
        }
        if self.marks_nothing() != rec.base_inks.marks_nothing {
            return Some("the colour space");
        }
        if rec.cmyk_read
            && !(same_rc(
                &self.state.black_generation,
                &rec.base_inks.black_generation,
            ) && same_rc(
                &self.state.undercolor_removal,
                &rec.base_inks.undercolor_removal,
            ))
        {
            return Some("the black generation or undercolor removal");
        }
        first_difference(&self.state, &rec.base)
    }

    /// Paint recorded mark `i` of `rec` under the clip in force now, as the
    /// program painted it. The state in force is put back whatever happens.
    /// Returns the work done, for the caller to charge.
    pub(crate) fn replay_mark(
        &mut self,
        rec: &Recording,
        i: usize,
        clips: &mut ReplayClips,
        probe: &crate::limits::LimitProbe,
    ) -> Result<u64, PsError> {
        let Some(mark) = rec.marks.get(i) else {
            return Ok(0);
        };
        self.refuse_recording(Refusal::Replay);
        let (clip, clip_work) = self.replay_clip(&mark.links, clips, probe)?;
        let bytes = mark.state.copy_bytes();
        probe.check_alloc(bytes)?;
        // alloc-checked: the copy is held to the cap just above.
        let mut state = mark.state.clone();
        state.clip = clip;
        let caller = std::mem::replace(&mut self.state, state);
        let done = match mark.kind {
            Mark::Fill(rule) => self.fill_limited_now(rule, probe),
            Mark::Stroke(units) => self.stroke_limited_now(probe, units),
        };
        self.state = caller;
        Ok(done?.saturating_add(clip_work))
    }

    /// The clip a mark with `links` paints under now: the clip in force with
    /// each link intersected onto it in order, reusing the masks `clips`
    /// made for the previous mark's shared links. The work of the masks made
    /// here comes back with it.
    fn replay_clip(
        &self,
        links: &[Link],
        clips: &mut ReplayClips,
        probe: &crate::limits::LimitProbe,
    ) -> Result<(Option<ClipState>, u64), PsError> {
        let shared = clips
            .made
            .iter()
            .zip(links)
            .take_while(|((made, _), link)| Rc::ptr_eq(made, &link.node))
            .count();
        clips.made.truncate(shared);
        let size = (self.pixmap.width(), self.pixmap.height());
        let mut work = 0u64;
        for link in &links[shared..] {
            let below = match clips.made.last() {
                Some((_, c)) => Some(c),
                None => self.state.clip.as_ref(),
            };
            let mut rest = *probe;
            rest.steps_left = probe.steps_left.map(|s| s.saturating_sub(work / 1024));
            probe.check_alloc((size.0 as usize).saturating_mul(size.1 as usize))?;
            let kept = link
                .coverage
                .as_ref()
                .filter(|c| (c.width, c.height) == size)
                .and_then(|c| c.mask_onto(below));
            let (mask, done) = match kept {
                Some(made) => made,
                None => Self::clip_onto(below, &link.node.path, link.node.rule, size, &rest)?,
            };
            work = work.saturating_add(done);
            probe.check(work / 1024)?;
            // The recorded node stands for the link: nothing a fill or a
            // stroke does reads the chain, only the mask.
            let node = link.node.clone();
            clips.made.push((node.clone(), ClipState::new(mask, node)));
        }
        let clip = match clips.made.last() {
            Some((_, c)) => Some(c.clone()),
            None => self.state.clip.clone(),
        };
        Ok((clip, work))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gfx::PsPath;

    const SIZE: (u32, u32) = (120, 90);

    fn circle(x: f64, y: f64, r: f64) -> PsPath {
        let mut g = Gfx::new(SIZE.0, SIZE.1).expect("canvas");
        g.newpath();
        g.arc(x, y, r, 0.0, 360.0, true).expect("arc");
        g.state.path.clone()
    }

    fn coverage(path: &PsPath) -> tiny_skia::Mask {
        let none = crate::limits::LimitProbe::NONE;
        Gfx::clip_coverage(path, FillRule::Winding, SIZE, &none)
            .expect("coverage")
            .0
    }

    fn clip_of(mask: tiny_skia::Mask, path: PsPath) -> ClipState {
        ClipState::new(
            mask,
            Rc::new(ClipNode {
                path,
                rule: FillRule::Winding,
                parent: None,
            }),
        )
    }

    /// A kept coverage multiplied onto a clip is the mask `clip` makes there,
    /// byte for byte, with no clip below and with an anti-aliased one.
    #[test]
    fn a_kept_coverage_makes_clips_own_mask() {
        let none = crate::limits::LimitProbe::NONE;
        let link = circle(50.3, 40.7, 31.2);
        let below = circle(70.0, 50.0, 28.4);
        let below = clip_of(coverage(&below), below);
        let kept = LinkCoverage::of(&coverage(&link), &none).expect("kept");
        for prev in [None, Some(&below)] {
            let (made, _) = kept.mask_onto(prev).expect("mask");
            let (clip, _) =
                Gfx::clip_onto(prev, &link, FillRule::Winding, SIZE, &none).expect("clip");
            assert_eq!(made.data(), clip.data());
        }
        // An empty coverage keeps nothing and makes an empty mask.
        let blank = tiny_skia::Mask::new(SIZE.0, SIZE.1).expect("mask");
        let empty = LinkCoverage::of(&blank, &none).expect("kept");
        assert_eq!(empty.bytes(), 0);
        let (made, _) = empty.mask_onto(None).expect("mask");
        assert!(made.data().iter().all(|&b| b == 0));
    }

    /// Why a replay keeps the procedure's order of clips: the `/255` product
    /// does not commute in general. Coverage from tiny-skia's 4x4 sampler
    /// comes in levels for which it happens to (multiples of 16, and 255), but
    /// a clip big enough for the polled rasteriser (`crate::coverage`, exact
    /// area) has any level, as here.
    #[test]
    fn the_clip_product_depends_on_its_order() {
        let level = |v: u8| {
            let mut m = tiny_skia::Mask::new(SIZE.0, SIZE.1).expect("mask");
            m.data_mut().fill(v);
            m
        };
        let base = clip_of(level(179), PsPath::default());
        let mut ab = level(128);
        Gfx::multiply_clip(&mut ab, Some(&base));
        let mut ab_then = level(77);
        Gfx::multiply_clip(&mut ab_then, Some(&clip_of(ab, PsPath::default())));
        let mut ba = level(77);
        Gfx::multiply_clip(&mut ba, Some(&base));
        let mut ba_then = level(128);
        Gfx::multiply_clip(&mut ba_then, Some(&clip_of(ba, PsPath::default())));
        assert_eq!((ab_then.data()[0], ba_then.data()[0]), (26, 27));
    }
}
