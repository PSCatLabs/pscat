//! Hit testing and user paths (#1264, PLRM 3rd ed.): `infill`, `ineofill`,
//! `instroke`, `inufill`, `inueofill`, `inustroke`, `uappend`, `upath`,
//! `ufill`, `ueofill`, `ustroke`, `ustrokepath`, `ucache` and `setbbox`.
//!
//! A user path is an array of numbers and the operators `moveto lineto
//! rmoveto rlineto curveto rcurveto arc arcn arct closepath`, led by
//! `[ucache] llx lly urx ury setbbox`. `append_userpath` runs it the way
//! Ghostscript does: each operator is the path operator of that name under
//! the box `setbbox` set, so a point past the box is a `rangecheck`, and a
//! user path that fails leaves the current path as it was. The operators
//! that paint or test one run it on a path of its own (`ufill` is `gsave
//! newpath userpath uappend fill grestore`), swapped in for the current
//! path and swapped back whatever happens.
//!
//! A user path is also taken in its encoded form (a data array or an
//! encoded number string, and an operator string, in a two-element array),
//! and each hit test has the form in which a user path stands where the
//! point goes: an aperture, which the path tested must share a pixel with
//! (`notes/1264-hit-testing-and-user-paths.md`).

use tiny_skia::{FillRule, Transform};

use crate::error::PsError;
use crate::gfx::{PathElement, PsPath};
use crate::interp::Interp;
use crate::name::PsName;
use crate::object::{Dict, Object, PsArray, PsString, Value};

use super::graphics::{arc_apply, arcto_apply, fill_common, pop_xy, wait_for_pattern};

pub fn install(dict: &mut Dict) {
    use super::op;
    op(dict, "setbbox", setbbox);
    op(dict, "ucache", ucache);
    op(dict, "uappend", uappend);
    op(dict, "upath", upath);
    op(dict, "ufill", ufill);
    op(dict, "ueofill", ueofill);
    op(dict, "ustroke", ustroke);
    op(dict, "ustrokepath", ustrokepath);
    op(dict, "infill", infill);
    op(dict, "ineofill", ineofill);
    op(dict, "instroke", instroke);
    op(dict, "inufill", inufill);
    op(dict, "inueofill", inueofill);
    op(dict, "inustroke", inustroke);
}

/// Elements of a user path between looks at the limits, as for a path of
/// segments (`gfx::FLATTEN_POLL`): each look is 4 of the 1024-element steps.
const POLL: usize = 4096;

/// Bytes one user-path element can add to the path (a segment of up to
/// three points and its tag), held against the heap cap before it is added.
const SEG_BYTES: usize = 64;

/// `llx lly urx ury setbbox`: the box later path points must lie in.
fn setbbox(it: &mut Interp) -> Result<(), PsError> {
    let ury = it.pop_f64()?;
    let urx = it.pop_f64()?;
    let lly = it.pop_f64()?;
    let llx = it.pop_f64()?;
    // The operator joins the path's own box, which is a walk over the path:
    // a step per 1024 segments, looked at before it is made.
    let walk = (it.gfx.state().path.seg_count() / 1024) as u64;
    it.poll_limits(walk)?;
    it.gfx.set_bbox(llx, lly, urx, ury, true)
}

/// `- ucache -`: a hint that the user path may be cached. Nothing here
/// caches, so it is accepted and does nothing, as in gs.
fn ucache(_it: &mut Interp) -> Result<(), PsError> {
    Ok(())
}

/// One of the operators a user path may hold.
#[derive(Clone, Copy, PartialEq)]
enum UOp {
    Ucache,
    Setbbox,
    Moveto,
    Lineto,
    Rmoveto,
    Rlineto,
    Curveto,
    Rcurveto,
    Arc,
    Arcn,
    Arct,
    Closepath,
}

impl UOp {
    fn named(name: &str) -> Option<UOp> {
        Some(match name {
            "ucache" => UOp::Ucache,
            "setbbox" => UOp::Setbbox,
            "moveto" => UOp::Moveto,
            "lineto" => UOp::Lineto,
            "rmoveto" => UOp::Rmoveto,
            "rlineto" => UOp::Rlineto,
            "curveto" => UOp::Curveto,
            "rcurveto" => UOp::Rcurveto,
            "arc" => UOp::Arc,
            "arcn" => UOp::Arcn,
            "arct" => UOp::Arct,
            "closepath" => UOp::Closepath,
            _ => return None,
        })
    }

    /// The operator an encoded user path's operator string means by `code`
    /// (PLRM 3rd ed., 4.6 "User Paths": 0 `setbbox` to 11 `ucache`).
    fn coded(code: u8) -> Option<UOp> {
        Some(match code {
            0 => UOp::Setbbox,
            1 => UOp::Moveto,
            2 => UOp::Rmoveto,
            3 => UOp::Lineto,
            4 => UOp::Rlineto,
            5 => UOp::Curveto,
            6 => UOp::Rcurveto,
            7 => UOp::Arc,
            8 => UOp::Arcn,
            9 => UOp::Arct,
            10 => UOp::Closepath,
            11 => UOp::Ucache,
            _ => return None,
        })
    }

    /// How many numbers it takes.
    fn operands(self) -> usize {
        match self {
            UOp::Ucache | UOp::Closepath => 0,
            UOp::Moveto | UOp::Lineto | UOp::Rmoveto | UOp::Rlineto => 2,
            UOp::Setbbox => 4,
            UOp::Arc | UOp::Arcn | UOp::Arct => 5,
            UOp::Curveto | UOp::Rcurveto => 6,
        }
    }
}

/// What one element of a user path is.
enum Token {
    Number(f64),
    Op(UOp),
    Other,
}

/// An element as the decoder reads it: a number, or an operator (an
/// executable name, as in a procedure, or an operator object, as in a bound
/// one: a literal name is neither, as in gs).
fn token(o: &Object) -> Token {
    match &o.value {
        Value::Integer(i) => Token::Number(*i as f64),
        Value::Real(r) => Token::Number(*r),
        Value::Name(n) if o.executable => UOp::named(n).map_or(Token::Other, Token::Op),
        Value::Operator(op) if o.executable => UOp::named(op.name).map_or(Token::Other, Token::Op),
        _ => Token::Other,
    }
}

/// No current point inside a user path is a `rangecheck`, not
/// `nocurrentpoint` (gs).
fn in_userpath(e: PsError) -> PsError {
    if e == PsError::NoCurrentPoint {
        PsError::Rangecheck
    } else {
        e
    }
}

/// Append the user path `up` to the current path, as `uappend` does.
///
/// Runs under the limits: the heap it can add is asked of the cap first,
/// the clock and the step count are looked at every [`POLL`] elements, and
/// an arc is charged by the segments it makes, as `arc` is. Any failure,
/// a limit included, takes back all it added, so the path is as it was.
/// The box `setbbox` sets belongs to the user path alone: the path's own
/// box is back when it is done.
pub(crate) fn append_userpath(it: &mut Interp, up: &UserPath) -> Result<(), PsError> {
    // An array's elements are all there is to do, so its heap is asked of the
    // cap at once. An encoded path's work is the operators it runs, which a
    // repeat count multiplies, so it asks as it goes ([`run_encoded`]).
    if let UserPath::Ops(a) = up {
        it.check_alloc(a.len().saturating_mul(SEG_BYTES))?;
    }
    let mark = it.gfx.path_mark();
    it.gfx.path_detach();
    let done = match up {
        UserPath::Ops(a) => run_userpath(it, a),
        UserPath::Encoded { data, ops } => run_encoded(it, data, ops),
    };
    it.gfx.path_finish(mark, done.is_ok());
    done
}

fn run_userpath(it: &mut Interp, up: &PsArray) -> Result<(), PsError> {
    // `Head`: before `setbbox` (only `ucache` may come before it), `Body`:
    // after.
    let mut body = false;
    let mut cached = false;
    let mut nums = [0f64; 6];
    let mut have = 0;
    for i in 0..up.len() {
        match up.peek(i, token).unwrap_or(Token::Other) {
            Token::Number(v) => {
                *nums.get_mut(have).ok_or(PsError::Typecheck)? = v;
                have += 1;
            }
            Token::Other => return Err(PsError::Typecheck),
            Token::Op(op) => {
                if have != op.operands() {
                    return Err(PsError::Typecheck);
                }
                let n = &nums[..have];
                have = 0;
                match op {
                    UOp::Ucache if !body && !cached => cached = true,
                    UOp::Setbbox if !body => {
                        it.gfx.set_bbox(n[0], n[1], n[2], n[3], false)?;
                        body = true;
                    }
                    UOp::Ucache | UOp::Setbbox => return Err(PsError::Typecheck),
                    _ if !body => return Err(PsError::Typecheck),
                    _ => apply(it, op, &nums, true)?,
                }
            }
        }
        if i % POLL == POLL - 1 {
            it.poll_limits(4)?;
        }
    }
    if !body || have != 0 {
        return Err(PsError::Typecheck);
    }
    Ok(())
}

/// In an encoded user path an absolute coordinate outside the `setbbox` box
/// is a `rangecheck` before a missing current point is a `nocurrentpoint`, as
/// gs has it (`lineto` and `curveto`; the relative operators and `arct` need
/// the current point first). An array already turns the one into the other.
fn check_box(it: &Interp, in_array: bool, points: &[(f64, f64)]) -> Result<(), PsError> {
    if !in_array
        && points
            .iter()
            .any(|(x, y)| !it.gfx.user_point_in_bbox(*x, *y))
    {
        return Err(PsError::Rangecheck);
    }
    Ok(())
}

/// One path operator of a user path, run on the current path. In an array
/// of operators a missing current point is a `rangecheck`, not
/// `nocurrentpoint` (gs); in an encoded path it stays one.
fn apply(it: &mut Interp, op: UOp, n: &[f64], in_array: bool) -> Result<(), PsError> {
    let fix = |e: PsError| if in_array { in_userpath(e) } else { e };
    match op {
        UOp::Moveto => it.gfx.moveto_checked(n[0], n[1])?,
        UOp::Lineto => {
            check_box(it, in_array, &[(n[0], n[1])])?;
            it.gfx.lineto(n[0], n[1]).map_err(fix)?;
        }
        UOp::Rmoveto => it.gfx.rmoveto(n[0], n[1]).map_err(fix)?,
        UOp::Rlineto => it.gfx.rlineto(n[0], n[1]).map_err(fix)?,
        UOp::Curveto => {
            check_box(it, in_array, &[(n[0], n[1]), (n[2], n[3]), (n[4], n[5])])?;
            it.gfx
                .curveto(n[0], n[1], n[2], n[3], n[4], n[5])
                .map_err(fix)?;
        }
        UOp::Rcurveto => it
            .gfx
            .rcurveto(n[0], n[1], n[2], n[3], n[4], n[5])
            .map_err(fix)?,
        UOp::Arc => arc_apply(it, n[0], n[1], n[2], n[3], n[4], true)?,
        UOp::Arcn => arc_apply(it, n[0], n[1], n[2], n[3], n[4], false)?,
        UOp::Arct => {
            arcto_apply(it, n[0], n[1], n[2], n[3], n[4]).map_err(fix)?;
        }
        UOp::Closepath => it.gfx.closepath(),
        UOp::Ucache | UOp::Setbbox => {}
    }
    Ok(())
}

/// How the numbers of an encoded number string are stored: its
/// representation byte says (PLRM 3rd ed., 3.14 "Binary Encoding Details", the homogeneous number array: 0 to 31
/// a 32-bit fixed point number with that many fraction bits, 32 to 47 a
/// 16-bit one with the representation less 32, 48 an IEEE real, 49 a real in
/// the machine's own order; 128 more is the same with the low byte first).
#[derive(Clone, Copy)]
struct NumFormat {
    kind: NumKind,
    little: bool,
}

#[derive(Clone, Copy)]
enum NumKind {
    Fixed32(u32),
    Fixed16(u32),
    Real,
    NativeReal,
}

impl NumFormat {
    fn from_representation(rep: u8) -> Option<NumFormat> {
        let kind = match rep & 127 {
            r @ 0..=31 => NumKind::Fixed32(u32::from(r)),
            r @ 32..=47 => NumKind::Fixed16(u32::from(r) - 32),
            48 => NumKind::Real,
            49 => NumKind::NativeReal,
            _ => return None,
        };
        Some(NumFormat {
            kind,
            little: rep >= 128,
        })
    }

    fn size(self) -> usize {
        match self.kind {
            NumKind::Fixed16(_) => 2,
            _ => 4,
        }
    }

    /// The number at `b`, which is `size()` bytes.
    fn read(self, b: &[u8]) -> f64 {
        let word = |b: &[u8]| -> [u8; 4] {
            let mut w = [b[0], b[1], b[2], b[3]];
            if self.little {
                w.reverse();
            }
            w
        };
        match self.kind {
            NumKind::Fixed32(scale) => {
                f64::from(i32::from_be_bytes(word(b))) / f64::from(1u32 << scale.min(31))
            }
            NumKind::Fixed16(scale) => {
                let mut h = [b[0], b[1]];
                if self.little {
                    h.reverse();
                }
                f64::from(i16::from_be_bytes(h)) / f64::from(1u32 << scale)
            }
            NumKind::Real => f64::from(f32::from_be_bytes(word(b))),
            NumKind::NativeReal => f64::from(f32::from_ne_bytes([b[0], b[1], b[2], b[3]])),
        }
    }
}

/// The numbers of an encoded user path, read as the operators ask for them.
enum Numbers<'a> {
    Array(&'a PsArray),
    /// An encoded number string, checked: `count` numbers in `format` after
    /// a four byte header.
    String {
        bytes: &'a PsString,
        format: NumFormat,
        count: usize,
    },
}

impl<'a> Numbers<'a> {
    /// Checks the header of a number string: 149, a representation, a count
    /// of two bytes, and that many numbers (a length that is not a whole
    /// number of them is rounded down, as gs does). gs finds a short or
    /// foreign string a `typecheck` and a representation it does not know
    /// or a count that does not match the length a `rangecheck`.
    fn of(data: &'a Data) -> Result<Numbers<'a>, PsError> {
        match data {
            Data::Array(a) => Ok(Numbers::Array(a)),
            Data::Numbers(bytes) => {
                let b = bytes.borrow_bytes();
                if b.len() < 4 || b[0] != 149 {
                    return Err(PsError::Typecheck);
                }
                let format = NumFormat::from_representation(b[1]).ok_or(PsError::Rangecheck)?;
                let count = if format.little {
                    u16::from_le_bytes([b[2], b[3]])
                } else {
                    u16::from_be_bytes([b[2], b[3]])
                } as usize;
                if (b.len() - 4) / format.size() != count {
                    return Err(PsError::Rangecheck);
                }
                drop(b);
                Ok(Numbers::String {
                    bytes,
                    format,
                    count,
                })
            }
        }
    }

    /// Number `i`; running out, or a data array element that is no number,
    /// is a `typecheck`.
    fn get(&self, i: usize) -> Result<f64, PsError> {
        match self {
            Numbers::Array(a) => a
                .peek(i, |o| match o.value {
                    Value::Integer(n) => Some(n as f64),
                    Value::Real(r) => Some(r),
                    _ => None,
                })
                .flatten()
                .ok_or(PsError::Typecheck),
            Numbers::String {
                bytes,
                format,
                count,
            } => {
                if i >= *count {
                    return Err(PsError::Typecheck);
                }
                let b = bytes.borrow_bytes();
                let at = 4 + i * format.size();
                let v = format.read(&b[at..at + format.size()]);
                // A NaN or an infinity is no number to gs.
                if v.is_finite() {
                    Ok(v)
                } else {
                    Err(PsError::Typecheck)
                }
            }
        }
    }
}

/// Run an encoded user path: `ops` is a string of operator codes (0 to 11 as
/// [`UOp::coded`] gives them; 33 to 255 mean the operator after them runs
/// 1 to 223 times, the last count before it the one that counts, and a count
/// with no operator after it does nothing), and the numbers each operator
/// takes come one after another from `data`; numbers left over are ignored.
///
/// Held to the limits as an array is, but by the operators run, not the
/// codes read: a repeat count makes two bytes into 223 operators, so the heap
/// is asked for the next [`POLL`] of them before they run, and the clock and
/// the step count are looked at after every [`POLL`], as for an array.
fn run_encoded(it: &mut Interp, data: &Data, ops: &PsString) -> Result<(), PsError> {
    let numbers = Numbers::of(data)?;
    let (mut body, mut cached) = (false, false);
    let (mut at, mut ran) = (0usize, 0usize);
    let mut repeat = 1usize;
    for i in 0..ops.len() {
        // A string of repeat counts runs nothing, and is a loop all the same.
        if i % POLL == POLL - 1 {
            it.poll_limits(4)?;
        }
        let code = ops.byte(i).unwrap_or(0);
        if code > 32 {
            repeat = usize::from(code) - 32;
            continue;
        }
        let op = UOp::coded(code).ok_or(PsError::Rangecheck)?;
        for _ in 0..std::mem::replace(&mut repeat, 1) {
            if ran % POLL == 0 {
                // The next chunk, and the copy a `Vec` makes of the path
                // when it grows past its capacity (which doubles).
                let held = it
                    .gfx
                    .state()
                    .path
                    .seg_count()
                    .saturating_mul(SEG_BYTES / 2);
                it.check_alloc(held.saturating_add(POLL * SEG_BYTES))?;
                if ran > 0 {
                    it.poll_limits(4)?;
                }
            }
            ran += 1;
            let mut n = [0f64; 6];
            for (k, slot) in n.iter_mut().enumerate().take(op.operands()) {
                *slot = numbers.get(at + k)?;
            }
            at += op.operands();
            match op {
                UOp::Ucache if !body && !cached => cached = true,
                UOp::Setbbox if !body => {
                    it.gfx.set_bbox(n[0], n[1], n[2], n[3], false)?;
                    body = true;
                }
                UOp::Ucache | UOp::Setbbox => return Err(PsError::Typecheck),
                _ if !body => return Err(PsError::Typecheck),
                _ => apply(it, op, &n, false)?,
            }
        }
    }
    if body {
        Ok(())
    } else {
        Err(PsError::Typecheck)
    }
}

/// A user path operand: an array of numbers and operators, or the encoded
/// form of one (#1264): a two-element array of the numbers (an array, or a
/// string of encoded numbers) and a string of operator codes.
pub(crate) enum UserPath {
    Ops(PsArray),
    Encoded { data: Data, ops: PsString },
}

/// The numbers of an encoded user path.
pub(crate) enum Data {
    Array(PsArray),
    Numbers(PsString),
}

/// The user path an operand is.
fn userpath_operand(o: Object) -> Result<UserPath, PsError> {
    let Value::Array(a) = o.value else {
        return Err(PsError::Typecheck);
    };
    if a.len() == 2
        && let Some(Value::String(ops)) = a.get(1).map(|o| o.value)
    {
        return match a.get(0).map(|o| o.value) {
            Some(Value::Array(d)) => Ok(UserPath::Encoded {
                data: Data::Array(d),
                ops,
            }),
            Some(Value::String(d)) => Ok(UserPath::Encoded {
                data: Data::Numbers(d),
                ops,
            }),
            _ => Err(PsError::Typecheck),
        };
    }
    Ok(UserPath::Ops(a))
}

/// Whether the operand on top of the stack is an array: where a point's
/// `y` is expected, a user path.
fn top_is_array(it: &Interp) -> bool {
    matches!(
        it.operand_stack().last().map(|o| &o.value),
        Some(Value::Array(_))
    )
}

/// The matrix at the top of the stack, if one is there (six numbers, as
/// gs reads it: any other array is a user path), popped.
fn pop_matrix(it: &mut Interp) -> Result<Option<Transform>, PsError> {
    let top = it.operand_stack().last().ok_or(PsError::StackUnderflow)?;
    let is_matrix = match &top.value {
        Value::Array(a) if a.len() == 6 => (0..6).all(|i| {
            a.peek(i, |o| matches!(o.value, Value::Integer(_) | Value::Real(_))) == Some(true)
        }),
        _ => false,
    };
    if !is_matrix {
        return Ok(None);
    }
    let obj = it.pop()?;
    super::matrix::read_matrix(&obj).map(Some)
}

/// `userpath uappend`.
fn uappend(it: &mut Interp) -> Result<(), PsError> {
    let up = userpath_operand(it.pop()?)?;
    append_userpath(it, &up)
}

/// `bool upath -> userpath`: the current path as a user path in the
/// current user space, led by `ucache` if `bool` is true and by its
/// `pathbbox` as `setbbox`. A lineto or curveto after a closepath comes
/// back with the moveto it starts at, as `pathforall` shows it. The empty
/// path is `0 0 0 0 setbbox`.
fn upath(it: &mut Interp) -> Result<(), PsError> {
    let flag = match it.pop()?.value {
        Value::Boolean(b) => b,
        _ => return Err(PsError::Typecheck),
    };
    let segs = it.gfx.state().path.seg_count();
    // At most a moveto and a lineto's three elements per segment, a curve's
    // seven, and the header: held against the heap cap before the array is
    // made.
    it.check_alloc(
        segs.saturating_mul(10)
            .saturating_add(8)
            .saturating_mul(std::mem::size_of::<Object>()),
    )?;
    let (lx, ly, ux, uy) = match it.gfx.path_bbox() {
        Ok(b) => b,
        Err(PsError::NoCurrentPoint) => (0.0, 0.0, 0.0, 0.0),
        Err(e) => return Err(e),
    };
    let name = |s: &str| Object::exec(Value::Name(PsName::from(s)));
    let (n_move, n_line, n_curve, n_close) = (
        name("moveto"),
        name("lineto"),
        name("curveto"),
        name("closepath"),
    );
    let mut out: Vec<Object> = Vec::with_capacity(segs.saturating_add(8));
    if flag {
        out.push(name("ucache"));
    }
    out.extend([lx, ly, ux, uy].map(Object::real));
    out.push(name("setbbox"));
    // `pathforall`'s rule: after a closepath, a lineto or curveto starts at
    // the start of the subpath that was closed.
    let (mut last_move, mut just_closed) = (None, false);
    for i in 0..segs {
        let Some(el) = it.gfx.state().path.element_at(i) else {
            break;
        };
        if matches!(el, PathElement::Line(_) | PathElement::Curve(..))
            && just_closed
            && let Some(p) = last_move
        {
            let (x, y) = it.gfx.device_to_user(p)?;
            out.extend([Object::real(x), Object::real(y), n_move.clone()]);
        }
        match el {
            PathElement::Move(p) => {
                last_move = Some(p);
                just_closed = false;
                let (x, y) = it.gfx.device_to_user(p)?;
                out.extend([Object::real(x), Object::real(y), n_move.clone()]);
            }
            PathElement::Line(p) => {
                just_closed = false;
                let (x, y) = it.gfx.device_to_user(p)?;
                out.extend([Object::real(x), Object::real(y), n_line.clone()]);
            }
            PathElement::Curve(a, b, p) => {
                just_closed = false;
                for q in [a, b, p] {
                    let (x, y) = it.gfx.device_to_user(q)?;
                    out.extend([Object::real(x), Object::real(y)]);
                }
                out.push(n_curve.clone());
            }
            PathElement::Close => {
                just_closed = true;
                out.push(n_close.clone());
            }
        }
        if i % POLL == POLL - 1 {
            it.poll_limits(4)?;
        }
    }
    it.push(Object::exec(Value::Array(PsArray::from_vec(out))));
    Ok(())
}

/// Run `body` on the user path `up` as the current path, with the current
/// path and CTM put back after (`ufill` is `gsave newpath userpath uappend
/// fill grestore`). With `keep_path`, a `body` that succeeds leaves what it
/// made as the current path (`ustrokepath`).
fn on_userpath<T>(
    it: &mut Interp,
    up: &UserPath,
    keep_path: bool,
    body: impl FnOnce(&mut Interp) -> Result<T, PsError>,
) -> Result<T, PsError> {
    let saved_path = std::mem::take(&mut it.gfx.state_mut().path);
    let saved_ctm = it.gfx.ctm();
    let result = append_userpath(it, up).and_then(|()| body(it));
    it.gfx.set_ctm(saved_ctm);
    if !(keep_path && result.is_ok()) {
        it.gfx.state_mut().path = saved_path;
    }
    result
}

fn ufill(it: &mut Interp) -> Result<(), PsError> {
    if wait_for_pattern(it, "ufill", ufill)? {
        return Ok(());
    }
    ufill_common(it, FillRule::Winding)
}

fn ueofill(it: &mut Interp) -> Result<(), PsError> {
    if wait_for_pattern(it, "ueofill", ueofill)? {
        return Ok(());
    }
    ufill_common(it, FillRule::EvenOdd)
}

fn ufill_common(it: &mut Interp, rule: FillRule) -> Result<(), PsError> {
    let up = userpath_operand(it.pop()?)?;
    on_userpath(it, &up, false, |it| fill_common(it, rule))
}

/// `userpath [matrix] ustroke`: the matrix shapes the pen and is applied
/// after the path is made, as `gsave newpath userpath uappend matrix concat
/// stroke grestore` does.
fn ustroke(it: &mut Interp) -> Result<(), PsError> {
    if wait_for_pattern(it, "ustroke", ustroke)? {
        return Ok(());
    }
    let matrix = pop_matrix(it)?;
    let up = userpath_operand(it.pop()?)?;
    on_userpath(it, &up, false, |it| {
        if let Some(m) = matrix {
            it.gfx.concat_ctm(m);
        }
        let probe = it.limit_probe();
        let work = it.gfx.stroke_limited(&probe)?;
        it.charge_probed_steps(work / 1024);
        Ok(())
    })
}

/// `userpath [matrix] ustrokepath`: the outline of the stroke becomes the
/// current path. An error leaves the current path as it was.
fn ustrokepath(it: &mut Interp) -> Result<(), PsError> {
    let matrix = pop_matrix(it)?;
    let up = userpath_operand(it.pop()?)?;
    on_userpath(it, &up, true, |it| {
        if let Some(m) = matrix {
            it.gfx.concat_ctm(m);
        }
        let probe = it.limit_probe();
        let work = it.gfx.stroke_path_limited(&probe)?;
        it.charge_probed_steps(work / 1024);
        Ok(())
    })
}

/// The answer to a hit test: the boolean, and the work charged.
fn answer(it: &mut Interp, (hit, work): (bool, u64)) {
    it.charge_probed_steps(work / 1024);
    it.push(Object::lit(Value::Boolean(hit)));
}

/// What a hit test asks of the path it is given.
#[derive(Clone, Copy)]
enum Test {
    Fill(FillRule),
    Stroke,
}

/// The path a user path makes, as a path of its own, in device space: the
/// aperture of a region form (#1264). Built on a path of its own, swapped
/// for the current path and put back whatever happens, as the operators
/// that paint a user path do. A user path with no point is a
/// `nocurrentpoint`, as in gs; one with a lone `moveto` is an aperture no
/// pixel of which can be painted.
fn aperture(it: &mut Interp, up: &UserPath) -> Result<PsPath, PsError> {
    let saved = std::mem::take(&mut it.gfx.state_mut().path);
    let built = append_userpath(it, up);
    let region = std::mem::replace(&mut it.gfx.state_mut().path, saved);
    built?;
    if region.current().is_none() {
        return Err(PsError::NoCurrentPoint);
    }
    Ok(region)
}

fn infill(it: &mut Interp) -> Result<(), PsError> {
    hit_current(it, Test::Fill(FillRule::Winding))
}

fn ineofill(it: &mut Interp) -> Result<(), PsError> {
    hit_current(it, Test::Fill(FillRule::EvenOdd))
}

/// `x y infill -> bool`: whether `fill` would paint the pixel the point is
/// in. `userpath infill -> bool` (the region form): whether it would paint
/// any pixel `fill` of the user path would.
fn hit_current(it: &mut Interp, test: Test) -> Result<(), PsError> {
    if top_is_array(it) {
        let up = userpath_operand(it.pop()?)?;
        let region = aperture(it, &up)?;
        let probe = it.limit_probe();
        let hit = match test {
            Test::Fill(rule) => it.gfx.hit_fill_region(rule, &region, &probe)?,
            Test::Stroke => it.gfx.hit_stroke_region(&region, &probe)?,
        };
        answer(it, hit);
        return Ok(());
    }
    let (x, y) = pop_xy(it)?;
    let at = it.gfx.user_to_device(x, y);
    let probe = it.limit_probe();
    let hit = match test {
        Test::Fill(rule) => it.gfx.hit_fill(rule, at, &probe)?,
        Test::Stroke => it.gfx.hit_stroke(at, &probe)?,
    };
    answer(it, hit);
    Ok(())
}

/// `x y instroke -> bool`, `userpath instroke -> bool`.
fn instroke(it: &mut Interp) -> Result<(), PsError> {
    hit_current(it, Test::Stroke)
}

fn inufill(it: &mut Interp) -> Result<(), PsError> {
    hit_fill_userpath(it, FillRule::Winding)
}

fn inueofill(it: &mut Interp) -> Result<(), PsError> {
    hit_fill_userpath(it, FillRule::EvenOdd)
}

/// `x y userpath inufill -> bool`, and `userpath1 userpath2 inufill -> bool`:
/// `userpath1` is the aperture and `userpath2` the path tested (filled by
/// the rule of the operator, nonzero for the aperture), as gs reads them.
/// The path is built first, so its errors come first.
fn hit_fill_userpath(it: &mut Interp, rule: FillRule) -> Result<(), PsError> {
    let up = userpath_operand(it.pop()?)?;
    if top_is_array(it) {
        let ap = userpath_operand(it.pop()?)?;
        let hit = on_userpath(it, &up, false, |it| {
            let region = aperture(it, &ap)?;
            let probe = it.limit_probe();
            it.gfx.hit_fill_region(rule, &region, &probe)
        })?;
        answer(it, hit);
        return Ok(());
    }
    let (x, y) = pop_xy(it)?;
    let at = it.gfx.user_to_device(x, y);
    let hit = on_userpath(it, &up, false, |it| {
        let probe = it.limit_probe();
        it.gfx.hit_fill(rule, at, &probe)
    })?;
    answer(it, hit);
    Ok(())
}

/// `x y userpath [matrix] inustroke -> bool` and `userpath1 userpath2
/// [matrix] inustroke -> bool`. The point (or aperture) is in the user space
/// the operator was called in; the matrix shapes the pen only, as the PLRM
/// says. (gs reads the matrix of the second form and then does not use it.)
fn inustroke(it: &mut Interp) -> Result<(), PsError> {
    let matrix = pop_matrix(it)?;
    let up = userpath_operand(it.pop()?)?;
    let aperture_up = if top_is_array(it) {
        Some(userpath_operand(it.pop()?)?)
    } else {
        None
    };
    let at = match aperture_up {
        Some(_) => None,
        None => {
            let (x, y) = pop_xy(it)?;
            // The pixel is found in the space the point was given in, before
            // the matrix changes it.
            Some(it.gfx.user_to_device(x, y))
        }
    };
    let hit = on_userpath(it, &up, false, |it| {
        let region = match &aperture_up {
            Some(ap) => Some(aperture(it, ap)?),
            None => None,
        };
        if let Some(m) = matrix {
            it.gfx.concat_ctm(m);
        }
        let probe = it.limit_probe();
        match (&region, at) {
            (Some(region), _) => it.gfx.hit_stroke_region(region, &probe),
            (None, Some(at)) => it.gfx.hit_stroke(at, &probe),
            (None, None) => Ok((false, 0)),
        }
    })?;
    answer(it, hit);
    Ok(())
}
