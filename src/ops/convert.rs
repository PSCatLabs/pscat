//! Type conversion and inspection operators.

use crate::error::PsError;
use crate::interp::Interp;
use crate::lexer::{Token, parse_number};
use crate::object::{Dict, Num, Object, Value};

pub fn install(dict: &mut Dict) {
    use super::op;
    op(dict, "cvi", cvi);
    op(dict, "cvr", cvr);
    op(dict, "cvn", cvn);
    op(dict, "cvs", cvs);
    op(dict, "cvx", cvx);
    op(dict, "cvlit", cvlit);
    op(dict, "type", type_op);
    op(dict, "xcheck", xcheck);
    op(dict, "cvrs", cvrs);
}

fn real_to_int(r: f64) -> Result<i64, PsError> {
    let t = r.trunc();
    if !t.is_finite() || t < i64::MIN as f64 || t > i64::MAX as f64 {
        return Err(PsError::Rangecheck);
    }
    Ok(t as i64)
}

/// How much of a string a "not a number" message quotes.
const QUOTED: usize = 40;

/// Number syntax in strings is the scanner's — radix forms included. A
/// `noaccess` string is refused (`invalidaccess`) before its text is looked
/// at. The string is read in place, never copied (a number is ASCII, so a
/// string that is not UTF-8 is not one), and the pass over it is counted as
/// work, a step per KiB (#1499).
fn parse_string_number(it: &mut Interp, obj: &Object) -> Result<Num, PsError> {
    let Value::String(s) = &obj.value else {
        return Err(PsError::Typecheck);
    };
    obj.check_readable()?;
    it.charge_scan(s.len())?;
    let bytes = s.borrow_bytes();
    let text = std::str::from_utf8(&bytes).unwrap_or("");
    let parsed = parse_number(text.trim());
    // The pass may have passed the clock: looked at before the number is
    // pushed, so a stop leaves the string (#1524).
    it.look_before_publish(bytes.len() / 1024)?;
    match parsed {
        Some(Token::Integer(i)) => Ok(Num::Int(i)),
        Some(Token::Real(r)) => Ok(Num::Real(r)),
        // Quoted up to a limit: a megabyte of text is not an error message.
        _ => Err(PsError::Syntax(format!(
            "not a number: {}",
            String::from_utf8_lossy(&bytes[..bytes.len().min(QUOTED)])
        ))),
    }
}

fn cvi(it: &mut Interp) -> Result<(), PsError> {
    // A number converts in place; a real out of range leaves it (#1047).
    if let Some(n) = it.top_num() {
        let i = match n {
            Num::Int(i) => i,
            Num::Real(r) => real_to_int(r)?,
        };
        it.replace_top(Value::Integer(i));
        return Ok(());
    }
    let obj = it.pop()?;
    let n = match obj.value {
        Value::Integer(i) => i,
        Value::Real(r) => real_to_int(r)?,
        Value::String(_) => match parse_string_number(it, &obj)? {
            Num::Int(i) => i,
            Num::Real(r) => real_to_int(r)?,
        },
        _ => return Err(PsError::Typecheck),
    };
    it.push(Object::int(n));
    Ok(())
}

fn cvr(it: &mut Interp) -> Result<(), PsError> {
    let obj = it.pop()?;
    let r = match obj.value {
        Value::Integer(i) => i as f64,
        Value::Real(r) => r,
        Value::String(_) => parse_string_number(it, &obj)?.to_f64(),
        _ => return Err(PsError::Typecheck),
    };
    it.push(Object::real(r));
    Ok(())
}

fn cvn(it: &mut Interp) -> Result<(), PsError> {
    let obj = it.pop()?;
    let Value::String(s) = &obj.value else {
        return Err(PsError::Typecheck);
    };
    obj.check_readable()?;
    // A name is as long as its string (gs refuses one over 1023 bytes, but
    // names of 64 KiB and more are built on purpose here, see
    // `tests/host_api.rs`). Its text is the string with each run of bytes that
    // is not UTF-8 repaired to U+FFFD (3 bytes), and interning copies it:
    // text that needed repair is made first and is live while the copy is, so
    // both are asked of the memory cap before either is made, and the pass is
    // counted as work (#1499).
    let bytes = s.borrow_bytes();
    it.charge_scan(bytes.len())?;
    let (text_len, repaired) = lossy_len(&bytes);
    it.check_alloc(text_len.saturating_mul(if repaired { 2 } else { 1 }))?;
    let text = String::from_utf8_lossy(&bytes);
    let name = crate::name::intern(&text);
    drop(text);
    drop(bytes);
    // Interning may have passed the clock: looked at before the name is
    // pushed, so a stop leaves the string (#1524).
    it.look_before_publish(text_len / 1024)?;
    it.push(Object {
        value: Value::Name(name),
        executable: obj.executable,
        readonly: false,
        noaccess: false,
        packed: false,
    });
    Ok(())
}

/// The length of `String::from_utf8_lossy(bytes)` and whether it differs from
/// `bytes` (a copy is then made), without making it: each maximal run of
/// bytes that is not UTF-8 becomes one U+FFFD.
fn lossy_len(bytes: &[u8]) -> (usize, bool) {
    let mut len = 0;
    let mut repaired = false;
    for chunk in bytes.utf8_chunks() {
        len += chunk.valid().len();
        if !chunk.invalid().is_empty() {
            len += '\u{FFFD}'.len_utf8();
            repaired = true;
        }
    }
    (len, repaired)
}

/// any buffer cvs -> the prefix of buffer holding any's text — a view,
/// which is why `getinterval` semantics had to come first.
///
/// gs's order: both operands must be there (`7 cvs` is `stackunderflow`),
/// the buffer is a string, then it can be written and a string being
/// converted can be read (`invalidaccess`, for a `readonly` or `noaccess`
/// buffer or a `noaccess` string), then it is long enough (#1362, #1499).
fn cvs(it: &mut Interp) -> Result<(), PsError> {
    let buf_obj = it.pop()?;
    let any = it.pop()?;
    let Value::String(buf) = &buf_obj.value else {
        return Err(PsError::Typecheck);
    };
    // Refused before the length check and before anything is asked of the
    // limits, so a refused call costs nothing; the operands are put back by
    // the ledger.
    buf_obj.check_writable()?;
    any.check_readable()?;
    // A string is copied as its bytes, not decoded (gs keeps a byte above
    // 127). One too long for the buffer is refused before the copy. The copy
    // that is made (a string as long as its buffer, which may be 16 MiB) is
    // asked of the memory cap first and counted as work, a step per KiB as a
    // file read is, before it is made. `s s cvs` (one storage for both
    // operands) reads its copy, never the live borrow.
    // A name's text is copied the same way (a name made by `cvn` of a large
    // string is as large), so it is charged, and refused when it does not fit,
    // the same.
    let src_len = match &any.value {
        Value::String(src) => Some(src.len()),
        Value::Name(n) => Some(n.len()),
        _ => None,
    };
    if let Some(len) = src_len {
        if len > buf.len() {
            return Err(PsError::Rangecheck);
        }
        it.charge_copy(len)?;
    }
    let text = any.text_bytes();
    // The copy may have passed the clock: looked at before it is written,
    // so a stop leaves the operands (#1524).
    it.look_before_publish(text.len() / 1024)?;
    buf.write_at(0, &text)?;
    it.push(Object::lit(Value::String(buf.interval(0, text.len())?)));
    Ok(())
}

/// num radix buffer cvrs -> radix representation (uppercase digits, no
/// sign handling beyond two's-complement, per the PLRM).
///
/// gs's order (#1499): the buffer and the radix must be there, then the radix
/// is an integer from 2 to 36, the buffer a string it may write, and only
/// then is the number asked for (`stackunderflow`) and looked at: anything that
/// is not a number is `rangecheck`, not `typecheck`.
fn cvrs(it: &mut Interp) -> Result<(), PsError> {
    let buf_obj = it.pop()?;
    let radix_obj = it.pop()?;
    let Value::Integer(radix) = radix_obj.value else {
        return Err(PsError::Typecheck);
    };
    if !(2..=36).contains(&radix) {
        return Err(PsError::Rangecheck);
    }
    let Value::String(buf) = &buf_obj.value else {
        return Err(PsError::Typecheck);
    };
    buf_obj.check_writable()?;
    let n = match it.pop()?.value {
        Value::Integer(i) => i,
        Value::Real(r) => real_to_int(r)?,
        _ => return Err(PsError::Rangecheck),
    };
    let text = if radix == 10 {
        n.to_string()
    } else {
        // Non-decimal radices interpret the value as unsigned 32-bit,
        // matching the PLRM's two's-complement behavior.
        to_radix(n as u32 as u64, radix as u64)
    };
    buf.write_at(0, text.as_bytes())?;
    it.push(Object::lit(Value::String(buf.interval(0, text.len())?)));
    Ok(())
}

fn to_radix(mut n: u64, radix: u64) -> String {
    const DIGITS: &[u8; 36] = b"0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZ";
    if n == 0 {
        return "0".to_string();
    }
    let mut out = Vec::new();
    while n > 0 {
        out.push(DIGITS[(n % radix) as usize]);
        n /= radix;
    }
    out.reverse();
    String::from_utf8_lossy(&out).into_owned()
}

fn cvx(it: &mut Interp) -> Result<(), PsError> {
    let mut obj = it.pop()?;
    obj.executable = true;
    it.push(obj);
    Ok(())
}

fn cvlit(it: &mut Interp) -> Result<(), PsError> {
    let mut obj = it.pop()?;
    obj.executable = false;
    it.push(obj);
    Ok(())
}

fn type_op(it: &mut Interp) -> Result<(), PsError> {
    let obj = it.pop()?;
    // The PLRM specifies the returned name is executable.
    it.push(Object::exec(Value::Name(obj.type_name().into())));
    Ok(())
}

fn xcheck(it: &mut Interp) -> Result<(), PsError> {
    let obj = it.pop()?;
    it.push(Object::bool(obj.executable));
    Ok(())
}
