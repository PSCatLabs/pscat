//! Colour rendering dictionaries: `setcolorrendering`, `currentcolorrendering`
//! and `findcolorrendering` (#1269).
//!
//! The PLRM renders a CIE-based colour to the device through a CRD;
//! Ghostscript does not (it paints CIE colour through ICC profiles, the same
//! under any CRD), and neither does pscat (`crate::cie`, #1698). So nothing
//! renders with one: the operators accept a CRD, validate it as Ghostscript 10.07.1 does, keep
//! the program's own dictionary in the graphics state and read it back
//! (`currentcolorrendering` gives back the very dictionary, `eq`), and nothing
//! paints through it. With none set, `currentcolorrendering` is the default
//! sRGB CRD gs builds, which is also the `/DefaultColorRendering` instance of
//! the `ColorRendering` resource category.
//!
//! What is checked, and in the order gs checks it (probed pairwise on 10.07.1
//! and pinned in `tests/colour_reproduction.rs`; the first failure is the
//! error):
//!
//! 1. `ColorRenderingType`: missing is `undefined`, a non-integer a
//!    `typecheck`, anything but 1 a `rangecheck` (gs also takes 101, a
//!    device-specific CRD, which pscat has no device for).
//! 2. `EncodeLMN` (optional), `EncodeABC` (optional) and `TransformPQR`
//!    (required: `undefined` when missing): an array of 3 procedures.
//!    Not an array or a non-procedure element is a `typecheck`, a length
//!    other than 3 a `rangecheck` (before the elements are looked at).
//!    The procedures are not called.
//! 3. `RenderTable` (optional): `[Na Nb Nc table m T0 .. Tm-1]`.
//! 4. `MatrixLMN` (optional, 9 numbers), `RangeLMN` (optional, 6),
//!    `MatrixABC` (optional, 9), `RangeABC` (optional, 6).
//! 5. `WhitePoint`, `BlackPoint` (3 numbers each; a missing `BlackPoint` is
//!    `[0 0 0]`), then the values: the white point needs X and Z above 0 and
//!    Y exactly 1 (a missing one is a `rangecheck`), the black point three
//!    non-negative numbers.
//! 6. `MatrixPQR` (optional, 9 numbers) and `RangePQR` (optional, 6).
//!
//! Other keys are ignored (gs keeps them too). Nothing is added to the
//! dictionary.

use std::cell::RefCell;
use std::rc::Rc;

use crate::error::PsError;
use crate::interp::Interp;
use crate::object::{Dict, Object, PsArray, Value};

/// Whether `o` is a procedure a CRD entry takes: an executable array (a
/// packed one too). An operator is not one.
fn is_proc(o: &Object) -> bool {
    o.executable && matches!(o.value, Value::Array(_))
}

/// The array under `key`, `Ok(None)` when absent, not an array a `typecheck`.
fn array_entry(d: &Dict, key: &str) -> Result<Option<PsArray>, PsError> {
    match d.get(key).map(|o| o.value) {
        None => Ok(None),
        Some(Value::Array(a)) => Ok(Some(a)),
        Some(_) => Err(PsError::Typecheck),
    }
}

/// An optional array of exactly `len` numbers, as the numbers. gs looks at
/// the elements first: `[(a)]` is a `typecheck` though it is the wrong length,
/// and `[1 2]` a `rangecheck`.
fn numbers(d: &Dict, key: &str, len: usize) -> Result<Option<Vec<f64>>, PsError> {
    let Some(a) = array_entry(d, key)? else {
        return Ok(None);
    };
    let all = (0..a.len())
        .map(|i| {
            a.get(i)
                .and_then(|e| e.num())
                .map(|n| n.to_f64())
                .ok_or(PsError::Typecheck)
        })
        .collect::<Result<Vec<_>, _>>()?;
    if all.len() == len {
        Ok(Some(all))
    } else {
        Err(PsError::Rangecheck)
    }
}

/// An array of three procedures; `required` makes a missing one `undefined`.
fn procs3(d: &Dict, key: &str, required: bool) -> Result<(), PsError> {
    let Some(a) = array_entry(d, key)? else {
        return if required {
            Err(PsError::Undefined(key.to_string()))
        } else {
            Ok(())
        };
    };
    if a.len() != 3 {
        return Err(PsError::Rangecheck);
    }
    if (0..3).all(|i| a.get(i).as_ref().is_some_and(is_proc)) {
        Ok(())
    } else {
        Err(PsError::Typecheck)
    }
}

/// An integer element of a `RenderTable`.
fn integer(o: Option<Object>) -> Result<i64, PsError> {
    match o.map(|o| o.value) {
        Some(Value::Integer(i)) => Ok(i),
        _ => Err(PsError::Typecheck),
    }
}

/// `RenderTable`: `[Na Nb Nc table m T0 .. Tm-1]`, `table` an array of `Na`
/// strings of `Nb x Nc x m` bytes each, `m` 3 or 4, and one procedure for
/// each of the `m` outputs. Each of `Na`, `Nb` and `Nc` is at least 2.
fn check_render_table(it: &mut Interp, d: &Dict) -> Result<(), PsError> {
    let Some(o) = d.get("RenderTable") else {
        return Ok(());
    };
    let Value::Array(a) = &o.value else {
        return Err(PsError::Typecheck);
    };
    if a.len() < 5 {
        return Err(PsError::Rangecheck);
    }
    let (na, nb, nc) = (integer(a.get(0))?, integer(a.get(1))?, integer(a.get(2))?);
    if na < 2 || nb < 2 || nc < 2 {
        return Err(PsError::Rangecheck);
    }
    let table = match a.get(3).map(|o| o.value) {
        Some(Value::Array(t)) => t,
        _ => return Err(PsError::Typecheck),
    };
    let m = integer(a.get(4))?;
    if !(m == 3 || m == 4) {
        return Err(PsError::Rangecheck);
    }
    // The procedures, one for each output and no more: what is there is
    // looked at before how many.
    if !(5..a.len()).all(|i| a.get(i).as_ref().is_some_and(is_proc)) {
        return Err(PsError::Typecheck);
    }
    if a.len() != 5 + m as usize {
        return Err(PsError::Rangecheck);
    }
    // One string of Nb x Nc x m bytes for each of the Na planes. The table's
    // own length is what bounds the work: it is compared before any walk.
    if table.len() as i64 != na {
        return Err(PsError::Rangecheck);
    }
    // A walk over `table.len()` slots, a step per 64: no copy is made, so the
    // memory cap is not asked.
    it.poll_limits((table.len() / 64) as u64)?;
    let want = nb.saturating_mul(nc).saturating_mul(m);
    for i in 0..table.len() {
        match table.get(i).map(|o| o.value) {
            Some(Value::String(s)) => {
                if s.len() as i64 != want {
                    return Err(PsError::Rangecheck);
                }
            }
            _ => return Err(PsError::Typecheck),
        }
    }
    Ok(())
}

/// Every check `setcolorrendering` makes of `d`, in gs's order.
fn check(it: &mut Interp, d: &Dict) -> Result<(), PsError> {
    match d.get("ColorRenderingType").map(|o| o.value) {
        None => return Err(PsError::Undefined("ColorRenderingType".to_string())),
        Some(Value::Integer(1)) => {}
        Some(Value::Integer(_)) => return Err(PsError::Rangecheck),
        Some(_) => return Err(PsError::Typecheck),
    }
    procs3(d, "EncodeLMN", false)?;
    procs3(d, "EncodeABC", false)?;
    procs3(d, "TransformPQR", true)?;
    check_render_table(it, d)?;
    numbers(d, "MatrixLMN", 9)?;
    numbers(d, "RangeLMN", 6)?;
    numbers(d, "MatrixABC", 9)?;
    numbers(d, "RangeABC", 6)?;
    let white = numbers(d, "WhitePoint", 3)?;
    let black = numbers(d, "BlackPoint", 3)?;
    // A missing white point is [0 0 0], which is refused as a bad one is.
    let w = white.unwrap_or_else(|| vec![0.0; 3]);
    // gs compares them as 32-bit reals (1e-50 is 0 there).
    if !(w[0] as f32 > 0.0 && w[2] as f32 > 0.0 && w[1] as f32 == 1.0) {
        return Err(PsError::Rangecheck);
    }
    if black.is_some_and(|b| b.iter().any(|v| v.is_nan() || (*v as f32) < 0.0)) {
        return Err(PsError::Rangecheck);
    }
    numbers(d, "MatrixPQR", 9)?;
    numbers(d, "RangePQR", 6)?;
    Ok(())
}

/// `crd setcolorrendering -`: the dictionary stays on the stack on any error.
pub(crate) fn set_color_rendering(it: &mut Interp) -> Result<(), PsError> {
    let top = it.ostack.last().ok_or(PsError::StackUnderflow)?.clone();
    let Value::Dict(d) = &top.value else {
        return Err(PsError::Typecheck);
    };
    // Cloned out, so nothing is borrowed while the table is walked.
    let snapshot = {
        let d = d.borrow();
        let mut copy = Dict::new();
        for key in [
            "ColorRenderingType",
            "EncodeLMN",
            "EncodeABC",
            "TransformPQR",
            "RenderTable",
            "MatrixLMN",
            "RangeLMN",
            "MatrixABC",
            "RangeABC",
            "WhitePoint",
            "BlackPoint",
            "MatrixPQR",
            "RangePQR",
        ] {
            if let Some(v) = d.get(key) {
                copy.put(key.into(), v);
            }
        }
        copy
    };
    check(it, &snapshot)?;
    it.pop()?;
    it.gfx.set_color_rendering(top);
    Ok(())
}

/// `- currentcolorrendering crd`.
pub(crate) fn current_color_rendering(it: &mut Interp) -> Result<(), PsError> {
    let crd = match it.gfx.color_rendering() {
        Some(c) => c.clone(),
        None => default_crd(it),
    };
    it.push(crd);
    Ok(())
}

/// A systemdict operator as an executable object, so a program that
/// redefines it does not change the default CRD's procedures.
fn sys(it: &Interp, name: &str) -> Object {
    it.systemdict()
        .borrow()
        .get(name)
        .unwrap_or_else(|| Object::exec(Value::Name(crate::name::intern(name))))
}

/// A readonly array of numbers, a whole one an integer (as gs's literal is).
fn mixed(vals: &[f64]) -> Object {
    let num = |v: f64| {
        if v.fract() == 0.0 {
            Object::int(v as i64)
        } else {
            Object::real(v)
        }
    };
    Object::array(vals.iter().map(|v| num(*v)).collect()).into_readonly()
}

fn reals(vals: &[f64]) -> Object {
    Object::array(vals.iter().map(|v| Object::real(*v)).collect()).into_readonly()
}

/// The default colour rendering dictionary: gs's sRGB output CRD with a D65
/// white point and a Bradford cone space (`gs_res.ps`), the same dictionary
/// every call and the `/DefaultColorRendering` resource instance. Built on
/// first use and kept for the life of the interpreter.
pub(crate) fn default_crd(it: &mut Interp) -> Object {
    if let Some(d) = &it.default_crd {
        return d.clone();
    }
    // The inverse sRGB gamma, as gs has it.
    let gamma = Object::procedure(vec![
        sys(it, "dup"),
        Object::real(0.00304),
        sys(it, "le"),
        Object::procedure(vec![Object::real(12.92321), sys(it, "mul")]),
        Object::procedure(vec![
            Object::int(1),
            Object::real(2.4),
            sys(it, "div"),
            sys(it, "exp"),
            Object::real(1.055),
            sys(it, "mul"),
            Object::real(0.055),
            sys(it, "sub"),
        ]),
        sys(it, "ifelse"),
    ]);
    // The PLRM's von Kries scaling in the cone space, for P, Q and R: scale
    // the component by the ratio of the white points (the operands are the
    // component, then the source and destination white points in PQR).
    let scale = |i: i64| {
        Object::procedure(vec![
            Object::int(4),
            sys(it, "index"),
            Object::int(i + 3),
            sys(it, "get"),
            sys(it, "div"),
            Object::int(2),
            sys(it, "index"),
            Object::int(i + 3),
            sys(it, "get"),
            sys(it, "mul"),
            Object::int(4),
            Object::procedure(vec![sys(it, "exch"), sys(it, "pop")]),
            sys(it, "repeat"),
        ])
    };
    let procs = |p: [Object; 3]| Object::array(p.to_vec()).into_readonly();
    let entries = vec![
        ("ColorRenderingType", Object::int(1)),
        // Whole numbers are integers, as gs writes them.
        ("RangePQR", mixed(&[-0.5, 2.0, -0.5, 2.0, -0.5, 2.0])),
        (
            "MatrixPQR",
            reals(&[
                0.8951, -0.7502, 0.0389, 0.2664, 1.7135, -0.0685, -0.1614, 0.0367, 1.0296,
            ]),
        ),
        (
            "MatrixLMN",
            reals(&[
                3.240449, -0.969265, 0.055643, -1.537136, 1.876011, -0.204026, -0.498531, 0.041556,
                1.057229,
            ]),
        ),
        ("EncodeABC", procs([gamma.clone(), gamma.clone(), gamma])),
        ("WhitePoint", mixed(&[0.9505, 1.0, 1.089])),
        ("BlackPoint", mixed(&[0.0, 0.0, 0.0])),
        ("TransformPQR", procs([scale(0), scale(1), scale(2)])),
    ];
    let mut d = Dict::new();
    for (k, v) in entries {
        d.put(k.into(), v);
    }
    let crd = Object::lit(Value::Dict(Rc::new(RefCell::new(d))));
    // Held by the interpreter for good, so a program's change to it rolls
    // back whenever it was first made (#1762).
    crate::object::hold(&crd);
    it.default_crd = Some(crd.clone());
    crd
}

/// The length of the text of a name or string, `typecheck` for anything else.
fn text_len(o: &Object) -> Result<usize, PsError> {
    match &o.value {
        Value::Name(n) => Ok(n.text_rc().len()),
        Value::String(s) => Ok(s.len()),
        _ => Err(PsError::Typecheck),
    }
}

/// Append the text of a name or string (a string's bytes as UTF-8, lossily),
/// `typecheck` for anything else.
fn push_text(out: &mut String, o: &Object) -> Result<(), PsError> {
    match &o.value {
        Value::Name(n) => out.push_str(&n.text_rc()),
        Value::String(s) => out.push_str(&String::from_utf8_lossy(&s.borrow_bytes())),
        _ => return Err(PsError::Typecheck),
    }
    Ok(())
}

/// `intent findcolorrendering crdname found`.
///
/// gs (`gs_lev2.ps`) builds `intent.pagedevicename.halftonename`, each of the
/// last two `none` when the device or halftone has no name, and asks whether
/// a `ColorRendering` resource of that name exists: if so its name and `true`,
/// else `/DefaultColorRendering` and `false`. The intent is a name or a
/// string. pscat's page device has no `/PageDeviceName` (`setpagedevice`
/// ignores it), so that part is always `none`; a halftone dictionary's
/// `/HalftoneName` is used. gs asks the `ColorRendering` procedure set for
/// those names, so a program that replaced the set could change them; pscat
/// has no such set and does not look.
pub(crate) fn find_color_rendering(it: &mut Interp) -> Result<(), PsError> {
    let top = it.ostack.last().ok_or(PsError::StackUnderflow)?.clone();
    let halftone = crate::screen::halftone_name(it);
    // The name is joined and then interned: two copies of the text, each up to
    // three times its length when a string holds bytes that are not UTF-8 (each
    // becomes U+FFFD): charged before either is made (a bad operand costs nothing).
    let intent_len = text_len(&top)?;
    let halftone_len = match &halftone {
        Some(o) => text_len(o)?,
        None => "none".len(),
    };
    let total = intent_len.saturating_add(halftone_len).saturating_add(8);
    it.charge_copy(total.saturating_mul(6))?;
    let mut crdname = String::with_capacity(total);
    push_text(&mut crdname, &top)?;
    crdname.push_str(".none.");
    match &halftone {
        Some(o) => push_text(&mut crdname, o)?,
        None => crdname.push_str("none"),
    }
    let category: Rc<str> = "ColorRendering".into();
    let key = Object::name(&crdname);
    let found = crate::ops::level2::lookup_instance(it, &category, &key)?.is_some();
    it.look_before_publish(total)?;
    it.pop()?;
    if found {
        it.push(key);
    } else {
        it.push(Object::name("DefaultColorRendering"));
    }
    it.push(Object::bool(found));
    Ok(())
}
