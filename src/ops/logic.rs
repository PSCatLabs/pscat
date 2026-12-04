//! Relational, boolean, and bitwise operators.

use std::cmp::Ordering;
use std::rc::Rc;

use crate::error::PsError;
use crate::interp::Interp;
use crate::object::{Dict, Num, Object, Value};

pub fn install(dict: &mut Dict) {
    use super::op;
    op(dict, "eq", eq);
    op(dict, "ne", ne);
    op(dict, "gt", gt);
    op(dict, "ge", ge);
    op(dict, "lt", lt);
    op(dict, "le", le);
    op(dict, "and", and);
    op(dict, "or", or);
    op(dict, "xor", xor);
    op(dict, "not", not);
}

/// PostScript `eq` semantics: numbers compare numerically across types,
/// strings by content, names and strings with the same text are equal,
/// composites by identity. The literal/executable attribute never
/// matters.
pub(crate) fn objects_equal(a: &Object, b: &Object) -> bool {
    use Value::*;
    match (&a.value, &b.value) {
        (Integer(x), Integer(y)) => x == y,
        (Real(x), Real(y)) => x == y,
        (Integer(x), Real(y)) | (Real(y), Integer(x)) => *x as f64 == *y,
        (Boolean(x), Boolean(y)) => x == y,
        (Mark, Mark) | (Null, Null) => true,
        (Name(x), Name(y)) => x == y,
        (String(x), String(y)) => x.same_object(y) || *x.borrow_bytes() == *y.borrow_bytes(),
        (Name(n), String(s)) | (String(s), Name(n)) => n.as_bytes() == &s.borrow_bytes()[..],
        (Array(x), Array(y)) => x.same_object(y),
        (Dict(x), Dict(y)) => Rc::ptr_eq(x, y),
        // By registered name, never by function address: addresses are
        // neither unique nor stable (identical-code folding, per-profile
        // codegen), and operators that share one function body
        // (`readonly`/`noaccess`) are different operators (#881).
        (Operator(x), Operator(y)) => x.name == y.name,
        (File(x), File(y)) => Rc::ptr_eq(x, y),
        (Save(x), Save(y)) => Rc::ptr_eq(x, y),
        (GState(x), GState(y)) => Rc::ptr_eq(x, y),
        (CMap(x), CMap(y)) => Rc::ptr_eq(x, y),
        _ => false,
    }
}

/// `eq` on two numbers, as `objects_equal` decides it.
#[inline(always)]
fn nums_equal(a: Num, b: Num) -> bool {
    match (a, b) {
        (Num::Int(x), Num::Int(y)) => x == y,
        (Num::Real(x), Num::Real(y)) => x == y,
        (Num::Int(x), Num::Real(y)) | (Num::Real(y), Num::Int(x)) => x as f64 == y,
    }
}

fn eq(it: &mut Interp) -> Result<(), PsError> {
    if let Some((a, b)) = it.top2_nums() {
        it.replace_top2(Value::Boolean(nums_equal(a, b)));
        return Ok(());
    }
    let b = it.pop()?;
    let a = it.pop()?;
    it.push(Object::lit(Value::Boolean(objects_equal(&a, &b))));
    Ok(())
}

fn ne(it: &mut Interp) -> Result<(), PsError> {
    if let Some((a, b)) = it.top2_nums() {
        it.replace_top2(Value::Boolean(!nums_equal(a, b)));
        return Ok(());
    }
    let b = it.pop()?;
    let a = it.pop()?;
    it.push(Object::lit(Value::Boolean(!objects_equal(&a, &b))));
    Ok(())
}

/// `compare` for two numbers on top of the stack, or `None` (stack
/// untouched) for anything else, including a NaN, which `compare` reports.
#[inline(always)]
fn compare_nums(it: &Interp) -> Option<Ordering> {
    match it.top2_nums()? {
        (Num::Int(x), Num::Int(y)) => Some(x.cmp(&y)),
        (a, b) => a.to_f64().partial_cmp(&b.to_f64()),
    }
}

/// A relational operator: the number fast path in place (#863), else the
/// general `compare`, which pops and fails as it always has.
#[inline(always)]
fn relational(it: &mut Interp, test: fn(Ordering) -> bool) -> Result<(), PsError> {
    if let Some(ord) = compare_nums(it) {
        it.replace_top2(Value::Boolean(test(ord)));
        return Ok(());
    }
    let ord = compare(it)?;
    it.push(Object::lit(Value::Boolean(test(ord))));
    Ok(())
}

/// Ordering is defined for number pairs and string pairs only.
fn compare(it: &mut Interp) -> Result<Ordering, PsError> {
    let b = it.pop()?;
    let a = it.pop()?;
    use Value::*;
    let ord = match (&a.value, &b.value) {
        (Integer(x), Integer(y)) => x.cmp(y),
        (Integer(_) | Real(_), Integer(_) | Real(_)) => {
            let (x, y) = (num_of(&a), num_of(&b));
            x.partial_cmp(&y).ok_or(PsError::UndefinedResult)?
        }
        (String(x), String(y)) => x.borrow_bytes().cmp(&y.borrow_bytes()),
        _ => return Err(PsError::Typecheck),
    };
    Ok(ord)
}

fn num_of(o: &Object) -> f64 {
    match o.value {
        Value::Integer(i) => i as f64,
        Value::Real(r) => r,
        // compare() only calls this on numeric operands.
        _ => unreachable!("num_of on non-number"),
    }
}

fn gt(it: &mut Interp) -> Result<(), PsError> {
    relational(it, |o| o == Ordering::Greater)
}

fn ge(it: &mut Interp) -> Result<(), PsError> {
    relational(it, |o| o != Ordering::Less)
}

fn lt(it: &mut Interp) -> Result<(), PsError> {
    relational(it, |o| o == Ordering::Less)
}

fn le(it: &mut Interp) -> Result<(), PsError> {
    relational(it, |o| o != Ordering::Greater)
}

/// and/or/xor are boolean on booleans, bitwise on integers.
fn bitwise(
    it: &mut Interp,
    bool_op: fn(bool, bool) -> bool,
    int_op: fn(i64, i64) -> i64,
) -> Result<(), PsError> {
    // Computed in place: a typecheck leaves both operands (#1047).
    let [.., a, b] = it.operand_stack() else {
        return Err(PsError::StackUnderflow);
    };
    let result = match (&a.value, &b.value) {
        (Value::Boolean(x), Value::Boolean(y)) => Value::Boolean(bool_op(*x, *y)),
        (Value::Integer(x), Value::Integer(y)) => Value::Integer(int_op(*x, *y)),
        _ => return Err(PsError::Typecheck),
    };
    it.replace_top2(result);
    Ok(())
}

fn and(it: &mut Interp) -> Result<(), PsError> {
    bitwise(it, |x, y| x && y, |x, y| x & y)
}

fn or(it: &mut Interp) -> Result<(), PsError> {
    bitwise(it, |x, y| x || y, |x, y| x | y)
}

fn xor(it: &mut Interp) -> Result<(), PsError> {
    bitwise(it, |x, y| x ^ y, |x, y| x ^ y)
}

fn not(it: &mut Interp) -> Result<(), PsError> {
    let result = match it.operand_stack().last().map(|o| &o.value) {
        Some(Value::Boolean(b)) => Value::Boolean(!b),
        Some(Value::Integer(i)) => Value::Integer(!i),
        Some(_) => return Err(PsError::Typecheck),
        None => return Err(PsError::StackUnderflow),
    };
    it.replace_top(result);
    Ok(())
}
