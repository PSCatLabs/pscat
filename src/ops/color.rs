//! Color spaces beyond the implicit device three — Stage 8 task 4.
//!
//! `setcolorspace` accepts the device names plus the array forms
//! found files actually use: `[/Indexed base hival lookup]` with a
//! string lookup table, `[/Separation name alt tintProc]` and
//! `[/DeviceN names alt tintProc attrs?]` (#1275, `crate::tint`). The
//! tint transform is a PostScript procedure; it runs through the
//! machine as a `Frame::PostOp` continuation (`interp.rs`), never by
//! recursing into the interpreter.
//!
//! An Indexed space takes a device, DeviceN, Separation or CIE-based base, and
//! a Pattern space a device, DeviceN, Separation (#1639) or CIE-based (#1731)
//! one.
//!
//! Documented gaps: Indexed lookup *procedures* (strings are what
//! Photoshop-era EPS emits) and Indexed bases of an Indexed space are
//! typecheck errors. The CIE-based spaces are `crate::cie` (`CIEBasedABC`
//! and `CIEBasedA` #1698, `CIEBasedDEF` and `CIEBasedDEFG` #1274), also as an
//! Indexed base, and as a Separation or DeviceN alternate or a Pattern base
//! (#1731), made ready by `cie_ready`. An Indexed space as a
//! Pattern's base is `undefined`, and `setpattern` in a Separation or Indexed
//! space paints with no base.

use std::rc::Rc;

use super::graphics::f32_readback;
use crate::error::PsError;
use crate::gfx::{ColorSpace, IndexedTable};
use crate::interp::{Interp, PostOp};
use crate::object::{Dict, Object, Value};

pub fn install(dict: &mut Dict) {
    use super::op;
    op(dict, "setcolorspace", setcolorspace);
    op(dict, "currentcolorspace", currentcolorspace);
    op(dict, "setcolor", setcolor);
    op(dict, "currentcolor", currentcolor);
    op(dict, "makepattern", makepattern);
    op(dict, "setpattern", setpattern);
    op(dict, "settransfer", settransfer);
    op(dict, "currenttransfer", currenttransfer);
    op(dict, "setcolortransfer", setcolortransfer);
    op(dict, "currentcolortransfer", currentcolortransfer);
    op(dict, "setblackgeneration", setblackgeneration);
    op(dict, "currentblackgeneration", currentblackgeneration);
    op(dict, "setundercolorremoval", setundercolorremoval);
    op(dict, "currentundercolorremoval", currentundercolorremoval);
    op(
        dict,
        "setcolorrendering",
        crate::colorrendering::set_color_rendering,
    );
    op(
        dict,
        "currentcolorrendering",
        crate::colorrendering::current_color_rendering,
    );
    op(
        dict,
        "findcolorrendering",
        crate::colorrendering::find_color_rendering,
    );
    op(dict, "setscreen", crate::screen::set_screen);
    op(dict, "currentscreen", crate::screen::current_screen);
    op(dict, "setcolorscreen", crate::screen::set_color_screen);
    op(
        dict,
        "currentcolorscreen",
        crate::screen::current_color_screen,
    );
    op(dict, "sethalftone", crate::screen::set_halftone);
    op(dict, "currenthalftone", crate::screen::current_halftone);
}

/// Whether `o` is a procedure `settransfer` takes: an executable array
/// (a packed one too: `true setpacking` makes `{ }` one).
fn is_proc(o: &Object) -> bool {
    o.executable && matches!(o.value, Value::Array(_))
}

/// `proc settransfer -` (#1267). The procedure is called 256 times, with
/// `k/255`, now; the transfer is the table those calls make (see
/// `crate::transfer`), so the procedure never runs again. Checked before
/// anything is taken: `typecheck` for an operand that is not an
/// executable array, `stackunderflow` for none. Errors from the
/// procedure or in collecting its results are the machine's, as in gs
/// (`{pop} settransfer` is a `stackunderflow`, `{(a)}` a `typecheck`).
fn settransfer(it: &mut Interp) -> Result<(), PsError> {
    let top = it.ostack.last().ok_or(PsError::StackUnderflow)?;
    if !is_proc(top) {
        return Err(PsError::Typecheck);
    }
    it.check_alloc(std::mem::size_of::<crate::transfer::Run>())?;
    let proc = it.pop()?;
    it.begin_transfer(crate::transfer::Run::single(proc))
}

/// `red green blue gray setcolortransfer -` (#1267): four procedures,
/// sampled gray first, then blue, green, red, as gs does. pscat's device is
/// RGB, so the red, green and blue tables paint everything and the gray
/// procedure is only read back.
fn setcolortransfer(it: &mut Interp) -> Result<(), PsError> {
    let len = it.ostack.len();
    if len < 4 {
        return Err(PsError::StackUnderflow);
    }
    if !it.ostack[len - 4..].iter().all(is_proc) {
        return Err(PsError::Typecheck);
    }
    it.check_alloc(std::mem::size_of::<crate::transfer::Run>())?;
    let gray = it.pop()?;
    let blue = it.pop()?;
    let green = it.pop()?;
    let red = it.pop()?;
    it.begin_transfer(crate::transfer::Run::color([red, green, blue, gray]))
}

/// `- currenttransfer proc`: the gray procedure; `{}` until one is set.
fn currenttransfer(it: &mut Interp) -> Result<(), PsError> {
    let proc = match it.gfx.transfer() {
        Some(t) => t.procs()[3].clone(),
        None => Object::procedure(Vec::new()),
    };
    it.push(proc);
    Ok(())
}

/// `- currentcolortransfer red green blue gray`.
fn currentcolortransfer(it: &mut Interp) -> Result<(), PsError> {
    let procs: [Object; 4] = match it.gfx.transfer() {
        Some(t) => t.procs().clone(),
        None => std::array::from_fn(|_| Object::procedure(Vec::new())),
    };
    for p in procs {
        it.push(p);
    }
    Ok(())
}

/// `proc setblackgeneration -` (#1269): sampled as `settransfer` samples,
/// with the same checks and errors (gs gives them to both): 256 calls with
/// `k/255`, the top 256 results taken and clamped to 0..1.
fn setblackgeneration(it: &mut Interp) -> Result<(), PsError> {
    let proc = take_function(it)?;
    it.begin_transfer(crate::transfer::Run::black_generation(proc))
}

/// `proc setundercolorremoval -` (#1269): as above, results clamped to -1..1.
fn setundercolorremoval(it: &mut Interp) -> Result<(), PsError> {
    let proc = take_function(it)?;
    it.begin_transfer(crate::transfer::Run::undercolor_removal(proc))
}

/// The procedure operand of `setblackgeneration` and `setundercolorremoval`,
/// checked before anything is taken or allocated and then popped.
fn take_function(it: &mut Interp) -> Result<Object, PsError> {
    let top = it.ostack.last().ok_or(PsError::StackUnderflow)?;
    if !is_proc(top) {
        return Err(PsError::Typecheck);
    }
    it.check_alloc(std::mem::size_of::<crate::transfer::Run>())?;
    it.pop()
}

/// The initial black-generation and undercolor-removal function, gs's
/// `{pop 0}`: a read-only packed array, taking `pop` from systemdict so a
/// program that redefines `pop` does not change it. One object for both, as
/// in gs (`currentblackgeneration currentundercolorremoval eq` is `true`).
fn default_function(it: &mut Interp) -> Object {
    if let Some(f) = &it.default_bg_ucr {
        return f.clone();
    }
    let pop = it
        .systemdict()
        .borrow()
        .get("pop")
        .unwrap_or_else(|| Object::exec(Value::Name(crate::name::intern("pop"))));
    let mut f = Object::procedure(vec![pop, Object::int(0)]).into_readonly();
    f.packed = true;
    // Held by the interpreter for good (#1762), like the default CRD.
    crate::object::hold(&f);
    it.default_bg_ucr = Some(f.clone());
    f
}

/// `- currentblackgeneration proc`; `{pop 0}` until one is set.
fn currentblackgeneration(it: &mut Interp) -> Result<(), PsError> {
    let proc = match it.gfx.black_generation() {
        Some(t) => t.proc().clone(),
        None => default_function(it),
    };
    it.push(proc);
    Ok(())
}

/// `- currentundercolorremoval proc`; `{pop 0}` until one is set.
fn currentundercolorremoval(it: &mut Interp) -> Result<(), PsError> {
    let proc = match it.gfx.undercolor_removal() {
        Some(t) => t.proc().clone(),
        None => default_function(it),
    };
    it.push(proc);
    Ok(())
}

fn device_space(name: &str) -> Option<ColorSpace> {
    match name {
        "DeviceGray" => Some(ColorSpace::Gray),
        "DeviceRGB" => Some(ColorSpace::Rgb),
        "DeviceCMYK" => Some(ColorSpace::Cmyk),
        _ => None,
    }
}

/// A base-space operand for Indexed/Separation: a device-space name,
/// or a one-element array wrapping one. Errors as gs gives them (#1639):
/// an unknown name is `undefined`, an empty array or a Separation base
/// `rangecheck`, any other space or kind of object `typecheck`.
fn base_ncomp(obj: &Object) -> Result<u32, PsError> {
    // A CIE-based base is read before this (`setcolorspace`'s Indexed arm).
    crate::tint::alternate_ncomp(obj, &mut 0).map(|m| m as u32)
}

fn setcolorspace(it: &mut Interp) -> Result<(), PsError> {
    let obj = it.pop()?;
    match &obj.value {
        Value::Name(n) if &**n == "Pattern" => {
            it.gfx.set_colorspace(ColorSpace::Pattern {
                base: None,
                src: Object::array(vec![Object::name("Pattern")]),
            });
            Ok(())
        }
        // gs: a CIE-based family alone, with no dictionary, is a `typecheck`.
        Value::Name(n) if crate::cie::is_family_name(n) => Err(PsError::Typecheck),
        Value::Name(n) => {
            let cs = device_space(n).ok_or_else(|| PsError::Undefined(n.to_string()))?;
            set_device_space(it, cs);
            Ok(())
        }
        Value::Array(a) => {
            let family = match a.get(0).as_ref().map(|o| &o.value) {
                Some(Value::Name(n)) => n.clone(),
                // gs: an empty array is a rangecheck.
                None => return Err(PsError::Rangecheck),
                _ => return Err(PsError::Typecheck),
            };
            match &*family {
                "DeviceGray" | "DeviceRGB" | "DeviceCMYK" => {
                    set_device_space(it, device_space(&family).expect("matched above"));
                    Ok(())
                }
                "Indexed" => {
                    if a.len() != 4 {
                        return Err(PsError::Rangecheck);
                    }
                    // gs checks the hival, then the lookup's type, then the
                    // base, then the lookup's length (#1639).
                    let hival = match a.get(2).as_ref().map(|o| &o.value) {
                        Some(Value::Integer(n)) if (0..=4095).contains(n) => *n as u32,
                        Some(Value::Integer(_)) => return Err(PsError::Rangecheck),
                        _ => return Err(PsError::Typecheck),
                    };
                    let lookup = match a.get(3).map(|o| o.value) {
                        Some(Value::String(s)) => s,
                        // Procedure lookups: documented gap (module doc).
                        _ => return Err(PsError::Typecheck),
                    };
                    let base_obj = a.get(1).expect("len checked");
                    // A DeviceN or Separation base (#1275, #1639): its entries
                    // go through the tint transform's function once, now.
                    // A CIE-based base (#1698): checked, then the lookup's
                    // length; each entry is converted once the base is sampled.
                    if let Some(fam) = crate::cie::family(&base_obj) {
                        let spec = parse_cie(it, &base_obj)?;
                        let need = (hival as usize + 1) * fam.n();
                        if lookup.len() < need {
                            return Err(PsError::Rangecheck);
                        }
                        it.charge_copy(need)?;
                        let lookup = lookup.borrow_bytes()[..need].to_vec();
                        // The entries' conversion and table, charged now.
                        it.poll_limits(walk_steps(hival as usize + 1))?;
                        it.check_alloc(
                            (hival as usize + 1).saturating_mul(3 * std::mem::size_of::<f32>()),
                        )?;
                        let then = crate::cie::Then::Indexed {
                            hival,
                            lookup,
                            src: obj.clone(),
                        };
                        return set_cie(it, &base_obj, spec, then);
                    }
                    let mut devn = if crate::tint::is_devicen(&base_obj) {
                        Some((parse_tint(it, &base_obj)?, crate::tint::SepKind::Spot))
                    } else if crate::tint::is_separation(&base_obj) {
                        Some(parse_separation(it, &base_obj)?)
                    } else {
                        None
                    };
                    let base = match &devn {
                        Some((spec, _)) => spec.n as u32,
                        None => base_ncomp(&base_obj)?,
                    };
                    let need = ((hival + 1) * base) as usize;
                    if lookup.len() < need {
                        return Err(PsError::Rangecheck);
                    }
                    // A base with a CIE-based alternate (#1731): sampled
                    // first, then `setcolorspace` runs again.
                    if let Some((spec, _)) = &mut devn {
                        if !ready_alternate(it, spec, || again(&obj))? {
                            return Ok(());
                        }
                        it.pending_cie = None;
                    }
                    // The entries the table reads, no more (at most 4096
                    // entries of 64 bytes), asked of the memory cap first.
                    it.charge_copy(need)?;
                    let lookup = lookup.borrow_bytes()[..need].to_vec();
                    match devn {
                        Some((spec, crate::tint::SepKind::Spot)) => {
                            return set_indexed_devicen(it, spec, hival, lookup, obj);
                        }
                        Some((spec, kind)) => {
                            // `/All` and `/None` need no function: no call.
                            it.poll_limits(walk_steps(spec.walked + hival as usize + 1))?;
                            it.check_alloc(
                                (hival as usize + 1).saturating_mul(std::mem::size_of::<f32>()),
                            )?;
                            let table = crate::tint::indexed_special(kind, hival, lookup);
                            crate::tint::install_indexed(&mut it.gfx, Rc::new(table), obj);
                            return Ok(());
                        }
                        None => {}
                    }
                    let table = Rc::new(IndexedTable {
                        base_ncomp: base,
                        hival,
                        lookup,
                        alt: None,
                        no_ink: false,
                        cmyk: it.gfx.cmyk_model(),
                    });
                    // Initial color for Indexed is index 0, per the PLRM.
                    crate::tint::install_indexed(&mut it.gfx, table, obj);
                    Ok(())
                }
                "DeviceN" => set_devicen(it, obj),
                "CIEBasedABC" | "CIEBasedA" | "CIEBasedDEF" | "CIEBasedDEFG" => {
                    let spec = parse_cie(it, &obj)?;
                    let then = crate::cie::Then::Space { src: obj.clone() };
                    set_cie(it, &obj, spec, then)
                }
                // `[/Pattern]` or `[/Pattern base]` (#1038): the colour is
                // the null pattern until `setcolor` gives one. The base,
                // an uncoloured pattern's component space, is a device
                // space; it reads back as an array, as in gs.
                "Pattern" => {
                    let (base, src) = match a.len() {
                        1 => (None, Object::array(vec![Object::name("Pattern")])),
                        2 => {
                            let b = a.get(1).expect("len checked");
                            // A DeviceN or Separation base (#1639).
                            if crate::tint::is_devicen(&b) || crate::tint::is_separation(&b) {
                                return set_pattern_over(it, b, obj);
                            }
                            // A CIE-based base (#1731): sampled first, then
                            // `setcolorspace` runs again.
                            if crate::cie::family(&b).is_some() {
                                let Some(space) = cie_ready(it, &b, || again(&obj))? else {
                                    return Ok(());
                                };
                                it.pending_cie = None;
                                let base = ColorSpace::Cie { space, src: b };
                                it.gfx.set_colorspace(ColorSpace::Pattern {
                                    base: Some(Box::new(base)),
                                    src: obj,
                                });
                                return Ok(());
                            }
                            let name = match &b.value {
                                // gs: a CIE-based family's name alone.
                                Value::Name(n) if crate::cie::is_family_name(n) => {
                                    return Err(PsError::Typecheck);
                                }
                                Value::Name(n) => n.clone(),
                                Value::Array(inner) if !inner.is_empty() => {
                                    match inner.get(0).map(|o| o.value) {
                                        Some(Value::Name(n)) => n,
                                        _ => return Err(PsError::Typecheck),
                                    }
                                }
                                _ => return Err(PsError::Typecheck),
                            };
                            // gs: a Pattern base is a `typecheck` (#1639).
                            if &*name == "Pattern" {
                                return Err(PsError::Typecheck);
                            }
                            let cs = device_space(&name)
                                .ok_or_else(|| PsError::Undefined(name.to_string()))?;
                            let src = Object::array(vec![
                                Object::name("Pattern"),
                                Object::array(vec![Object::name(&name)]),
                            ]);
                            (Some(Box::new(cs)), src)
                        }
                        _ => return Err(PsError::Rangecheck),
                    };
                    it.gfx.set_colorspace(ColorSpace::Pattern { base, src });
                    Ok(())
                }
                "Separation" => {
                    // Checked as gs checks it (#1639): the length, the colorant
                    // (a name or a string), the tint transform, then the
                    // alternate. `/All` and `/None` paint without the tint
                    // transform (#1638); otherwise the colorant is kept only
                    // inside `src`.
                    let (mut spec, kind) = parse_separation(it, &obj)?;
                    // A CIE-based alternate is sampled first, `/All` and
                    // `/None` too (gs, #1731); `setcolorspace` runs again then.
                    if !ready_alternate(it, &mut spec, || again(&obj))? {
                        return Ok(());
                    }
                    it.pending_cie = None;
                    let (alt, proc, cie) = (spec.alt_ncomp as u32, spec.tint, spec.cie);
                    it.gfx.set_colorspace(ColorSpace::Separation {
                        alt_ncomp: alt,
                        tint_proc: proc.clone(),
                        src: obj.clone(),
                        kind,
                        cie: cie.clone(),
                    });
                    // Initial color is tint 1.0 (full colorant), per the
                    // PLRM — run the transform like any setcolor.
                    it.gfx.set_spot(1.0);
                    if kind != crate::tint::SepKind::Spot {
                        set_special_separation(it, kind, 1.0);
                        return Ok(());
                    }
                    it.begin_postop(
                        PostOp::SeparationColor {
                            alt_ncomp: alt,
                            cie,
                        },
                        vec![Object::real(1.0)],
                        &proc,
                    )
                }
                _ => Err(PsError::Undefined(family.to_string())),
            }
        }
        _ => Err(PsError::Typecheck),
    }
}

/// What [`find_cie`] found for a CIE-based space.
enum Found {
    /// The space, sampled before (or with no procedures to sample).
    Space(Rc<crate::cie::Space>),
    /// Its procedures must be sampled: the spec and its cache key.
    Sample(Box<(crate::cie::Spec, Option<crate::cie::Key>)>),
}

/// The CIE-based space `obj`, read into `spec` (#1698), if it needs no
/// sampling. The space in force, when `obj` is the very array it was set from,
/// is not looked at again (gs: even if the array has changed since); one equal
/// by content to a space already sampled is taken from `Interp::cie_cache`;
/// any other has its procedures sampled.
fn find_cie(it: &mut Interp, obj: &Object, mut spec: crate::cie::Spec) -> Result<Found, PsError> {
    if let (ColorSpace::Cie { space, src }, Value::Array(a)) = (it.gfx.colorspace(), &obj.value)
        && let Value::Array(b) = &src.value
        && a.same_object(b)
    {
        return Ok(Found::Space(space.clone()));
    }
    let mut budget = crate::cie::KEY_BUDGET;
    let mut found = None;
    for i in (0..it.cie_cache.len()).rev() {
        let mut scanned = 0;
        let same = it.cie_cache[i].0.matches(&spec, &mut budget, &mut scanned);
        // A `CIEBasedDEF(G)` table compared with each kept one (#1274),
        // charged entry by entry.
        it.charge_scan(scanned)?;
        if same {
            found = Some(i);
            break;
        }
    }
    it.poll_limits(walk_steps(crate::cie::KEY_BUDGET - budget))?;
    if let Some(i) = found {
        let entry = it.cie_cache.remove(i);
        let space = entry.1.clone();
        it.cie_cache.push(entry);
        return Ok(Found::Space(space));
    }
    // The key copies the procedures (at most `KEY_BUDGET` elements), and the
    // space holds a table per procedure, a copy of a `CIEBasedDEF(G)` table
    // and its grid: their size is counted first, without copying, and all of
    // it asked of the memory cap, and the walks, the table copy and the
    // grid's nodes charged, before anything is copied or built (Codex round 1
    // on #1724; #1274).
    let mut budget = crate::cie::KEY_BUDGET;
    let size = spec.key_size(&mut budget);
    let elements = crate::cie::KEY_BUDGET - budget;
    it.poll_limits(walk_steps(elements.saturating_mul(2)))?;
    let key_bytes = size.map_or(0, |strings| {
        elements
            .saturating_mul(std::mem::size_of::<Object>())
            .saturating_add(strings)
    });
    it.check_alloc(key_bytes.saturating_add(spec.space_bytes()))?;
    it.charge_scan(spec.table_bytes())?;
    it.poll_limits(spec.grid_steps())?;
    spec.copy_table()?;
    let mut budget = crate::cie::KEY_BUDGET;
    let key = size.and_then(|_| spec.key(&mut budget));
    if let Some(space) = spec.build_plain(&mut || it.poll_limits(0)) {
        let space = Rc::new(space?);
        if let Some(key) = key {
            it.remember_cie(key, space.clone());
        }
        return Ok(Found::Space(space));
    }
    Ok(Found::Sample(Box::new((spec, key))))
}

/// Read and check the CIE-based space `obj` ([`crate::cie::parse`]), its
/// table's strings and arrays charged as walked, whether or not it is good
/// (#1274).
fn parse_cie(it: &mut Interp, obj: &Object) -> Result<crate::cie::Spec, PsError> {
    let mut walked = 0;
    let spec = crate::cie::parse(obj, &mut walked);
    it.poll_limits(walk_steps(walked))?;
    spec
}

/// [`crate::tint::parse`] of a DeviceN space, the tables of any CIE-based
/// spaces in it charged as walked whether or not it is good (#1274).
pub(super) fn parse_tint(it: &mut Interp, obj: &Object) -> Result<crate::tint::Spec, PsError> {
    let mut walked = 0;
    let spec = crate::tint::parse(obj, 0, &mut walked);
    if walked > 0 {
        it.poll_limits(walk_steps(walked))?;
    }
    spec
}

/// [`crate::tint::parse_separation`], a CIE-based alternate's table charged
/// as walked whether or not the space is good (#1274).
pub(super) fn parse_separation(
    it: &mut Interp,
    obj: &Object,
) -> Result<(crate::tint::Spec, crate::tint::SepKind), PsError> {
    let mut walked = 0;
    let spec = crate::tint::parse_separation(obj, &mut walked);
    if walked > 0 {
        it.poll_limits(walk_steps(walked))?;
    }
    spec
}

/// `setcolorspace` of a CIE-based space `obj`, read into `spec` (#1698), or
/// of an Indexed space over one (`then`): installed at once when
/// [`find_cie`] has the space, else when its procedures are sampled, through
/// the machine.
fn set_cie(
    it: &mut Interp,
    obj: &Object,
    spec: crate::cie::Spec,
    then: crate::cie::Then,
) -> Result<(), PsError> {
    match find_cie(it, obj, spec)? {
        Found::Space(space) => install_cie(it, space, then),
        Found::Sample(sample) => {
            let (spec, key) = *sample;
            it.begin_cie(crate::cie::Run::new(spec, key, then))
        }
    }
}

/// The sampled space of `obj`, a CIE-based array that another space or an
/// operator uses (#1731): a Separation or DeviceN alternate, a Pattern base,
/// a shading's space. Found as `setcolorspace` finds one ([`find_cie`]), or
/// the one just sampled for this operator (`Interp::pending_cie`, by the
/// array). `None` when its procedures are being sampled now: `retry` (the
/// operator, after any operands it took off the stack) runs when they are
/// done. Checks the array first.
pub(crate) fn cie_ready(
    it: &mut Interp,
    obj: &Object,
    retry: impl FnOnce() -> Vec<Object>,
) -> Result<Option<Rc<crate::cie::Space>>, PsError> {
    let spec = parse_cie(it, obj)?;
    if let Some((src, space)) = &it.pending_cie
        && let (Value::Array(a), Value::Array(b)) = (&src.value, &obj.value)
        && a.same_object(b)
    {
        return Ok(Some(space.clone()));
    }
    match find_cie(it, obj, spec)? {
        Found::Space(space) => Ok(Some(space)),
        Found::Sample(sample) => {
            let (spec, key) = *sample;
            let then = crate::cie::Then::Pending { src: obj.clone() };
            it.begin_cie_then(crate::cie::Run::new(spec, key, then), retry())?;
            Ok(None)
        }
    }
}

/// Make a Separation or DeviceN space's CIE-based alternate ready (#1731), as
/// [`cie_ready`] does: `false` when it is being sampled now and `retry` runs
/// after. A device alternate needs nothing.
pub(crate) fn ready_alternate(
    it: &mut Interp,
    spec: &mut crate::tint::Spec,
    retry: impl FnOnce() -> Vec<Object>,
) -> Result<bool, PsError> {
    let Some(alt) = spec.cie_alt.clone() else {
        return Ok(true);
    };
    match cie_ready(it, &alt, retry)? {
        Some(space) => {
            spec.cie = Some(space);
            Ok(true)
        }
        None => Ok(false),
    }
}

/// The body that runs `setcolorspace` again on `obj` once a CIE-based space
/// it holds is sampled (#1731): the operand goes back on the stack first.
fn again(obj: &Object) -> Vec<Object> {
    vec![
        obj.clone(),
        Object::exec(Value::Operator(crate::object::Operator {
            name: "setcolorspace",
            func: setcolorspace,
        })),
    ]
}

/// Install a sampled CIE-based space, with its initial colour (each
/// component 0, clamped into its range), or the Indexed space over it, each
/// entry converted (a lookup byte maps onto its component's range, per the
/// PLRM), with index 0 as its colour.
pub(crate) fn install_cie(
    it: &mut Interp,
    space: Rc<crate::cie::Space>,
    then: crate::cie::Then,
) -> Result<(), PsError> {
    match then {
        crate::cie::Then::Space { src } => {
            let initial = space.initial();
            set_cie_color(it, &space, &initial);
            it.gfx.set_colorspace(ColorSpace::Cie { space, src });
        }
        // An operator's space: found again when the operator runs again.
        crate::cie::Then::Pending { src } => it.pending_cie = Some((src, space)),
        crate::cie::Then::Indexed { hival, lookup, src } => {
            let n = space.n();
            // alloc-checked: (hival + 1) * 3 floats were asked of the memory
            // cap before the base was sampled (the Indexed arm above).
            let mut alt = Vec::new();
            alt.try_reserve_exact((hival as usize + 1) * 3)
                .map_err(|_| PsError::Limitcheck)?;
            // alloc-checked: at most four components.
            let lo_hi: Vec<(f64, f64)> = (0..n)
                .map(|k| {
                    (
                        space.clamp(k, f64::NEG_INFINITY),
                        space.clamp(k, f64::INFINITY),
                    )
                })
                .collect();
            for entry in lookup.chunks_exact(n) {
                let mut c = [0.0; 4];
                for (k, (&byte, &(lo, hi))) in entry.iter().zip(&lo_hi).enumerate() {
                    c[k] = lo + f64::from(byte) / 255.0 * (hi - lo);
                }
                let (r, g, b) = space.rgb(&c[..n]);
                alt.extend([r as f32, g as f32, b as f32]);
            }
            let table = Rc::new(IndexedTable {
                base_ncomp: n as u32,
                hival,
                lookup,
                alt: Some((3, alt)),
                no_ink: false,
                cmyk: it.gfx.cmyk_model(),
            });
            crate::tint::install_indexed(&mut it.gfx, table, src);
        }
    }
    Ok(())
}

/// Make `c` (already in range) the current colour of a CIE-based space: kept
/// for `currentcolor`, painted converted.
fn set_cie_color(it: &mut Interp, space: &crate::cie::Space, c: &[f64]) {
    let (r, g, b) = space.rgb(c);
    it.gfx.set_rgb(r, g, b);
    // alloc-checked: at most four components.
    it.gfx
        .set_devn(c.iter().map(|&v| v as f32).collect::<Vec<_>>().into());
}

/// A device space comes with its initial colour in gs; pscat leaves the
/// painting colour alone (changing it would move renders), but a CMYK
/// space reads back the PLRM's initial `0 0 0 1` (#513).
fn set_device_space(it: &mut Interp, cs: ColorSpace) {
    if matches!(cs, ColorSpace::Cmyk) {
        it.gfx.set_native_cmyk([0.0, 0.0, 0.0, 1.0]);
    }
    it.gfx.set_colorspace(cs);
}

/// `- currentcolor comp1 ... compn` -- the components of the current
/// colour in the current space (#513): one for Gray, three for RGB, four
/// for CMYK, and the index (an integer) or the tint for Indexed and
/// Separation. Rounded to the `f32` they are held as, as gs prints them.
fn currentcolor(it: &mut Interp) -> Result<(), PsError> {
    it.gfx.note_colour_space_read();
    let out: Vec<Object> = match it.gfx.colorspace() {
        ColorSpace::Gray => vec![Object::real(f32_readback(it.gfx.rgb().0))],
        ColorSpace::Rgb => {
            let (r, g, b) = it.gfx.rgb();
            [r, g, b]
                .into_iter()
                .map(|v| Object::real(f32_readback(v)))
                .collect()
        }
        ColorSpace::Cmyk => it
            .gfx
            .cmyk()
            .into_iter()
            .map(|v| Object::real(f32_readback(v)))
            .collect(),
        ColorSpace::Indexed { .. } => vec![Object::int(it.gfx.spot() as i64)],
        ColorSpace::Separation { .. } => vec![Object::real(f32_readback(f64::from(it.gfx.spot())))],
        ColorSpace::Cie { space, .. } => {
            let n = space.n();
            let comps = it.gfx.devn();
            (0..n)
                .map(|k| {
                    let v = comps.and_then(|c| c.get(k)).copied().unwrap_or(0.0);
                    Object::real(f32_readback(f64::from(v)))
                })
                .collect()
        }
        ColorSpace::DeviceN { dn, .. } => {
            let n = dn.n;
            let comps = it.gfx.devn().cloned();
            (0..n)
                .map(|k| {
                    let v = comps
                        .as_ref()
                        .and_then(|c| c.get(k))
                        .copied()
                        .unwrap_or(1.0);
                    Object::real(f32_readback(f64::from(v)))
                })
                .collect()
        }
        // The pattern dictionary, after an uncoloured pattern's components
        // in the base space; `null` for the null pattern (gs).
        ColorSpace::Pattern { base, .. } => match it.gfx.pattern() {
            None => vec![Object::lit(Value::Null)],
            Some(p) => {
                let mut out = Vec::new();
                if p.pattern.uncolored()
                    && let Some(base) = base
                {
                    out = base_components(it, base);
                }
                out.push(p.dict.clone());
                out
            }
        },
    };
    for o in out {
        it.push(o);
    }
    Ok(())
}

fn currentcolorspace(it: &mut Interp) -> Result<(), PsError> {
    it.gfx.note_colour_space_read();
    let obj = match it.gfx.colorspace() {
        ColorSpace::Gray => Object::array(vec![Object::name("DeviceGray")]),
        ColorSpace::Rgb => Object::array(vec![Object::name("DeviceRGB")]),
        ColorSpace::Cmyk => Object::array(vec![Object::name("DeviceCMYK")]),
        ColorSpace::Indexed { src, .. }
        | ColorSpace::Separation { src, .. }
        | ColorSpace::DeviceN { src, .. }
        | ColorSpace::Cie { src, .. }
        | ColorSpace::Pattern { src, .. } => src.clone(),
    };
    it.push(obj);
    Ok(())
}

/// Component count of the current space's *setcolor operands* (for
/// Indexed that's one index; for Separation one tint).
fn setcolor(it: &mut Interp) -> Result<(), PsError> {
    // A paint recording (#1738): the colour comes from the space in force.
    it.gfx.note_colour_space_read();
    match it.gfx.colorspace().clone() {
        ColorSpace::Gray => {
            let g = it.pop_f64()?;
            it.gfx.set_rgb(g, g, g);
            Ok(())
        }
        ColorSpace::Rgb => {
            let b = it.pop_f64()?;
            let g = it.pop_f64()?;
            let r = it.pop_f64()?;
            it.gfx.set_rgb(r, g, b);
            Ok(())
        }
        ColorSpace::Cmyk => {
            let k = it.pop_f64()?;
            let y = it.pop_f64()?;
            let m = it.pop_f64()?;
            let c = it.pop_f64()?;
            it.gfx.set_cmyk(c, m, y, k);
            Ok(())
        }
        ColorSpace::Indexed { table, .. } => {
            // Out-of-range indices clamp, pinned against gs (the PLRM
            // says rangecheck; gs renders — so do we).
            let idx = it.pop_int()?.clamp(0, i64::from(table.hival));
            it.gfx.set_indexed(&table, idx as usize);
            it.gfx.set_spot(idx as f64);
            Ok(())
        }
        ColorSpace::Separation {
            alt_ncomp,
            tint_proc,
            kind,
            cie,
            ..
        } => {
            let tint = it.pop_f64()?.clamp(0.0, 1.0);
            it.gfx.set_spot(tint);
            if kind != crate::tint::SepKind::Spot {
                set_special_separation(it, kind, tint);
                return Ok(());
            }
            it.begin_postop(
                PostOp::SeparationColor { alt_ncomp, cie },
                vec![Object::real(tint)],
                &tint_proc,
            )
        }
        ColorSpace::DeviceN { dn, .. } => set_devicen_color(it, dn),
        ColorSpace::Pattern { base, .. } => set_pattern_color(it, base.as_deref()),
        // n numbers, checked before any is taken (gs: `stackunderflow`,
        // `typecheck`, the operands left), each clamped into its range.
        ColorSpace::Cie { space, .. } => {
            let n = space.n();
            let len = it.ostack.len();
            if len < n {
                return Err(PsError::StackUnderflow);
            }
            let mut c = [0.0; 4];
            for (k, o) in it.ostack[len - n..].iter().enumerate() {
                c[k] = space.clamp(k, o.num().ok_or(PsError::Typecheck)?.to_f64());
            }
            for _ in 0..n {
                it.pop()?;
            }
            set_cie_color(it, &space, &c[..n]);
            Ok(())
        }
    }
}

/// The colour of a Separation `/All` or `/None` tint (#1638), with no call
/// of the tint transform, as gs's `setcolor` makes it: `/All` paints
/// `1 - tint` gray whatever the alternate; `/None` paints nothing (the
/// colour reads back 0 0 0, as gs reads it back).
fn set_special_separation(it: &mut Interp, kind: crate::tint::SepKind, tint: f64) {
    let g = if kind == crate::tint::SepKind::All {
        1.0 - if tint.is_nan() { 0.0 } else { tint }
    } else {
        0.0
    };
    it.gfx.set_rgb(g, g, g);
}

/// The steps a walk of `elements` procedure or attribute elements is charged.
fn walk_steps(elements: usize) -> u64 {
    (elements / 64 + 1) as u64
}

/// The calculator form of a DeviceN space's tint transform, or `None` when
/// it must be sampled; the walk is charged.
pub(super) fn compile_tint(
    it: &mut Interp,
    spec: &crate::tint::Spec,
) -> Result<Option<crate::tint::Calc>, PsError> {
    // The top level's length, looked at before the walk: a long procedure
    // is charged before it is read (the walk stops at `CALC_MAX_ELEMENTS`).
    if let Value::Array(a) = &spec.tint.value {
        it.poll_limits(walk_steps(a.len().min(crate::tint::CALC_MAX_ELEMENTS)))?;
    }
    let mut walked = 0;
    let calc = crate::tint::Calc::compile(&spec.tint, &mut walked);
    it.poll_limits(walk_steps(walked))?;
    Ok(calc)
}

/// `[/DeviceN names alt tint attrs?] setcolorspace` (#1275). A tint transform
/// that is a calculator function is installed at once; any other is sampled
/// first, by a run of calls through the machine (`crate::tint::Run`), with
/// the operand left on the stack under them as gs leaves it, and installed
/// when the run is done. A space equal by content to the DeviceN space in
/// force reuses its samples, as gs does (it does not call the procedure
/// again); the colour is still reset to its initial value.
fn set_devicen(it: &mut Interp, obj: Object) -> Result<(), PsError> {
    let mut spec = parse_tint(it, &obj)?;
    it.poll_limits(walk_steps(spec.walked))?;
    // A CIE-based alternate is sampled first (#1731): `setcolorspace` runs
    // again then.
    if !ready_alternate(it, &mut spec, || again(&obj))? {
        return Ok(());
    }
    it.pending_cie = None;
    if let Some(calc) = compile_tint(it, &spec)? {
        let dn = crate::tint::device_n(
            spec,
            crate::tint::TintFn::Calc(Rc::new(calc)),
            it.gfx.cmyk_model(),
        );
        crate::tint::install(&mut it.gfx, dn, obj);
        return Ok(());
    }
    if spec.n > crate::tint::MAX_SAMPLED_INPUTS {
        return Err(PsError::Rangecheck);
    }
    if let Some(dn) = same_sampled_space(it, &obj)? {
        crate::tint::install(&mut it.gfx, dn, obj);
        return Ok(());
    }
    // The copy the same-space test compares with later, made (and charged)
    // before the procedure runs and can change it.
    const BUDGET: usize = 1 << 16;
    let mut budget = BUDGET;
    let key = crate::tint::snapshot(&obj, &mut budget);
    it.check_alloc((BUDGET - budget).saturating_mul(std::mem::size_of::<Object>()))?;
    it.poll_limits(walk_steps(BUDGET - budget))?;
    let spec = crate::tint::Spec { key, ..spec };
    begin_sampling(it, spec, obj, |spec, src| crate::tint::Then::Space {
        spec,
        src,
    })
}

/// The DeviceN space in force, when it is sampled and `obj` names the same
/// colorants, alternate and tint transform (by content).
fn same_sampled_space(
    it: &mut Interp,
    obj: &Object,
) -> Result<Option<Rc<crate::tint::DeviceN>>, PsError> {
    let ColorSpace::DeviceN { dn, .. } = it.gfx.colorspace() else {
        return Ok(None);
    };
    // Compared with the copy kept when it was sampled, not with its
    // operand: the program may have changed that array since (Codex round
    // 1 on #1618).
    let Some(key) = dn.key.as_ref() else {
        return Ok(None);
    };
    let (Value::Array(a), Value::Array(b)) = (&obj.value, &key.value) else {
        return Ok(None);
    };
    const BUDGET: usize = 1 << 16;
    let mut budget = BUDGET;
    let same = (0..4).all(|i| match (a.get(i), b.get(i)) {
        (Some(x), Some(y)) => crate::tint::same_content(&x, &y, &mut budget),
        _ => false,
    });
    let dn = dn.clone();
    it.poll_limits(walk_steps(BUDGET - budget))?;
    Ok(same.then_some(dn))
}

/// Start sampling `spec`'s tint transform for `setcolorspace`: `obj` goes
/// back on the stack, under the calls, and `then` says what is installed.
fn begin_sampling(
    it: &mut Interp,
    spec: crate::tint::Spec,
    obj: Object,
    then: impl FnOnce(crate::tint::Spec, Object) -> crate::tint::Then,
) -> Result<(), PsError> {
    let (n, m) = (spec.n, spec.alt_ncomp);
    it.check_alloc(crate::tint::Run::table_bytes(n, m))?;
    let proc = spec.tint.clone();
    let range = spec.out_range();
    let run = crate::tint::Run::new(proc, n, m, then(spec, obj.clone()))
        .ranged(range)
        .keeping_operand();
    it.push(obj);
    if let Err(e) = it.begin_tint(run, None) {
        it.pop()?;
        return Err(e);
    }
    Ok(())
}

/// `[/Indexed [/DeviceN ...] hival lookup] setcolorspace` (#1275): each
/// entry through the tint transform's function, now (a calculator function
/// at once; a procedure once sampled).
fn set_indexed_devicen(
    it: &mut Interp,
    spec: crate::tint::Spec,
    hival: u32,
    lookup: Vec<u8>,
    obj: Object,
) -> Result<(), PsError> {
    it.poll_limits(walk_steps(spec.walked))?;
    if let Some(calc) = compile_tint(it, &spec)? {
        let dn = crate::tint::device_n(
            spec,
            crate::tint::TintFn::Calc(Rc::new(calc)),
            it.gfx.cmyk_model(),
        );
        it.check_alloc(
            (hival as usize + 1)
                .saturating_mul(dn.entry_ncomp())
                .saturating_mul(std::mem::size_of::<f32>()),
        )?;
        let table = crate::tint::indexed_table(&dn, hival, lookup, &mut |steps| {
            it.poll_limits(steps as u64)
        })?;
        crate::tint::install_indexed(&mut it.gfx, Rc::new(table), obj);
        return Ok(());
    }
    if spec.n > crate::tint::MAX_SAMPLED_INPUTS {
        return Err(PsError::Rangecheck);
    }
    // The entries' conversion, done when the sampling run finishes (outside
    // any operator), charged now: each entry reads its sampled function's
    // corners (Codex round 1 on #1618).
    it.poll_limits(
        ((hival as usize + 1).saturating_mul(crate::tint::sampled_cost(spec.n)) as u64)
            .saturating_add(walk_steps(hival as usize + 1)),
    )?;
    it.check_alloc(
        (hival as usize + 1)
            .saturating_mul(spec.entry_ncomp())
            .saturating_mul(std::mem::size_of::<f32>()),
    )?;
    begin_sampling(it, spec, obj, |spec, src| crate::tint::Then::Indexed {
        spec,
        hival,
        lookup,
        src,
    })
}

/// `setcolor` in a DeviceN space (#1275): n numbers, checked before any is
/// taken (`stackunderflow`, `typecheck`), each clamped to 0..1. The tint
/// transform runs on them, as Separation's does; a space whose names are
/// all `/None` or `/All` takes the colour from its function instead, as gs
/// does.
fn set_devicen_color(it: &mut Interp, dn: Rc<crate::tint::DeviceN>) -> Result<(), PsError> {
    let n = dn.n;
    let len = it.ostack.len();
    if len < n {
        return Err(PsError::StackUnderflow);
    }
    // alloc-checked: n is at most MAX_COLORANTS (64).
    let mut comps = Vec::with_capacity(n);
    for o in &it.ostack[len - n..] {
        let v = o.num().ok_or(PsError::Typecheck)?.to_f64();
        comps.push(if v.is_nan() { 0.0 } else { v.clamp(0.0, 1.0) });
    }
    for _ in 0..n {
        it.pop()?;
    }
    // alloc-checked: n is at most MAX_COLORANTS (64).
    it.gfx
        .set_devn(comps.iter().map(|&v| v as f32).collect::<Vec<_>>().into());
    if dn.special != crate::tint::Special::Normal {
        crate::tint::apply_color(&mut it.gfx, &dn, &comps);
        return Ok(());
    }
    let operands = comps.into_iter().map(Object::real).collect();
    it.begin_postop(
        PostOp::SeparationColor {
            alt_ncomp: dn.alt_ncomp as u32,
            cie: dn.cie.clone(),
        },
        operands,
        &dn.tint,
    )
}

/// `[/Pattern base] setcolorspace` over a DeviceN or Separation `base` (#1639):
/// an uncoloured pattern's components are the base's, and take their colour
/// from the tint transform's function, as in gs (which samples it here, every
/// time, and calls nothing in `setcolor`). A calculator function is installed
/// at once; any other procedure is sampled first, as `setcolorspace` of the
/// base itself would (`obj`, the operand, stays under the calls). A `/All`
/// Separation base paints `1 - tint` gray and `/None` black (gs raises
/// `unregistered` at the first mark in a `/None` one), with no call.
fn set_pattern_over(it: &mut Interp, base: Object, obj: Object) -> Result<(), PsError> {
    let (mut spec, kind) = if crate::tint::is_devicen(&base) {
        (parse_tint(it, &base)?, crate::tint::SepKind::Spot)
    } else {
        parse_separation(it, &base)?
    };
    it.poll_limits(walk_steps(spec.walked))?;
    // A CIE-based alternate (#1731): sampled first, then `setcolorspace` runs
    // again.
    if !ready_alternate(it, &mut spec, || again(&obj))? {
        return Ok(());
    }
    it.pending_cie = None;
    match kind {
        crate::tint::SepKind::None => {
            it.gfx.set_colorspace(ColorSpace::Pattern {
                base: Some(Box::new(ColorSpace::Separation {
                    alt_ncomp: spec.alt_ncomp as u32,
                    tint_proc: spec.tint,
                    src: base,
                    kind,
                    cie: spec.cie,
                })),
                src: obj,
            });
            return Ok(());
        }
        crate::tint::SepKind::All => {
            let func = crate::tint::TintFn::Calc(Rc::new(crate::tint::Calc::empty()));
            let dn = crate::tint::device_n(spec, func, it.gfx.cmyk_model());
            crate::tint::install_pattern(&mut it.gfx, dn, base, obj);
            return Ok(());
        }
        crate::tint::SepKind::Spot => {}
    }
    if let Some(calc) = compile_tint(it, &spec)? {
        let dn = crate::tint::device_n(
            spec,
            crate::tint::TintFn::Calc(Rc::new(calc)),
            it.gfx.cmyk_model(),
        );
        crate::tint::install_pattern(&mut it.gfx, dn, base, obj);
        return Ok(());
    }
    if spec.n > crate::tint::MAX_SAMPLED_INPUTS {
        return Err(PsError::Rangecheck);
    }
    begin_sampling(it, spec, obj, |spec, src| crate::tint::Then::Pattern {
        spec,
        base,
        src,
    })
}

/// The current colour's components in a device `base` space, as
/// `currentcolor` gives them.
fn base_components(it: &Interp, base: &ColorSpace) -> Vec<Object> {
    let real = |v: f64| Object::real(f32_readback(v));
    match base {
        ColorSpace::Separation { .. } => {
            let tint = it
                .gfx
                .devn()
                .and_then(|c| c.first())
                .copied()
                .unwrap_or(1.0);
            vec![real(f64::from(tint))]
        }
        ColorSpace::DeviceN { dn, .. } => {
            let comps = it.gfx.devn();
            (0..dn.n)
                .map(|k| {
                    real(f64::from(
                        comps.and_then(|c| c.get(k)).copied().unwrap_or(1.0),
                    ))
                })
                .collect()
        }
        ColorSpace::Rgb => {
            let (r, g, b) = it.gfx.rgb();
            vec![real(r), real(g), real(b)]
        }
        ColorSpace::Cmyk => it.gfx.cmyk().into_iter().map(real).collect(),
        // As set, clamped into their ranges (#1731).
        ColorSpace::Cie { space, .. } => {
            let comps = it.gfx.devn();
            (0..space.n())
                .map(|k| {
                    real(f64::from(
                        comps.and_then(|c| c.get(k)).copied().unwrap_or(0.0),
                    ))
                })
                .collect()
        }
        _ => vec![real(it.gfx.rgb().0)],
    }
}

/// The pattern dictionary on top of the stack and its tile (#1038):
/// `typecheck` for a non-dictionary, `undefined` for a dictionary
/// `makepattern` did not return (gs).
fn top_pattern(it: &Interp) -> Result<(Object, crate::pattern::PatternRef), PsError> {
    let top = it.ostack.last().ok_or(PsError::StackUnderflow)?;
    let Value::Dict(d) = &top.value else {
        return Err(PsError::Typecheck);
    };
    let tile = it
        .pattern_lazy(d)
        .ok_or_else(|| PsError::Undefined("Implementation".to_string()))?;
    Ok((top.clone(), tile))
}

/// `setcolor` in a pattern space (#1038): `pattern` alone, or an
/// uncoloured pattern's components in the base space under it. Checked
/// before anything is popped. With no base (`[/Pattern]`) an uncoloured
/// pattern takes no components and paints in the colour already set, as
/// gs takes it.
fn set_pattern_color(it: &mut Interp, base: Option<&ColorSpace>) -> Result<(), PsError> {
    let (dict, tile) = top_pattern(it)?;
    let n = match base {
        Some(base) if tile.uncolored() => base.ncomp() as usize,
        _ => 0,
    };
    let len = it.ostack.len();
    if len < n + 1 {
        return Err(PsError::StackUnderflow);
    }
    // alloc-checked: n is at most MAX_COLORANTS (64).
    let mut comps = [0f64; crate::tint::MAX_COLORANTS];
    for (slot, o) in comps.iter_mut().zip(&it.ostack[len - 1 - n..len - 1]) {
        *slot = o.num().ok_or(PsError::Typecheck)?.to_f64();
    }
    // A DeviceN or Separation base (#1639): the colour from its function, made
    // and charged before anything is taken or set, so a stop leaves the
    // operands as they were.
    let painted = match base {
        Some(ColorSpace::DeviceN { dn, .. }) if n > 0 => {
            for v in &mut comps[..n] {
                *v = if v.is_nan() { 0.0 } else { v.clamp(0.0, 1.0) };
            }
            let (painted, ops) = crate::tint::color_of(dn, &comps[..n]);
            it.poll_limits(ops as u64)?;
            Some(painted)
        }
        // A CIE-based base (#1731): each component clamped into its range.
        Some(ColorSpace::Cie { space, .. }) if n > 0 => {
            for (k, v) in comps[..n].iter_mut().enumerate() {
                *v = space.clamp(k, *v);
            }
            let (r, g, b) = space.rgb(&comps[..n]);
            Some(crate::tint::Painted::Rgb(r, g, b))
        }
        _ => None,
    };
    it.ostack.truncate(len - 1 - n);
    if let Some(painted) = painted {
        // alloc-checked: n is at most MAX_COLORANTS (64).
        let held: Vec<f32> = comps[..n].iter().map(|&v| v as f32).collect();
        it.gfx.set_devn(held.into());
        crate::tint::set_painted(&mut it.gfx, painted);
    } else if n > 0 && matches!(base, Some(ColorSpace::Separation { .. })) {
        // A `/None` base: no ink to take a colour from, but the tint reads
        // back as it was set.
        let tint = if comps[0].is_nan() {
            0.0
        } else {
            comps[0].clamp(0.0, 1.0)
        };
        it.gfx.set_devn(Rc::from([tint as f32]));
        it.gfx.set_rgb(0.0, 0.0, 0.0);
    } else {
        match n {
            1 => it.gfx.set_rgb(comps[0], comps[0], comps[0]),
            3 => it.gfx.set_rgb(comps[0], comps[1], comps[2]),
            4 => it.gfx.set_cmyk(comps[0], comps[1], comps[2], comps[3]),
            _ => {}
        }
    }
    it.gfx.set_pattern(crate::gfx::PatternColor {
        pattern: tile,
        dict,
    });
    Ok(())
}

/// `pattern setpattern` / `comp1 ... compn pattern setpattern` (#1038):
/// outside a pattern space, first set `[/Pattern cs]` over the current
/// space `cs` (gs does this for coloured patterns too), then `setcolor`.
/// A current space that is not a device space gives a pattern space
/// with no base.
fn setpattern(it: &mut Interp) -> Result<(), PsError> {
    top_pattern(it)?;
    if !matches!(it.gfx.colorspace(), ColorSpace::Pattern { .. }) {
        let base = match it.gfx.colorspace() {
            cs @ (ColorSpace::Gray
            | ColorSpace::Rgb
            | ColorSpace::Cmyk
            | ColorSpace::DeviceN { .. }
            | ColorSpace::Cie { .. }) => Some(Box::new(cs.clone())),
            _ => None,
        };
        currentcolorspace(it)?;
        let current = it.pop()?;
        let src = Object::array(vec![Object::name("Pattern"), current]);
        it.gfx.set_colorspace(ColorSpace::Pattern { base, src });
    }
    setcolor(it)
}

/// `dict matrix makepattern pattern` (#1038, #1298): PatternType 1
/// (tiling) or 2 (shading). The pattern matrix is `matrix` times the CTM;
/// the dictionary returned is a copy of `dict` with an `/Implementation`
/// entry, as in gs. A tiling pattern's `PaintProc` runs at the pattern's
/// first use, as in gs (`crate::pattern`, #1341).
/// Errors as gs gives them: a missing key is `undefined`, a value of the
/// wrong type `typecheck`, out of range (including an empty or inverted
/// `/BBox` and a zero step) `rangecheck`. gs takes a real PatternType with
/// a whole value (`2.0`).
fn makepattern(it: &mut Interp) -> Result<(), PsError> {
    let len = it.ostack.len();
    if len < 2 {
        return Err(PsError::StackUnderflow);
    }
    let matrix = super::matrix::read_matrix(&it.ostack[len - 1]).map_err(|_| PsError::Typecheck)?;
    let Value::Dict(d) = &it.ostack[len - 2].value else {
        return Err(PsError::Typecheck);
    };
    let d = d.clone();
    let pattern_type = match d.borrow().get("PatternType").map(|o| o.value) {
        None => return Err(PsError::Undefined("PatternType".to_string())),
        Some(Value::Integer(n)) => n as f64,
        Some(Value::Real(r)) => r,
        Some(_) => return Err(PsError::Typecheck),
    };
    if pattern_type == 2.0 {
        return make_shading_pattern(it, &d, matrix);
    }
    if pattern_type != 1.0 {
        return Err(PsError::Rangecheck);
    }
    let (spec, proc) = {
        let dict = d.borrow();
        let get = |key: &str| {
            dict.get(key)
                .ok_or_else(|| PsError::Undefined(key.to_string()))
        };
        let int = |key: &str| match get(key)?.value {
            Value::Integer(n) => Ok(n),
            _ => Err(PsError::Typecheck),
        };
        let num = |o: &Object| o.num().map(|n| n.to_f64()).ok_or(PsError::Typecheck);
        let paint_type = int("PaintType")?;
        let tiling_type = int("TilingType")?;
        if !(1..=2).contains(&paint_type) || !(1..=3).contains(&tiling_type) {
            return Err(PsError::Rangecheck);
        }
        let Value::Array(bbox) = get("BBox")?.value else {
            return Err(PsError::Typecheck);
        };
        if bbox.len() != 4 {
            return Err(PsError::Rangecheck);
        }
        let mut b = [0f64; 4];
        for (i, slot) in b.iter_mut().enumerate() {
            *slot = num(&bbox.get(i).expect("len checked"))?;
        }
        let xstep = num(&get("XStep")?)?;
        let ystep = num(&get("YStep")?)?;
        let proc = get("PaintProc")?;
        if !proc.executable || !matches!(proc.value, Value::Array(_)) {
            return Err(PsError::Typecheck);
        }
        if !(b[0] < b[2] && b[1] < b[3] && b.iter().all(|v| v.is_finite()))
            || xstep == 0.0
            || ystep == 0.0
            || !xstep.is_finite()
            || !ystep.is_finite()
        {
            return Err(PsError::Rangecheck);
        }
        let spec = crate::pattern::TileSpec {
            uncolored: paint_type == 2,
            tiling_type: tiling_type as u8,
            bbox: b,
            xstep,
            ystep,
            matrix: it.gfx.ctm().pre_concat(matrix),
        };
        (spec, proc)
    };
    if matrix.invert().is_none() {
        return Err(PsError::Typecheck);
    }
    let copy = pattern_copy(&d)?;
    // The geometry is checked now; the `PaintProc` runs at first use
    // (#1341, `crate::pattern`).
    let lazy = it.gfx.make_pattern(spec, proc)?;
    it.remember_pattern(&copy, crate::pattern::PatternRef::Tile(lazy));
    it.ostack.truncate(len - 2);
    it.push(Object::lit(Value::Dict(copy)));
    Ok(())
}

/// The dictionary `makepattern` returns: a copy of `d` with an
/// `/Implementation` entry, as in gs.
fn pattern_copy(d: &Rc<std::cell::RefCell<Dict>>) -> Result<Rc<std::cell::RefCell<Dict>>, PsError> {
    let mut copy = Dict::new();
    for (k, v) in d.borrow().pairs() {
        copy.put_obj(&k, v)?;
    }
    copy.put("Implementation".into(), Object::array(Vec::new()));
    Ok(Rc::new(std::cell::RefCell::new(copy)))
}

/// `makepattern` of a PatternType 2 dictionary (#1298): its `/Shading`
/// is read as `shfill` reads one, with the same errors, plus its
/// `/Background`; a missing `/Shading` is `undefined`, one that is not a
/// dictionary `typecheck` (gs 10.07.1). `/ExtGState` is not read (gs takes
/// any value for it, and pscat has no ExtGState). A singular matrix is
/// taken, as gs takes it, and paints nothing. Nothing runs: a shading
/// pattern has no `PaintProc`.
fn make_shading_pattern(
    it: &mut Interp,
    d: &Rc<std::cell::RefCell<Dict>>,
    matrix: tiny_skia::Transform,
) -> Result<(), PsError> {
    // A DeviceN, Separation or CIE-based `/ColorSpace` (#1275, #1731) is made
    // ready first: sampling its procedures runs `makepattern` again after,
    // its operands as they were.
    let shading = d.borrow().get("Shading");
    let ready = match shading.as_ref().map(|o| &o.value) {
        Some(Value::Dict(sd)) => {
            let retry = crate::object::Operator {
                name: "makepattern",
                func: makepattern,
            };
            match super::shading::shading_space(it, sd, retry)? {
                None => return Ok(()),
                Some(ready) => ready,
            }
        }
        _ => None,
    };
    let probe = it.limit_probe();
    let (shading, background) = {
        let dict = d.borrow();
        let sh = dict
            .get("Shading")
            .ok_or_else(|| PsError::Undefined("Shading".to_string()))?;
        let Value::Dict(sd) = &sh.value else {
            return Err(PsError::Typecheck);
        };
        let sd = sd.borrow();
        let cmyk = it.gfx.cmyk_model();
        (
            crate::shading::parse_shading_dict(&sd, &probe, ready.as_ref(), cmyk)?,
            crate::shading::parse_background(&sd, ready.as_ref(), cmyk, &probe)?,
        )
    };
    // A DeviceN space's calculator operations, run building the stops, a
    // step each (Codex round 2 on #1618).
    if let Some(crate::shading::CsKind::DeviceN(dn)) = &ready {
        it.poll_limits(dn.spent.take())?;
    }
    let probe = it.limit_probe();
    let copy = pattern_copy(d)?;
    let to_device = it.gfx.ctm().pre_concat(matrix);
    let (sp, work) = it
        .gfx
        .make_shading_pattern(shading, background, to_device, &probe)?;
    it.charge_probed_steps(work / 1024);
    it.remember_pattern(&copy, crate::pattern::PatternRef::Shading(sp));
    let len = it.ostack.len();
    it.ostack.truncate(len - 2);
    it.push(Object::lit(Value::Dict(copy)));
    Ok(())
}
