//! Font and text operators — thin operand-stack adapters over
//! `crate::font` (the glyph engine) plus the FontDirectory bookkeeping.
//! Architecture and deviations: `docs/dev/FONTS.md`.

use std::cell::RefCell;
use std::rc::Rc;

use crate::encodings;
use crate::error::PsError;
use crate::font::{self, Axes, FontState, ShowMode, ShowParams};
use crate::interp::Interp;
use crate::object::{Dict, Object, PsString, Value};

pub fn install(dict: &mut Dict) {
    use super::op;
    op(dict, "findfont", findfont);
    op(dict, "scalefont", scalefont);
    op(dict, "makefont", makefont);
    op(dict, "setfont", setfont);
    op(dict, "currentfont", currentfont);
    op(dict, "rootfont", rootfont);
    op(dict, "composefont", composefont);
    op(dict, "definefont", definefont);
    op(dict, "selectfont", selectfont);
    op(dict, "show", show);
    op(dict, "ashow", ashow);
    op(dict, "widthshow", widthshow);
    op(dict, "awidthshow", awidthshow);
    op(dict, "kshow", kshow);
    op(dict, "xshow", xshow);
    op(dict, "yshow", yshow);
    op(dict, "xyshow", xyshow);
    op(dict, "cshow", cshow);
    op(dict, "glyphshow", glyphshow);
    op(dict, "stringwidth", stringwidth);
    op(dict, "charpath", charpath);
    op(dict, "setcachedevice", setcachedevice);
    op(dict, "setcachedevice2", setcachedevice2);
    op(dict, "setcharwidth", setcharwidth);

    // The shared font-registration dict, and the two standard encoding
    // vectors, as ordinary systemdict values. Font dicts get their own
    // Encoding copies; these arrays are the reference instances programs
    // read (`ISOLatin1Encoding 233 get`) or install wholesale.
    dict.put(
        "FontDirectory".into(),
        Object::lit(Value::Dict(Rc::new(RefCell::new(Dict::new())))),
    );
    dict.put(
        "StandardEncoding".into(),
        encoding_array(encodings::standard_encoding()),
    );
    dict.put(
        "ISOLatin1Encoding".into(),
        encoding_array(encodings::iso_latin1_encoding()),
    );
}

fn encoding_array(names: [&'static str; 256]) -> Object {
    Object::array(names.into_iter().map(Object::name).collect())
}

pub(crate) fn font_directory(it: &Interp) -> Result<Rc<RefCell<Dict>>, PsError> {
    match it.load("FontDirectory").as_ref().map(|o| &o.value) {
        Some(Value::Dict(d)) => Ok(d.clone()),
        // Only reachable if a program clobbers the name with a non-dict.
        _ => Err(PsError::InvalidFont),
    }
}

fn pop_font_dict(it: &mut Interp) -> Result<Rc<RefCell<Dict>>, PsError> {
    match &it.pop()?.value {
        Value::Dict(d) => Ok(d.clone()),
        _ => Err(PsError::Typecheck),
    }
}

fn pop_string(it: &mut Interp) -> Result<PsString, PsError> {
    match &it.pop()?.value {
        Value::String(s) => Ok(s.clone()),
        _ => Err(PsError::Typecheck),
    }
}

/// key findfont → font dict. Registered fonts come back identically;
/// built-in names materialize on first use; unknown names substitute
/// the default face rather than erroring, Ghostscript-style, so found
/// files keep running (documented deviation). A face from a font pack
/// that is not installed gets the closest built-in face and one stderr
/// note per name naming the pack to install (`font::resolve`, issues
/// #599 and #728); the render goes on.
pub(crate) fn findfont(it: &mut Interp) -> Result<(), PsError> {
    let key = it.pop()?;
    let dir = font_directory(it)?;
    let existing = dir.borrow().get_obj(&key)?;
    let dict = match existing.as_ref().map(|o| &o.value) {
        Some(Value::Dict(d)) => d.clone(),
        _ => {
            let requested = match &key.value {
                Value::Name(n) => n.to_string(),
                Value::String(s) => s.text(),
                _ => String::new(),
            };
            let resolved = font::resolve(&requested);
            if let Some(note) = resolved.stand_in_note
                && it.font_notes_shown.insert(requested)
            {
                // The wasm build has no stderr; its host reads the notes
                // from `Interp::font_warnings` (issue #750).
                #[cfg(not(target_arch = "wasm32"))]
                let _ = it.write_stderr(format!("{note}\n").as_bytes(), false);
                if !it.font_warnings.is_empty() {
                    it.font_warnings.push('\n');
                }
                it.font_warnings.push_str(&note);
            }
            let d = font::build_builtin_dict(resolved.fid)?;
            it.journal_dict(&dir);
            dir.borrow_mut()
                .put_obj(&key, Object::lit(Value::Dict(d.clone())))?;
            d
        }
    };
    it.push(Object::lit(Value::Dict(dict)));
    Ok(())
}

/// The FID `definefont` gives a dict that lacks one.
enum NewFid {
    Known(i64),
    /// A Type 42 face, registered only when the call succeeds.
    Embedded(font::PendingFace),
}

/// key font definefont → font. Installs into FontDirectory; gives dicts
/// that lack one an FID (the seam to the outline registry — see docs/dev/FONTS.md).
pub(crate) fn definefont(it: &mut Interp) -> Result<(), PsError> {
    let font_obj = it.pop()?;
    let key = it.pop()?;
    let font = define_font(it, &key, font_obj)?;
    it.push(font);
    Ok(())
}

/// `definefont`'s work, on operands already taken: file `font_obj` under
/// `key` and give it an `FID` if it lacks one; returns the font.
fn define_font(it: &mut Interp, key: &Object, font_obj: Object) -> Result<Object, PsError> {
    let Value::Dict(d) = &font_obj.value else {
        return Err(PsError::Typecheck);
    };
    let needs_fid = d.borrow().get("FID").is_none();
    // Only the FID is decided here; the face, the FID and the directory
    // entry are all stored after the last fallible step, so a refused call
    // (a null key, a bad face, a limit) leaves the dict and the interpreter
    // as they were.
    let new_fid = if needs_fid {
        let font_type = match d.borrow().get("FontType").as_ref().map(|o| &o.value) {
            Some(Value::Integer(t)) => Some(*t),
            _ => None,
        };
        // Procedural fonts have no outline registry entry: Type 3
        // glyphs are BuildChar/BuildGlyph procedures, Type 1 glyphs
        // are CharStrings — both rendered by the show machinery.
        // A copy of a built-in dict (the re-encoding idiom, which drops
        // `FID`) keeps its face through `font::FACE_KEY` (issue #1022).
        // Anything else gets the substitute face so it still renders.
        let has_charstrings = d.borrow().get("CharStrings").is_some();
        Some(
            if font_type == Some(42) && (has_charstrings || d.borrow().get("sfnts").is_some()) {
                let probe = it.limit_probe();
                let mut work = 0;
                let parsed = it.gfx.document_fonts.define(&d.borrow(), &probe, &mut work);
                it.charge_probed_steps(work);
                NewFid::Embedded(parsed?)
            } else if font_type == Some(3) || has_charstrings {
                NewFid::Known(font::FID_NONE)
            } else {
                NewFid::Known(font::face_entry_fid(&d.borrow()).unwrap_or(font::SUBSTITUTE))
            },
        )
    } else {
        None
    };
    let dir = font_directory(it)?;
    it.journal_dict(&dir);
    dir.borrow_mut().put_obj(key, font_obj.clone())?;
    if let Some(new_fid) = new_fid {
        let fid = match new_fid {
            NewFid::Known(fid) => fid,
            NewFid::Embedded(face) => it.gfx.document_fonts.commit(face),
        };
        it.journal_dict(d);
        d.borrow_mut().put("FID".into(), Object::int(fid));
    }
    Ok(font_obj)
}

fn read_matrix6(obj: &Object) -> Result<[f64; 6], PsError> {
    let Value::Array(a) = &obj.value else {
        return Err(PsError::Typecheck);
    };
    if a.len() != 6 {
        return Err(PsError::Rangecheck);
    }
    let mut m = [0.0; 6];
    for (i, slot) in m.iter_mut().enumerate() {
        *slot = match a.get(i).as_ref().map(|o| &o.value) {
            Some(Value::Integer(n)) => *n as f64,
            Some(Value::Real(r)) => *r,
            _ => return Err(PsError::Typecheck),
        };
    }
    Ok(m)
}

fn font_matrix_of(d: &Rc<RefCell<Dict>>) -> Result<[f64; 6], PsError> {
    let obj = d.borrow().get("FontMatrix").ok_or(PsError::InvalidFont)?;
    read_matrix6(&obj)
}

/// Shallow-copy a font dict and give it the composed FontMatrix — the
/// shared engine of scalefont/makefont. Entries (Encoding included) are
/// shared with the original, per the PLRM's copy semantics.
fn derive_font(d: &Rc<RefCell<Dict>>, m: [f64; 6]) -> Result<Rc<RefCell<Dict>>, PsError> {
    let fm = font_matrix_of(d)?;
    let composed = font::compose(fm, m);
    let mut copy = Dict::new();
    for (k, v) in d.borrow().pairs() {
        copy.put_obj(&k, v)?;
    }
    copy.put(
        "FontMatrix".into(),
        Object::array(composed.into_iter().map(Object::real).collect()),
    );
    Ok(Rc::new(RefCell::new(copy)))
}

/// font scale scalefont → font' — sugar for makefont with a uniform
/// scale matrix.
fn scalefont(it: &mut Interp) -> Result<(), PsError> {
    let s = it.pop_f64()?;
    let d = pop_font_dict(it)?;
    let derived = derive_font(&d, [s, 0.0, 0.0, s, 0.0, 0.0])?;
    it.push(Object::lit(Value::Dict(derived)));
    Ok(())
}

fn makefont(it: &mut Interp) -> Result<(), PsError> {
    let m = read_matrix6(&it.pop()?)?;
    let d = pop_font_dict(it)?;
    let derived = derive_font(&d, m)?;
    it.push(Object::lit(Value::Dict(derived)));
    Ok(())
}

fn font_state_of(d: Rc<RefCell<Dict>>) -> Result<FontState, PsError> {
    let fid = match d.borrow().get("FID").as_ref().map(|o| &o.value) {
        Some(Value::Integer(i)) => *i,
        // A dict never passed through findfont/definefont isn't a font.
        _ => return Err(PsError::InvalidFont),
    };
    if font::cidfont::is_cid_font(&d.borrow()) {
        // Its em-unit glyph space as the 1000-unit space the painter takes
        // (`cid glyphshow`, #1657).
        let identity = [1.0, 0.0, 0.0, 1.0, 0.0, 0.0];
        return font::composite::cid_state(d, identity);
    }
    let matrix = font_matrix_of(&d)?;
    let composite = font::composite::of_font(&d.borrow());
    Ok(FontState {
        dict: d,
        fid,
        matrix,
        cid: false,
        composite,
        root: None,
    })
}

fn setfont(it: &mut Interp) -> Result<(), PsError> {
    let d = pop_font_dict(it)?;
    let fs = font_state_of(d)?;
    it.gfx.set_font(fs);
    Ok(())
}

fn currentfont(it: &mut Interp) -> Result<(), PsError> {
    it.gfx.note_font_read();
    let fs = it.gfx.state().font.clone().ok_or(PsError::InvalidFont)?;
    it.push(Object::lit(Value::Dict(fs.dict)));
    Ok(())
}

/// – rootfont → font (PLRM 8.2, LanguageLevel 2): the font `show` was given,
/// when the current font is a descendant of a composite (Type 0) font: the
/// Type 0 font while a `cshow` procedure runs with its descendant as the
/// current font (#1657), the only place a descendant is ever current, since
/// a CIDFont's glyphs run no procedure. Otherwise the current font, as
/// Ghostscript 10.07.1 answers after `setfont` and inside a Type 3
/// `BuildChar`. With no font set it is `invalidfont`, as `currentfont`.
fn rootfont(it: &mut Interp) -> Result<(), PsError> {
    it.gfx.note_font_read();
    let fs = it.gfx.state().font.as_ref().ok_or(PsError::InvalidFont)?;
    let root = fs.root.clone().unwrap_or_else(|| fs.dict.clone());
    it.push(Object::lit(Value::Dict(root)));
    Ok(())
}

/// key cmap array composefont → font (LanguageLevel 3, #1657): a Type 0
/// font with `FMapType` 9 that `show` decodes through `cmap` (a `CMap`
/// resource name, or a CMap dictionary `defineresource` has built) into the
/// CIDFonts of `array` (dictionaries, or `CIDFont` resource names), defined
/// as a font under `key`, as gs's `composefont` (`gs_cmap.ps`) defines it.
/// Errors as gs raises them: `typecheck` for an `array` that is not one,
/// `undefinedresource` for a CMap that does not exist, `invalidfont` for a
/// CMap dictionary that is not built. Deviation: a base font (a `Font`
/// dict, or a key no CIDFont has, which gs looks up as a `Font`) as a
/// descendant, which gs takes, is `invalidfont`.
fn composefont(it: &mut Interp) -> Result<(), PsError> {
    let array = it.pop()?;
    let cmap = it.pop()?;
    let key = it.pop()?;
    let Value::Array(fonts) = &array.value else {
        return Err(PsError::Typecheck);
    };
    // Any other operand is a resource key, as gs's `findresource` takes it.
    let cmap_dict = match &cmap.value {
        Value::Dict(d) => d.clone(),
        _ => {
            let category: Rc<str> = Rc::from("CMap");
            let cmap = super::level2::key_as_name(it, cmap.clone())?;
            match super::level2::lookup_instance(it, &category, &cmap)? {
                Some(Object {
                    value: Value::Dict(d),
                    ..
                }) => d,
                Some(_) => return Err(PsError::Typecheck),
                None => return Err(PsError::UndefinedResource),
            }
        }
    };
    if font::composite::built_cmap(&cmap_dict.borrow()).is_none() {
        return Err(PsError::InvalidFont);
    }
    // The descendants, each looked up (a CIDFont's face is read and charged
    // by the lookup, #1656) and polled for.
    // Its `FDepVector` and its `Encoding`, one slot a descendant each.
    it.charge_slots(fonts.len().saturating_mul(2))?;
    let category: Rc<str> = Rc::from("CIDFont");
    // alloc-checked: `charge_slots` above asked for these slots (free under 64).
    let mut fdep = Vec::with_capacity(fonts.len());
    for i in 0..fonts.len() {
        if i % 1024 == 1023 {
            it.poll_limits(1)?;
        }
        let item = fonts.get(i).ok_or(PsError::Rangecheck)?;
        // A key no CIDFont has is a `Font` to gs, which pscat refuses as it
        // refuses a base font dict.
        let dict = match &item.value {
            Value::Dict(d) => d.clone(),
            _ => {
                let item = super::level2::key_as_name(it, item.clone())?;
                match super::level2::lookup_instance(it, &category, &item)? {
                    Some(Object {
                        value: Value::Dict(d),
                        ..
                    }) => d,
                    _ => return Err(PsError::InvalidFont),
                }
            }
        };
        if !font::cidfont::is_cid_font(&dict.borrow()) {
            return Err(PsError::InvalidFont);
        }
        fdep.push(Object::lit(Value::Dict(dict)));
    }
    let font = font::composite::compose_dict(&key, cmap_dict, fdep);
    // Filed under `key` (a string made a name, charged) and given an `FID`,
    // as `definefont` does; `FontName` keeps the key as given, as in gs.
    let dir_key = super::level2::key_as_name(it, key)?;
    it.look_before_publish(fonts.len())?;
    let font = define_font(
        it,
        &dir_key,
        Object::lit(Value::Dict(Rc::new(RefCell::new(font)))),
    )?;
    it.push(font);
    Ok(())
}

/// key scale|matrix selectfont — Level 2 shorthand for
/// findfont scalefont/makefont setfont, and how most found files set
/// their type.
fn selectfont(it: &mut Interp) -> Result<(), PsError> {
    let top = it.pop()?;
    let m = match &top.value {
        Value::Array(_) => read_matrix6(&top)?,
        Value::Integer(n) => {
            let s = *n as f64;
            [s, 0.0, 0.0, s, 0.0, 0.0]
        }
        Value::Real(s) => [*s, 0.0, 0.0, *s, 0.0, 0.0],
        _ => return Err(PsError::Typecheck),
    };
    // findfont on the key, reusing its registry/substitution logic.
    findfont(it).and_then(|()| {
        let d = pop_font_dict(it)?;
        let derived = derive_font(&d, m)?;
        it.gfx.set_font(font_state_of(derived)?);
        Ok(())
    })
}

/// The current font, for an operator of the show family: `invalidfont`
/// with none set, `typecheck` for a CIDFont, which only a Type 0 font can
/// draw through (Ghostscript 10.07.1, `show`, `stringwidth`, `charpath`,
/// `cshow`, `xshow` and the rest, an empty string included; #1656).
fn show_font(it: &Interp) -> Result<(), PsError> {
    it.gfx.note_font_read();
    let fs = it.gfx.state().font.as_ref().ok_or(PsError::InvalidFont)?;
    if fs.cid {
        return Err(PsError::Typecheck);
    }
    Ok(())
}

/// The shared front door of the show family: validate what the PLRM
/// wants validated *before* anything paints (font set; current point
/// for the painting/charpath forms), then queue the show as an
/// execution-stack frame — the machine does the rest, one glyph per
/// step (Type 3 glyph procedures run as ordinary frames above it).
fn begin_show(
    it: &mut Interp,
    text: PsString,
    params: ShowParams,
    mode: ShowMode,
    kshow_proc: Option<Object>,
) -> Result<(), PsError> {
    it.gfx.note_font_read();
    it.gfx.state().font.as_ref().ok_or(PsError::InvalidFont)?;
    let pen = match mode {
        // stringwidth is pure metrics; no current point required.
        ShowMode::Width => crate::gfx::DevPoint { x: 0.0, y: 0.0 },
        _ => it
            .gfx
            .device_current_point()
            .ok_or(PsError::NoCurrentPoint)?,
    };
    // After the current point, as in Ghostscript.
    show_font(it)?;
    it.begin_show(font::ShowCtx::new(
        text.to_vec(),
        params,
        mode,
        kshow_proc,
        pen,
    ))
}

fn show(it: &mut Interp) -> Result<(), PsError> {
    let s = pop_string(it)?;
    begin_show(it, s, ShowParams::default(), ShowMode::Paint, None)
}

/// name glyphshow (Level 2) — show one glyph selected by name, whatever
/// the Encoding holds: how a program reaches `/eacute` in a
/// StandardEncoding font. Only a name is accepted (a string is a
/// typecheck, as in Ghostscript).
///
/// cid glyphshow, with a CIDFont current (#1657): the glyph of that CID, as
/// gs draws it; a negative CID is `rangecheck` (before the current point),
/// a CID the font has no glyph for draws CID 0. A Type 0 font refuses a name
/// with `invalidfont` and an integer with `typecheck`, as gs does.
fn glyphshow(it: &mut Interp) -> Result<(), PsError> {
    let operand = it.pop()?;
    // The operand's type is checked first, so with no font set anything but
    // a name is still `typecheck`.
    it.gfx.note_font_read();
    let fs = it.gfx.state().font.as_ref();
    let cid_font = fs.is_some_and(|fs| fs.cid);
    let composite = fs.is_some_and(|fs| fs.composite.is_some());
    let name = match &operand.value {
        Value::Name(_) if composite => return Err(PsError::InvalidFont),
        Value::Name(n) => n.clone(),
        Value::Integer(cid) if cid_font => {
            let cid = u32::try_from(*cid).map_err(|_| PsError::Rangecheck)?;
            let pen = it
                .gfx
                .device_current_point()
                .ok_or(PsError::NoCurrentPoint)?;
            return it.begin_show(font::ShowCtx::cid(cid, pen));
        }
        _ => return Err(PsError::Typecheck),
    };
    show_font(it)?;
    let pen = it
        .gfx
        .device_current_point()
        .ok_or(PsError::NoCurrentPoint)?;
    it.begin_show(font::ShowCtx::glyph(name, pen))
}

/// ax ay string ashow — per-glyph extra advance.
fn ashow(it: &mut Interp) -> Result<(), PsError> {
    let s = pop_string(it)?;
    let ay = it.pop_f64()?;
    let ax = it.pop_f64()?;
    let params = ShowParams {
        extra: (ax, ay),
        char_extra: None,
    };
    begin_show(it, s, params, ShowMode::Paint, None)
}

/// The `char` operand of `widthshow`/`awidthshow`: still a byte per the
/// PLRM. Unicode-mode fonts (see `font::is_unicode_font`) can show
/// codepoints past 255, but the one real use of `widthshow` — widening
/// space (code 32) to justify a line — is well under 256 regardless of
/// font, so there's no call to widen this past `u8` for a capability
/// nothing exercises.
///
/// On a composite font (#1657) it is compared with each code as a whole
/// (its bytes big-endian) and may be any integer, as in gs: one no code can
/// be (negative, or past four bytes) widens nothing (`None`).
fn pop_char_code(it: &mut Interp) -> Result<Option<u32>, PsError> {
    let c = it.pop_int()?;
    if it
        .gfx
        .state()
        .font
        .as_ref()
        .is_some_and(|fs| fs.composite.is_some())
    {
        return Ok(u32::try_from(c).ok());
    }
    u8::try_from(c)
        .map(|b| Some(u32::from(b)))
        .map_err(|_| PsError::Rangecheck)
}

/// cx cy char string widthshow — extra advance on one byte (classically,
/// justifying by widening spaces).
fn widthshow(it: &mut Interp) -> Result<(), PsError> {
    let s = pop_string(it)?;
    let ch = pop_char_code(it)?;
    let cy = it.pop_f64()?;
    let cx = it.pop_f64()?;
    let params = ShowParams {
        extra: (0.0, 0.0),
        char_extra: ch.map(|ch| (ch, (cx, cy))),
    };
    begin_show(it, s, params, ShowMode::Paint, None)
}

/// cx cy char ax ay string awidthshow — both at once.
fn awidthshow(it: &mut Interp) -> Result<(), PsError> {
    let s = pop_string(it)?;
    let ay = it.pop_f64()?;
    let ax = it.pop_f64()?;
    let ch = pop_char_code(it)?;
    let cy = it.pop_f64()?;
    let cx = it.pop_f64()?;
    let params = ShowParams {
        extra: (ax, ay),
        char_extra: ch.map(|ch| (ch, (cx, cy))),
    };
    begin_show(it, s, params, ShowMode::Paint, None)
}

/// proc string kshow — the proc runs between each pair of characters
/// with their codes on the stack, and may move the current point (the
/// classic manual-kerning hook) or even change the font.
fn kshow(it: &mut Interp) -> Result<(), PsError> {
    let s = pop_string(it)?;
    let proc = it.pop()?;
    if !proc.executable || !matches!(proc.value, Value::Array(_)) {
        return Err(PsError::Typecheck);
    }
    // The PLRM's rule, and gs's: no `kshow` on a composite font (#1657).
    if it
        .gfx
        .state()
        .font
        .as_ref()
        .is_some_and(|fs| fs.composite.is_some())
    {
        return Err(PsError::InvalidFont);
    }
    begin_show(it, s, ShowParams::default(), ShowMode::Paint, Some(proc))
}

/// string numarray|numstring xshow, yshow, xyshow (Level 2, #1180):
/// paint each glyph like `show`, then move the current point by the next
/// number (`xshow`: dx, `yshow`: dy) or pair (`xyshow`: dx dy) in user
/// space instead of by the glyph's width. This is how typesetters and
/// PDF converters place every glyph exactly.
///
/// The checks run in Ghostscript's order (`tests/xshow.rs` compares
/// them): both operand types, then an encoded string's header and count,
/// then too few numbers for the glyphs (`rangecheck`; extra numbers are
/// ignored), then the current point, then a CIDFont (`typecheck`, #1656),
/// then the values: every array element
/// a number (`typecheck`, the unused ones included) and every encoded real
/// finite (`undefinedresult`). Nothing paints before they all pass.
fn positioned_show(it: &mut Interp, axes: Axes) -> Result<(), PsError> {
    let nums = it.pop()?;
    let Value::String(s) = it.pop()?.value else {
        return Err(PsError::Typecheck);
    };
    if !matches!(nums.value, Value::Array(_) | Value::String(_)) {
        return Err(PsError::Typecheck);
    }
    let nums = crate::numstring::NumOperand::of(&nums)?;
    let text = s.to_vec();
    let glyphs = match it
        .gfx
        .state()
        .font
        .as_ref()
        .and_then(|fs| fs.composite.clone())
    {
        Some(comp) => composite_codes(it, &comp.cmap, &text)?,
        None => font::glyph_count(&it.gfx, &text)?,
    };
    if nums.len() < glyphs.saturating_mul(axes.per_glyph()) {
        return Err(PsError::Rangecheck);
    }
    let pen = it
        .gfx
        .device_current_point()
        .ok_or(PsError::NoCurrentPoint)?;
    // After the count and the current point, as in Ghostscript.
    show_font(it)?;
    let displace = font::Displacements::new(nums.into_numbers()?, axes);
    it.begin_show(font::ShowCtx::positioned(text, displace, pen))
}

/// How many codes `text` decodes to through `cmap`: the glyphs a Type 0
/// font's `xshow` places (#1657; gs counts codes, not bytes). The lookups'
/// work is charged a step a record visited, with a look at the limits every
/// 1024 codes or 1024 steps of lookups, whichever comes first.
fn composite_codes(
    it: &mut Interp,
    cmap: &crate::cmap::CMap,
    text: &[u8],
) -> Result<usize, PsError> {
    let (mut pos, mut n, mut work) = (0, 0usize, 0u64);
    while pos < text.len() {
        let d = cmap.decode_next(&text[pos..]);
        pos += d.consumed;
        n += 1;
        work = work.saturating_add(d.work as u64);
        // A large map makes one code a lot of work: look once that work, or
        // 1024 codes, has built up.
        if work >= 1024 || n.is_multiple_of(1024) {
            it.poll_limits(std::mem::take(&mut work))?;
        }
    }
    it.poll_limits(work)?;
    Ok(n)
}

fn xshow(it: &mut Interp) -> Result<(), PsError> {
    positioned_show(it, Axes::X)
}

fn yshow(it: &mut Interp) -> Result<(), PsError> {
    positioned_show(it, Axes::Y)
}

fn xyshow(it: &mut Interp) -> Result<(), PsError> {
    positioned_show(it, Axes::XY)
}

/// proc string cshow (Level 2, #1180): for each character, push its code
/// and its width `wx wy` in user space and call proc, with the current
/// font as the base font (set again after each call, as in gs). On a Type 0
/// font (#1657) the code is its last byte and the proc runs with the
/// descendant that drew it as the current font (scaled by the Type 0 font's
/// matrix), `rootfont` giving the Type 0 font, as in gs.
/// cshow paints nothing and needs no current point: the proc decides
/// what to do with each character, usually a `show` of its own.
///
/// `string proc cshow` works too: Ghostscript takes the operands in either
/// order, so a program written against it may rely on that.
fn cshow(it: &mut Interp) -> Result<(), PsError> {
    let is_proc = |o: &Object| o.executable && matches!(o.value, Value::Array(_));
    let top = it.pop()?;
    let under = it.pop()?;
    let (proc, s) = if is_proc(&top) {
        (top, under)
    } else {
        (under, top)
    };
    let Value::String(s) = s.value else {
        return Err(PsError::Typecheck);
    };
    if !is_proc(&proc) {
        return Err(PsError::Typecheck);
    }
    show_font(it)?;
    let base = it.gfx.state().font.clone().ok_or(PsError::InvalidFont)?;
    it.begin_show(font::ShowCtx::cshow(s.to_vec(), proc, base))
}

/// The results are pushed when the frame completes — which the machine
/// reaches before the next token, so program order is preserved. For
/// Type 3 fonts this *executes* BuildChar with painting suppressed;
/// that's where the width comes from, per the PLRM.
fn stringwidth(it: &mut Interp) -> Result<(), PsError> {
    let s = pop_string(it)?;
    begin_show(it, s, ShowParams::default(), ShowMode::Width, None)
}

/// string bool charpath — append the text's outlines to the current
/// path. The bool selects stroke-path vs fill-path semantics in real
/// PostScript; outline fonts have only one useful form, so both operands
/// produce it. Type 3 glyphs advance without contributing outlines
/// (documented in docs/dev/FONTS.md).
fn charpath(it: &mut Interp) -> Result<(), PsError> {
    let Value::Boolean(_) = it.pop()?.value else {
        return Err(PsError::Typecheck);
    };
    let s = pop_string(it)?;
    begin_show(it, s, ShowParams::default(), ShowMode::Charpath, None)
}

/// wx wy llx lly urx ury setcachedevice — inside BuildChar, declares the
/// glyph's width (and a bbox we don't cache by). PLRM says painting
/// after it uses the inherited color; without a glyph cache that needs
/// no enforcement.
fn setcachedevice(it: &mut Interp) -> Result<(), PsError> {
    let mut v = [0.0; 6];
    for slot in v.iter_mut().rev() {
        *slot = it.pop_f64()?;
    }
    record_glyph_width(it, (v[0], v[1]), "setcachedevice")
}

/// Level 2 variant with vertical-writing metrics; w0 is all we use.
fn setcachedevice2(it: &mut Interp) -> Result<(), PsError> {
    let mut v = [0.0; 10];
    for slot in v.iter_mut().rev() {
        *slot = it.pop_f64()?;
    }
    record_glyph_width(it, (v[0], v[1]), "setcachedevice2")
}

/// wx wy setcharwidth — like setcachedevice without the bbox; the glyph
/// may paint in color.
fn setcharwidth(it: &mut Interp) -> Result<(), PsError> {
    let wy = it.pop_f64()?;
    let wx = it.pop_f64()?;
    record_glyph_width(it, (wx, wy), "setcharwidth")
}

fn record_glyph_width(it: &mut Interp, w: (f64, f64), op: &str) -> Result<(), PsError> {
    if it.set_type3_glyph_width(w) {
        Ok(())
    } else {
        // Outside a glyph procedure these names have no meaning.
        Err(PsError::Undefined(op.to_string()))
    }
}

#[cfg(test)]
mod embedded_tests {
    use super::*;
    use std::fmt::Write;

    fn definition() -> String {
        let bytes = include_bytes!("../../fonts/LiberationSans-Regular.ttf");
        let mut ps = String::from(
            "/Probe << /FontType 42 /FontMatrix [1 0 0 1 0 0] /Encoding StandardEncoding /CharStrings << /A 36 /.notdef 0 >> /sfnts [",
        );
        for chunk in bytes.chunks(8192) {
            ps.push('<');
            for byte in chunk {
                write!(ps, "{byte:02x}").unwrap();
            }
            ps.push_str("00>");
        }
        ps.push_str("] >> definefont pop ");
        ps
    }

    fn font_dict(it: &Interp) -> Rc<RefCell<Dict>> {
        let directory = font_directory(it).unwrap();
        let Value::Dict(dict) = directory.borrow().get("Probe").unwrap().value else {
            panic!("expected font dictionary");
        };
        dict
    }

    fn weak_face(it: &Interp) -> std::rc::Weak<owned_ttf_parser::OwnedFace> {
        let Value::Integer(fid) = font_dict(it).borrow().get("FID").unwrap().value else {
            panic!("expected FID")
        };
        Rc::downgrade(it.gfx.document_fonts.get(fid).unwrap())
    }

    #[test]
    fn restore_releases_the_face_before_pdf_export() {
        let mut it = Interp::with_page(80, 60).unwrap();
        it.gfx.enable_pdf();
        it.gfx.set_pdf_text(crate::pdf::PdfText::Text);
        it.run_str(&("save ".to_owned() + &definition())).unwrap();
        let face = weak_face(&it);
        it.run_str("/Probe findfont 24 scalefont setfont 10 10 moveto (A) show restore")
            .unwrap();
        assert!(face.upgrade().is_none());
        let pdf = it.gfx.pdf_document().unwrap();
        assert!(String::from_utf8_lossy(&pdf).contains("+LiberationSans"));
    }

    /// The PDF subset of a Type 42 font goes by its dict's `/FontName`
    /// (a name or a string), not by the TrueType name table inside sfnts;
    /// without one it takes the table's name (above, `+LiberationSans`).
    #[test]
    fn the_pdf_subset_takes_the_dicts_font_name() {
        for (font_name, subset) in [
            ("/FontName /MyType42Face", "+MyType42Face"),
            ("/FontName (Spaced Name)", "+SpacedName"),
        ] {
            let mut it = Interp::with_page(80, 60).unwrap();
            it.gfx.enable_pdf();
            it.gfx.set_pdf_text(crate::pdf::PdfText::Text);
            it.run_str(&definition().replacen(
                "/FontType 42",
                &format!("{font_name} /FontType 42"),
                1,
            ))
            .unwrap();
            it.run_str("/Probe findfont 24 scalefont setfont 10 10 moveto (A) show")
                .unwrap();
            let pdf = it.gfx.pdf_document().unwrap();
            let pdf = String::from_utf8_lossy(&pdf);
            assert!(pdf.contains(subset), "{font_name}");
            assert!(!pdf.contains("+LiberationSans"), "{font_name}");
        }
    }

    #[test]
    fn an_invalid_face_is_discarded_and_its_read_is_charged() {
        let mut it = Interp::with_page(80, 60).unwrap();
        it.set_limits(crate::Limits::none().with_max_steps(1000))
            .unwrap();
        it.run_str("/Probe << /FontType 42 /CharStrings <<>> /sfnts [4096 string] >>")
            .unwrap();
        let before = it.steps_used();
        assert_eq!(definefont(&mut it), Err(PsError::InvalidFont));
        assert_eq!(it.steps_used() - before, 5);
        assert_eq!(it.gfx.document_fonts.len(), 0);
    }

    /// The budget looks `DocumentFonts::define` makes on a dict whose
    /// `sfnts` is `parts` (no `CharStrings` when `charstrings` is false),
    /// and whether it parsed.
    fn looks(parts: Vec<Vec<u8>>, charstrings: bool) -> (bool, u64) {
        let mut it = Interp::with_page(10, 10).unwrap();
        it.push(Object::array(
            parts.into_iter().map(Object::string).collect(),
        ));
        it.run_str(if charstrings {
            "/parts exch def << /sfnts parts /CharStrings << /.notdef 0 >> >>"
        } else {
            "/parts exch def << /sfnts parts >>"
        })
        .unwrap();
        let Value::Dict(d) = it.pop().unwrap().value else {
            panic!("expected a dict");
        };
        let before = crate::limits::CHECKS.with(std::cell::Cell::get);
        let parsed =
            it.gfx
                .document_fonts
                .define(&d.borrow(), &crate::limits::LimitProbe::NONE, &mut 0);
        let looks = crate::limits::CHECKS.with(std::cell::Cell::get) - before;
        (parsed.is_ok(), looks)
    }

    /// Every return of `define` ends with a budget look, the error returns
    /// after the sfnts copy included: one there that ran out the clock is
    /// `limitexceeded`, not `invalidfont` (checklist item 4). A wall-clock
    /// test of it would race the copy, so this counts the looks.
    #[test]
    fn every_return_of_define_ends_with_a_budget_look() {
        let face = include_bytes!("../../fonts/LiberationSans-Regular.ttf")
            .chunks(8192)
            .map(<[u8]>::to_vec)
            .collect();
        let (ok, on_success) = looks(face, true);
        assert!(ok);
        // A collection, and bytes that are no face: both fail after the copy.
        let (ok, on_collection) = looks(vec![b"ttcf\0\x01\0\0".to_vec()], true);
        assert!(!ok);
        assert_eq!(on_collection, on_success);
        let (ok, on_garbage) = looks(vec![vec![0; 64]], true);
        assert!(!ok);
        assert_eq!(on_garbage, on_success);
        // An early return, before the walk of sfnts, still looks once.
        let (ok, early) = looks(vec![vec![0; 64]], false);
        assert!(!ok);
        assert_eq!(early, 1);
    }

    #[test]
    fn dropping_a_failed_interpreter_releases_its_selected_face() {
        let mut it = Interp::with_page(80, 60).unwrap();
        it.run_str(&definition()).unwrap();
        let face = weak_face(&it);
        assert!(
            it.run_str("/Probe findfont dup /self 2 index put setfont unknownTestOperator")
                .is_err()
        );
        let dict = font_dict(&it);
        drop(it);
        assert!(face.upgrade().is_none());
        dict.borrow_mut().undef(&Object::name("self")).unwrap();
    }
}
