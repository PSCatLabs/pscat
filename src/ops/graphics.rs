//! Path construction, painting, graphics state, and coordinate-system
//! operators. These are thin operand-stack adapters; the geometry lives
//! in `crate::gfx`.

use tiny_skia::{FillRule, Transform};

use crate::error::PsError;
use crate::fmath;
use crate::interp::Interp;
use crate::object::{Dict, Object, Value};

pub fn install(dict: &mut Dict) {
    use super::op;
    // Path construction
    op(dict, "newpath", newpath);
    op(dict, "moveto", moveto);
    op(dict, "lineto", lineto);
    op(dict, "rmoveto", rmoveto);
    op(dict, "rlineto", rlineto);
    op(dict, "curveto", curveto);
    op(dict, "rcurveto", rcurveto);
    op(dict, "arc", arc);
    op(dict, "arcn", arcn);
    op(dict, "arcto", arcto);
    op(dict, "arct", arct);
    op(dict, "closepath", closepath);
    op(dict, "currentpoint", currentpoint);
    // Painting
    op(dict, "fill", fill);
    op(dict, "eofill", eofill);
    op(dict, "stroke", stroke);
    op(dict, "strokepath", strokepath);
    op(dict, "erasepage", erasepage);
    op(dict, "showpage", showpage);
    op(dict, "copypage", copypage);
    op(dict, "nulldevice", nulldevice);
    op(dict, "initgraphics", initgraphics);
    // Graphics state
    op(dict, "gsave", gsave);
    op(dict, "grestore", grestore);
    op(dict, "grestoreall", grestoreall);
    // Level 2 gstate objects (#394)
    op(dict, "gstate", gstate);
    op(dict, "currentgstate", currentgstate);
    op(dict, "setgstate", setgstate);
    op(dict, "setgray", setgray);
    op(dict, "setrgbcolor", setrgbcolor);
    op(dict, "setlinewidth", setlinewidth);
    op(dict, "setflat", setflat);
    op(dict, "currentflat", currentflat);
    op(dict, "setlinecap", setlinecap);
    op(dict, "setlinejoin", setlinejoin);
    op(dict, "setmiterlimit", setmiterlimit);
    op(dict, "currentlinecap", currentlinecap);
    op(dict, "currentlinejoin", currentlinejoin);
    op(dict, "currentmiterlimit", currentmiterlimit);
    op(dict, "setstrokeadjust", setstrokeadjust);
    op(dict, "setoverprint", setoverprint);
    op(dict, "currentoverprint", currentoverprint);
    op(dict, "setsmoothness", setsmoothness);
    op(dict, "currentsmoothness", currentsmoothness);
    op(dict, "currentstrokeadjust", currentstrokeadjust);
    op(dict, "setdash", setdash);
    op(dict, "currentdash", currentdash);
    op(dict, "sethsbcolor", sethsbcolor);
    op(dict, "currenthsbcolor", currenthsbcolor);
    op(dict, "setcmykcolor", setcmykcolor);
    op(dict, "currentcmykcolor", currentcmykcolor);
    op(dict, "currentrgbcolor", currentrgbcolor);
    op(dict, "currentgray", currentgray);
    op(dict, "currentlinewidth", currentlinewidth);
    // pscat extensions (issue #47) -- not PLRM operators; see their
    // definitions below and docs/dev/design/WATERCOLOR.md.
    op(dict, "setalpha", setalpha);
    op(dict, "currentalpha", currentalpha);
    op(dict, "setblendmode", setblendmode);
    op(dict, "currentblendmode", currentblendmode);
    // pscat extension (issue #1406): transparency groups.
    op(dict, "begingroup", begingroup);
    op(dict, "endgroup", endgroup);
    // pscat extension (issue #488): a clip identity query, dot-named as
    // non-standard; lib/drykit.ps probes it with `where`.
    op(dict, ".sameclip", sameclip);
    // Rectangle conveniences (Level 2)
    op(dict, "rectfill", rectfill);
    op(dict, "rectstroke", rectstroke);
    op(dict, "rectclip", rectclip);
    // Forms (#1271)
    op(dict, "execform", execform);
    // Clipping
    op(dict, "clip", clip);
    op(dict, "eoclip", eoclip);
    op(dict, "clippath", clippath);
    op(dict, "initclip", initclip);
    // Level 3 (#494)
    op(dict, "clipsave", clipsave);
    op(dict, "cliprestore", cliprestore);
    op(dict, "pathbbox", pathbbox);
    op(dict, "pathforall", pathforall);
    op(dict, "flattenpath", flattenpath);
    op(dict, "reversepath", reversepath);
    // Coordinate system (the matrix-operand forms live in ops::matrix)
    op(dict, "translate", translate);
    op(dict, "scale", scale);
    op(dict, "rotate", rotate);
}

pub(super) fn pop_xy(it: &mut Interp) -> Result<(f64, f64), PsError> {
    let y = it.pop_f64()?;
    let x = it.pop_f64()?;
    Ok((x, y))
}

fn newpath(it: &mut Interp) -> Result<(), PsError> {
    it.gfx.newpath();
    Ok(())
}

fn moveto(it: &mut Interp) -> Result<(), PsError> {
    let (x, y) = pop_xy(it)?;
    // A point past the box `setbbox` set is a `rangecheck` (#1264).
    it.gfx.moveto_checked(x, y)
}

fn lineto(it: &mut Interp) -> Result<(), PsError> {
    let (x, y) = pop_xy(it)?;
    it.gfx.lineto(x, y)
}

fn rmoveto(it: &mut Interp) -> Result<(), PsError> {
    let (dx, dy) = pop_xy(it)?;
    it.gfx.rmoveto(dx, dy)
}

fn rlineto(it: &mut Interp) -> Result<(), PsError> {
    let (dx, dy) = pop_xy(it)?;
    it.gfx.rlineto(dx, dy)
}

fn pop6(it: &mut Interp) -> Result<[f64; 6], PsError> {
    let mut v = [0.0; 6];
    for slot in v.iter_mut().rev() {
        *slot = it.pop_f64()?;
    }
    Ok(v)
}

fn curveto(it: &mut Interp) -> Result<(), PsError> {
    let [x1, y1, x2, y2, x3, y3] = pop6(it)?;
    it.gfx.curveto(x1, y1, x2, y2, x3, y3)
}

fn rcurveto(it: &mut Interp) -> Result<(), PsError> {
    let [dx1, dy1, dx2, dy2, dx3, dy3] = pop6(it)?;
    it.gfx.rcurveto(dx1, dy1, dx2, dy2, dx3, dy3)
}

fn arc_common(it: &mut Interp, ccw: bool) -> Result<(), PsError> {
    let ang2 = it.pop_f64()?;
    let ang1 = it.pop_f64()?;
    let r = it.pop_f64()?;
    let (x, y) = pop_xy(it)?;
    arc_apply(it, x, y, r, ang1, ang2, ccw)
}

/// `arc` / `arcn` on the operands already popped, under the limits (also a
/// user path's, #1264).
pub(super) fn arc_apply(
    it: &mut Interp,
    x: f64,
    y: f64,
    r: f64,
    ang1: f64,
    ang2: f64,
    ccw: bool,
) -> Result<(), PsError> {
    let probe = it.limit_probe();
    // An arc a limit stops is taken back whole (#1264): the path is as it
    // was, as for every operator that is refused.
    let mark = it.gfx.path_mark();
    let done = it
        .gfx
        .arc_limited(x, y, r, ang1, ang2, ccw, &probe)
        .and_then(|segments| {
            // A step per 1024 segments, as a file read is charged per KiB
            // (#1176), so a step cap bounds a run of huge arcs too. An
            // ordinary arc (four segments a turn) is not charged and costs
            // no clock read.
            if segments >= 1024 {
                it.poll_limits((segments / 1024) as u64)?;
            }
            Ok(())
        });
    it.gfx.path_finish(mark, done.is_ok());
    done
}

fn arc(it: &mut Interp) -> Result<(), PsError> {
    arc_common(it, true)
}

fn arcn(it: &mut Interp) -> Result<(), PsError> {
    arc_common(it, false)
}

/// What `arcto` does to the path, in user space: a straight line to
/// (x1, y1) only, or a line to the first tangent point and one cubic
/// to the second.
#[derive(Debug, PartialEq)]
enum ArcTo {
    Line,
    Arc {
        t1: (f64, f64),
        c1: (f64, f64),
        c2: (f64, f64),
        t2: (f64, f64),
    },
}

/// The largest device coordinate Ghostscript's fixed-point path can hold
/// (`max_fixed`, 24.8 bits, in 72-dpi device units). gs raises
/// `limitcheck` for an arcto point beyond it; so does pscat, measured in
/// the same units (device pixels over the device's pixels per point).
const ARCTO_MAX_DEVICE: f64 = 2147483647.0 / 256.0;

/// The geometry of `arcto`, PLRM 3rd ed. §8.2, following Ghostscript's
/// `gs_arcto` decision for decision: `UndefinedResult` when p1 equals p0
/// or p2 (a zero leg), a plain line to p1 only when the legs are exactly
/// collinear (cross product 0), otherwise the circle of radius `r`
/// tangent to both legs, drawn as the one cubic gs draws however far it
/// sweeps (a negative `r` mirrors it through p1; a zero `r` gives a
/// zero-length cubic at p1). There is no tolerance: a nearly collinear
/// corner is real geometry, and when its tangent points leave the
/// device's coordinate range (`fits`) it is `Limitcheck`, as in gs.
fn arcto_geometry(
    p0: (f64, f64),
    p1: (f64, f64),
    p2: (f64, f64),
    r: f64,
    fits: impl Fn((f64, f64)) -> bool,
) -> Result<ArcTo, PsError> {
    let (d0x, d0y) = (p0.0 - p1.0, p0.1 - p1.1);
    let (d2x, d2y) = (p2.0 - p1.0, p2.1 - p1.1);
    let (sq0, sq2) = (d0x * d0x + d0y * d0y, d2x * d2x + d2y * d2y);
    if sq0 == 0.0 || sq2 == 0.0 {
        return Err(PsError::UndefinedResult);
    }
    if d0x * d2y == d0y * d2x {
        return Ok(ArcTo::Line);
    }
    let (l0, l2) = (fmath::sqrt(sq0), fmath::sqrt(sq2));
    let (u0, u2) = ((d0x / l0, d0y / l0), (d2x / l2, d2y / l2));
    let cross = u0.0 * u2.1 - u0.1 * u2.0;
    let dot = u0.0 * u2.0 + u0.1 * u2.1;
    // Corner angle at p1 in (0, pi); the arc turns through pi minus it.
    let corner = fmath::atan2(cross.abs(), dot);
    let t = r / fmath::tan(corner / 2.0);
    let k = 4.0 / 3.0 * fmath::tan((std::f64::consts::PI - corner) / 4.0);
    let t1 = (p1.0 + t * u0.0, p1.1 + t * u0.1);
    let t2 = (p1.0 + t * u2.0, p1.1 + t * u2.1);
    let c1 = (t1.0 - r * k * u0.0, t1.1 - r * k * u0.1);
    let c2 = (t2.0 - r * k * u2.0, t2.1 - r * k * u2.1);
    let all = [t1, c1, c2, t2];
    if all
        .iter()
        .any(|p| !(p.0.is_finite() && p.1.is_finite() && fits(*p)))
    {
        return Err(PsError::Limitcheck);
    }
    Ok(ArcTo::Arc { t1, c1, c2, t2 })
}

/// `m` applied to a user point, in f64.
fn arcto_dev(m: Transform, p: (f64, f64)) -> (f64, f64) {
    let (sx, kx, tx) = (f64::from(m.sx), f64::from(m.kx), f64::from(m.tx));
    let (ky, sy, ty) = (f64::from(m.ky), f64::from(m.sy), f64::from(m.ty));
    (sx * p.0 + kx * p.1 + tx, ky * p.0 + sy * p.1 + ty)
}

/// The inverse of `m` applied to a device point, in f64, so the stored
/// current point comes back with no single-precision rounding on top of
/// its storage. `UndefinedResult` for a singular CTM, as `currentpoint`.
fn arcto_user(m: Transform, q: (f64, f64)) -> Result<(f64, f64), PsError> {
    let (sx, kx, tx) = (f64::from(m.sx), f64::from(m.kx), f64::from(m.tx));
    let (ky, sy, ty) = (f64::from(m.ky), f64::from(m.sy), f64::from(m.ty));
    let det = sx * sy - kx * ky;
    if det == 0.0 || !det.is_finite() {
        return Err(PsError::UndefinedResult);
    }
    let (dx, dy) = (q.0 - tx, q.1 - ty);
    Ok(((sy * dx - kx * dy) / det, (sx * dy - ky * dx) / det))
}

/// `x1 y1 x2 y2 r arcto` -> `xt1 yt1 xt2 yt2` (PLRM 3rd ed. §8.2), and
/// the shared body of `arct`: the tangent points. Operands are popped
/// first and stay consumed on an error, like every operator here; the
/// path changes only once nothing can fail any more.
fn arcto_common(it: &mut Interp) -> Result<[f64; 4], PsError> {
    let r = it.pop_f64()?;
    let (x2, y2) = pop_xy(it)?;
    let (x1, y1) = pop_xy(it)?;
    arcto_apply(it, x1, y1, x2, y2, r)
}

/// `arcto` on the operands already popped (also `arct` in a user path,
/// #1264). Under a `setbbox` box the line and the curve are taken back
/// together if either leaves it.
pub(super) fn arcto_apply(
    it: &mut Interp,
    x1: f64,
    y1: f64,
    x2: f64,
    y2: f64,
    r: f64,
) -> Result<[f64; 4], PsError> {
    let q0 = it
        .gfx
        .current_device_point()
        .ok_or(PsError::NoCurrentPoint)?;
    // pscat keeps the current point in single-precision device space, so
    // under a rotation it comes back a hair off the user point the
    // program gave. p0 = p1 is therefore also checked where it is stored:
    // the same f32 transform `lineto x1 y1` would store (gs keeps a
    // double current point and needs only the user-space test below).
    if q0 == it.gfx.user_to_device(x1, y1) {
        return Err(PsError::UndefinedResult);
    }
    let m = it.gfx.ctm();
    let p0 = arcto_user(m, (f64::from(q0.x), f64::from(q0.y)))?;
    let base = it.gfx.base_ctm();
    let per_point = fmath::hypot(f64::from(base.sx), f64::from(base.ky));
    let per_point = if per_point > 0.0 { per_point } else { 1.0 };
    let fits = |p: (f64, f64)| {
        let q = arcto_dev(m, p);
        q.0.abs() / per_point <= ARCTO_MAX_DEVICE && q.1.abs() / per_point <= ARCTO_MAX_DEVICE
    };
    let arc = arcto_geometry(p0, (x1, y1), (x2, y2), r, fits)?;
    match arc {
        ArcTo::Line => {
            it.gfx.lineto(x1, y1)?;
            Ok([x1, y1, x1, y1])
        }
        ArcTo::Arc { t1, c1, c2, t2 } => {
            let mark = it.gfx.path_mark();
            let done = it
                .gfx
                .lineto(t1.0, t1.1)
                .and_then(|()| it.gfx.curveto(c1.0, c1.1, c2.0, c2.1, t2.0, t2.1));
            it.gfx.path_finish(mark, done.is_ok());
            done?;
            Ok([t1.0, t1.1, t2.0, t2.1])
        }
    }
}

fn arcto(it: &mut Interp) -> Result<(), PsError> {
    for v in arcto_common(it)? {
        it.push(Object::real(v));
    }
    Ok(())
}

/// Level 1's `arct`: `arcto` without the tangent points.
fn arct(it: &mut Interp) -> Result<(), PsError> {
    arcto_common(it).map(|_| ())
}

fn closepath(it: &mut Interp) -> Result<(), PsError> {
    it.gfx.closepath();
    Ok(())
}

fn currentpoint(it: &mut Interp) -> Result<(), PsError> {
    let (x, y) = it.gfx.current_user_point()?;
    it.push(Object::real(x));
    it.push(Object::real(y));
    Ok(())
}

/// move line curve close pathforall — enumerate the current path,
/// running the matching proc per element with its coordinates (user
/// space) on the stack. The path is snapshotted when the operator
/// runs; the PLRM leaves mid-enumeration path mutation undefined, and
/// a snapshot keeps the charpath-then-rebuild idiom safe.
fn pathforall(it: &mut Interp) -> Result<(), PsError> {
    let mut procs: [Object; 4] = std::array::from_fn(|_| Object::lit(Value::Null));
    for slot in procs.iter_mut().rev() {
        let obj = it.pop()?;
        match &obj.value {
            Value::Array(_) if obj.executable => *slot = obj,
            _ => return Err(PsError::Typecheck),
        }
    }
    use crate::gfx::PathElement;
    use crate::interp::PathForallEl;
    let mut elems = Vec::new();
    // Per the PLRM: a lineto/curveto that immediately follows closepath
    // with no intervening moveto behaves as though a moveto to the
    // current point (which closepath resets to the subpath's own
    // start) had been inserted first -- Ghostscript honors this
    // (confirmed directly), starting a fresh subpath there rather than
    // silently extending the just-closed one. `PsPath`'s own segment
    // list doesn't carry that implicit moveto, so it's synthesized here
    // rather than in the path model itself -- this is the one consumer
    // that cares about subpath *boundaries*; renderers and exporters
    // walk the same segments unchanged and don't need it (a cross-model
    // review finding, PR #76).
    let mut last_move = None;
    let mut just_closed = false;
    for el in it.gfx.state().path.elements() {
        match el {
            PathElement::Move(p) => {
                last_move = Some(p);
                just_closed = false;
            }
            PathElement::Line(_) | PathElement::Curve(..) if just_closed => {
                if let Some(p) = last_move {
                    let (x, y) = it.gfx.device_to_user(p)?;
                    elems.push(PathForallEl::Move(x, y));
                }
                just_closed = false;
            }
            PathElement::Close => just_closed = true,
            _ => {}
        }
        elems.push(match el {
            PathElement::Move(p) => {
                let (x, y) = it.gfx.device_to_user(p)?;
                PathForallEl::Move(x, y)
            }
            PathElement::Line(p) => {
                let (x, y) = it.gfx.device_to_user(p)?;
                PathForallEl::Line(x, y)
            }
            PathElement::Curve(c1, c2, p) => {
                let (x1, y1) = it.gfx.device_to_user(c1)?;
                let (x2, y2) = it.gfx.device_to_user(c2)?;
                let (x3, y3) = it.gfx.device_to_user(p)?;
                PathForallEl::Curve([x1, y1, x2, y2, x3, y3])
            }
            PathElement::Close => PathForallEl::Close,
        });
    }
    it.begin_pathforall(elems, procs)
}

fn flattenpath(it: &mut Interp) -> Result<(), PsError> {
    let probe = it.limit_probe();
    let segments = it.gfx.flatten_path(&probe)?;
    // A step per 1024 segments (#1188). The probe has already held the
    // whole count against the step limit, before the path was replaced, so
    // this only counts them.
    it.charge_probed_steps((segments / 1024) as u64);
    Ok(())
}

/// `reversepath` (#1266), under the limits as `flattenpath` is: the copy is
/// held against the heap cap first, the probe is looked at as it is written,
/// and a step is charged per 1024 segments.
fn reversepath(it: &mut Interp) -> Result<(), PsError> {
    let probe = it.limit_probe();
    let segments = it.gfx.reverse_path(&probe)?;
    it.charge_probed_steps((segments / 1024) as u64);
    Ok(())
}

/// A marking operator that has to wait for the current pattern's
/// `PaintProc` (#1341): starts it and returns `true`, and the operator
/// runs again after, with its operands untouched.
pub(super) fn wait_for_pattern(
    it: &mut Interp,
    name: &'static str,
    func: crate::object::OpFn,
) -> Result<bool, PsError> {
    it.pattern_gate(crate::object::Operator { name, func })
}

fn fill(it: &mut Interp) -> Result<(), PsError> {
    if wait_for_pattern(it, "fill", fill)? {
        return Ok(());
    }
    fill_common(it, FillRule::Winding)
}

fn eofill(it: &mut Interp) -> Result<(), PsError> {
    if wait_for_pattern(it, "eofill", eofill)? {
        return Ok(());
    }
    fill_common(it, FillRule::EvenOdd)
}

/// `fill`/`eofill` under the limits (#1188): the rasteriser looks at them
/// as it goes, and its work is charged a step per 1024 units, as `arc`
/// charges its segments. An ordinary fill is not charged. The rasteriser
/// holds the whole work against the step limit before anything is painted,
/// so this only counts it.
pub(super) fn fill_common(it: &mut Interp, rule: FillRule) -> Result<(), PsError> {
    let probe = it.limit_probe();
    let work = it.gfx.fill_limited(rule, &probe)?;
    it.charge_probed_steps(work / 1024);
    Ok(())
}

fn stroke(it: &mut Interp) -> Result<(), PsError> {
    if wait_for_pattern(it, "stroke", stroke)? {
        return Ok(());
    }
    // Under the limits for a shading pattern's layer (#1298), whose work is
    // held against the step limit before anything is painted.
    let probe = it.limit_probe();
    let work = it.gfx.stroke_limited(&probe)?;
    it.charge_probed_steps(work / 1024);
    Ok(())
}

/// `strokepath` -- replace the current path with the outline `stroke`
/// would paint. No error on an empty path (gs-pinned).
fn strokepath(it: &mut Interp) -> Result<(), PsError> {
    // Under the limits (#1224, #1264): the walks that drop zero-length
    // segments are charged a step per 1024 segments, the stroker's work is
    // priced before it runs, and a stop leaves the path.
    let probe = it.limit_probe();
    let work = it.gfx.stroke_path_limited(&probe)?;
    it.charge_probed_steps(work / 1024);
    Ok(())
}

fn erasepage(it: &mut Interp) -> Result<(), PsError> {
    it.gfx.erase();
    Ok(())
}

/// showpage snapshots the finished page and resets the graphics state
/// (full initgraphics — pinned against gs: CTM, color, width all
/// reset). The erase is lazy: the image stays on the canvas until the
/// next painting op, so single-page programs keep their picture and
/// the window keeps showing it — resolving the Stage 2 deviation
/// without defeating the point of watching.
fn showpage(it: &mut Interp) -> Result<(), PsError> {
    // Buffered disk files go out with each page (issue #762); a failure is
    // kept on the file and reported by its own `closefile`.
    let _ = it.flush_files();
    it.gfx.showpage();
    it.gfx.init_graphics();
    it.gfx.dirty = true;
    Ok(())
}

/// Level 1 copypage: emit the page, keep canvas and graphics state.
fn copypage(it: &mut Interp) -> Result<(), PsError> {
    it.gfx.copypage();
    Ok(())
}

/// Level 1 nulldevice (#739): install a device that discards all marking.
/// `gsave nulldevice ... grestore` is the idiom; the flag is graphics state.
fn nulldevice(it: &mut Interp) -> Result<(), PsError> {
    it.gfx.nulldevice();
    Ok(())
}

fn initgraphics(it: &mut Interp) -> Result<(), PsError> {
    it.gfx.init_graphics();
    Ok(())
}

fn gsave(it: &mut Interp) -> Result<(), PsError> {
    it.gfx.gsave();
    Ok(())
}

/// Pop to the innermost save's boundary (the state stays available for
/// that save's restore), or to the bottom when no save is live.
fn grestoreall(it: &mut Interp) -> Result<(), PsError> {
    it.do_grestoreall();
    it.device_restore_result()?;
    Ok(())
}

/// `- gstate gstate`: a new gstate object holding a copy of the current
/// graphics state (path, CTM, colour, font, clip and the rest). The
/// copy is cheap: the clip mask and its chain are shared `Rc`s, so the
/// cost is the current path's length, not the page's pixel count.
fn gstate(it: &mut Interp) -> Result<(), PsError> {
    let g = it.gfx.state().clone();
    it.push(Object::lit(Value::GState(std::rc::Rc::new(
        std::cell::RefCell::new(g),
    ))));
    Ok(())
}

/// `gstate currentgstate gstate`: overwrite the operand's contents with
/// the current graphics state and push it back (the same object, so
/// `eq` still holds). Journaled, so `restore` undoes it.
fn currentgstate(it: &mut Interp) -> Result<(), PsError> {
    let obj = it.pop()?;
    let Value::GState(g) = &obj.value else {
        it.push(obj);
        return Err(PsError::Typecheck);
    };
    let g = g.clone();
    it.journal_gstate(&g);
    *g.borrow_mut() = it.gfx.state().clone();
    it.push(obj);
    Ok(())
}

/// `gstate setgstate -`: replace the current graphics state with a copy
/// of the operand's. The gsave stack is untouched (PLRM), so a later
/// `grestore` still pops to whatever was saved before. The clip comes
/// back exactly: the same mask and chain `Rc`s that were in force when
/// the gstate was taken, nested and `eoclip` links included.
fn setgstate(it: &mut Interp) -> Result<(), PsError> {
    let obj = it.pop()?;
    let Value::GState(g) = &obj.value else {
        it.push(obj);
        return Err(PsError::Typecheck);
    };
    *it.gfx.state_mut() = g.borrow().clone();
    // A gstate made under another page device brings it back (#909).
    it.gfx.sync_device();
    it.after_device_change();
    it.device_restore_result()?;
    Ok(())
}

/// `gstate .sameclip bool` (pscat extension, #488; not a PLRM operator
/// and absent from Ghostscript): true when the clip in force is the very
/// clip the gstate holds -- both none, or the same clip chain. Identity,
/// not geometry: `gsave`/`grestore`, `setgstate` and `save`/`restore`
/// keep it; any `clip`, `eoclip`, `rectclip` or `initclip` after a clip
/// breaks it, even one with an identical path. `lib/drykit.ps` uses it
/// to see a `grestore` it has no shadow for (a bound wrapper's).
fn sameclip(it: &mut Interp) -> Result<(), PsError> {
    let obj = it.pop()?;
    let Value::GState(g) = &obj.value else {
        it.push(obj);
        return Err(PsError::Typecheck);
    };
    let same = it.gfx.state().same_clip(&g.borrow());
    // A paint recording (#1738) cannot replay a choice made by comparing
    // its clip with a gstate from before it.
    it.gfx.recording_sameclip(&g.borrow());
    it.push(Object::bool(same));
    Ok(())
}

/// Pop the newest `gsave`. At a `save` boundary the state the `save`
/// took comes back without a pop; at the bottom of the stack, the job's
/// initial state (Ghostscript's behaviour, #505).
fn grestore(it: &mut Interp) -> Result<(), PsError> {
    it.do_grestore();
    it.device_restore_result()?;
    Ok(())
}

fn setgray(it: &mut Interp) -> Result<(), PsError> {
    let g = it.pop_f64()?;
    it.gfx.set_rgb(g, g, g);
    // The color operators select their color space implicitly, per the
    // PLRM — the image dict form reads it for its component count.
    it.gfx.set_colorspace(crate::gfx::ColorSpace::Gray);
    Ok(())
}

fn setrgbcolor(it: &mut Interp) -> Result<(), PsError> {
    let b = it.pop_f64()?;
    let g = it.pop_f64()?;
    let r = it.pop_f64()?;
    it.gfx.set_rgb(r, g, b);
    it.gfx.set_colorspace(crate::gfx::ColorSpace::Rgb);
    Ok(())
}

/// Flatness is a curve-approximation hint; we store it (clamped to
/// the PLRM's 0.2..100) and let tiny-skia flatten as it pleases.
fn setflat(it: &mut Interp) -> Result<(), PsError> {
    let f = it.pop_f64()?;
    it.gfx.state_mut().flatness = f.clamp(0.2, 100.0);
    Ok(())
}

fn currentflat(it: &mut Interp) -> Result<(), PsError> {
    let f = it.gfx.state().flatness;
    it.push(Object::real(f));
    Ok(())
}

fn setlinewidth(it: &mut Interp) -> Result<(), PsError> {
    let w = it.pop_f64()?;
    it.gfx.set_line_width(w);
    Ok(())
}

/// `num setalpha -` -- fill/stroke opacity, 0 (invisible) to 1
/// (opaque). **A pscat extension, not a PLRM operator**: real
/// Ghostscript exposes no PostScript-callable alpha operator at all
/// (tested in issue #46's spike, `docs/dev/design/WATERCOLOR.md`), so a program
/// that calls this will not render the same way under plain `gs
/// file.ps`. `lib/paintkit.ps`'s watercolor section probes for it with
/// `systemdict /setalpha known` and falls back to flattening each wash
/// against white when it's absent.
///
/// Clamped rather than range-checked, matching how the color operators
/// here already treat out-of-range components. Snapshotted by
/// `gsave`/`grestore` and reset by `initgraphics`, like every other
/// paint attribute. Reaches `fill`, `stroke`, shown text, `shfill` and, since
/// #766, `image`/`imagemask`/`colorimage` (see `GraphicsState::alpha`).
fn setalpha(it: &mut Interp) -> Result<(), PsError> {
    let a = it.pop_f64()?;
    it.gfx.state_mut().alpha = a.clamp(0.0, 1.0) as f32;
    Ok(())
}

fn currentalpha(it: &mut Interp) -> Result<(), PsError> {
    let a = it.gfx.state().alpha;
    it.push(Object::real(a as f64));
    Ok(())
}

/// `name setblendmode -` -- `/Normal` (source-over, the default) or
/// `/Multiply`. Another pscat extension (issue #47), with the same
/// Ghostscript caveat as `setalpha`.
///
/// An unrecognized name is a `rangecheck`, deliberately: silently
/// falling back to /Normal would let a typo diverge from what the
/// program asked for with no signal at all, the same reasoning
/// `lib/paintkit.ps`'s `pkribbon` uses to reject an unknown cap style
/// rather than defaulting it.
fn setblendmode(it: &mut Interp) -> Result<(), PsError> {
    let obj = it.pop()?;
    let Value::Name(n) = &obj.value else {
        return Err(PsError::Typecheck);
    };
    let mode = crate::gfx::BlendMode::from_ps_name(n).ok_or(PsError::Rangecheck)?;
    it.gfx.state_mut().blend = mode;
    Ok(())
}

fn currentblendmode(it: &mut Interp) -> Result<(), PsError> {
    let name = it.gfx.state().blend.as_ps_name();
    it.push(Object::name(name));
    Ok(())
}

/// `dict begingroup -` -- open a transparency group (#1406): marks from
/// here to the matching `endgroup` are drawn as one layer, which then
/// composites onto the page with `currentalpha` times `/Alpha` and with
/// `/Blend` (else `currentblendmode`), as a PDF transparency group XObject
/// does. Inside, alpha starts at 1 and the blend at `/Normal`. A pscat
/// extension: gs 10.x has `.begintransparencygroup` but no PostScript
/// program can use it (`unregistered`, and no `.endtransparencygroup`).
///
/// `/Alpha` is clamped as `setalpha` clamps; `/Blend` takes the names
/// `setblendmode` takes, anything else `rangecheck`. Other keys are
/// ignored. See `notes/1406-transparency-groups.md`.
fn begingroup(it: &mut Interp) -> Result<(), PsError> {
    let obj = it.pop()?;
    let Value::Dict(d) = &obj.value else {
        return Err(PsError::Typecheck);
    };
    let (alpha, blend) = {
        let d = d.borrow();
        let alpha = match d.get("Alpha").map(|o| o.value) {
            None => None,
            Some(Value::Integer(n)) => Some((n as f64).clamp(0.0, 1.0) as f32),
            Some(Value::Real(r)) => Some(r.clamp(0.0, 1.0) as f32),
            Some(_) => return Err(PsError::Typecheck),
        };
        let blend = match d.get("Blend").map(|o| o.value) {
            None => None,
            Some(Value::Name(n)) => {
                Some(crate::gfx::BlendMode::from_ps_name(&n).ok_or(PsError::Rangecheck)?)
            }
            Some(_) => return Err(PsError::Typecheck),
        };
        (alpha, blend)
    };
    let probe = it.limit_probe();
    let work = it.gfx.begin_group(alpha, blend, &probe)?;
    it.charge_probed_steps(work / 1024);
    Ok(())
}

/// `- endgroup -` -- close the innermost transparency group opened at this
/// level (the page, or the running pattern `PaintProc`) and composite it;
/// the graphics state comes back to the one `begingroup` had. With no group
/// open there it does nothing, as `grestore` with nothing saved does.
fn endgroup(it: &mut Interp) -> Result<(), PsError> {
    // The composite looks at the limits as it goes; the group is closed
    // whatever it meets, and its work is charged either way.
    let probe = it.limit_probe();
    let (work, met) = it.gfx.end_group(&probe);
    it.charge_probed_steps(work / 1024);
    met
}

fn setlinecap(it: &mut Interp) -> Result<(), PsError> {
    let n = it.pop_int()?;
    it.gfx.set_line_cap(n)
}

fn setlinejoin(it: &mut Interp) -> Result<(), PsError> {
    let n = it.pop_int()?;
    it.gfx.set_line_join(n)
}

fn setmiterlimit(it: &mut Interp) -> Result<(), PsError> {
    let limit = it.pop_f64()?;
    it.gfx.set_miter_limit(limit)
}

fn currentlinecap(it: &mut Interp) -> Result<(), PsError> {
    it.push(Object::int(it.gfx.line_cap()));
    Ok(())
}

fn currentlinejoin(it: &mut Interp) -> Result<(), PsError> {
    it.push(Object::int(it.gfx.line_join()));
    Ok(())
}

/// The miter limit is held as `f32`, so it reads back as the shortest
/// decimal of that `f32` (`3.3 setmiterlimit currentmiterlimit` is `3.3`).
fn currentmiterlimit(it: &mut Interp) -> Result<(), PsError> {
    it.push(Object::real(f32_readback(it.gfx.miter_limit())));
    Ok(())
}

/// `bool setstrokeadjust -` (#513). The flag is stored and read back, and
/// saved by `gsave`; it does not change how pscat strokes.
fn setstrokeadjust(it: &mut Interp) -> Result<(), PsError> {
    let obj = it.pop()?;
    let Value::Boolean(b) = obj.value else {
        return Err(PsError::Typecheck);
    };
    it.gfx.state_mut().stroke_adjust = b;
    Ok(())
}

fn currentstrokeadjust(it: &mut Interp) -> Result<(), PsError> {
    let b = it.gfx.state().stroke_adjust;
    it.push(Object::bool(b));
    Ok(())
}

/// `bool setoverprint -` (#1270). Stored, read back and carried by `gsave`,
/// `grestore` and gstates; pscat paints no separations, so nothing overprints.
/// A non-boolean is `typecheck` with the operand left, as in gs.
fn setoverprint(it: &mut Interp) -> Result<(), PsError> {
    let obj = it.pop()?;
    let Value::Boolean(b) = obj.value else {
        return Err(PsError::Typecheck);
    };
    it.gfx.state_mut().overprint = b;
    Ok(())
}

fn currentoverprint(it: &mut Interp) -> Result<(), PsError> {
    let b = it.gfx.state().overprint;
    it.push(Object::bool(b));
    Ok(())
}

/// `number setsmoothness -` (#1270). The value is clamped to 0..1 as gs
/// clamps it (`2 setsmoothness currentsmoothness` is `1.0`, `-1` is `0.0`),
/// held as `f32` and read back as that `f32`'s shortest decimal, as the
/// miter limit is. Stored only: the rasteriser does not use it.
fn setsmoothness(it: &mut Interp) -> Result<(), PsError> {
    let s = it.pop_f64()?;
    it.gfx.state_mut().smoothness = s.clamp(0.0, 1.0) as f32;
    Ok(())
}

fn currentsmoothness(it: &mut Interp) -> Result<(), PsError> {
    let s = it.gfx.state().smoothness;
    it.push(Object::real(f32_readback(f64::from(s))));
    Ok(())
}

fn setdash(it: &mut Interp) -> Result<(), PsError> {
    let phase = it.pop_f64()?;
    let obj = it.pop()?;
    let Value::Array(a) = &obj.value else {
        return Err(PsError::Typecheck);
    };
    let mut pattern = Vec::with_capacity(a.len());
    for i in 0..a.len() {
        match a.get(i).as_ref().map(|o| &o.value) {
            Some(Value::Integer(n)) => pattern.push(*n as f64),
            Some(Value::Real(r)) => pattern.push(*r),
            _ => return Err(PsError::Typecheck),
        }
    }
    it.gfx.set_dash(pattern, phase)
}

fn currentdash(it: &mut Interp) -> Result<(), PsError> {
    let (pattern, phase) = it.gfx.current_dash();
    it.push(Object::array(
        pattern.into_iter().map(Object::real).collect(),
    ));
    it.push(Object::real(phase));
    Ok(())
}

fn sethsbcolor(it: &mut Interp) -> Result<(), PsError> {
    let b = it.pop_f64()?;
    let s = it.pop_f64()?;
    let h = it.pop_f64()?;
    it.gfx.set_hsb(h, s, b);
    // sethsbcolor sets DeviceRGB like setrgbcolor (PLRM), which also
    // leaves a pattern space (#1038).
    it.gfx.set_colorspace(crate::gfx::ColorSpace::Rgb);
    Ok(())
}

fn currenthsbcolor(it: &mut Interp) -> Result<(), PsError> {
    let (h, s, b) = if it.gfx.colorspace().reads_black() {
        (0.0, 0.0, 0.0)
    } else {
        it.gfx.hsb()
    };
    it.push(Object::real(f32_readback(h)));
    it.push(Object::real(f32_readback(s)));
    it.push(Object::real(f32_readback(b)));
    Ok(())
}

fn setcmykcolor(it: &mut Interp) -> Result<(), PsError> {
    let k = it.pop_f64()?;
    let y = it.pop_f64()?;
    let m = it.pop_f64()?;
    let c = it.pop_f64()?;
    it.gfx.set_cmyk(c, m, y, k);
    it.gfx.set_colorspace(crate::gfx::ColorSpace::Cmyk);
    Ok(())
}

fn currentcmykcolor(it: &mut Interp) -> Result<(), PsError> {
    // A paint recording (#1738): the answer goes through black generation
    // and undercolor removal, and the space.
    it.gfx.note_cmyk_read();
    it.gfx.note_colour_space_read();
    let cmyk = if it.gfx.colorspace().reads_black() {
        [0.0, 0.0, 0.0, 1.0]
    } else {
        it.gfx.cmyk()
    };
    for v in cmyk {
        it.push(Object::real(f32_readback(v)));
    }
    Ok(())
}

fn currentrgbcolor(it: &mut Interp) -> Result<(), PsError> {
    // Rounded like `currentgray` (#515), so `0.3 0.6 0.9 setrgbcolor
    // currentrgbcolor` reads back `0.3 0.6 0.9` as gs prints it, not the
    // widened f32s.
    // Black in a CIE-based space (#1698), as gs reads it back.
    let (r, g, b) = if it.gfx.colorspace().reads_black() {
        (0.0, 0.0, 0.0)
    } else {
        it.gfx.rgb()
    };
    it.push(Object::real(f32_readback(r)));
    it.push(Object::real(f32_readback(g)));
    it.push(Object::real(f32_readback(b)));
    Ok(())
}

fn currentgray(it: &mut Interp) -> Result<(), PsError> {
    let g = if it.gfx.colorspace().reads_black() {
        0.0
    } else {
        it.gfx.gray()
    };
    it.push(Object::real(f32_readback(g)));
    Ok(())
}

/// A colour component as `currentgray`, `currentrgbcolor` (#515) and
/// `currenthsbcolor` report it (#505), and the other readbacks of values held in `f32` (the CMYK
/// components, `currentmiterlimit`: #513).
/// The colour is held in `f32`, and Ghostscript's reals are `f32` too, so
/// the value is rounded to `f32` and then read back as the `f64` nearest
/// that `f32`'s shortest decimal: `0.3 setgray currentgray` gives `0.3`
/// (not the widened `0.30000001192092896`) and the gray of a 50% gray RGB
/// gives `0.5` (not the `0.49999999999999994` that `0.3r + 0.59g + 0.11b`
/// sums to in `f64`), as gs prints. Setting the value again lands on the
/// same `f32`, so a read-then-set round trip still changes nothing.
pub(super) fn f32_readback(x: f64) -> f64 {
    (x as f32).to_string().parse().unwrap_or(x)
}

fn currentlinewidth(it: &mut Interp) -> Result<(), PsError> {
    let w = it.gfx.line_width();
    it.push(Object::real(w));
    Ok(())
}

/// The rect operand forms shared by rectfill/rectstroke/rectclip:
/// `x y width height`, or a list of 4n numbers (each quad one rectangle;
/// empty allowed, other counts typecheck — gs-pinned), given as an array
/// or as an encoded number string (PLRM 3.14.5, #1192; `crate::numstring`).
/// gs's order: the type, then a string's header (`typecheck`/`rangecheck`),
/// then the count, then the values (a non-number or a non-finite real).
fn pop_rects(it: &mut Interp) -> Result<Vec<[f64; 4]>, PsError> {
    let top = it.pop()?;
    match &top.value {
        Value::Integer(n) => {
            let h = *n as f64;
            pop_rect_under_height(it, h)
        }
        Value::Real(h) => {
            let h = *h;
            pop_rect_under_height(it, h)
        }
        _ => {
            let list = crate::numstring::NumOperand::of(&top)?;
            if list.len() % 4 != 0 {
                return Err(PsError::Typecheck);
            }
            let nums = list.into_numbers()?;
            Ok(nums.as_chunks::<4>().0.to_vec())
        }
    }
}

fn pop_rect_under_height(it: &mut Interp, h: f64) -> Result<Vec<[f64; 4]>, PsError> {
    let w = it.pop_f64()?;
    let (x, y) = pop_xy(it)?;
    Ok(vec![[x, y, w, h]])
}

/// [`Gfx::rects_in_box`] with its work charged: a step per 256 rectangles.
fn gate_rects(it: &mut Interp, rects: &[[f64; 4]], always: bool) -> Result<bool, PsError> {
    let probe = it.limit_probe();
    let mut scanned = 0;
    let boxed = it.gfx.rects_in_box(rects, always, &probe, &mut scanned);
    // What was scanned is charged on every path out, a refusal and a caught
    // `rangecheck` included.
    it.charge_probed_steps(scanned / 256);
    boxed
}

fn append_rects(it: &mut Interp, rects: &[[f64; 4]]) -> Result<(), PsError> {
    for &[x, y, w, h] in rects {
        it.gfx.moveto(x, y);
        it.gfx.lineto(x + w, y)?;
        it.gfx.lineto(x + w, y + h)?;
        it.gfx.lineto(x, y + h)?;
        it.gfx.closepath();
    }
    Ok(())
}

/// `x y w h rectfill` / `numarray rectfill` — paint inside an implicit
/// gsave: current path and graphics state untouched (gs-pinned).
fn rectfill(it: &mut Interp) -> Result<(), PsError> {
    if wait_for_pattern(it, "rectfill", rectfill)? {
        return Ok(());
    }
    let rects = pop_rects(it)?;
    // Under a CTM that is not rectilinear gs takes an empty path to build the
    // rectangles on, and a `setbbox` box applies (#1264).
    let boxed = gate_rects(it, &rects, false)?;
    let probe = it.limit_probe();
    it.gfx.gsave();
    it.gfx.newpath();
    let built = append_rects(it, &rects);
    let mut work = Ok(0);
    if built.is_ok() {
        // Under the limits like `fill` (#1188): a numarray can hold
        // millions of rectangles.
        work = it.gfx.fill_limited(FillRule::Winding, &probe);
    }
    it.gfx.grestore();
    built?;
    it.charge_probed_steps(work? / 1024);
    if boxed {
        it.gfx.forget_bbox();
    }
    Ok(())
}

/// `x y w h rectstroke` / `numarray rectstroke`, optionally with a
/// matrix on top. gs pin: a 6-element array in top position is always
/// the matrix, never a rect list; any other array is rects.
fn rectstroke(it: &mut Interp) -> Result<(), PsError> {
    if wait_for_pattern(it, "rectstroke", rectstroke)? {
        return Ok(());
    }
    let top = it.pop()?;
    let matrix = if matches!(&top.value, Value::Array(a) if a.len() == 6) {
        Some(super::matrix::read_matrix(&top)?)
    } else {
        it.push(top);
        None
    };
    let rects = pop_rects(it)?;
    // gs builds the rectangles on an empty current path itself, and a
    // `setbbox` box applies to them (#1264), except in the form with a matrix.
    let boxed = matrix.is_none() && gate_rects(it, &rects, true)?;
    it.gfx.gsave();
    it.gfx.newpath();
    let built = append_rects(it, &rects);
    if built.is_ok() {
        // The matrix concats *after* the path is built: it shapes the
        // pen, not the rectangles (the PLRM's gsave…concat…stroke form).
        if let Some(m) = matrix {
            it.gfx.concat_ctm(m);
        }
        let probe = it.limit_probe();
        match it.gfx.stroke_limited(&probe) {
            Ok(work) => it.charge_probed_steps(work / 1024),
            Err(e) => {
                it.gfx.grestore();
                return Err(e);
            }
        }
    }
    it.gfx.grestore();
    if boxed && built.is_ok() {
        it.gfx.forget_bbox();
    }
    built
}

/// `x y w h rectclip` / `numarray rectclip` — intersect the clip and
/// leave the current path empty (gs-pinned; an empty rect list clips
/// everything away, also pinned).
fn rectclip(it: &mut Interp) -> Result<(), PsError> {
    let mut rects = pop_rects(it)?;
    // gs lists a zero-area clip (a point or a line) from the rectangle with
    // a non-negative width: `10 20 -5 0 rectclip` starts at `5 20`. A
    // negative height is kept as given, and so is any rectangle with area
    // (#1197, gs 10.07.1).
    for r in &mut rects {
        if (r[2] == 0.0 || r[3] == 0.0) && r[2] < 0.0 {
            r[0] += r[2];
            r[2] = -r[2];
        }
    }
    // The rectangles are built in the current path, which `rectclip` leaves
    // empty. Any error (a limit refusing the clip included, #1219) puts the
    // program's own path back: a refused operator changes nothing.
    let saved = std::mem::take(&mut it.gfx.state_mut().path);
    let done = append_rects(it, &rects).and_then(|()| clip_common(it, FillRule::Winding));
    match done {
        Ok(()) => it.gfx.newpath(),
        Err(e) => {
            it.gfx.state_mut().path = saved;
            return Err(e);
        }
    }
    Ok(())
}

/// `form execform -` (#1271): paint a form, as the PLRM and Ghostscript do.
/// Inside a `gsave` it concatenates the form's `/Matrix`, clips to its
/// `/BBox` (as `rectclip`) and runs its `/PaintProc` with the form
/// dictionary on the operand stack; the `grestore` comes when the PaintProc
/// has returned or been unwound ([`Interp::begin_form`]).
///
/// The checks run in Ghostscript's order (`.execform1`): `/FormType`
/// (1, or 1.0), `/Matrix` (six numbers), `/BBox` (four numbers), then
/// `/PaintProc` (any object: it is `exec`ed), and a form with no
/// `/Implementation` is given a null one, which the PLRM reserves for the
/// implementation. An error raised by any of them leaves the operands and
/// the graphics state as they were; so does one in the PaintProc.
fn execform(it: &mut Interp) -> Result<(), PsError> {
    let top = it
        .operand_stack()
        .last()
        .ok_or(PsError::StackUnderflow)?
        .clone();
    let Value::Dict(d) = &top.value else {
        return Err(PsError::Typecheck);
    };
    let below = it.operand_stack().len() - 1;
    let form_type = d.borrow().get("FormType");
    let one = match form_type.as_ref().map(|o| &o.value) {
        Some(Value::Integer(1)) => true,
        Some(Value::Real(r)) => *r == 1.0,
        _ => false,
    };
    if !one {
        return Err(PsError::Undefined("FormType".to_string()));
    }
    // Everything that can be refused for room or limits comes first, as one
    // question: a refused `execform` allocates nothing and changes nothing,
    // not even the form.
    let snapshot_slots = if d.borrow().get("Implementation").is_none() {
        it.dict_snapshot_slots(d)
    } else {
        0
    };
    it.form_preflight(snapshot_slots)?;
    it.gfx.gsave();
    match form_setup(it, d, below) {
        Ok(paintproc) => it.begin_form(top, paintproc),
        Err(e) => {
            it.do_grestore();
            Err(e)
        }
    }
}

/// The steps of `execform` that change the graphics state or the form, up
/// to the PaintProc, and the PaintProc.
fn form_setup(
    it: &mut Interp,
    d: &std::rc::Rc<std::cell::RefCell<Dict>>,
    below: usize,
) -> Result<Object, PsError> {
    let get = |key: &str| {
        d.borrow()
            .get(key)
            .ok_or_else(|| PsError::Undefined(key.to_string()))
    };
    let matrix = crate::ops::matrix::read_matrix(&get("Matrix")?)?;
    it.gfx.concat_ctm(matrix);
    form_clip(it, &get("BBox")?, below)?;
    let paintproc = get("PaintProc")?;
    match d.borrow().get("Implementation") {
        None => {}
        Some(o) if matches!(o.value, Value::Null) => return Ok(paintproc),
        // A form with an implementation of its own: gs looks for a cached
        // form in it. Nothing here makes one.
        Some(o) if matches!(o.value, Value::Dict(_)) => {
            return Err(PsError::Undefined("FormID".to_string()));
        }
        Some(_) => return Err(PsError::Typecheck),
    }
    // The PLRM's private `/Implementation`, put even in a read-only form.
    // The journal's copy of the dictionary was asked for in the preflight.
    it.journal_dict(d);
    d.borrow_mut()
        .put("Implementation".into(), Object::lit(Value::Null));
    Ok(paintproc)
}

/// Clip to the `/BBox` as gs does: `aload pop exch 3 index sub exch 2 index
/// sub rectclip`, so `[llx lly urx ury]` is the rectangle `llx lly
/// (urx-llx) (ury-lly)`. Gs runs that on whatever the array holds, which is
/// four numbers or an error: a non-array is `typecheck`; an array of two,
/// three or more than four is `typecheck` (it reaches the form dictionary or
/// the CTM); one of none or one runs out of operands (`stackunderflow`) when
/// the stack has fewer than four under the `3 index`, `typecheck` otherwise.
fn form_clip(it: &mut Interp, bbox: &Object, below: usize) -> Result<(), PsError> {
    let Value::Array(a) = &bbox.value else {
        return Err(PsError::Typecheck);
    };
    if a.len() != 4 {
        return Err(if a.len() < 2 && below + 2 + a.len() < 4 {
            PsError::StackUnderflow
        } else {
            PsError::Typecheck
        });
    }
    let mut v = [0.0f64; 4];
    for (i, slot) in v.iter_mut().enumerate() {
        *slot = match a.get(i).map(|o| o.value) {
            Some(Value::Integer(n)) => n as f64,
            Some(Value::Real(r)) => r,
            _ => return Err(PsError::Typecheck),
        };
    }
    let [llx, lly, urx, ury] = v;
    for n in [llx, lly, urx - llx, ury - lly] {
        it.push(Object::real(n));
    }
    rectclip(it)
}

fn clip(it: &mut Interp) -> Result<(), PsError> {
    clip_common(it, FillRule::Winding)
}

fn eoclip(it: &mut Interp) -> Result<(), PsError> {
    clip_common(it, FillRule::EvenOdd)
}

/// `clip`/`eoclip`/`rectclip` under the limits (#1219): a clip of very many
/// curves is rasterised where the limits are looked at, and its work is
/// charged a step per 1024 units, as `fill`'s is. A refused clip leaves the
/// clip and the path as they were.
fn clip_common(it: &mut Interp, rule: FillRule) -> Result<(), PsError> {
    let probe = it.limit_probe();
    let work = it.gfx.clip_limited(rule, &probe)?;
    it.charge_probed_steps(work / 1024);
    Ok(())
}

fn clippath(it: &mut Interp) -> Result<(), PsError> {
    it.gfx.set_path_to_clip();
    Ok(())
}

fn initclip(it: &mut Interp) -> Result<(), PsError> {
    it.gfx.initclip();
    Ok(())
}

/// `- clipsave -` (Level 3, #494): save the clip in force on this `gsave`
/// level's clip stack.
fn clipsave(it: &mut Interp) -> Result<(), PsError> {
    it.gfx.clipsave();
    Ok(())
}

/// `- cliprestore -` (Level 3, #494): put back the clip the newest
/// `clipsave` at this `gsave` level saved; with none, the clip the level
/// started with (no clip at the top level). Semantics pinned against
/// Ghostscript 10.07.1 (`notes/494-clipsave-cliprestore.md`).
fn cliprestore(it: &mut Interp) -> Result<(), PsError> {
    it.do_cliprestore()
}

fn pathbbox(it: &mut Interp) -> Result<(), PsError> {
    let (lx, ly, ux, uy) = it.gfx.path_bbox()?;
    it.push(Object::real(lx));
    it.push(Object::real(ly));
    it.push(Object::real(ux));
    it.push(Object::real(uy));
    Ok(())
}

fn translate(it: &mut Interp) -> Result<(), PsError> {
    let (tx, ty) = pop_xy(it)?;
    it.gfx
        .concat_ctm(Transform::from_translate(tx as f32, ty as f32));
    Ok(())
}

fn scale(it: &mut Interp) -> Result<(), PsError> {
    let (sx, sy) = pop_xy(it)?;
    it.gfx
        .concat_ctm(Transform::from_scale(sx as f32, sy as f32));
    Ok(())
}

fn rotate(it: &mut Interp) -> Result<(), PsError> {
    let angle = it.pop_f64()?;
    it.gfx.concat_ctm(crate::fmath::rotation(angle as f32));
    Ok(())
}
