//! `.appendovals` (#1587): many ellipses appended to the current path in one
//! call, a pscat extension (dot-named: neither the PLRM nor Ghostscript has
//! it).
//!
//! ```text
//! values stride kappa .appendovals -
//! ```
//!
//! `values` is a flat array of numbers, `stride` numbers to an ellipse:
//!
//! - **stride 4**, `cx cy rx ry`: an axis-aligned ellipse, built as
//!   paintkit's `pjoval` builds it;
//! - **stride 6**, `cx cy ux uy a b`: semi-axis `a` along the direction
//!   `(ux, uy)` and `b` across it, built as drykit's `dkoval` builds it.
//!
//! Each ellipse is a `moveto`, four `curveto`s whose inner control points
//! sit `kappa` of a semi-axis along the tangent (0.5523 in both libraries;
//! 0.5522847 is the circle's own), and a `closepath`, in the current user
//! space. The numbers are computed exactly as the PostScript procedures
//! below compute them, with the arithmetic operators' own integer and real
//! rules ([`crate::ops::arith::num_add`] and its siblings), and go through
//! the same path calls as `moveto`, `curveto` and `closepath`, so the path
//! is the one the procedures make, segment for segment and bit for bit:
//!
//! ```postscript
//! % stride 4: cx cy rx ry -> path   (pjoval, lib/paintkit.ps)
//! /ey exch def /ex exch def /oy exch def /ox exch def
//! /kx ex kappa mul def /ky ey kappa mul def
//! ox ex add oy moveto
//! ox ex add oy ky add  ox kx add oy ey add  ox oy ey add curveto
//! ox kx sub oy ey add  ox ex sub oy ky add  ox ex sub oy curveto
//! ox ex sub oy ky sub  ox kx sub oy ey sub  ox oy ey sub curveto
//! ox kx add oy ey sub  ox ex add oy ky sub  ox ex add oy curveto
//! closepath
//!
//! % stride 6: cx cy ux uy a b -> path   (dkoval, lib/drykit.ps)
//! /1x ux a mul def /1y uy a mul def /2x uy neg b mul def /2y ux b mul def
//! /m1x 1x kappa mul def /m1y 1y kappa mul def
//! /m2x 2x kappa mul def /m2y 2y kappa mul def
//! /X1 cx 1x add def /Y1 cy 1y add def /X2 cx 2x add def /Y2 cy 2y add def
//! /X3 cx 1x sub def /Y3 cy 1y sub def /X4 cx 2x sub def /Y4 cy 2y sub def
//! X1 Y1 moveto
//! X1 m2x add Y1 m2y add X2 m1x add Y2 m1y add X2 Y2 curveto
//! X2 m1x sub Y2 m1y sub X3 m2x add Y3 m2y add X3 Y3 curveto
//! X3 m2x sub Y3 m2y sub X4 m1x sub Y4 m1y sub X4 Y4 curveto
//! X4 m1x add Y4 m1y add X1 m2x sub Y1 m2y sub X1 Y1 curveto
//! closepath
//! ```
//!
//! Errors: `typecheck` for a `values` that is not an array, a `kappa` or an
//! element that is not a number, or a `stride` that is not an integer;
//! `rangecheck` for a stride other than 4 or 6, a length that is not a
//! multiple of it, or a point outside the box `setbbox` set. Any failure,
//! a limit included, leaves the path and the operands as they were.
//!
//! Limits (`docs/dev/DISPATCH.md`, the first-pass limits checklist): the
//! heap the path may need is asked of the memory cap before it grows; each
//! ellipse is a step, counted and looked at every [`POLL`] ellipses, and
//! once more, for the rest, before every return.

use crate::error::PsError;
use crate::interp::Interp;
use crate::object::{Dict, Num, Value};
use crate::ops::arith::{num_add, num_mul, num_neg, num_sub};

pub fn install(dict: &mut Dict) {
    use super::op;
    op(dict, ".appendovals", appendovals);
}

/// Ellipses between looks at the limits. Each is a step.
const POLL: usize = 1024;

/// Path segments one ellipse adds: a moveto, four curvetos and a closepath.
const SEGS: usize = 6;

/// One ellipse's points in user space, in path order: the moveto's point,
/// then each curveto's two control points and end point.
pub(crate) type OvalPoints = [(Num, Num); 13];

/// `cx cy rx ry` as paintkit's `pjoval` makes it (see the module docs).
pub(crate) fn axis_oval(ox: Num, oy: Num, ex: Num, ey: Num, k: Num) -> OvalPoints {
    let (add, sub, mul) = (num_add, num_sub, num_mul);
    let kx = mul(ex, k);
    let ky = mul(ey, k);
    [
        (add(ox, ex), oy),
        (add(ox, ex), add(oy, ky)),
        (add(ox, kx), add(oy, ey)),
        (ox, add(oy, ey)),
        (sub(ox, kx), add(oy, ey)),
        (sub(ox, ex), add(oy, ky)),
        (sub(ox, ex), oy),
        (sub(ox, ex), sub(oy, ky)),
        (sub(ox, kx), sub(oy, ey)),
        (ox, sub(oy, ey)),
        (add(ox, kx), sub(oy, ey)),
        (add(ox, ex), sub(oy, ky)),
        (add(ox, ex), oy),
    ]
}

/// `cx cy ux uy a b` as drykit's `dkoval` makes it (see the module docs).
#[allow(clippy::too_many_arguments)]
pub(crate) fn turned_oval(
    cx: Num,
    cy: Num,
    ux: Num,
    uy: Num,
    a: Num,
    b: Num,
    k: Num,
) -> OvalPoints {
    let (add, sub, mul) = (num_add, num_sub, num_mul);
    let (x1, y1) = (mul(ux, a), mul(uy, a));
    let (x2, y2) = (mul(num_neg(uy), b), mul(ux, b));
    let (m1x, m1y) = (mul(x1, k), mul(y1, k));
    let (m2x, m2y) = (mul(x2, k), mul(y2, k));
    let (px1, py1) = (add(cx, x1), add(cy, y1));
    let (px2, py2) = (add(cx, x2), add(cy, y2));
    let (px3, py3) = (sub(cx, x1), sub(cy, y1));
    let (px4, py4) = (sub(cx, x2), sub(cy, y2));
    [
        (px1, py1),
        (add(px1, m2x), add(py1, m2y)),
        (add(px2, m1x), add(py2, m1y)),
        (px2, py2),
        (sub(px2, m1x), sub(py2, m1y)),
        (add(px3, m2x), add(py3, m2y)),
        (px3, py3),
        (sub(px3, m2x), sub(py3, m2y)),
        (sub(px4, m1x), sub(py4, m1y)),
        (px4, py4),
        (add(px4, m1x), add(py4, m1y)),
        (sub(px1, m2x), sub(py1, m2y)),
        (px1, py1),
    ]
}

/// `values stride kappa .appendovals -` (see the module docs).
fn appendovals(it: &mut Interp) -> Result<(), PsError> {
    let k = it.pop_num()?;
    let stride = it.pop_int()?;
    let values = it.pop()?;
    values.check_readable()?;
    let Value::Array(values) = values.value else {
        return Err(PsError::Typecheck);
    };
    if stride != 4 && stride != 6 {
        return Err(PsError::Rangecheck);
    }
    let stride = stride as usize;
    if values.len() % stride != 0 {
        return Err(PsError::Rangecheck);
    }
    let count = values.len() / stride;
    let mark = it.gfx.path_mark();
    // Ellipses built, and those already charged by the loop's looks.
    let (mut done, mut charged) = (0usize, 0usize);
    let built = build(it, &values, stride, k, count, &mut done, &mut charged);
    // The last look, on every return: the ellipses built since the last
    // poll are charged, and a limit the call passed wins over the error
    // that ended it (checklist item 4).
    let looked = it.poll_limits(done.saturating_sub(charged) as u64);
    let result = looked.and(built);
    it.gfx.path_finish(mark, result.is_ok());
    result
}

fn build(
    it: &mut Interp,
    values: &crate::object::PsArray,
    stride: usize,
    k: Num,
    count: usize,
    done: &mut usize,
    charged: &mut usize,
) -> Result<(), PsError> {
    // The whole growth is asked of the heap cap before the path grows, and
    // made in one allocation.
    it.check_alloc(it.gfx.path_reserve_bytes(count.saturating_mul(SEGS)))?;
    it.gfx.path_reserve(count.saturating_mul(SEGS));
    let mut row = [Num::Int(0); 6];
    for i in 0..count {
        if i > 0 && i % POLL == 0 {
            // Counted as charged before the look: a look that stops the
            // call has charged them all the same.
            *charged = i;
            it.poll_limits(POLL as u64)?;
        }
        values.with_slice(|s| {
            for (slot, o) in row.iter_mut().zip(&s[i * stride..(i + 1) * stride]) {
                *slot = o.num().ok_or(PsError::Typecheck)?;
            }
            Ok::<(), PsError>(())
        })?;
        let p = if stride == 4 {
            axis_oval(row[0], row[1], row[2], row[3], k)
        } else {
            turned_oval(row[0], row[1], row[2], row[3], row[4], row[5], k)
        };
        let f = |j: usize| (p[j].0.to_f64(), p[j].1.to_f64());
        let (x, y) = f(0);
        it.gfx.moveto_checked(x, y)?;
        for c in 0..4 {
            let ((x1, y1), (x2, y2), (x3, y3)) = (f(3 * c + 1), f(3 * c + 2), f(3 * c + 3));
            it.gfx.curveto(x1, y1, x2, y2, x3, y3)?;
        }
        it.gfx.closepath();
        *done = i + 1;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::object::Object;

    /// The body of `/name { ... } bind def` in a library file.
    fn proc_body(src: &str, name: &str) -> String {
        let start = src
            .find(&format!("\n/{name} {{"))
            .unwrap_or_else(|| panic!("/{name} not found"));
        let rest = &src[start + name.len() + 4..];
        let end = rest.find("\n} bind def").expect("its end");
        rest[..end].to_string()
    }

    /// The library's procedure, run with `moveto` and `curveto` redefined
    /// to collect their operands and `closepath` to do nothing.
    struct Library {
        it: Interp,
        run: String,
    }

    impl Library {
        fn new(body: &str, setup: &str) -> Self {
            let mut it = Interp::new();
            it.run_str(
                "/pts 64 array def /n 0 def \
                 /put1 { pts n 3 -1 roll put /n n 1 add def } def \
                 /moveto { exch put1 put1 } def \
                 /curveto { 6 array astore { put1 } forall } def \
                 /closepath { } def",
            )
            .expect("collectors");
            let run = format!("/n 0 def {setup} {body} pts 0 n getinterval");
            Library { it, run }
        }

        /// The points the procedure gives for `args`, pushed in order.
        fn points(&mut self, args: &[Num]) -> Vec<(Num, Num)> {
            for &a in args {
                self.it.push(match a {
                    Num::Int(i) => Object::int(i),
                    Num::Real(r) => Object::real(r),
                });
            }
            self.it.run_str(&self.run).expect("library procedure runs");
            let Value::Array(a) = self.it.pop().expect("points").value else {
                panic!("points array");
            };
            let nums: Vec<Num> = (0..a.len())
                .map(|i| a.get(i).and_then(|o: Object| o.num()).expect("number"))
                .collect();
            assert_eq!(nums.len(), 26, "a moveto and four curvetos");
            nums.chunks(2).map(|c| (c[0], c[1])).collect()
        }
    }

    fn bits(p: &[(Num, Num)]) -> Vec<(u64, u64)> {
        p.iter()
            .map(|(x, y)| (x.to_f64().to_bits(), y.to_f64().to_bits()))
            .collect()
    }

    /// A spread of operands: integers, reals, both zeros, negatives, and
    /// integers whose products and sums overflow into reals.
    const WIDE: [Num; 14] = [
        Num::Int(0),
        Num::Int(1),
        Num::Int(-3),
        Num::Int(7),
        Num::Int(i64::MAX / 2),
        Num::Int(i64::MAX),
        Num::Int(i64::MIN),
        Num::Real(0.0),
        Num::Real(-0.0),
        Num::Real(0.3),
        Num::Real(-12.625),
        Num::Real(1.0 / 3.0),
        Num::Real(123456.789),
        Num::Real(1e-9),
    ];

    /// Where the sign of a zero and the integer rules show: every tuple of
    /// these is tried.
    const SIGNS: [Num; 6] = [
        Num::Int(0),
        Num::Real(0.0),
        Num::Real(-0.0),
        Num::Int(1),
        Num::Real(-1.5),
        Num::Real(0.3),
    ];

    /// Every `width`-tuple of `SIGNS`, then `random` tuples of `WIDE`.
    fn tuples(width: usize, random: usize) -> Vec<Vec<Num>> {
        let mut out = Vec::new();
        for mut code in 0..SIGNS.len().pow(width as u32) {
            out.push(
                (0..width)
                    .map(|_| {
                        let n = SIGNS[code % SIGNS.len()];
                        code /= SIGNS.len();
                        n
                    })
                    .collect(),
            );
        }
        let mut state: u64 = 0x9e37_79b9_7f4a_7c15;
        for _ in 0..random {
            out.push(
                (0..width)
                    .map(|_| {
                        state = state
                            .wrapping_mul(6364136223846793005)
                            .wrapping_add(1442695040888963407);
                        WIDE[(state >> 33) as usize % WIDE.len()]
                    })
                    .collect(),
            );
        }
        out
    }

    #[test]
    fn axis_ovals_are_pjoval_bit_for_bit() {
        let body = proc_body(include_str!("../../lib/paintkit.ps"), "pjoval");
        // The library's kappa, as its source spells it.
        assert!(body.contains("0.5523 mul"), "pjoval's kappa moved: {body}");
        let mut lib = Library::new(&body, "");
        let k = Num::Real(0.5523);
        for t in tuples(4, 4000) {
            let ours = axis_oval(t[0], t[1], t[2], t[3], k);
            assert_eq!(bits(&lib.points(&t)), bits(&ours), "pjoval {t:?}");
        }
    }

    #[test]
    fn turned_ovals_are_dkoval_bit_for_bit() {
        let body = proc_body(include_str!("../../lib/drykit.ps"), "dkoval");
        assert!(body.contains("0.5523 mul"), "dkoval's kappa moved: {body}");
        let mut lib = Library::new(
            &body,
            "/dkeb exch def /dkea exch def /dkey exch def \
             /dkex exch def /dkcy exch def /dkcx exch def",
        );
        let k = Num::Real(0.5523);
        for t in tuples(6, 4000) {
            let ours = turned_oval(t[0], t[1], t[2], t[3], t[4], t[5], k);
            assert_eq!(bits(&lib.points(&t)), bits(&ours), "dkoval {t:?}");
        }
    }

    #[test]
    fn an_integer_zero_negates_to_an_integer_zero() {
        // `0 neg` is the integer 0, whose `1 mul` is +0.0, where a real -0.0
        // would give -0.0, and -0.0 + +0.0 is +0.0 where -0.0 + -0.0 is -0.0:
        // so X2 = cx + (uy neg b mul) is +0.0 here.
        let p = turned_oval(
            Num::Real(-0.0),
            Num::Int(0),
            Num::Int(1),
            Num::Int(0),
            Num::Real(2.0),
            Num::Real(1.0),
            Num::Real(0.5523),
        );
        assert_eq!(p[3].0.to_f64().to_bits(), 0f64.to_bits());
    }
}
