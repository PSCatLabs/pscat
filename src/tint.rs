//! `DeviceN` colour spaces (#1275): `[/DeviceN names alternate tintTransform]`
//! and Level 3's `[/DeviceN names alternate tintTransform attributes]`.
//!
//! A DeviceN colour has one component per name; the tint transform maps the
//! components to a colour in the alternate space, which is what pscat paints
//! (its device has no separations; keeping them in PDF output is #1276).
//! This follows Ghostscript 10.07.1, measured; `notes/1275-devicen.md` has the
//! probes and the deviations.
//!
//! gs keeps two forms of the tint transform:
//!
//! - **`setcolor` runs the procedure**, once, through the machine (a
//!   `PostOp::SeparationColor` continuation, as Separation does), so a fill
//!   gets the exact colour.
//! - **Everything else reads a function made from it at `setcolorspace`**:
//!   the initial colour, an image's samples, a shading's colours and an
//!   Indexed space's entries. A procedure that uses only what a PostScript
//!   calculator function (`FunctionType` 4) can hold, plus gs's own `repeat`,
//!   becomes that function and is evaluated exactly ([`Calc`]), without
//!   running the procedure at all. Any other procedure is sampled on a grid
//!   ([`Sampled`]: 512 points for one input, fewer per axis as inputs and
//!   outputs grow, about 4096 numbers in all), by calling it once per point
//!   through the machine ([`Run`]), and then interpolated. gs refuses to
//!   sample more than 16 inputs (`rangecheck`); a calculator function takes up
//!   to 64.
//!
//! A space whose names are all `/None` or `/All` takes its `setcolor` colour
//! from the function too (gs does not call the procedure there), and the
//! single-colorant `[/All]` paints as `1 - tint` gray whatever the
//! procedure says, as gs paints it on an RGB device.
//!
//! A Separation space's images read the same kind of function, made from its
//! tint transform as a one-input DeviceN one when an image needs it
//! ([`separation_spec`], #1638). So do an Indexed space's entries over a
//! Separation base and the components of an uncoloured pattern in a Pattern
//! space over a DeviceN or Separation one ([`parse_separation`], #1639).
//!
//! The alternate may be a CIE-based space (#1731): [`Spec::cie`] holds it once
//! the operator has sampled it, and every conversion above goes through it,
//! the tint transform's output clamped into its ranges (gs) rather than 0..1;
//! a sampled function keeps each output as a fraction of its range.

use std::rc::Rc;

use crate::error::PsError;
use crate::object::{Object, Value};

/// Most colorants a DeviceN space may name (gs: `limitcheck` beyond).
pub(crate) const MAX_COLORANTS: usize = 64;

/// Most inputs gs samples a procedure for (`rangecheck` beyond).
pub(crate) const MAX_SAMPLED_INPUTS: usize = 16;

/// The numbers gs's sampled function holds, at most: the grid shrinks per
/// axis until points times outputs fit (but never below 2 points an axis).
const SAMPLE_BUDGET: usize = 4096;

/// Calculator operations one evaluation may run before it is given up (its
/// colour is then the alternate space's zero). gs has no such cap; a tint
/// transform that needs more than this is not a colour function.
const CALC_BUDGET: usize = 1024;

/// Deepest nesting of procedures a calculator function may have.
const CALC_MAX_DEPTH: usize = 32;

/// Most procedure elements a calculator function may have, nested ones
/// included; a longer procedure is sampled. Bounds what reading it costs
/// and the list it is compiled to.
pub(crate) const CALC_MAX_ELEMENTS: usize = 1 << 16;

/// Deepest a calculator function's operand stack may grow (gs: 100).
const CALC_MAX_STACK: usize = 100;

/// What the colorant names say about how the space paints.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Special {
    /// Ordinary colorants: `setcolor` runs the tint transform.
    Normal,
    /// Every name is `/None` or `/All`: `setcolor` takes its colour from the
    /// function, not the procedure.
    NoCall,
    /// Exactly `[/All]`: paints as `1 - tint` gray.
    All,
    /// A Separation `/None` colorant (#1654): no ink, so a shading over it is
    /// black whatever the alternate, as gs fills it. Only a shading's
    /// one-input space takes it.
    NoInk,
}

/// A checked DeviceN array, before its tint transform has a function.
pub(crate) struct Spec {
    pub n: usize,
    /// The names and attribute entries read checking it, for the step
    /// charge.
    pub walked: usize,
    pub alt_ncomp: usize,
    pub tint: Object,
    pub special: Special,
    /// A copy of the space's first four elements as they were when it was
    /// sampled ([`snapshot`]), for the same-space test: the operand itself
    /// is a mutable array a program can change and pass again.
    pub key: Option<Object>,
    /// A CIE-based alternate's array (#1731), checked; the operator makes it
    /// ready ([`Spec::cie`]) before the space is used.
    pub cie_alt: Option<Object>,
    /// The CIE-based alternate, sampled: the alternate's components go
    /// through it.
    pub cie: Option<Rc<crate::cie::Space>>,
}

impl Spec {
    /// Each output's range for a sampled tint transform: a CIE-based
    /// alternate's components' (gs keeps a result in its range, not 0..1),
    /// else 0..1.
    pub(crate) fn out_range(&self) -> [(f64, f64); 4] {
        out_range(self.cie.as_deref())
    }

    /// Components an Indexed space's entry keeps: RGB through a CIE-based
    /// alternate, else the alternate's own.
    pub(crate) fn entry_ncomp(&self) -> usize {
        if self.cie.is_some() {
            3
        } else {
            self.alt_ncomp
        }
    }
}

/// [`Spec::out_range`] of an alternate.
fn out_range(cie: Option<&crate::cie::Space>) -> [(f64, f64); 4] {
    let mut out = [(0.0, 1.0); 4];
    if let Some(space) = cie {
        for (k, slot) in out.iter_mut().enumerate().take(space.n()) {
            *slot = (space.range()[2 * k], space.range()[2 * k + 1]);
        }
    }
    out
}

/// What a DeviceN colour space holds (shared by the graphics states that
/// copy it).
pub(crate) struct DeviceN {
    pub n: usize,
    pub alt_ncomp: usize,
    pub tint: Object,
    pub special: Special,
    pub func: TintFn,
    /// [`Spec::key`]: set for a space sampled by `setcolorspace`.
    pub key: Option<Object>,
    /// [`Spec::cie`]: a CIE-based alternate the colour goes through.
    pub cie: Option<Rc<crate::cie::Space>>,
    /// Calculator operations [`DeviceN::rgb`] has run and nobody has charged
    /// yet: a shading's stops are built while it is parsed, and the
    /// operator charges them before it paints (Codex round 2 on #1618).
    pub spent: std::cell::Cell<u64>,
    /// How a CMYK alternate becomes RGB (#1717): the page device's choice
    /// when the space was made.
    pub cmyk: crate::cmyk::CmykModel,
}

/// The function form of a tint transform.
#[derive(Clone)]
pub(crate) enum TintFn {
    Calc(Rc<Calc>),
    Sampled(Rc<Sampled>),
}

impl DeviceN {
    /// Components an Indexed space's entry keeps ([`Spec::entry_ncomp`]).
    pub(crate) fn entry_ncomp(&self) -> usize {
        if self.cie.is_some() {
            3
        } else {
            self.alt_ncomp
        }
    }

    /// The colour `x` paints, as RGB.
    pub(crate) fn rgb(&self, x: &[f64]) -> (f64, f64, f64) {
        let (c, ops) = self.rgb_counted(x);
        self.spent.set(self.spent.get().saturating_add(ops as u64));
        c
    }

    /// The colour `x` paints, and the calculator operations that took.
    pub(crate) fn rgb_counted(&self, x: &[f64]) -> ((f64, f64, f64), usize) {
        if self.special == Special::All {
            let g = 1.0 - x.first().copied().unwrap_or(0.0).clamp(0.0, 1.0);
            return ((g, g, g), 0);
        }
        if self.special == Special::NoInk {
            return ((0.0, 0.0, 0.0), 0);
        }
        let (mut c, ops) = match &self.func {
            TintFn::Calc(calc) => match calc.eval(x, self.alt_ncomp) {
                Some(r) => r,
                None => ([0.0; 4], CALC_BUDGET),
            },
            TintFn::Sampled(s) => (s.eval(x), s.cost()),
        };
        (
            alt_color(self.alt_ncomp, self.cie.as_deref(), &mut c, self.cmyk),
            ops,
        )
    }
}

/// An alternate-space colour as RGB: through a CIE-based alternate, clamped
/// into its ranges (#1731), else clamped to 0..1 and converted as
/// [`alt_rgb`] does.
fn alt_color(
    m: usize,
    cie: Option<&crate::cie::Space>,
    c: &mut [f64; 4],
    cmyk: crate::cmyk::CmykModel,
) -> (f64, f64, f64) {
    if let Some(space) = cie {
        return space.rgb(&c[..m]);
    }
    for v in c.iter_mut() {
        *v = if v.is_nan() { 0.0 } else { v.clamp(0.0, 1.0) };
    }
    alt_rgb(m, c, cmyk)
}

/// An alternate-space colour as RGB (the conversion `setcmykcolor` and the
/// image path use).
pub(crate) fn alt_rgb(m: usize, c: &[f64; 4], cmyk: crate::cmyk::CmykModel) -> (f64, f64, f64) {
    match m {
        1 => (c[0], c[0], c[0]),
        3 => (c[0], c[1], c[2]),
        _ if cmyk == crate::cmyk::CmykModel::Ink => crate::cmyk::ink_rgb(c[0], c[1], c[2], c[3]),
        _ => (
            (1.0 - c[0]) * (1.0 - c[3]),
            (1.0 - c[1]) * (1.0 - c[3]),
            (1.0 - c[2]) * (1.0 - c[3]),
        ),
    }
}

// ------------------------------------------------------------ validation

fn device_ncomp(name: &str) -> Option<usize> {
    match name {
        "DeviceGray" => Some(1),
        "DeviceRGB" => Some(3),
        "DeviceCMYK" => Some(4),
        _ => None,
    }
}

/// What a colorant is: `/All`, `/None` or another, from a name or a string
/// compared in place (a string colorant is never copied); `None` for
/// anything else.
fn colorant_kind(o: &Object) -> Option<Colorant> {
    let of = |b: &[u8]| match b {
        b"All" => Colorant::All,
        b"None" => Colorant::None,
        _ => Colorant::Other,
    };
    match &o.value {
        Value::Name(n) => Some(of((**n).as_bytes())),
        Value::String(s) => Some(of(&s.borrow_bytes())),
        _ => None,
    }
}

/// A Separation space's colorant (#1638). gs paints `/All` as `1 - tint`
/// gray and `/None` not at all, and calls the tint transform for neither in
/// `setcolor`.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum SepKind {
    /// Any other colorant: painted through the tint transform.
    Spot,
    All,
    None,
}

/// A Separation space's tint transform as a one-input DeviceN one, for the
/// function its images read (#1638).
pub(crate) fn separation_spec(tint: Object, alt_ncomp: usize) -> Spec {
    Spec {
        n: 1,
        walked: 0,
        alt_ncomp,
        tint,
        special: Special::Normal,
        key: None,
        cie_alt: None,
        cie: None,
    }
}

/// Whether `obj` is a Separation array (its first element the name
/// `Separation`).
pub(crate) fn is_separation(obj: &Object) -> bool {
    match &obj.value {
        Value::Array(a) => {
            matches!(a.get(0).map(|e| e.value), Some(Value::Name(n)) if &*n == "Separation")
        }
        _ => false,
    }
}

/// A Separation array checked as gs checks it where it is the base of
/// another space (an Indexed or Pattern space, #1639): the length (exactly
/// four, `rangecheck`), the colorant (a name or a string), the tint
/// transform (a procedure), then the alternate (a device space; as for
/// DeviceN, a Separation alternate is a `rangecheck`, an unknown name
/// `undefined`, anything else `typecheck`). Gives the space as a one-input
/// function spec and the colorant's kind: `/All` and `/None` need no
/// function (gs paints `1 - tint` gray and nothing).
/// `cie_walked` counts what a CIE-based alternate's table took to check, for
/// the caller to charge whether or not the space is good (#1274).
pub(crate) fn parse_separation(
    obj: &Object,
    cie_walked: &mut usize,
) -> Result<(Spec, SepKind), PsError> {
    let Value::Array(a) = &obj.value else {
        return Err(PsError::Typecheck);
    };
    if a.len() != 4 {
        return Err(PsError::Rangecheck);
    }
    let get = |i: usize| a.get(i).ok_or(PsError::Rangecheck);
    let kind = match colorant_kind(&get(1)?) {
        Some(Colorant::All) => SepKind::All,
        Some(Colorant::None) => SepKind::None,
        Some(Colorant::Other) => SepKind::Spot,
        None => return Err(PsError::Typecheck),
    };
    let tint = get(3)?;
    if !is_proc(&tint) {
        return Err(PsError::Typecheck);
    }
    let alt = get(2)?;
    let alt_ncomp = alternate_ncomp(&alt, cie_walked)?;
    let mut spec = separation_spec(tint, alt_ncomp);
    spec.walked = 4;
    spec.cie_alt = cie_alt(&alt);
    match kind {
        SepKind::All => spec.special = Special::All,
        SepKind::None => spec.special = Special::NoInk,
        SepKind::Spot => {}
    }
    Ok((spec, kind))
}

#[derive(Clone, Copy, PartialEq)]
enum Colorant {
    All,
    None,
    Other,
}

/// Most names and attribute entries one check of a DeviceN space reads, its
/// nested `/Colorants` spaces included (`limitcheck` past it; gs has no cap,
/// and a dictionary of DeviceN spaces of dictionaries of them takes it
/// minutes).
pub(crate) const MAX_WALK: usize = 1 << 16;

/// Count `n` more elements read; `limitcheck` past [`MAX_WALK`].
fn walk(walked: &mut usize, n: usize) -> Result<(), PsError> {
    *walked = walked.saturating_add(n);
    if *walked > MAX_WALK {
        return Err(PsError::Limitcheck);
    }
    Ok(())
}

/// The alternate space: a device space, as a name or a one-element array.
/// gs: an unknown name is `undefined`; a Separation `rangecheck`; any other
/// special space, a non-name, or an empty array `typecheck` (the empty array
/// `rangecheck`).
/// `cie_walked` counts what a CIE-based alternate's table took to check
/// (#1274), for the caller to charge whether or not the space is good; it is
/// bounded by `cie`'s own table limit rather than [`MAX_WALK`].
pub(crate) fn alternate_ncomp(o: &Object, cie_walked: &mut usize) -> Result<usize, PsError> {
    // A CIE-based alternate (#1731), checked as `setcolorspace` checks the
    // space; the family's name alone is a `typecheck` (gs).
    if let Some(fam) = crate::cie::family(o) {
        crate::cie::parse(o, cie_walked)?;
        return Ok(fam.n());
    }
    let name = match &o.value {
        Value::Name(n) if is_cie_name(n) => return Err(PsError::Typecheck),
        Value::Name(n) => n.to_string(),
        Value::Array(a) => match a.get(0).map(|e| e.value) {
            None => return Err(PsError::Rangecheck),
            Some(Value::Name(n)) => {
                if &*n == "Separation" {
                    return Err(PsError::Rangecheck);
                }
                n.to_string()
            }
            Some(_) => return Err(PsError::Typecheck),
        },
        _ => return Err(PsError::Typecheck),
    };
    if let Some(m) = device_ncomp(&name) {
        return Ok(m);
    }
    match name.as_str() {
        "Indexed" | "Separation" | "DeviceN" | "Pattern" => Err(PsError::Typecheck),
        _ => Err(PsError::Undefined(name)),
    }
}

fn is_proc(o: &Object) -> bool {
    o.executable && matches!(o.value, Value::Array(_))
}

fn is_cie_name(n: &str) -> bool {
    crate::cie::is_family_name(n)
}

/// The alternate `o` when it is a CIE-based space (#1731).
fn cie_alt(o: &Object) -> Option<Object> {
    crate::cie::family(o).map(|_| o.clone())
}

/// A colour space named inside the attributes dictionary (a `/Colorants`
/// entry, or `/Process`'s `/ColorSpace`): checked, not used. A device space
/// as a name or an array, a Separation array whose alternate is one, or a
/// DeviceN array (checked as one); an unknown name is `undefined`, anything
/// else `typecheck`.
fn check_named_space(
    o: &Object,
    depth: usize,
    walked: &mut usize,
    cie_walked: &mut usize,
) -> Result<(), PsError> {
    walk(walked, 1)?;
    // A CIE-based space, checked as `setcolorspace` checks one; its name
    // alone is a `typecheck` (gs, #1731).
    if crate::cie::family(o).is_some() {
        return crate::cie::parse(o, cie_walked).map(|_| ());
    }
    let (name, arr) = match &o.value {
        Value::Name(n) if is_cie_name(n) => return Err(PsError::Typecheck),
        Value::Name(n) => (n.to_string(), None),
        Value::Array(a) => match a.get(0).map(|e| e.value) {
            Some(Value::Name(n)) => (n.to_string(), Some(a.clone())),
            None => return Err(PsError::Rangecheck),
            Some(_) => return Err(PsError::Typecheck),
        },
        _ => return Err(PsError::Typecheck),
    };
    if device_ncomp(&name).is_some() {
        return Ok(());
    }
    match (name.as_str(), arr) {
        ("Separation", Some(a)) => {
            if a.len() != 4 {
                return Err(PsError::Rangecheck);
            }
            let alt = a.get(2).ok_or(PsError::Rangecheck)?;
            let tint = a.get(3).ok_or(PsError::Rangecheck)?;
            if !is_proc(&tint) {
                return Err(PsError::Typecheck);
            }
            alternate_ncomp(&alt, cie_walked).map(|_| ())
        }
        ("DeviceN", Some(_)) if depth < 4 => {
            parse_walk(o, depth + 1, walked, cie_walked).map(|_| ())
        }
        ("Separation" | "DeviceN" | "Indexed" | "Pattern", _) => Err(PsError::Typecheck),
        _ => Err(PsError::Undefined(name)),
    }
}

/// The attributes dictionary (Level 3), checked as gs checks it and
/// otherwise ignored (gs paints through the tint transform on an RGB
/// device): `/Subtype` a name or a string; `/Colorants` a dictionary of
/// colour spaces; `/Process` a dictionary with a `/ColorSpace` and a
/// `/Components` array. Returns the entries walked, for the step charge.
fn check_attributes(
    o: &Object,
    depth: usize,
    walked: &mut usize,
    cie_walked: &mut usize,
) -> Result<(), PsError> {
    let Value::Dict(d) = &o.value else {
        return Err(PsError::Typecheck);
    };
    let d = d.borrow();
    if let Some(s) = d.get("Subtype")
        && !matches!(s.value, Value::Name(_) | Value::String(_))
    {
        return Err(PsError::Typecheck);
    }
    if let Some(c) = d.get("Colorants") {
        let Value::Dict(cd) = &c.value else {
            return Err(PsError::Typecheck);
        };
        for space in cd.borrow().name_values() {
            check_named_space(space, depth, walked, cie_walked)?;
        }
    }
    if let Some(p) = d.get("Process") {
        let Value::Dict(pd) = &p.value else {
            return Err(PsError::Typecheck);
        };
        let pd = pd.borrow();
        let cs = pd
            .get("ColorSpace")
            .ok_or_else(|| PsError::Undefined("ColorSpace".into()))?;
        let comps = pd
            .get("Components")
            .ok_or_else(|| PsError::Undefined("Components".into()))?;
        check_named_space(&cs, depth, walked, cie_walked)?;
        if !matches!(comps.value, Value::Array(_)) {
            return Err(PsError::Typecheck);
        }
    }
    Ok(())
}

/// Check a `[/DeviceN names alt tint attrs?]` array in gs's order: the
/// length, the names (an array of names or strings, not empty, at most
/// [`MAX_COLORANTS`]), the tint transform (a procedure), the alternate
/// space, then the attributes dictionary. A sixth element is ignored.
///
/// `cie_walked` counts what CIE-based spaces' tables took to check (#1274),
/// for the caller to charge whether or not the space is good.
pub(crate) fn parse(obj: &Object, depth: usize, cie_walked: &mut usize) -> Result<Spec, PsError> {
    let mut walked = 0;
    parse_walk(obj, depth, &mut walked, cie_walked)
}

/// [`parse`], counting what it reads into `walked` (nested spaces too).
fn parse_walk(
    obj: &Object,
    depth: usize,
    walked: &mut usize,
    cie_walked: &mut usize,
) -> Result<Spec, PsError> {
    let Value::Array(a) = &obj.value else {
        return Err(PsError::Typecheck);
    };
    if a.len() < 4 {
        return Err(PsError::Rangecheck);
    }
    let get = |i: usize| a.get(i).ok_or(PsError::Rangecheck);
    let names = get(1)?;
    let Value::Array(names) = &names.value else {
        return Err(PsError::Typecheck);
    };
    if names.is_empty() {
        return Err(PsError::Typecheck);
    }
    if names.len() > MAX_COLORANTS {
        return Err(PsError::Limitcheck);
    }
    walk(walked, names.len())?;
    // alloc-checked: at most MAX_COLORANTS (64) small values.
    let mut kinds = Vec::with_capacity(names.len());
    for i in 0..names.len() {
        let o = names.get(i).ok_or(PsError::Rangecheck)?;
        kinds.push(colorant_kind(&o).ok_or(PsError::Typecheck)?);
    }
    let tint = get(3)?;
    if !is_proc(&tint) {
        return Err(PsError::Typecheck);
    }
    let alt = get(2)?;
    let alt_ncomp = alternate_ncomp(&alt, cie_walked)?;
    if let Some(attrs) = a.get(4) {
        check_attributes(&attrs, depth, walked, cie_walked)?;
    }
    let special = if kinds == [Colorant::All] {
        Special::All
    } else if kinds.iter().all(|&k| k != Colorant::Other) {
        Special::NoCall
    } else {
        Special::Normal
    };
    Ok(Spec {
        n: kinds.len(),
        walked: *walked,
        alt_ncomp,
        tint,
        special,
        key: None,
        cie_alt: cie_alt(&alt),
        cie: None,
    })
}

/// Whether `obj` is a DeviceN array (its first element the name `DeviceN`).
pub(crate) fn is_devicen(obj: &Object) -> bool {
    match &obj.value {
        Value::Array(a) => {
            matches!(a.get(0).map(|e| e.value), Some(Value::Name(n)) if &*n == "DeviceN")
        }
        _ => false,
    }
}

/// A deep copy of `obj`'s first four elements (the family, the names, the
/// alternate and the tint transform) for [`Spec::key`]: arrays copied all
/// the way down, other values as they are, a string by its bytes. `None`
/// when it is too big to keep (more than `budget` elements, nested past
/// [`CALC_MAX_DEPTH`], a string over 1 KiB): such a space is never taken
/// for the one in force. Counts the elements copied out of `budget`.
pub(crate) fn snapshot(obj: &Object, budget: &mut usize) -> Option<Object> {
    let Value::Array(a) = &obj.value else {
        return None;
    };
    let head: Vec<Object> = (0..a.len().min(4)).filter_map(|i| a.get(i)).collect();
    let items = head
        .iter()
        .map(|o| copy_deep(o, budget, 0))
        .collect::<Option<Vec<_>>>()?;
    Some(Object::array(items))
}

/// What [`copy_deep`] would allocate for `o`, without copying: `false` when
/// it would give `None`. Counts the elements out of `budget`, as it does, and
/// adds the bytes of the strings it would copy to `bytes`, so a caller can
/// ask the memory cap before the copy is made (#1698).
pub(crate) fn copy_deep_size(
    o: &Object,
    budget: &mut usize,
    depth: usize,
    bytes: &mut usize,
) -> bool {
    if *budget == 0 || depth > CALC_MAX_DEPTH {
        return false;
    }
    *budget -= 1;
    match &o.value {
        Value::Array(a) => {
            if a.len() > *budget {
                return false;
            }
            (0..a.len()).all(|i| {
                a.get(i)
                    .is_some_and(|e| copy_deep_size(&e, budget, depth + 1, bytes))
            })
        }
        Value::String(st) => {
            *bytes += st.len();
            st.len() <= 1024
        }
        _ => true,
    }
}

pub(crate) fn copy_deep(o: &Object, budget: &mut usize, depth: usize) -> Option<Object> {
    if *budget == 0 || depth > CALC_MAX_DEPTH {
        return None;
    }
    *budget -= 1;
    let mut out = o.clone();
    match &o.value {
        Value::Array(a) => {
            if a.len() > *budget {
                return None;
            }
            let items = (0..a.len())
                .map(|i| a.get(i).and_then(|e| copy_deep(&e, budget, depth + 1)))
                .collect::<Option<Vec<_>>>()?;
            out.value = Value::Array(crate::object::PsArray::from_vec(items));
        }
        Value::String(st) => {
            if st.len() > 1024 {
                return None;
            }
            out.value = Value::String(crate::object::PsString::from_bytes(st.to_vec()));
        }
        _ => {}
    }
    Some(out)
}

/// Whether two colour-space operands are the same by content (gs does not
/// sample again for a space equal to the one in force): the same types and
/// values, arrays element by element. `budget` bounds the walk; running out
/// answers `false`; what it used is `budget` less what is left.
pub(crate) fn same_content(a: &Object, b: &Object, budget: &mut usize) -> bool {
    same_content_at(a, b, budget, 0)
}

fn same_content_at(a: &Object, b: &Object, budget: &mut usize, depth: usize) -> bool {
    // Too deep to be a tint transform worth comparing: not the same, so it
    // is sampled again (and never a recursion as deep as the input).
    if *budget == 0 || depth > CALC_MAX_DEPTH {
        return false;
    }
    *budget -= 1;
    if a.executable != b.executable {
        return false;
    }
    match (&a.value, &b.value) {
        (Value::Integer(x), Value::Integer(y)) => x == y,
        (Value::Real(x), Value::Real(y)) => x.to_bits() == y.to_bits(),
        (Value::Boolean(x), Value::Boolean(y)) => x == y,
        (Value::Null, Value::Null) | (Value::Mark, Value::Mark) => true,
        (Value::Name(x), Value::Name(y)) => x == y,
        (Value::String(x), Value::String(y)) => {
            x.same_object(y) || *x.borrow_bytes() == *y.borrow_bytes()
        }
        (Value::Operator(x), Value::Operator(y)) => x.name == y.name,
        (Value::Dict(x), Value::Dict(y)) => Rc::ptr_eq(x, y),
        (Value::Array(x), Value::Array(y)) => {
            if x.same_object(y) {
                return true;
            }
            if x.len() != y.len() {
                return false;
            }
            (0..x.len()).all(|i| match (x.get(i), y.get(i)) {
                (Some(p), Some(q)) => same_content_at(&p, &q, budget, depth + 1),
                _ => false,
            })
        }
        _ => false,
    }
}

// ------------------------------------------------------------ calculator

#[derive(Clone, Copy, Debug)]
enum Val {
    Int(i64),
    Real(f64),
    Bool(bool),
}

impl Val {
    fn num(self) -> Option<f64> {
        match self {
            Val::Int(i) => Some(i as f64),
            Val::Real(r) => Some(r),
            Val::Bool(_) => None,
        }
    }
}

#[derive(Clone, Copy, Debug)]
enum CalcOp {
    Abs,
    Add,
    And,
    Atan,
    Bitshift,
    Ceiling,
    Copy,
    Cos,
    Cvi,
    Cvr,
    Div,
    Dup,
    Eq,
    Exch,
    Exp,
    Floor,
    Ge,
    Gt,
    Idiv,
    Index,
    Le,
    Ln,
    Log,
    Lt,
    Mod,
    Mul,
    Ne,
    Neg,
    Not,
    Or,
    Pop,
    Roll,
    Round,
    Sin,
    Sqrt,
    Sub,
    Truncate,
    Xor,
}

fn calc_op(name: &str) -> Option<CalcOp> {
    use CalcOp::*;
    Some(match name {
        "abs" => Abs,
        "add" => Add,
        "and" => And,
        "atan" => Atan,
        "bitshift" => Bitshift,
        "ceiling" => Ceiling,
        "copy" => Copy,
        "cos" => Cos,
        "cvi" => Cvi,
        "cvr" => Cvr,
        "div" => Div,
        "dup" => Dup,
        "eq" => Eq,
        "exch" => Exch,
        "exp" => Exp,
        "floor" => Floor,
        "ge" => Ge,
        "gt" => Gt,
        "idiv" => Idiv,
        "index" => Index,
        "le" => Le,
        "ln" => Ln,
        "log" => Log,
        "lt" => Lt,
        "mod" => Mod,
        "mul" => Mul,
        "ne" => Ne,
        "neg" => Neg,
        "not" => Not,
        "or" => Or,
        "pop" => Pop,
        "roll" => Roll,
        "round" => Round,
        "sin" => Sin,
        "sqrt" => Sqrt,
        "sub" => Sub,
        "truncate" => Truncate,
        "xor" => Xor,
        _ => return None,
    })
}

#[derive(Debug)]
enum Item {
    Push(Val),
    Op(CalcOp),
    If(Vec<Item>),
    IfElse(Vec<Item>, Vec<Item>),
    Repeat(Vec<Item>),
}

/// A tint transform held as a calculator function.
pub(crate) struct Calc {
    body: Vec<Item>,
}

/// The name an element of a procedure stands for, if it is an operator or
/// an executable name.
fn exec_name(o: &Object) -> Option<String> {
    match &o.value {
        Value::Operator(op) => Some(op.name.to_string()),
        Value::Name(n) if o.executable => Some(n.to_string()),
        _ => None,
    }
}

impl Calc {
    /// A function that holds nothing: it fails on every input. The stand-in
    /// for the one a `/All` colorant never reads.
    pub(crate) fn empty() -> Calc {
        Calc { body: Vec::new() }
    }

    /// The calculator form of `proc`, or `None` if it uses anything a
    /// calculator function cannot hold: numbers, booleans, the `FunctionType`
    /// 4 operators by name (an operator object or an executable name), and
    /// nested procedures only before `if`, `ifelse` or `repeat`. Counts the
    /// elements read into `walked`.
    pub(crate) fn compile(proc: &Object, walked: &mut usize) -> Option<Calc> {
        Self::compile_body(proc, 0, walked)
            .ok()
            .map(|body| Calc { body })
    }

    /// Bytes a compiled element takes, at most (#1273: a calculator
    /// function's list is asked of the memory cap before it is built).
    pub(crate) const ITEM_BYTES: usize = std::mem::size_of::<Item>();

    /// The elements of `proc` and the procedures nested in it, counted up to
    /// `most` (and no further), down to [`CALC_MAX_DEPTH`] levels.
    pub(crate) fn elements(proc: &Object, most: usize) -> usize {
        fn walk(o: &Object, depth: usize, left: &mut usize) {
            let Value::Array(a) = &o.value else {
                return;
            };
            if depth > CALC_MAX_DEPTH || *left == 0 {
                return;
            }
            let n = a.len().min(*left);
            *left -= n;
            a.with_slice(|elems| {
                for e in elems.iter().take(n) {
                    if is_proc(e) {
                        walk(e, depth + 1, left);
                    }
                }
            });
        }
        let mut left = most;
        walk(proc, 0, &mut left);
        most - left
    }

    /// `proc` as a `FunctionType` 4 function's `/Function` (#1273), with the
    /// errors gs 10.07.1 gives for what a calculator function cannot hold:
    /// `typecheck` for a non-procedure or an element that is not a number,
    /// boolean, name, operator or procedure (a string, `null`); `rangecheck`
    /// for a literal name, an operator or name that is not a calculator
    /// operator, and a procedure not followed by `if`, `ifelse` or `repeat`.
    /// gs looks a name up first and gives `undefined` for one it does not
    /// know and `typecheck` for one that is a procedure; this has no
    /// dictionary stack to look in and gives `rangecheck` for both. A
    /// procedure past [`CALC_MAX_ELEMENTS`] elements or [`CALC_MAX_DEPTH`]
    /// levels is a `limitcheck` (gs has no such cap).
    pub(crate) fn compile_function(proc: &Object, walked: &mut usize) -> Result<Calc, PsError> {
        if !is_proc(proc) {
            return Err(PsError::Typecheck);
        }
        Self::compile_body(proc, 0, walked).map(|body| Calc { body })
    }

    fn compile_body(proc: &Object, depth: usize, walked: &mut usize) -> Result<Vec<Item>, PsError> {
        if depth > CALC_MAX_DEPTH {
            return Err(PsError::Limitcheck);
        }
        if !is_proc(proc) {
            return Err(PsError::Rangecheck);
        }
        let Value::Array(a) = &proc.value else {
            return Err(PsError::Rangecheck);
        };
        *walked = walked.saturating_add(a.len());
        if *walked > CALC_MAX_ELEMENTS {
            return Err(PsError::Limitcheck);
        }
        a.with_slice(|elems| Self::compile_elems(elems, depth, walked))
    }

    fn compile_elems(
        elems: &[Object],
        depth: usize,
        walked: &mut usize,
    ) -> Result<Vec<Item>, PsError> {
        let mut out = Vec::with_capacity(elems.len());
        let mut i = 0;
        while i < elems.len() {
            let e = &elems[i];
            if is_proc(e) {
                let first = Self::compile_body(e, depth + 1, walked)?;
                let next = elems.get(i + 1).and_then(exec_name);
                match next.as_deref() {
                    Some("if") => {
                        out.push(Item::If(first));
                        i += 2;
                    }
                    Some("repeat") => {
                        out.push(Item::Repeat(first));
                        i += 2;
                    }
                    _ => {
                        let second = elems
                            .get(i + 1)
                            .filter(|o| is_proc(o))
                            .ok_or(PsError::Rangecheck)?;
                        if elems.get(i + 2).and_then(exec_name).as_deref() != Some("ifelse") {
                            return Err(PsError::Rangecheck);
                        }
                        let second = Self::compile_body(second, depth + 1, walked)?;
                        out.push(Item::IfElse(first, second));
                        i += 3;
                    }
                }
                continue;
            }
            match &e.value {
                Value::Integer(n) => out.push(Item::Push(Val::Int(*n))),
                Value::Real(r) => out.push(Item::Push(Val::Real(*r))),
                Value::Boolean(b) => out.push(Item::Push(Val::Bool(*b))),
                Value::Name(_) | Value::Operator(_) => {
                    let name = exec_name(e).ok_or(PsError::Rangecheck)?;
                    match name.as_str() {
                        "true" => out.push(Item::Push(Val::Bool(true))),
                        "false" => out.push(Item::Push(Val::Bool(false))),
                        // gs reads `null` as the null object: a typecheck.
                        "null" => return Err(PsError::Typecheck),
                        _ => out.push(Item::Op(calc_op(&name).ok_or(PsError::Rangecheck)?)),
                    }
                }
                _ => return Err(PsError::Typecheck),
            }
            i += 1;
        }
        Ok(out)
    }

    /// Run the function on `x` (each input clamped to 0..1, as the function's
    /// `Domain`) and take the top `m` results. `None` on an error (an operand
    /// of the wrong type, too few results, an undefined result, more than
    /// [`CALC_BUDGET`] operations). Also gives the operations run.
    pub(crate) fn eval(&self, x: &[f64], m: usize) -> Option<([f64; 4], usize)> {
        let mut st: Vec<Val> = x
            .iter()
            .map(|v| Val::Real(if v.is_nan() { 0.0 } else { v.clamp(0.0, 1.0) }))
            .collect();
        let mut ops = 0usize;
        run_items(&self.body, &mut st, &mut ops, CALC_BUDGET)?;
        if st.len() < m || m > 4 {
            return None;
        }
        let mut out = [0.0; 4];
        for (slot, v) in out.iter_mut().zip(&st[st.len() - m..]) {
            *slot = v.num()?;
        }
        Some((out, ops))
    }

    /// Run as a `FunctionType` 4 function (#1273): `x` pushed as given (the
    /// caller clamps it to the Domain), the top `out.len()` results into
    /// `out`. False on an error (as [`Calc::eval`], with at most `budget`
    /// operations), `out` then untouched. Gives the operations run either way.
    pub(crate) fn eval_function(&self, x: &[f64], out: &mut [f64], budget: usize) -> (bool, usize) {
        let mut st: Vec<Val> = Vec::with_capacity(x.len() + out.len());
        st.extend(x.iter().map(|&v| Val::Real(v)));
        let mut ops = 0usize;
        if run_items(&self.body, &mut st, &mut ops, budget).is_none() || st.len() < out.len() {
            return (false, ops);
        }
        let top = &st[st.len() - out.len()..];
        if top.iter().any(|v| v.num().is_none()) {
            return (false, ops);
        }
        for (slot, v) in out.iter_mut().zip(top) {
            *slot = v.num().unwrap_or(0.0);
        }
        (true, ops)
    }
}

fn run_items(items: &[Item], st: &mut Vec<Val>, ops: &mut usize, budget: usize) -> Option<()> {
    for item in items {
        *ops += 1;
        if *ops > budget || st.len() > CALC_MAX_STACK {
            return None;
        }
        match item {
            Item::Push(v) => st.push(*v),
            Item::Op(op) => run_op(*op, st)?,
            Item::If(body) => {
                if let Val::Bool(b) = st.pop()? {
                    if b {
                        run_items(body, st, ops, budget)?;
                    }
                } else {
                    return None;
                }
            }
            Item::IfElse(a, b) => {
                let Val::Bool(c) = st.pop()? else {
                    return None;
                };
                run_items(if c { a } else { b }, st, ops, budget)?;
            }
            Item::Repeat(body) => {
                let Val::Int(n) = st.pop()? else {
                    return None;
                };
                if n < 0 {
                    return None;
                }
                for _ in 0..n {
                    run_items(body, st, ops, budget)?;
                    *ops += 1;
                    if *ops > budget {
                        return None;
                    }
                }
            }
        }
    }
    Some(())
}

fn real(v: f64) -> Option<Val> {
    v.is_finite().then_some(Val::Real(v))
}

fn int_or_real(i: Option<i64>, r: f64) -> Option<Val> {
    match i {
        Some(i) => Some(Val::Int(i)),
        None => real(r),
    }
}

fn run_op(op: CalcOp, st: &mut Vec<Val>) -> Option<()> {
    use CalcOp::*;
    let pop = |st: &mut Vec<Val>| st.pop();
    let num = |v: Val| v.num();
    let int = |v: Val| match v {
        Val::Int(i) => Some(i),
        _ => None,
    };
    let out = match op {
        Dup => *st.last()?,
        Pop => {
            pop(st)?;
            return Some(());
        }
        Exch => {
            let b = pop(st)?;
            let a = pop(st)?;
            st.push(b);
            a
        }
        Copy => {
            let n = int(pop(st)?)?;
            let n = usize::try_from(n).ok()?;
            if n > st.len() || st.len() + n > CALC_MAX_STACK {
                return None;
            }
            let from = st.len() - n;
            st.extend_from_within(from..);
            return Some(());
        }
        Index => {
            let n = usize::try_from(int(pop(st)?)?).ok()?;
            if n >= st.len() {
                return None;
            }
            st[st.len() - 1 - n]
        }
        Roll => {
            let j = int(pop(st)?)?;
            let n = usize::try_from(int(pop(st)?)?).ok()?;
            if n > st.len() {
                return None;
            }
            if n > 0 {
                let from = st.len() - n;
                let k = j.rem_euclid(n as i64) as usize;
                st[from..].rotate_right(k);
            }
            return Some(());
        }
        Abs | Neg | Ceiling | Floor | Round | Truncate => {
            let v = pop(st)?;
            match v {
                Val::Int(i) => match op {
                    Abs => int_or_real(i.checked_abs(), (i as f64).abs())?,
                    Neg => int_or_real(i.checked_neg(), -(i as f64))?,
                    _ => Val::Int(i),
                },
                Val::Real(r) => real(match op {
                    Abs => r.abs(),
                    Neg => -r,
                    Ceiling => r.ceil(),
                    Floor => r.floor(),
                    Round => (r + 0.5).floor(),
                    _ => r.trunc(),
                })?,
                Val::Bool(_) => return None,
            }
        }
        Add | Sub | Mul => {
            let b = pop(st)?;
            let a = pop(st)?;
            match (a, b) {
                (Val::Int(x), Val::Int(y)) => {
                    let (i, r) = match op {
                        Add => (x.checked_add(y), x as f64 + y as f64),
                        Sub => (x.checked_sub(y), x as f64 - y as f64),
                        _ => (x.checked_mul(y), x as f64 * y as f64),
                    };
                    int_or_real(i, r)?
                }
                _ => {
                    let (x, y) = (num(a)?, num(b)?);
                    real(match op {
                        Add => x + y,
                        Sub => x - y,
                        _ => x * y,
                    })?
                }
            }
        }
        Div => {
            let b = num(pop(st)?)?;
            let a = num(pop(st)?)?;
            if b == 0.0 {
                return None;
            }
            real(a / b)?
        }
        Idiv | Mod => {
            let b = int(pop(st)?)?;
            let a = int(pop(st)?)?;
            if b == 0 {
                return None;
            }
            Val::Int(if matches!(op, Idiv) {
                a.checked_div(b)?
            } else {
                a.checked_rem(b)?
            })
        }
        Atan => {
            let den = num(pop(st)?)?;
            let numr = num(pop(st)?)?;
            if numr == 0.0 && den == 0.0 {
                return None;
            }
            let mut d = crate::fmath::atan2(numr, den).to_degrees();
            if d < 0.0 {
                d += 360.0;
            }
            real(d)?
        }
        Cos | Sin => {
            let a = num(pop(st)?)?.to_radians();
            real(if matches!(op, Cos) {
                crate::fmath::cos(a)
            } else {
                crate::fmath::sin(a)
            })?
        }
        Sqrt => {
            let a = num(pop(st)?)?;
            if a < 0.0 {
                return None;
            }
            real(a.sqrt())?
        }
        Ln | Log => {
            let a = num(pop(st)?)?;
            if a <= 0.0 {
                return None;
            }
            real(if matches!(op, Ln) {
                crate::fmath::ln(a)
            } else {
                crate::fmath::log10(a)
            })?
        }
        Exp => {
            let e = num(pop(st)?)?;
            let b = num(pop(st)?)?;
            real(crate::fmath::powf(b, e))?
        }
        Cvi => match pop(st)? {
            Val::Int(i) => Val::Int(i),
            Val::Real(r) => {
                let t = r.trunc();
                if !(i32::MIN as f64..=i32::MAX as f64).contains(&t) {
                    return None;
                }
                Val::Int(t as i64)
            }
            Val::Bool(_) => return None,
        },
        Cvr => real(num(pop(st)?)?)?,
        Eq | Ne => {
            let b = pop(st)?;
            let a = pop(st)?;
            let same = match (a, b) {
                (Val::Bool(x), Val::Bool(y)) => x == y,
                (Val::Bool(_), _) | (_, Val::Bool(_)) => false,
                _ => num(a)? == num(b)?,
            };
            Val::Bool(if matches!(op, Eq) { same } else { !same })
        }
        Gt | Ge | Lt | Le => {
            let b = num(pop(st)?)?;
            let a = num(pop(st)?)?;
            Val::Bool(match op {
                Gt => a > b,
                Ge => a >= b,
                Lt => a < b,
                _ => a <= b,
            })
        }
        And | Or | Xor => {
            let b = pop(st)?;
            let a = pop(st)?;
            match (a, b) {
                (Val::Bool(x), Val::Bool(y)) => Val::Bool(match op {
                    And => x && y,
                    Or => x || y,
                    _ => x ^ y,
                }),
                (Val::Int(x), Val::Int(y)) => Val::Int(match op {
                    And => x & y,
                    Or => x | y,
                    _ => x ^ y,
                }),
                _ => return None,
            }
        }
        Not => match pop(st)? {
            Val::Bool(b) => Val::Bool(!b),
            Val::Int(i) => Val::Int(!i),
            Val::Real(_) => return None,
        },
        Bitshift => {
            let s = int(pop(st)?)?;
            let v = int(pop(st)?)? as i32;
            Val::Int(i64::from(if s >= 32 || s <= -32 {
                0
            } else if s >= 0 {
                v.wrapping_shl(s as u32)
            } else {
                ((v as u32) >> (-s) as u32) as i32
            }))
        }
    };
    st.push(out);
    Some(())
}

// ------------------------------------------------------------ sampling

/// Points per axis gs samples a procedure of `n` inputs and `m` outputs at:
/// 512 for one input, at most 50 otherwise, fewer until the points times
/// the outputs fit [`SAMPLE_BUDGET`], never fewer than 2 (measured on gs
/// 10.07.1 for 1 to 16 inputs and each device alternate).
pub(crate) fn grid_size(n: usize, m: usize) -> usize {
    let mut s = if n == 1 { 512 } else { 50 };
    while s > 2 && points(s, n).saturating_mul(m) > SAMPLE_BUDGET {
        s -= 1;
    }
    s
}

fn points(s: usize, n: usize) -> usize {
    (0..n).fold(1usize, |acc, _| acc.saturating_mul(s))
}

/// A tint transform sampled on a grid of `s` points per input, the last
/// input varying fastest (gs's order), each value a 16-bit fraction (as gs
/// keeps them). Evaluated by multilinear interpolation; with more than 8
/// inputs (2 points an axis, 2^n corners) by simplex interpolation, which
/// takes n + 1 of them.
pub(crate) struct Sampled {
    n: usize,
    m: usize,
    s: usize,
    /// Each value as a fraction of its output's range ([`Spec::out_range`]).
    data: Vec<f32>,
    range: [(f64, f64); 4],
}

/// The sample input `i / (s - 1)` as gs hands it to the procedure: a 32-bit
/// real.
fn grid_input(i: usize, s: usize) -> f64 {
    f64::from(i as f32 / (s - 1) as f32)
}

/// A result as gs keeps it: a 32-bit real, clamped to 0..1 and rounded to
/// 16 bits (0.9 is 58981/65535 there: the 32-bit 0.9 is just under the
/// half-way point that the 64-bit one lands on).
fn quantize(v: f64) -> f32 {
    let v = if v.is_nan() {
        0.0
    } else {
        f64::from(v.clamp(0.0, 1.0) as f32)
    };
    ((v * 65535.0).round() / 65535.0) as f32
}

/// A result as a fraction of its range `(lo, hi)`, kept as [`quantize`]
/// keeps one in 0..1 (a CIE-based alternate's range, #1731).
fn quantize_in(v: f64, (lo, hi): (f64, f64)) -> f32 {
    if (lo, hi) == (0.0, 1.0) {
        return quantize(v);
    }
    let span = hi - lo;
    if span <= 0.0 || v.is_nan() {
        return 0.0;
    }
    quantize((v.clamp(lo, hi) - lo) / span)
}

/// The corners one evaluation of a sampled function of `n` inputs reads.
pub(crate) fn sampled_cost(n: usize) -> usize {
    if n <= 8 { 1 << n } else { n + 1 }
}

impl Sampled {
    /// The work of one evaluation, in operations: the corners it reads.
    pub(crate) fn cost(&self) -> usize {
        sampled_cost(self.n)
    }

    /// `calc` sampled on gs's grid (#1275), for a shading that evaluates its
    /// colour space once a device pixel (`ShadingType` 1, 4 to 7): there a
    /// calculator function of up to [`CALC_BUDGET`] operations a pixel would
    /// be work no step charge sees. `poll` is given the operations run, a
    /// step each, every 64 points.
    pub(crate) fn of_calc(
        calc: &Calc,
        n: usize,
        m: usize,
        range: [(f64, f64); 4],
        poll: &mut dyn FnMut(usize) -> Result<(), PsError>,
    ) -> Result<Sampled, PsError> {
        let s = grid_size(n, m);
        let total = points(s, n);
        // alloc-checked: Run::table_bytes(n, m), asked by the caller.
        let mut data = Vec::with_capacity(total.saturating_mul(m));
        let mut x = vec![0.0; n];
        let mut ops = 0;
        for k in 0..total {
            let mut rest = k;
            for slot in x.iter_mut().rev() {
                *slot = grid_input(rest % s, s);
                rest /= s;
            }
            let (v, used) = calc.eval(&x, m).unwrap_or(([0.0; 4], CALC_BUDGET));
            ops += used;
            data.extend(v[..m].iter().zip(range).map(|(&c, r)| quantize_in(c, r)));
            if k % 64 == 63 {
                poll(std::mem::take(&mut ops) + 64)?;
            }
        }
        poll(ops)?;
        Ok(Sampled {
            n,
            m,
            s,
            data,
            range,
        })
    }

    fn at(&self, index: usize, k: usize) -> f64 {
        let f = f64::from(self.data.get(index * self.m + k).copied().unwrap_or(0.0));
        let (lo, hi) = self.range[k];
        lo + f * (hi - lo)
    }

    pub(crate) fn eval(&self, x: &[f64]) -> [f64; 4] {
        let n = self.n;
        let top = (self.s - 1) as f64;
        // Each axis: its lower grid index and the fraction above it.
        let mut base = [0usize; 64];
        let mut frac = [0f64; 64];
        for k in 0..n {
            let v = x.get(k).copied().unwrap_or(0.0);
            let g = if v.is_nan() { 0.0 } else { v.clamp(0.0, 1.0) } * top;
            let i = (g.floor() as usize).min(self.s - 2);
            base[k] = i;
            frac[k] = g - i as f64;
        }
        let mut stride = [0usize; 64];
        let mut step = 1;
        for k in (0..n).rev() {
            stride[k] = step;
            step *= self.s;
        }
        let mut out = [0.0; 4];
        let origin: usize = (0..n).map(|k| base[k] * stride[k]).sum();
        if n <= 8 {
            for corner in 0..(1usize << n) {
                let mut w = 1.0;
                let mut idx = origin;
                for (k, (&f, &st)) in frac.iter().zip(&stride).take(n).enumerate() {
                    if corner & (1 << k) != 0 {
                        w *= f;
                        idx += st;
                    } else {
                        w *= 1.0 - f;
                    }
                    if w == 0.0 {
                        break;
                    }
                }
                if w != 0.0 {
                    for (j, o) in out.iter_mut().enumerate().take(self.m) {
                        *o += w * self.at(idx, j);
                    }
                }
            }
        } else {
            // Simplex: walk from the base corner, stepping along the axes in
            // falling order of their fractions.
            let mut order: Vec<usize> = (0..n).collect();
            order.sort_by(|&a, &b| frac[b].total_cmp(&frac[a]));
            let mut idx = origin;
            let mut prev = 1.0;
            for &k in &order {
                let w = prev - frac[k];
                for (j, o) in out.iter_mut().enumerate().take(self.m) {
                    *o += w * self.at(idx, j);
                }
                idx += stride[k];
                prev = frac[k];
            }
            for (j, o) in out.iter_mut().enumerate().take(self.m) {
                *o += prev * self.at(idx, j);
            }
        }
        out
    }
}

/// What a finished sampling run makes.
pub(crate) enum Then {
    /// `setcolorspace` of a DeviceN space: install it.
    Space { spec: Spec, src: Object },
    /// `setcolorspace` of an Indexed space over a DeviceN one: convert the
    /// lookup table's entries and install the Indexed space.
    Indexed {
        spec: Spec,
        hival: u32,
        lookup: Vec<u8>,
        src: Object,
    },
    /// `setcolorspace` of a Pattern space over a DeviceN or Separation one
    /// (#1639): install the Pattern space with the sampled function as the
    /// base of its uncoloured patterns. `base` is the base array, `src` the
    /// whole operand.
    Pattern {
        spec: Spec,
        base: Object,
        src: Object,
    },
    /// A shading's DeviceN space (`shfill`, `makepattern`): leave the
    /// function for the operator, which runs again next.
    Pending,
}

/// What a sampling run asks of the machine next.
pub(crate) enum Step {
    /// Call the procedure with these operands.
    Call(Vec<Object>, Object),
    /// Every point sampled.
    Done(Rc<Sampled>),
}

/// A procedure being sampled: the state of the loop the interpreter keeps
/// on its execution stack (`PostOp::Tint`). Each call's results are taken
/// as gs takes them: the top `m` operands, which must be numbers
/// (`typecheck`; too few is one too, as in gs, whose own operands lie under
/// them), clamped to 0..1; anything else the call left is dropped. Nothing
/// is installed until the last point is in, so an error leaves the colour
/// space as it was.
pub(crate) struct Run {
    pub(crate) proc: Object,
    n: usize,
    m: usize,
    s: usize,
    k: usize,
    total: usize,
    base: usize,
    data: Vec<f32>,
    /// Each output's range ([`Spec::out_range`]).
    range: [(f64, f64); 4],
    /// The `setcolorspace` operand lies under the calls, as in gs: taken
    /// off when the run is done, left there by an error.
    keep_operand: bool,
    pub(crate) then: Then,
}

impl Run {
    /// The bytes the run's table takes, for the memory check made before it
    /// is created.
    pub(crate) fn table_bytes(n: usize, m: usize) -> usize {
        points(grid_size(n, m), n)
            .saturating_mul(m)
            .saturating_mul(std::mem::size_of::<f32>())
    }

    pub(crate) fn new(proc: Object, n: usize, m: usize, then: Then) -> Run {
        let s = grid_size(n, m);
        let total = points(s, n);
        Run {
            proc,
            n,
            m,
            s,
            k: 0,
            total,
            base: 0,
            data: Vec::with_capacity(total.saturating_mul(m)),
            range: [(0.0, 1.0); 4],
            keep_operand: false,
            then,
        }
    }

    /// Results are kept in these ranges ([`Spec::out_range`]), not 0..1.
    pub(crate) fn ranged(mut self, range: [(f64, f64); 4]) -> Run {
        self.range = range;
        self
    }

    /// The run's operand (a `setcolorspace` array) is on the stack under it.
    pub(crate) fn keeping_operand(mut self) -> Run {
        self.keep_operand = true;
        self
    }

    /// The next call, or the finished table. An error leaves the operand
    /// stack as the call left it.
    pub(crate) fn step(&mut self, ostack: &mut Vec<Object>) -> Result<Step, PsError> {
        if self.k == 0 {
            self.base = ostack.len();
        } else {
            let len = ostack.len();
            if len < self.base + self.m {
                return Err(if len < self.m {
                    PsError::StackUnderflow
                } else {
                    PsError::Typecheck
                });
            }
            let top = &ostack[len - self.m..];
            for (o, &r) in top.iter().zip(&self.range) {
                let v = o.num().ok_or(PsError::Typecheck)?.to_f64();
                self.data.push(quantize_in(v, r));
            }
            ostack.truncate(self.base);
        }
        if self.k == self.total {
            if self.keep_operand {
                ostack.truncate(self.base.saturating_sub(1));
            }
            let data = std::mem::take(&mut self.data);
            return Ok(Step::Done(Rc::new(Sampled {
                n: self.n,
                m: self.m,
                s: self.s,
                data,
                range: self.range,
            })));
        }
        let mut rest = self.k;
        let mut inputs = vec![Object::real(0.0); self.n];
        for slot in inputs.iter_mut().rev() {
            *slot = Object::real(grid_input(rest % self.s, self.s));
            rest /= self.s;
        }
        self.k += 1;
        Ok(Step::Call(inputs, self.proc.clone()))
    }
}

/// The DeviceN space of a finished calculator compile or sampling run.
pub(crate) fn device_n(spec: Spec, func: TintFn, cmyk: crate::cmyk::CmykModel) -> Rc<DeviceN> {
    Rc::new(DeviceN {
        n: spec.n,
        alt_ncomp: spec.alt_ncomp,
        tint: spec.tint,
        special: spec.special,
        func,
        key: spec.key,
        cie: spec.cie,
        spent: std::cell::Cell::new(0),
        cmyk,
    })
}

/// The lookup table of an Indexed space over `dn`: each entry's `n` bytes
/// (0..255 as 0..1) through the tint transform's function, kept as the
/// alternate's components. Gives the calculator operations run.
pub(crate) fn convert_entries(
    dn: &DeviceN,
    hival: u32,
    lookup: &[u8],
    poll: &mut dyn FnMut(usize) -> Result<(), PsError>,
) -> Result<Vec<f32>, PsError> {
    let n = dn.n;
    // alloc-checked: (hival + 1) times the entry's components (`entry_ncomp`)
    // was asked of the memory cap by the caller.
    let mut out = Vec::with_capacity((hival as usize + 1) * dn.entry_ncomp());
    let mut ops = 0;
    let mut x = vec![0.0; n];
    for e in 0..=hival as usize {
        // The operations run so far, a step each, every 64 entries.
        if e % 64 == 63 {
            poll(std::mem::take(&mut ops) + 64)?;
        }
        for (k, slot) in x.iter_mut().enumerate() {
            *slot = f64::from(lookup.get(e * n + k).copied().unwrap_or(0)) / 255.0;
        }
        let mut c = if dn.special == Special::All {
            [1.0 - x[0], 0.0, 0.0, 0.0]
        } else {
            match &dn.func {
                TintFn::Calc(c) => match c.eval(&x, dn.alt_ncomp) {
                    Some((v, k)) => {
                        ops += k;
                        v
                    }
                    None => {
                        ops += CALC_BUDGET;
                        [0.0; 4]
                    }
                },
                TintFn::Sampled(s) => s.eval(&x),
            }
        };
        // Through a CIE-based alternate (#1731): the entry is kept as RGB.
        if let (Some(space), false) = (&dn.cie, dn.special == Special::All) {
            let (r, g, b) = alt_color(dn.alt_ncomp, Some(space), &mut c, dn.cmyk);
            out.extend([r as f32, g as f32, b as f32]);
            continue;
        }
        for v in &c[..if dn.special == Special::All {
            1
        } else {
            dn.alt_ncomp
        }] {
            out.push(if v.is_nan() { 0.0 } else { v.clamp(0.0, 1.0) } as f32);
        }
    }
    poll(ops + (hival as usize + 1) % 64)?;
    Ok(out)
}

/// The colour `x` paints in `dn`'s space, from the function (not the
/// procedure), or `[/All]`'s gray; and the work that took (calculator
/// operations, or a sampled function's corners).
pub(crate) enum Painted {
    Rgb(f64, f64, f64),
    Cmyk(f64, f64, f64, f64),
}

pub(crate) fn color_of(dn: &DeviceN, x: &[f64]) -> (Painted, usize) {
    if dn.special == Special::All {
        let g = 1.0 - x.first().copied().unwrap_or(0.0).clamp(0.0, 1.0);
        return (Painted::Rgb(g, g, g), 0);
    }
    if dn.special == Special::NoInk {
        return (Painted::Rgb(0.0, 0.0, 0.0), 0);
    }
    let (mut c, ops) = match &dn.func {
        TintFn::Calc(calc) => match calc.eval(x, dn.alt_ncomp) {
            Some(r) => r,
            None => ([0.0; 4], CALC_BUDGET),
        },
        TintFn::Sampled(s) => (s.eval(x), s.cost()),
    };
    if let Some(space) = &dn.cie {
        let (r, g, b) = alt_color(dn.alt_ncomp, Some(space), &mut c, dn.cmyk);
        return (Painted::Rgb(r, g, b), ops);
    }
    for v in &mut c {
        *v = if v.is_nan() { 0.0 } else { v.clamp(0.0, 1.0) };
    }
    let painted = match dn.alt_ncomp {
        1 => Painted::Rgb(c[0], c[0], c[0]),
        3 => Painted::Rgb(c[0], c[1], c[2]),
        _ => Painted::Cmyk(c[0], c[1], c[2], c[3]),
    };
    (painted, ops)
}

/// Make a colour from [`color_of`] the current colour.
pub(crate) fn set_painted(gfx: &mut crate::gfx::Gfx, p: Painted) {
    match p {
        Painted::Rgb(r, g, b) => gfx.set_rgb(r, g, b),
        Painted::Cmyk(c, m, y, k) => gfx.set_cmyk(c, m, y, k),
    }
}

/// Make `x` the current colour of `dn`'s space: the alternate's colour from
/// the function (not the procedure), or `[/All]`'s gray.
pub(crate) fn apply_color(gfx: &mut crate::gfx::Gfx, dn: &DeviceN, x: &[f64]) {
    set_painted(gfx, color_of(dn, x).0);
}

/// Install `dn` as the colour space, with its initial colour: every
/// component 1.0, coloured through the function as gs colours it.
pub(crate) fn install(gfx: &mut crate::gfx::Gfx, dn: Rc<DeviceN>, src: Object) {
    let ones = vec![1.0; dn.n];
    apply_color(gfx, &dn, &ones);
    gfx.set_devn(Rc::from(vec![1.0f32; dn.n]));
    gfx.set_colorspace(crate::gfx::ColorSpace::DeviceN { dn, src });
}

/// Install an Indexed space whose entries are `table`'s, with index 0 as its
/// colour (the PLRM's initial colour).
pub(crate) fn install_indexed(
    gfx: &mut crate::gfx::Gfx,
    table: Rc<crate::gfx::IndexedTable>,
    src: Object,
) {
    gfx.set_indexed(&table, 0);
    gfx.set_spot(0.0);
    gfx.set_colorspace(crate::gfx::ColorSpace::Indexed { table, src });
}

/// Install a Pattern space whose uncoloured patterns take their components
/// in `dn`'s space (#1639). `base` is the base array as the program gave
/// it, `src` the whole `[/Pattern base]` operand, which `currentcolorspace`
/// gives back.
pub(crate) fn install_pattern(
    gfx: &mut crate::gfx::Gfx,
    dn: Rc<DeviceN>,
    base: Object,
    src: Object,
) {
    gfx.set_colorspace(crate::gfx::ColorSpace::Pattern {
        base: Some(Box::new(crate::gfx::ColorSpace::DeviceN { dn, src: base })),
        src,
    });
}

/// The Indexed table over a Separation `/All` or `/None` base (#1639): `/All`
/// entries are `1 - tint` gray, `/None` ones black and marking nothing, as gs
/// paints them. No function is read, so the tint transform is never called
/// (gs samples it at `setcolorspace`; see the notes).
pub(crate) fn indexed_special(
    kind: SepKind,
    hival: u32,
    lookup: Vec<u8>,
) -> crate::gfx::IndexedTable {
    let conv = (0..=hival as usize)
        .map(|e| {
            if kind == SepKind::All {
                1.0 - f32::from(lookup.get(e).copied().unwrap_or(0)) / 255.0
            } else {
                0.0
            }
        })
        .collect();
    crate::gfx::IndexedTable {
        base_ncomp: 1,
        hival,
        lookup,
        alt: Some((1, conv)),
        no_ink: kind == SepKind::None,
        cmyk: crate::cmyk::CmykModel::Formula,
    }
}

/// The Indexed table over `dn` for `lookup` (the bytes as given, `n` an
/// entry), its entries converted. Gives the calculator operations run.
pub(crate) fn indexed_table(
    dn: &DeviceN,
    hival: u32,
    lookup: Vec<u8>,
    poll: &mut dyn FnMut(usize) -> Result<(), PsError>,
) -> Result<crate::gfx::IndexedTable, PsError> {
    let conv = convert_entries(dn, hival, &lookup, poll)?;
    let m = if dn.special == Special::All {
        1
    } else {
        dn.entry_ncomp()
    };
    Ok(crate::gfx::IndexedTable {
        base_ncomp: dn.n as u32,
        hival,
        lookup,
        alt: Some((m as u32, conv)),
        no_ink: false,
        cmyk: dn.cmyk,
    })
}

/// A sampling run is done: do what it was for.
pub(crate) fn finish(gfx: &mut crate::gfx::Gfx, run: &mut Run, sampled: Rc<Sampled>) {
    let then = std::mem::replace(&mut run.then, Then::Pending);
    match then {
        Then::Space { spec, src } => {
            let dn = device_n(spec, TintFn::Sampled(sampled), gfx.cmyk_model());
            install(gfx, dn, src)
        }
        Then::Indexed {
            spec,
            hival,
            lookup,
            src,
        } => {
            let dn = device_n(spec, TintFn::Sampled(sampled), gfx.cmyk_model());
            // A sampled function runs no operations: nothing to charge.
            if let Ok(table) = indexed_table(&dn, hival, lookup, &mut |_| Ok(())) {
                install_indexed(gfx, Rc::new(table), src);
            }
        }
        Then::Pattern { spec, base, src } => {
            let dn = device_n(spec, TintFn::Sampled(sampled), gfx.cmyk_model());
            install_pattern(gfx, dn, base, src)
        }
        Then::Pending => gfx.pending_tint = Some((run.proc.clone(), sampled)),
    }
}

/// The function sampled for the operator now running again, if it is
/// `spec`'s: the same procedure object, inputs and outputs. The slot is
/// emptied either way.
pub(crate) fn take_pending(gfx: &mut crate::gfx::Gfx, spec: &Spec) -> Option<Rc<Sampled>> {
    let (proc, sampled) = gfx.pending_tint.take()?;
    let same = match (&proc.value, &spec.tint.value) {
        (Value::Array(a), Value::Array(b)) => a.same_object(b),
        _ => false,
    };
    (same && sampled.n == spec.n && sampled.m == spec.alt_ncomp).then_some(sampled)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn copy_deep_size_counts_what_copy_deep_copies() {
        let s = || {
            Object::lit(Value::String(crate::object::PsString::from_bytes(vec![
                7;
                100
            ])))
        };
        let inner = Object::array(vec![s(), Object::int(1)]);
        let proc = Object::procedure(vec![inner.clone(), s(), Object::int(2)]);
        let (mut b1, mut b2, mut bytes) = (1000, 1000, 0);
        assert!(copy_deep_size(&proc, &mut b1, 0, &mut bytes));
        assert!(copy_deep(&proc, &mut b2, 0).is_some());
        assert_eq!((b1, bytes), (b2, 200));
        // Too big for the budget, or a string over 1 KiB: neither makes one.
        let long = Object::lit(Value::String(crate::object::PsString::from_bytes(vec![
            0;
            1025
        ])));
        for (o, budget) in [(proc.clone(), 3), (long, 1000)] {
            let (mut b1, mut b2, mut bytes) = (budget, budget, 0);
            assert!(!copy_deep_size(&o, &mut b1, 0, &mut bytes));
            assert!(copy_deep(&o, &mut b2, 0).is_none());
        }
    }

    #[test]
    fn the_grid_is_gss() {
        // gs 10.07.1's call counts at setcolorspace, per inputs and outputs.
        let cases = [
            (1, 1, 512),
            (1, 3, 512),
            (1, 4, 512),
            (2, 1, 2500),
            (2, 3, 1296),
            (2, 4, 1024),
            (3, 1, 4096),
            (3, 3, 1331),
            (3, 4, 1000),
            (4, 1, 4096),
            (4, 3, 1296),
            (4, 4, 625),
            (5, 1, 3125),
            (5, 3, 1024),
            (5, 4, 1024),
            (6, 1, 4096),
            (6, 3, 729),
            (7, 1, 2187),
            (7, 3, 128),
            (7, 4, 128),
            (8, 1, 256),
            (9, 1, 512),
            (13, 3, 8192),
            (16, 1, 65536),
        ];
        for (n, m, calls) in cases {
            assert_eq!(points(grid_size(n, m), n), calls, "n={n} m={m}");
        }
    }

    fn calc(src: &[Object]) -> Option<Calc> {
        let mut walked = 0;
        Calc::compile(&Object::procedure(src.to_vec()), &mut walked)
    }

    fn name(n: &str) -> Object {
        Object::exec(Value::Name(crate::name::intern(n)))
    }

    #[test]
    fn a_calculator_function_runs_its_operators() {
        // {add 2 div dup 0.5 mul}
        let c = calc(&[
            name("add"),
            Object::int(2),
            name("div"),
            name("dup"),
            Object::real(0.5),
            name("mul"),
        ])
        .expect("converts");
        let (v, _) = c.eval(&[0.5, 0.25], 2).expect("runs");
        assert_eq!(v[..2], [0.375, 0.1875]);
    }

    #[test]
    fn anything_else_is_not_a_calculator_function() {
        assert!(calc(&[name("min")]).is_none());
        assert!(calc(&[Object::name("add")]).is_none());
        assert!(calc(&[Object::string(b"a".to_vec())]).is_none());
        assert!(calc(&[Object::procedure(vec![]), name("exec")]).is_none());
        assert!(calc(&[Object::procedure(vec![]), name("if")]).is_some());
        assert!(calc(&[Object::int(2), Object::procedure(vec![]), name("repeat")]).is_some());
    }

    #[test]
    fn a_runaway_repeat_is_given_up() {
        let c = calc(&[
            Object::int(1_000_000),
            Object::procedure(vec![Object::int(1), name("pop")]),
            name("repeat"),
        ])
        .expect("converts");
        assert!(c.eval(&[0.5], 1).is_none());
    }

    #[test]
    fn a_sampled_function_interpolates_between_its_points() {
        // f(a, b) = a * b on a 3 x 3 grid: multilinear interpolation of a
        // bilinear function is exact.
        let s = 3;
        let mut data = Vec::new();
        for i in 0..s {
            for j in 0..s {
                data.push(quantize(grid_input(i, s) * grid_input(j, s)));
            }
        }
        let f = Sampled {
            n: 2,
            m: 1,
            s,
            data,
            range: [(0.0, 1.0); 4],
        };
        let v = f.eval(&[0.3, 0.7])[0];
        assert!((v - 0.21).abs() < 1e-4, "{v}");
    }

    #[test]
    fn a_ranged_result_is_kept_as_a_fraction_of_its_range() {
        // #1731: a CIE-based alternate's 0..2 range keeps 1.5, not 1.
        let range = [(0.0, 2.0), (0.0, 1.0), (0.0, 1.0), (0.0, 1.0)];
        let f = Sampled {
            n: 1,
            m: 1,
            s: 2,
            data: vec![quantize_in(1.5, range[0]), quantize_in(9.0, range[0])],
            range,
        };
        assert!((f.eval(&[0.0])[0] - 1.5).abs() < 1e-4);
        assert!((f.eval(&[1.0])[0] - 2.0).abs() < 1e-4);
        assert_eq!(quantize_in(0.25, (0.0, 1.0)), quantize(0.25));
    }

    #[test]
    fn simplex_interpolation_reproduces_a_linear_function() {
        let n = 9;
        let s = 2;
        let mut data = Vec::new();
        for k in 0..points(s, n) {
            // Inputs from the index, last fastest: f = their sum / n.
            let mut rest = k;
            let mut sum = 0.0;
            for _ in 0..n {
                sum += (rest % s) as f64;
                rest /= s;
            }
            data.push(quantize(sum / n as f64));
        }
        let f = Sampled {
            n,
            m: 1,
            s,
            data,
            range: [(0.0, 1.0); 4],
        };
        let x = [0.1, 0.9, 0.5, 0.3, 0.7, 0.2, 0.0, 1.0, 0.4];
        let want: f64 = x.iter().sum::<f64>() / n as f64;
        let v = f.eval(&x)[0];
        assert!((v - want).abs() < 1e-4, "{v} {want}");
    }
}
