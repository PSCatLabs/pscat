//! Arithmetic and math operators.
//!
//! Type discipline follows the PLRM: integer ⊕ integer stays integer
//! unless the result overflows (then it becomes a real); any real operand
//! makes the result real; `div` always produces a real; `idiv`/`mod` are
//! integer-only. Trig operates in degrees.

use crate::error::PsError;
use crate::fmath;
use crate::interp::Interp;
use crate::object::{Dict, Num, Object, Value};

pub fn install(dict: &mut Dict) {
    use super::op;
    op(dict, "add", add);
    op(dict, "sub", sub);
    op(dict, "mul", mul);
    op(dict, "div", div);
    op(dict, "idiv", idiv);
    op(dict, "mod", ps_mod);
    op(dict, "neg", neg);
    // Not PLRM operators, but gs defines them (min/max in its init
    // file, .min/.max internally) and found files use all four.
    op(dict, "min", min);
    op(dict, "max", max);
    op(dict, ".min", min);
    op(dict, ".max", max);
    op(dict, "abs", abs);
    op(dict, "ceiling", ceiling);
    op(dict, "floor", floor);
    op(dict, "round", round);
    op(dict, "truncate", truncate);
    op(dict, "sqrt", sqrt);
    op(dict, "sin", sin);
    op(dict, "cos", cos);
    op(dict, "atan", atan);
    op(dict, "exp", exp);
    op(dict, "ln", ln);
    op(dict, "log", log);
    op(dict, "rand", rand);
    op(dict, "srand", srand);
    op(dict, "rrand", rrand);
    op(dict, "bitshift", bitshift);
}

/// The LCG's multiplier and increment (compiled kernels emit the same step).
pub(crate) const RAND_MUL: i64 = 1_103_515_245;
pub(crate) const RAND_INC: i64 = 12_345;

/// The classic LCG; range [0, 2^31), per the PLRM's `rand`.
fn rand(it: &mut Interp) -> Result<(), PsError> {
    it.rand_state = (it.rand_state.wrapping_mul(RAND_MUL).wrapping_add(RAND_INC)) & RAND_MASK;
    it.push(Object::int(it.rand_state));
    Ok(())
}

/// Marks an `rrand` result handed out while a seed override is armed
/// (issue #202). `rrand` yields `state | RRAND_TAG`; a later `srand` of
/// exactly such a value is a state *restore*, not a seeding, so the
/// override leaves it alone. The tag sits at bit 40, above the 31-bit
/// state and below 2^53, so it survives a trip through a real. A value
/// outside `[RRAND_TAG, RRAND_TAG + 2^31)` -- every ordinary seed, and
/// any seed a library derives by arithmetic from `rrand` -- is still
/// forced.
pub(crate) const RRAND_TAG: i64 = 1 << 40;
pub(crate) const RAND_MASK: i64 = 0x7fff_ffff;

fn srand(it: &mut Interp) -> Result<(), PsError> {
    let requested = it.pop_int()?;
    match it.seed_override {
        // A sweep (issue #21) still consumes the operand per the PLRM,
        // it just ignores its value -- the found script's own `N
        // srand` line keeps working unmodified. The one exception is
        // an `rrand` value coming back (the save/restore idiom every
        // seeded library uses): forcing that would replace the saved
        // stream with the forced seed, so it restores exactly and does
        // not count as the override firing.
        Some(_) if requested & !RAND_MASK == RRAND_TAG => {
            it.rand_state = requested & RAND_MASK;
        }
        Some(forced) => {
            it.rand_state = forced & RAND_MASK;
            it.seed_override_fired = true;
        }
        None => it.rand_state = requested & RAND_MASK,
    }
    Ok(())
}

fn rrand(it: &mut Interp) -> Result<(), PsError> {
    // Plain state without an override, so a default render is untouched.
    let tag = if it.seed_override.is_some() {
        RRAND_TAG
    } else {
        0
    };
    it.push(Object::int(it.rand_state | tag));
    Ok(())
}

fn bitshift(it: &mut Interp) -> Result<(), PsError> {
    let shift = it.pop_int()?;
    let x = it.pop_int()?;
    let result = if shift >= 64 {
        0
    } else if shift <= -64 {
        x >> 63
    } else if shift >= 0 {
        x.wrapping_shl(shift as u32)
    } else {
        x >> (-shift) as u32
    };
    it.push(Object::int(result));
    Ok(())
}

fn pop2(it: &mut Interp) -> Result<(Num, Num), PsError> {
    let b = it.pop_num()?;
    let a = it.pop_num()?;
    Ok((a, b))
}

/// Integer op that promotes to real on overflow, real op otherwise.
#[inline(always)]
fn binary(
    it: &mut Interp,
    int_op: fn(i64, i64) -> Option<i64>,
    real_op: fn(f64, f64) -> f64,
) -> Result<(), PsError> {
    // Two numbers on top cannot fail: compute in place (#863). Anything
    // else takes the general path below, which pops and checks one
    // operand at a time, so a failure leaves the stack as it always has.
    if let Some((a, b)) = it.top2_nums() {
        it.replace_top2(num_result(a, b, int_op, real_op));
        return Ok(());
    }
    let (a, b) = pop2(it)?;
    it.push(Object::lit(num_result(a, b, int_op, real_op)));
    Ok(())
}

#[inline(always)]
fn num_result(
    a: Num,
    b: Num,
    int_op: fn(i64, i64) -> Option<i64>,
    real_op: fn(f64, f64) -> f64,
) -> Value {
    match num_op(a, b, int_op, real_op) {
        Num::Int(i) => Value::Integer(i),
        Num::Real(r) => Value::Real(r),
    }
}

#[inline(always)]
fn num_op(
    a: Num,
    b: Num,
    int_op: fn(i64, i64) -> Option<i64>,
    real_op: fn(f64, f64) -> f64,
) -> Num {
    match (a, b) {
        (Num::Int(x), Num::Int(y)) => int_op(x, y)
            .map(Num::Int)
            .unwrap_or_else(|| Num::Real(real_op(x as f64, y as f64))),
        _ => Num::Real(real_op(a.to_f64(), b.to_f64())),
    }
}

fn real_add(x: f64, y: f64) -> f64 {
    x + y
}

fn real_sub(x: f64, y: f64) -> f64 {
    x - y
}

fn real_mul(x: f64, y: f64) -> f64 {
    x * y
}

/// `a b add`, as the operator computes it, for native code that must give
/// the same number a PostScript procedure would (`.appendovals`, #1587).
#[inline(always)]
pub(crate) fn num_add(a: Num, b: Num) -> Num {
    num_op(a, b, i64::checked_add, real_add)
}

/// `a b sub`, as the operator computes it.
#[inline(always)]
pub(crate) fn num_sub(a: Num, b: Num) -> Num {
    num_op(a, b, i64::checked_sub, real_sub)
}

/// `a b mul`, as the operator computes it.
#[inline(always)]
pub(crate) fn num_mul(a: Num, b: Num) -> Num {
    num_op(a, b, i64::checked_mul, real_mul)
}

/// `a neg`, as the operator computes it: an integer stays one (so `0 neg`
/// is `0`, not `-0.0`) unless it is the one that overflows.
#[inline(always)]
pub(crate) fn num_neg(a: Num) -> Num {
    match a {
        Num::Int(i) => i
            .checked_neg()
            .map(Num::Int)
            .unwrap_or_else(|| Num::Real(-(i as f64))),
        Num::Real(r) => Num::Real(-r),
    }
}

fn min(it: &mut Interp) -> Result<(), PsError> {
    binary(it, |x, y| Some(x.min(y)), f64::min)
}

fn max(it: &mut Interp) -> Result<(), PsError> {
    binary(it, |x, y| Some(x.max(y)), f64::max)
}

fn add(it: &mut Interp) -> Result<(), PsError> {
    binary(it, i64::checked_add, real_add)
}

fn sub(it: &mut Interp) -> Result<(), PsError> {
    binary(it, i64::checked_sub, real_sub)
}

fn mul(it: &mut Interp) -> Result<(), PsError> {
    binary(it, i64::checked_mul, real_mul)
}

fn div(it: &mut Interp) -> Result<(), PsError> {
    if let Some((a, b)) = it.top2_nums() {
        let d = b.to_f64();
        if d != 0.0 {
            it.replace_top2(Value::Real(a.to_f64() / d));
            return Ok(());
        }
    }
    let (a, b) = pop2(it)?;
    let d = b.to_f64();
    if d == 0.0 {
        return Err(PsError::UndefinedResult);
    }
    it.push(Object::real(a.to_f64() / d));
    Ok(())
}

fn idiv(it: &mut Interp) -> Result<(), PsError> {
    let b = it.pop_int()?;
    let a = it.pop_int()?;
    if b == 0 {
        return Err(PsError::UndefinedResult);
    }
    // checked_div only fails on i64::MIN / -1, whose true result has no
    // integer representation — undefinedresult, same as the spec's spirit.
    let q = a.checked_div(b).ok_or(PsError::UndefinedResult)?;
    it.push(Object::int(q));
    Ok(())
}

fn ps_mod(it: &mut Interp) -> Result<(), PsError> {
    let b = it.pop_int()?;
    let a = it.pop_int()?;
    if b == 0 {
        return Err(PsError::UndefinedResult);
    }
    // Rust's % matches the PLRM: the result takes the sign of the dividend.
    let r = a.checked_rem(b).ok_or(PsError::UndefinedResult)?;
    it.push(Object::int(r));
    Ok(())
}

fn neg(it: &mut Interp) -> Result<(), PsError> {
    let obj = match num_neg(it.pop_num()?) {
        Num::Int(i) => Object::int(i),
        Num::Real(r) => Object::real(r),
    };
    it.push(obj);
    Ok(())
}

fn abs(it: &mut Interp) -> Result<(), PsError> {
    let obj = match it.pop_num()? {
        Num::Int(i) => i
            .checked_abs()
            .map(Object::int)
            .unwrap_or_else(|| Object::real(-(i as f64))),
        Num::Real(r) => Object::real(r.abs()),
    };
    it.push(obj);
    Ok(())
}

/// ceiling/floor/round/truncate return the same type they were given:
/// an integer is already its own rounding.
fn rounding(it: &mut Interp, f: fn(f64) -> f64) -> Result<(), PsError> {
    let v = match it.top_num().ok_or_else(|| top_error(it))? {
        Num::Int(i) => Value::Integer(i),
        Num::Real(r) => Value::Real(f(r)),
    };
    it.replace_top(v);
    Ok(())
}

/// The error for a unary number operator whose operand is missing or not
/// a number.
fn top_error(it: &Interp) -> PsError {
    if it.operand_stack().is_empty() {
        PsError::StackUnderflow
    } else {
        PsError::Typecheck
    }
}

fn ceiling(it: &mut Interp) -> Result<(), PsError> {
    rounding(it, f64::ceil)
}

fn floor(it: &mut Interp) -> Result<(), PsError> {
    rounding(it, f64::floor)
}

fn truncate(it: &mut Interp) -> Result<(), PsError> {
    rounding(it, f64::trunc)
}

fn round(it: &mut Interp) -> Result<(), PsError> {
    // PLRM: ties round to the *greater* value (-0.5 rounds to 0), which is
    // neither Rust's round (away from zero) nor round_ties_even.
    rounding(it, |x| {
        let f = x.floor();
        if x - f >= 0.5 { f + 1.0 } else { f }
    })
}

/// Computed in place: an error (`sqrt` of a negative) leaves the operand
/// where it was (#1047).
fn unary_real(it: &mut Interp, f: impl Fn(f64) -> Result<f64, PsError>) -> Result<(), PsError> {
    let x = it.top_num().ok_or_else(|| top_error(it))?.to_f64();
    let r = f(x)?;
    it.replace_top(Value::Real(r));
    Ok(())
}

fn sqrt(it: &mut Interp) -> Result<(), PsError> {
    unary_real(it, |x| {
        if x < 0.0 {
            Err(PsError::Rangecheck)
        } else {
            Ok(fmath::sqrt(x))
        }
    })
}

fn sin(it: &mut Interp) -> Result<(), PsError> {
    unary_real(it, |x| Ok(fmath::sin(x.to_radians())))
}

fn cos(it: &mut Interp) -> Result<(), PsError> {
    unary_real(it, |x| Ok(fmath::cos(x.to_radians())))
}

fn ln(it: &mut Interp) -> Result<(), PsError> {
    unary_real(it, |x| {
        if x <= 0.0 {
            Err(PsError::Rangecheck)
        } else {
            Ok(fmath::ln(x))
        }
    })
}

fn log(it: &mut Interp) -> Result<(), PsError> {
    unary_real(it, |x| {
        if x <= 0.0 {
            Err(PsError::Rangecheck)
        } else {
            Ok(fmath::log10(x))
        }
    })
}

fn atan(it: &mut Interp) -> Result<(), PsError> {
    let den = it.pop_num()?.to_f64();
    let num = it.pop_num()?.to_f64();
    if num == 0.0 && den == 0.0 {
        return Err(PsError::UndefinedResult);
    }
    // PLRM specifies degrees in [0, 360); atan2 gives (-180, 180].
    let mut angle = fmath::atan2(num, den).to_degrees();
    if angle < 0.0 {
        angle += 360.0;
    }
    it.push(Object::real(angle));
    Ok(())
}

fn exp(it: &mut Interp) -> Result<(), PsError> {
    let exponent = it.pop_num()?.to_f64();
    let base = it.pop_num()?.to_f64();
    let r = fmath::powf(base, exponent);
    // NaN here means a negative base with a non-integral exponent.
    if r.is_nan() {
        return Err(PsError::UndefinedResult);
    }
    it.push(Object::real(r));
    Ok(())
}
