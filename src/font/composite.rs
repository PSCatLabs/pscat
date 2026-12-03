//! Type 0 fonts over a CMap (`FMapType` 9, #1657, part 3 of `composefont`,
//! #1272). `docs/dev/FONTS.md`, "Type 0 fonts", has the design;
//! `notes/1657-composefont.md` the Ghostscript 10.07.1 measurements.
//!
//! `show` decodes its string through the font's CMap ([`CMap::decode_next`]),
//! one code a glyph; the code's CID is drawn by the descendant CIDFont it
//! names (`FDepVector`), through [`cidfont::glyph_for_cid`]. A code no
//! mapping covers is CID 0, as a tail too short to be a code is, as in gs.
//!
//! The descendant's glyph space is its own `FontMatrix` (gs's CIDFonts have
//! the identity: one unit an em) and then the Type 0 font's; the outline
//! painter works in 1000 units an em, so the descendant's [`FontState`]
//! carries that composition with its linear part divided by 1000, and
//! `line_extent`, the recorded text and the painter need no case of their
//! own.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::{Arc, Mutex};

use ttf_parser::GlyphId;

use super::{FontState, ShowMode, cidfont, compose, face_for, paint_resolved_glyph_limited};
use crate::cmap::CMap;
use crate::error::PsError;
use crate::gfx::{DevPoint, Gfx};
use crate::limits::LimitProbe;
use crate::object::{Dict, Object, PsArray, Value};

/// What `setfont` keeps of a Type 0 font with `FMapType` 9: its built code
/// map and its `FDepVector`. The descendants are read from the array per
/// glyph, as `Encoding` is read per glyph, so `setfont` copies nothing.
pub struct Composite {
    pub(crate) cmap: Rc<CMap>,
    fdep: PsArray,
}

/// The integer at `key`, if there is one.
fn int(d: &Dict, key: &str) -> Option<i64> {
    match d.get(key).map(|o| o.value) {
        Some(Value::Integer(n)) => Some(n),
        _ => None,
    }
}

/// The built code map of a CMap dictionary: its `CodeMap`, once
/// `defineresource` has built it. `None` for anything else.
pub(crate) fn built_cmap(cmap: &Dict) -> Option<Rc<CMap>> {
    match cmap.get("CodeMap").map(|o| o.value) {
        Some(Value::CMap(m)) if m.is_built() => Some(m),
        _ => None,
    }
}

/// The composite font `font` is, when it is one pscat draws: `FontType` 0,
/// `FMapType` 9, a `CMap` dictionary whose code map is built and an
/// `FDepVector` array. `None` for any other dict, so a Type 0 font of
/// another `FMapType` keeps the stand-in face it had before #1657.
pub(crate) fn of_font(font: &Dict) -> Option<Rc<Composite>> {
    if int(font, "FontType")? != 0 || int(font, "FMapType")? != 9 {
        return None;
    }
    let Some(Value::Dict(cmap)) = font.get("CMap").map(|o| o.value) else {
        return None;
    };
    let cmap = built_cmap(&cmap.borrow())?;
    let Some(Value::Array(fdep)) = font.get("FDepVector").map(|o| o.value) else {
        return None;
    };
    Some(Rc::new(Composite { cmap, fdep }))
}

/// A font matrix `[a b c d tx ty]` of numbers, as `setfont` reads one.
pub(crate) fn matrix_of(d: &Dict) -> Result<[f64; 6], PsError> {
    let Some(Value::Array(a)) = d.get("FontMatrix").map(|o| o.value) else {
        return Err(PsError::InvalidFont);
    };
    if a.len() != 6 {
        return Err(PsError::Rangecheck);
    }
    let mut m = [0.0; 6];
    for (i, slot) in m.iter_mut().enumerate() {
        *slot = match a.get(i).map(|o| o.value) {
            Some(Value::Integer(n)) => n as f64,
            Some(Value::Real(r)) => r,
            _ => return Err(PsError::Typecheck),
        };
    }
    Ok(m)
}

/// `font` with its linear part divided by 1000: a CIDFont's em-unit glyph
/// space as the 1000-unit space the outline painter takes.
fn per_mille(m: [f64; 6]) -> [f64; 6] {
    [
        m[0] / 1000.0,
        m[1] / 1000.0,
        m[2] / 1000.0,
        m[3] / 1000.0,
        m[4],
        m[5],
    ]
}

/// The [`FontState`] a CIDFont `dict` draws with under `parent` (the Type 0
/// font's matrix, or the identity for a CIDFont set by `setfont`): its own
/// `FontMatrix` and then `parent`, in 1000-unit glyph space.
pub(crate) fn cid_state(dict: Rc<RefCell<Dict>>, parent: [f64; 6]) -> Result<FontState, PsError> {
    let own = matrix_of(&dict.borrow())?;
    // The registry face its glyphs come from, as `glyph_for_cid` finds it,
    // so the line box and the recorded font are that face's.
    let fid = {
        let d = dict.borrow();
        super::face_entry_fid(&d)
            .or_else(|| int(&d, "FID").filter(|&f| f >= 0 && face_for(f).is_ok()))
            .unwrap_or(super::FID_NONE)
    };
    Ok(FontState {
        dict,
        fid,
        matrix: per_mille(compose(own, parent)),
        cid: true,
        composite: None,
        root: None,
    })
}

impl Composite {
    /// The descendant `index` of `FDepVector`, read now, as the CIDFont it
    /// must be: `rangecheck` when there is none (an empty `FDepVector`, as
    /// gs), `invalidfont` for anything but a CIDFont dict.
    pub(crate) fn descendant(&self, index: u8, root: &FontState) -> Result<FontState, PsError> {
        let Some(obj) = self.fdep.get(usize::from(index)) else {
            return Err(PsError::Rangecheck);
        };
        let Value::Dict(d) = obj.value else {
            return Err(PsError::InvalidFont);
        };
        if !cidfont::is_cid_font(&d.borrow()) {
            return Err(PsError::InvalidFont);
        }
        cid_state(d, root.matrix)
    }
}

/// The code a decoded glyph had, as `cshow` and `widthshow` see it: its
/// bytes read big-endian (at most four, the longest code a CMap maps).
pub(crate) fn code_value(bytes: &[u8]) -> u32 {
    bytes
        .iter()
        .take(crate::cmap::MAX_CODE_SIZE)
        .fold(0u32, |c, &b| (c << 8) | u32::from(b))
}

/// Paint (or measure, or append) a CID glyph of the CIDFont `desc` (a state
/// from [`cid_state`]) at `pen`, returning its user-space advance. `found`
/// is the face and glyph [`glyph_of`] gave; with none, nothing is drawn and
/// the pen does not move. `ch` is the character the glyph stands for, when
/// it is known, for PDF text.
#[allow(clippy::too_many_arguments)]
pub(crate) fn paint_cid(
    gfx: &mut Gfx,
    desc: &FontState,
    found: Option<(i64, u16)>,
    ch: Option<char>,
    mode: &ShowMode,
    pen: DevPoint,
    probe: &LimitProbe,
    work: &mut u64,
) -> Result<(f64, f64), PsError> {
    let Some((fid, gid)) = found else {
        return Ok((0.0, 0.0));
    };
    let face = face_for(fid)?;
    let text = ch.map(|c| (fid, c));
    paint_resolved_glyph_limited(
        gfx,
        face,
        desc.matrix,
        Some(GlyphId(gid)),
        mode,
        pen,
        text,
        GlyphId(0),
        probe,
        work,
    )
}

/// The registry face and glyph the CID `cid` of `desc` draws with: CID 0's
/// when it has none, as gs draws `.notdef`; `None` when CID 0 has none
/// either.
pub(crate) fn glyph_of(desc: &FontState, cid: u32) -> Option<(i64, u16)> {
    let d = desc.dict.borrow();
    cidfont::glyph_for_cid(&d, cid).or_else(|| cidfont::glyph_for_cid(&d, 0))
}

/// Glyph index -> the character it draws, per registry face, made from the
/// face's Unicode `cmap` the first time a CID glyph of that face is shown
/// with text wanted (PDF text, the page's recorded text). Where several code
/// points map to one glyph, [`rank`] picks.
type Reverse = Arc<HashMap<u16, char>>;

/// Which of the code points sharing a glyph it stands for: the lowest, except
/// that a CJK radical (U+2E80-U+2FDF) or compatibility ideograph
/// (U+F900-U+FAFF, U+2F800-U+2FA1F) gives way to the unified ideograph it
/// duplicates (Noto Sans KR draws 一 for U+2F00 and U+4E00; text means U+4E00).
fn rank(c: char) -> (bool, char) {
    let alias = matches!(
        u32::from(c),
        0x2E80..=0x2FDF | 0xF900..=0xFAFF | 0x2F800..=0x2FA1F
    );
    (alias, c)
}

static REVERSE: Mutex<Vec<(i64, Reverse)>> = Mutex::new(Vec::new());

/// Code points read between two looks at the limits while a reverse map is
/// made.
const REVERSE_POLL: u64 = 16 << 10;

/// The code points a reverse map asks the face for: Unicode planes 0 to 2,
/// where every CJK character is (the BMP, and the ideograph extensions of
/// the SIP). A glyph only a code point past them reaches has no character.
const REVERSE_RANGE: std::ops::Range<u32> = 0..0x3_0000;

/// The character glyph `gid` of the registry face `fid` draws, by the
/// face's Unicode `cmap` read backwards: what a CID-keyed show records and
/// writes as PDF text, since an `Identity` CID says nothing of it. `None`
/// for a glyph no code point maps to (and for glyph 0, `.notdef`).
///
/// The first call for a face asks its `cmap` for every code point of
/// [`REVERSE_RANGE`]: the memory cap is asked for the map first, the code
/// points asked are counted as work (`work`, a step per KiB as the show
/// charges it) and the limits are looked at every [`REVERSE_POLL`] of them;
/// a refused build keeps nothing.
pub(crate) fn char_of_glyph(
    fid: i64,
    gid: u16,
    probe: &LimitProbe,
    work: &mut u64,
) -> Result<Option<char>, PsError> {
    if gid == 0 {
        return Ok(None);
    }
    let cached = REVERSE
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .iter()
        .find(|(f, _)| *f == fid)
        .map(|(_, r)| Arc::clone(r));
    let reverse = match cached {
        Some(r) => r,
        None => {
            let built = Arc::new(build_reverse(fid, probe, work)?);
            let mut all = REVERSE
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            // Another interpreter may have made it meanwhile: keep one.
            match all.iter().find(|(f, _)| *f == fid) {
                Some((_, r)) => Arc::clone(r),
                None => {
                    all.push((fid, Arc::clone(&built)));
                    built
                }
            }
        }
    };
    Ok(reverse.get(&gid).copied())
}

fn build_reverse(
    fid: i64,
    probe: &LimitProbe,
    work: &mut u64,
) -> Result<HashMap<u16, char>, PsError> {
    let face = face_for(fid)?;
    let glyphs = usize::from(face.number_of_glyphs());
    // A key, a char and the table's own word per glyph, at most.
    probe.check_alloc(glyphs.saturating_mul(16))?;
    let mut map: HashMap<u16, char> = HashMap::with_capacity(glyphs);
    let Some(cmap) = crate::guard::catch(|| face.tables().cmap).flatten() else {
        return Ok(map);
    };
    let subtables: Vec<_> = cmap
        .subtables
        .into_iter()
        .filter(|s| s.is_unicode())
        .collect();
    // The code points are asked for one by one, not enumerated by the
    // subtable (`Subtable::codepoints` cannot be stopped, and a hostile
    // range can name four billion), so the walk is bounded and a limit stops
    // it. A missing entry is a character the text says nothing of.
    let mut read: u64 = 0;
    for cp in REVERSE_RANGE {
        read += 1;
        if read.is_multiple_of(REVERSE_POLL)
            && let Err(e) = probe.check(work.saturating_add(read) / 1024)
        {
            *work = work.saturating_add(read);
            return Err(e);
        }
        let Some(c) = char::from_u32(cp) else {
            continue;
        };
        for sub in &subtables {
            let Some(g) = crate::guard::catch(|| sub.glyph_index(cp)).flatten() else {
                continue;
            };
            map.entry(g.0)
                .and_modify(|have| {
                    if rank(c) < rank(*have) {
                        *have = c;
                    }
                })
                .or_insert(c);
        }
    }
    *work = work.saturating_add(read);
    probe.check(*work / 1024)?;
    Ok(map)
}

/// `composefont`'s dict (#1657): a Type 0 font with `FMapType` 9 over the
/// CMap dictionary `cmap` and the descendants `fdep`, with the keys
/// Ghostscript 10.07.1 gives one except `OrigFont` (gs's points back at the
/// font itself; a dict holding itself would never be freed here) and `FID`,
/// which `definefont` adds.
pub(crate) fn compose_dict(name: &Object, cmap: Rc<RefCell<Dict>>, fdep: Vec<Object>) -> Dict {
    let wmode = int(&cmap.borrow(), "WMode").unwrap_or(0);
    let n = fdep.len() as i64;
    let mut d = Dict::new();
    d.put("FontType".into(), Object::int(0));
    d.put("FMapType".into(), Object::int(9));
    d.put("WMode".into(), Object::int(wmode));
    d.put("FontName".into(), name.clone());
    d.put(
        "FontMatrix".into(),
        Object::array(
            [1.0, 0.0, 0.0, 1.0, 0.0, 0.0]
                .into_iter()
                .map(Object::real)
                .collect(),
        ),
    );
    d.put(
        "Encoding".into(),
        Object::array((0..n).map(Object::int).collect()),
    );
    d.put("PrefEnc".into(), Object::lit(Value::Null));
    d.put(
        "FontInfo".into(),
        Object::lit(Value::Dict(Rc::new(RefCell::new(Dict::new())))),
    );
    d.put("CMap".into(), Object::lit(Value::Dict(cmap)));
    d.put("FDepVector".into(), Object::array(fdep));
    d
}

/// A copy of the CIDFont state `desc` whose `FontMatrix` is the one it draws
/// with (its own and then the Type 0 font's), the dict a `cshow` procedure
/// sees as the current font, as gs gives it; `root` is the Type 0 font, for
/// `rootfont`. The memory cap is asked for the copy first, and the copy is
/// charged as work (`work`, a step per 64 entries as `charge_slots` counts
/// them) and held against the step limit before it is made.
pub(crate) fn scaled_descendant(
    desc: &FontState,
    root: &Rc<RefCell<Dict>>,
    probe: &LimitProbe,
    work: &mut u64,
) -> Result<FontState, PsError> {
    let src = desc.dict.borrow();
    let slots = src.len().saturating_add(1);
    probe.check_alloc(slots.saturating_mul(2 * std::mem::size_of::<Object>()))?;
    // `work` counts a step per 1024 units: 16 units an entry.
    *work = work.saturating_add((slots as u64).saturating_mul(16));
    probe.check(*work / 1024)?;
    let full = [
        desc.matrix[0] * 1000.0,
        desc.matrix[1] * 1000.0,
        desc.matrix[2] * 1000.0,
        desc.matrix[3] * 1000.0,
        desc.matrix[4],
        desc.matrix[5],
    ];
    let mut copy = Dict::new();
    for (k, v) in src.pairs() {
        copy.put_obj(&k, v)?;
    }
    copy.put(
        "FontMatrix".into(),
        Object::array(full.into_iter().map(Object::real).collect()),
    );
    drop(src);
    Ok(FontState {
        dict: Rc::new(RefCell::new(copy)),
        fid: desc.fid,
        // Its matrix is now the whole composition: in 1000-unit space, the
        // same as `desc`'s.
        matrix: desc.matrix,
        cid: true,
        composite: None,
        root: Some(Rc::clone(root)),
    })
}
