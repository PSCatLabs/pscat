//! `shfill` — Level 3's shading-fill operator (issue #20). Thin
//! operand adapter; the shading-dictionary engine is `crate::shading`,
//! the painting is `Gfx::shfill`.
//!
//! Named `shfill`, not `sh`: confirmed against gs 10.07.1 (`gs
//! -dNODISPLAY -c "/shfill where =="` finds it, `/sh where ==` doesn't)
//! — a first draft named it `sh` after PDF's content-stream operator
//! of that name, which takes a shading *resource name*, not the
//! dictionary directly; PostScript's own Level 3 operator for exactly
//! this (a shading dict straight off the stack) is `shfill`. Caught by
//! a Codex review at the PR stage, not before — every hand-test during
//! development called it `sh` too, so nothing forced this open until
//! reviewed against gs itself.

use crate::error::PsError;
use crate::interp::Interp;
use crate::object::{Dict, Value};

pub fn install(dict: &mut Dict) {
    use super::op;
    op(dict, "shfill", shfill);
}

fn shfill(it: &mut Interp) -> Result<(), PsError> {
    // A DeviceN space is made ready first, the dictionary still on the
    // stack: sampling its tint transform runs `shfill` again after.
    let devn = match it.ostack.last().map(|o| &o.value) {
        Some(Value::Dict(d)) => {
            let d = d.clone();
            let retry = crate::object::Operator {
                name: "shfill",
                func: shfill,
            };
            match shading_devicen(it, &d, retry)? {
                None => return Ok(()),
                Some(devn) => devn,
            }
        }
        _ => {
            it.gfx.pending_tint = None;
            None
        }
    };
    let obj = it.pop()?;
    let Value::Dict(d) = &obj.value else {
        return Err(PsError::Typecheck);
    };
    let probe = it.limit_probe();
    let spec = crate::shading::parse_shading_dict(
        &d.borrow(),
        &probe,
        devn.as_ref(),
        it.gfx.cmyk_model(),
    )?;
    // A DeviceN space's calculator operations, run building the stops, a
    // step each, before anything is painted.
    if let Some(dn) = &devn {
        it.poll_limits(dn.spent.take())?;
    }
    let probe = it.limit_probe();
    let work = match spec {
        crate::shading::ParsedShading::Gradient(g) => it.gfx.shfill_limited(g, &probe)?,
        crate::shading::ParsedShading::Function(f) => it.gfx.shfill_function_limited(f, &probe)?,
        crate::shading::ParsedShading::Mesh(m) => it.gfx.shfill_mesh_limited(&m, &probe)?,
    };
    // A step per 1024 units, held against the step limit before the page
    // was painted (#1219), so this only counts them.
    it.charge_probed_steps(work / 1024);
    Ok(())
}

/// A shading dictionary's DeviceN or Separation `/ColorSpace` (#1275,
/// #1654), made ready for parsing: `Some(None)` when the space is neither,
/// `Some(Some(space))`
/// when it is and its tint transform has a function (a calculator function,
/// or one sampled for this operator), and `None` when the tint transform is
/// being sampled now: `retry` runs again when that is done (the operands are
/// left as they are), and the operator returns at once. The space is checked
/// as `setcolorspace` checks it.
pub(crate) fn shading_devicen(
    it: &mut Interp,
    d: &std::rc::Rc<std::cell::RefCell<Dict>>,
    retry: crate::object::Operator,
) -> Result<Option<Option<std::rc::Rc<crate::tint::DeviceN>>>, PsError> {
    let cs = d.borrow().get("ColorSpace");
    let Some(cs) = cs.filter(|c| crate::tint::is_devicen(c) || crate::tint::is_separation(c))
    else {
        // A function left by a run whose operator then failed before it
        // got here is not for this one.
        it.gfx.pending_tint = None;
        return Ok(Some(None));
    };
    // A Separation space (#1654) is a one-input DeviceN one, checked as gs
    // checks a Separation base. `/All` shades `1 - tint` gray and `/None`
    // black, with no function: gs samples the procedure for both, pscat
    // never calls it.
    let (spec, kind) = if crate::tint::is_devicen(&cs) {
        (crate::tint::parse(&cs, 0)?, crate::tint::SepKind::Spot)
    } else {
        crate::tint::parse_separation(&cs)?
    };
    it.poll_limits((spec.walked / 64 + 1) as u64)?;
    if kind != crate::tint::SepKind::Spot {
        it.gfx.pending_tint = None;
        let func = crate::tint::TintFn::Calc(std::rc::Rc::new(crate::tint::Calc::empty()));
        return Ok(Some(Some(crate::tint::device_n(
            spec,
            func,
            it.gfx.cmyk_model(),
        ))));
    }
    if let Some(calc) = super::color::compile_tint(it, &spec)? {
        // A shading that colours each device pixel (types 1 and 4 to 7)
        // takes the calculator function sampled on gs's grid, so the work a
        // pixel costs stays the interpolation's (a deviation: gs evaluates
        // it exactly).
        let per_pixel = matches!(
            d.borrow().get("ShadingType").map(|o| o.value),
            Some(Value::Integer(1 | 4..=7))
        );
        let func = if per_pixel && spec.n <= 4 {
            it.check_alloc(crate::tint::Run::table_bytes(spec.n, spec.alt_ncomp))?;
            let sampled = crate::tint::Sampled::of_calc(&calc, spec.n, spec.alt_ncomp, &mut |k| {
                it.poll_limits(k as u64)
            })?;
            crate::tint::TintFn::Sampled(std::rc::Rc::new(sampled))
        } else {
            crate::tint::TintFn::Calc(std::rc::Rc::new(calc))
        };
        return Ok(Some(Some(crate::tint::device_n(
            spec,
            func,
            it.gfx.cmyk_model(),
        ))));
    }
    if spec.n > crate::tint::MAX_SAMPLED_INPUTS {
        return Err(PsError::Rangecheck);
    }
    if let Some(sampled) = crate::tint::take_pending(&mut it.gfx, &spec) {
        let func = crate::tint::TintFn::Sampled(sampled);
        return Ok(Some(Some(crate::tint::device_n(
            spec,
            func,
            it.gfx.cmyk_model(),
        ))));
    }
    it.check_alloc(crate::tint::Run::table_bytes(spec.n, spec.alt_ncomp))?;
    let run = crate::tint::Run::new(
        spec.tint.clone(),
        spec.n,
        spec.alt_ncomp,
        crate::tint::Then::Pending,
    );
    it.begin_tint(run, Some(retry))?;
    Ok(None)
}
