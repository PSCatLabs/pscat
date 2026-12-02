//! Screens and halftone dictionaries (`setscreen`, `setcolorscreen`,
//! `sethalftone` and their readbacks, #1268).
//!
//! The screen is part of the device, and pscat's output is contone RGB. On
//! Ghostscript 10.07.1's `png16m` a screen changes no pixel (a gray ramp is
//! byte-identical under any screen, halftone dictionary or halftone
//! `/TransferFunction`), so pscat does the same: these operators accept a
//! screen, validate it as gs does, hold it in the graphics state and read it
//! back, and nothing paints through it. The `--halftone` render mode is a
//! separate post-pass with one fixed screen (`src/halftone.rs`); it does not
//! read these.
//!
//! What gs checks, and so what is checked here (probed on 10.07.1, pinned in
//! `tests/screens.rs`):
//!
//! - the operands and the dictionary's entries for type and range, with the
//!   errors gs gives (`typecheck`, `rangecheck`, `undefined` for a missing
//!   entry);
//! - each spot function, by *calling* it: x and y in -1..1 on the stack, one
//!   result that is a number in -1..1. gs calls it once per pixel of the
//!   screen's cell, a count that depends on its device; pscat calls it on a
//!   grid of `n x n` points, `n` = the cell's width in device pixels clamped to
//!   1..=32, strictly inside (-1, 1), so at most 1024 calls a spot function.
//!   The results are not kept: nothing reads them. The calls are ordinary
//!   procedure calls on the execution stack (`PostOp::Screen`), so the step
//!   and time limits charge and poll them, and a program's `--max-steps`
//!   stops a spot function that runs long.
//!
//! Nothing is installed until every spot function has run, so a failed call
//! leaves the screen in force as it was.

use std::cell::RefCell;
use std::rc::Rc;

use crate::error::PsError;
use crate::file::FileHandle;
use crate::interp::Interp;
use crate::object::{Dict, Object, Value};

/// The lowest frequency (lines per inch) gs accepts: below it a screen's cell
/// is larger than its device can hold and gs says `rangecheck`. gs's own cut
/// depends on the device's resolution (0.1 at 72 dpi, a little more at 300);
/// pscat takes the 72 dpi one for every resolution.
pub(crate) const MIN_FREQUENCY: f64 = 0.1;

/// The widest a sampled cell is, in points of the grid.
const MAX_GRID: usize = 32;

/// The most threshold bytes a type 6 or 16 dictionary may name.
const MAX_THRESHOLD_BYTES: usize = 1 << 26;

/// The most a threshold array may be wide or high (gs: `rangecheck` above).
const MAX_DIM: i64 = 65535;

/// A screen as the program gave it: frequency, angle and spot function.
#[derive(Clone)]
pub(crate) struct ScreenParams {
    pub(crate) freq: Object,
    pub(crate) angle: Object,
    pub(crate) spot: Object,
}

/// What `GraphicsState` holds for a screen: the halftone dictionary the
/// readback gives and, for the Level 1 forms, the four screens
/// `currentscreen` and `currentcolorscreen` read back.
pub(crate) struct Halftone {
    /// What `currenthalftone` returns.
    dict: Object,
    /// Whether it is returned as a fresh copy each time (the dictionary a
    /// `setscreen` or `setcolorscreen` made) or as the program's own
    /// dictionary (`sethalftone`: gs hands back the very object).
    fresh: bool,
    /// Red, green, blue and gray, for a type 1 or the type 2 a
    /// `setcolorscreen` made. A halftone of any other kind reads back to
    /// `currentscreen` as `60 0 <dict>`, as in gs.
    screens: Option<[ScreenParams; 4]>,
}

impl Halftone {
    fn new(dict: Object, fresh: bool, screens: Option<[ScreenParams; 4]>) -> Self {
        Halftone {
            dict,
            fresh,
            screens,
        }
    }

    /// The dictionary `currenthalftone` pushes.
    pub(crate) fn readback(&self) -> Object {
        if self.fresh {
            copy_dict(&self.dict)
        } else {
            self.dict.clone()
        }
    }

    /// Red, green, blue, gray, when the screen is one `currentscreen` reads
    /// as numbers.
    pub(crate) fn screens(&self) -> Option<&[ScreenParams; 4]> {
        self.screens.as_ref()
    }
}

/// A one-level copy of a dictionary (the dictionaries copied here are
/// small and flat).
fn copy_dict(o: &Object) -> Object {
    let Value::Dict(d) = &o.value else {
        return o.clone();
    };
    let mut copy = Dict::new();
    for (k, v) in d.borrow().pairs() {
        // A key that was in a dictionary is a valid key.
        let _ = copy.put_obj(&k, v);
    }
    Object::lit(Value::Dict(Rc::new(RefCell::new(copy))))
}

/// The device's default screen for a resolution in dots per inch (gs 10.07.1,
/// probed from 36 to 2400 dpi): a 16 by 16 cell at 0 degrees below 150 dpi,
/// then a 45 degree line screen that climbs with the resolution.
pub(crate) fn default_frequency_angle(dpi: f64) -> (f64, f64) {
    let dpi = if dpi.is_finite() && dpi > 0.0 {
        dpi
    } else {
        72.0
    };
    if dpi < 150.0 {
        (dpi * 0.0624961, 0.0)
    } else if dpi < 300.0 {
        ((dpi * 0.249377).min(46.0), 45.0)
    } else if dpi < 600.0 {
        (60.0, 45.0)
    } else if dpi < 1000.0 {
        (106.0, 45.0)
    } else if dpi < 2400.0 {
        (133.0, 45.0)
    } else {
        (150.0, 45.0)
    }
}

/// The spot function the default screen reads back as: the PLRM's example,
/// `{180 mul cos exch 180 mul cos add 2 div}`, with its operators taken from
/// systemdict so a program that redefines `cos` does not change it.
fn default_spot(it: &Interp) -> Object {
    let sd = it.systemdict();
    let sd = sd.borrow();
    let op = |n: &str| {
        sd.get(n)
            .unwrap_or_else(|| Object::exec(Value::Name(crate::name::intern(n))))
    };
    Object::procedure(vec![
        Object::int(180),
        op("mul"),
        op("cos"),
        op("exch"),
        Object::int(180),
        op("mul"),
        op("cos"),
        op("add"),
        Object::int(2),
        op("div"),
    ])
}

/// The screen in force as four screens (red, green, blue, gray) and the
/// dictionary `currenthalftone` gives: the default when none was set.
pub(crate) fn current(it: &Interp) -> Rc<Halftone> {
    if let Some(h) = it.gfx.halftone() {
        return h.clone();
    }
    let (freq, angle) = default_frequency_angle(it.gfx.device_dpi());
    let params = ScreenParams {
        // Rounded as a program would write it, so it reads back as 4.4997192,
        // not 4.4997191999999995.
        freq: Object::real((freq * 1e7).round() / 1e7),
        angle: Object::real(angle),
        spot: default_spot(it),
    };
    Rc::new(Halftone::new(
        type1_dict(&params),
        true,
        Some(std::array::from_fn(|_| params.clone())),
    ))
}

fn dict_object(entries: Vec<(String, Object)>) -> Object {
    let mut d = Dict::new();
    for (k, v) in entries {
        d.put(k.into(), v);
    }
    Object::lit(Value::Dict(Rc::new(RefCell::new(d))))
}

/// The type 1 dictionary a `setscreen` makes (and the default reads back as).
fn type1_dict(p: &ScreenParams) -> Object {
    dict_object(vec![
        ("HalftoneType".into(), Object::int(1)),
        ("Frequency".into(), p.freq.clone()),
        ("Angle".into(), p.angle.clone()),
        ("SpotFunction".into(), p.spot.clone()),
    ])
}

const COLORANTS: [&str; 4] = ["Red", "Green", "Blue", "Gray"];

/// The type 2 dictionary a `setcolorscreen` makes.
fn type2_dict(screens: &[ScreenParams; 4]) -> Object {
    let mut entries = vec![("HalftoneType".to_string(), Object::int(2))];
    for (name, p) in COLORANTS.iter().zip(screens) {
        entries.push((format!("{name}Frequency"), p.freq.clone()));
        entries.push((format!("{name}Angle"), p.angle.clone()));
        entries.push((format!("{name}SpotFunction"), p.spot.clone()));
    }
    dict_object(entries)
}

/// A spot function the operators take: an executable array (a packed one
/// too). gs refuses an operator (`/pop load`) with a `typecheck`.
pub(crate) fn is_spot_function(o: &Object) -> bool {
    o.executable && matches!(o.value, Value::Array(_))
}

/// A spot function to sample: how many grid points a side, and the function.
struct Job {
    n: usize,
    spot: Object,
}

impl Job {
    fn new(dpi: f64, freq: f64, spot: Object) -> Self {
        let cell = dpi / freq;
        let n = if cell.is_finite() {
            (cell.round() as usize).clamp(1, MAX_GRID)
        } else {
            MAX_GRID
        };
        Job { n, spot }
    }
}

/// Everything a screen operator checks before it takes an operand.
struct Plan {
    jobs: Vec<Job>,
    /// Threshold files a type 6 or 16 dictionary names, and how many bytes
    /// each must give.
    reads: Vec<(FileHandle, usize)>,
    screens: Option<[ScreenParams; 4]>,
}

fn get(d: &Dict, key: &str) -> Result<Object, PsError> {
    d.get(key)
        .ok_or_else(|| PsError::Undefined(key.to_string()))
}

fn number(o: &Object) -> Result<f64, PsError> {
    o.num().map(|n| n.to_f64()).ok_or(PsError::Typecheck)
}

/// A frequency of at least [`MIN_FREQUENCY`] (a NaN is refused too).
fn check_frequency(f: f64) -> Result<f64, PsError> {
    if f >= MIN_FREQUENCY {
        Ok(f)
    } else {
        Err(PsError::Rangecheck)
    }
}

/// A threshold array's width or height: an integer from 1 to 65535.
fn dimension(d: &Dict, key: &str) -> Result<usize, PsError> {
    match get(d, key)?.value {
        Value::Integer(n) if (1..=MAX_DIM).contains(&n) => Ok(n as usize),
        Value::Integer(_) => Err(PsError::Rangecheck),
        _ => Err(PsError::Typecheck),
    }
}

/// `w x h` cells, a `rangecheck` where it does not fit (a 32-bit `usize`).
fn area(w: usize, h: usize) -> Result<usize, PsError> {
    w.checked_mul(h).ok_or(PsError::Rangecheck)
}

fn spot_entry(
    it: &Interp,
    d: &Dict,
    prefix: &str,
    plan: &mut Plan,
) -> Result<ScreenParams, PsError> {
    let freq = get(d, &format!("{prefix}Frequency"))?;
    let angle = get(d, &format!("{prefix}Angle"))?;
    let spot = get(d, &format!("{prefix}SpotFunction"))?;
    // Every typecheck before the rangecheck, as gs orders them.
    let f = number(&freq)?;
    number(&angle)?;
    if !is_spot_function(&spot) {
        return Err(PsError::Typecheck);
    }
    let f = check_frequency(f)?;
    plan.jobs
        .push(Job::new(it.gfx.device_dpi(), f, spot.clone()));
    Ok(ScreenParams { freq, angle, spot })
}

/// A string of exactly `need` bytes.
fn exact_string(o: &Object, need: usize) -> Result<(), PsError> {
    match &o.value {
        Value::String(s) if s.len() == need => Ok(()),
        Value::String(_) => Err(PsError::Rangecheck),
        _ => Err(PsError::Typecheck),
    }
}

/// A type 6 or 16 `/Thresholds`: a string of exactly `need` bytes, or a file
/// that gives at least that many (read when the screen is set). gs takes the
/// file only; the PLRM allows both.
fn string_or_file(o: &Object, need: usize, plan: &mut Plan) -> Result<(), PsError> {
    if need > MAX_THRESHOLD_BYTES {
        return Err(PsError::Rangecheck);
    }
    match &o.value {
        Value::File(f) => {
            plan.reads.push((f.clone(), need));
            Ok(())
        }
        _ => exact_string(o, need),
    }
}

/// Check one halftone dictionary, collecting what must be sampled and read.
/// `nested`: it is a type 5 dictionary's `/Default`, which may not be a type 5.
fn check_dict(
    it: &Interp,
    d: &Rc<RefCell<Dict>>,
    nested: bool,
    plan: &mut Plan,
) -> Result<(), PsError> {
    let dict = d.borrow();
    let ty = match get(&dict, "HalftoneType")?.value {
        Value::Integer(n) => n,
        _ => return Err(PsError::Typecheck),
    };
    match ty {
        1 => {
            let p = spot_entry(it, &dict, "", plan)?;
            if !nested {
                plan.screens = Some(std::array::from_fn(|_| p.clone()));
            }
        }
        2 => {
            // As a type 5's /Default a type 2 or 4 is a `rangecheck`.
            if nested {
                return Err(PsError::Rangecheck);
            }
            // Read back by `currentscreen` as `60 0 <dict>`, as in gs: only a
            // `setcolorscreen` keeps the four screens as numbers.
            for name in COLORANTS {
                spot_entry(it, &dict, name, plan)?;
            }
        }
        3 => {
            let (w, h) = (dimension(&dict, "Width")?, dimension(&dict, "Height")?);
            exact_string(&get(&dict, "Thresholds")?, area(w, h)?)?;
        }
        4 => {
            if nested {
                return Err(PsError::Rangecheck);
            }
            for name in COLORANTS {
                let w = dimension(&dict, &format!("{name}Width"))?;
                let h = dimension(&dict, &format!("{name}Height"))?;
                exact_string(&get(&dict, &format!("{name}Thresholds"))?, area(w, h)?)?;
            }
        }
        5 => {
            if nested {
                return Err(PsError::Rangecheck);
            }
            // gs checks the /Default and leaves the colorant entries to the
            // moment a colorant is painted: an incomplete one is accepted.
            let Some(Object {
                value: Value::Dict(inner),
                ..
            }) = dict.get("Default")
            else {
                return Err(PsError::Rangecheck);
            };
            drop(dict);
            check_dict(it, &inner, true, plan)?;
            // gs ignores a type 5 dictionary's own /TransferFunction.
            return Ok(());
        }
        6 => {
            let (w, h) = (dimension(&dict, "Width")?, dimension(&dict, "Height")?);
            string_or_file(&get(&dict, "Thresholds")?, area(w, h)?, plan)?;
        }
        10 => {
            let x = dimension(&dict, "Xsquare")?;
            let y = dimension(&dict, "Ysquare")?;
            let need = area(x, x)?.checked_add(area(y, y)?);
            exact_string(&get(&dict, "Thresholds")?, need.ok_or(PsError::Rangecheck)?)?;
        }
        16 => {
            let (w, h) = (dimension(&dict, "Width")?, dimension(&dict, "Height")?);
            let mut cells = area(w, h)?;
            // A second rectangle takes both its sides.
            match (dict.get("Width2"), dict.get("Height2")) {
                (None, None) => {}
                _ => {
                    let (w2, h2) = (dimension(&dict, "Width2")?, dimension(&dict, "Height2")?);
                    cells = cells
                        .checked_add(area(w2, h2)?)
                        .ok_or(PsError::Rangecheck)?;
                }
            }
            let need = cells.checked_mul(2).ok_or(PsError::Rangecheck)?;
            string_or_file(&get(&dict, "Thresholds")?, need, plan)?;
        }
        _ => return Err(PsError::Rangecheck),
    }
    drop(dict);
    check_transfer(d)
}

/// An optional `/TransferFunction` must be a procedure. (gs also calls it 256
/// times; pscat does not, as nothing paints through it.)
fn check_transfer(d: &Rc<RefCell<Dict>>) -> Result<(), PsError> {
    match d.borrow().get("TransferFunction") {
        Some(t) if !(t.executable && matches!(t.value, Value::Array(_))) => Err(PsError::Typecheck),
        _ => Ok(()),
    }
}

/// Read and drop `need` bytes of a threshold file, charging and polling as it
/// goes (a step per KiB); a file that ends first is a `rangecheck`.
fn consume(it: &mut Interp, f: &FileHandle, need: usize) -> Result<(), PsError> {
    const CHUNK: usize = 1 << 16;
    let mut left = need;
    while left > 0 {
        let take = left.min(CHUNK);
        for _ in 0..take {
            if f.borrow_mut().read_byte()?.is_none() {
                return Err(PsError::Rangecheck);
            }
        }
        left -= take;
        it.poll_limits((take / 1024).max(1) as u64)?;
    }
    it.poll_limits(0)
}

/// `sethalftone`'s work once its operand has been seen: the dictionary stays
/// on the stack under the sampling and is taken off when the last spot
/// function has run.
pub(crate) fn set_halftone(it: &mut Interp) -> Result<(), PsError> {
    start_halftone(it, 0)
}

/// `sethalftone`'s work for the dictionary on top of the stack, with `below`
/// more operands under it that go with it when the screen is installed
/// (`setscreen` and `setcolorscreen` given a dictionary, #1623). On an error
/// they stay, as gs leaves `freq angle dict`.
fn start_halftone(it: &mut Interp, below: usize) -> Result<(), PsError> {
    let top = it.ostack.last().ok_or(PsError::StackUnderflow)?.clone();
    let Value::Dict(d) = &top.value else {
        return Err(PsError::Typecheck);
    };
    let mut plan = Plan {
        jobs: Vec::new(),
        reads: Vec::new(),
        screens: None,
    };
    check_dict(it, d, false, &mut plan)?;
    it.check_alloc(plan.jobs.len() * std::mem::size_of::<Job>() + std::mem::size_of::<Run>())?;
    for (f, need) in std::mem::take(&mut plan.reads) {
        consume(it, &f, need)?;
    }
    // A type 1 dictionary that has room for them gets the screen the device
    // made from its request (gs fills /ActualFrequency and /ActualAngle in;
    // pscat's screen is exactly what was asked for).
    fill_actuals(it, d);
    let halftone = Halftone::new(top.clone(), false, plan.screens);
    let base = it.ostack.len();
    it.begin_screen(Run::new(halftone, plan.jobs, Some((base, below))))
}

/// `setscreen` and `setcolorscreen` given a halftone dictionary in place of
/// the procedure (PLRM 3; gs `gs_dps2.ps`): the operands below it are ignored
/// and the dictionary is installed as by `sethalftone`. A type 1 dictionary
/// first takes the operands' frequency and angle (the last two numbers before
/// the dictionary, as given: an integer stays an integer) and the
/// `/AccurateScreens` user parameter, written into the program's own
/// dictionary, even when the screen is then refused. Written through the save
/// journal, so a `restore` undoes it. `below` is 2 or 11.
fn set_screen_dict(it: &mut Interp, below: usize) -> Result<(), PsError> {
    let len = it.ostack.len();
    if len < below + 1 {
        return Err(PsError::StackUnderflow);
    }
    let Value::Dict(d) = it.ostack[len - 1].value.clone() else {
        return Err(PsError::Typecheck);
    };
    // gs asks `1 eq`, which a real 1.0 also passes (and `sethalftone` then
    // refuses it with a `typecheck`, the dictionary already written).
    let type_one = match d.borrow().get("HalftoneType").map(|o| o.value) {
        Some(Value::Integer(n)) => n == 1,
        Some(Value::Real(r)) => r == 1.0,
        _ => false,
    };
    if type_one {
        let freq = it.ostack[len - 3].clone();
        let angle = it.ostack[len - 2].clone();
        // The journal's copy of the dictionary, the run and its one spot
        // function are asked for before anything is written.
        it.charge_slots(it.dict_snapshot_slots(&d))?;
        it.check_alloc(std::mem::size_of::<Run>() + std::mem::size_of::<Job>())?;
        let accurate = crate::ops::params::accurate_screens(it);
        it.journal_dict(&d);
        let mut dict = d.borrow_mut();
        dict.put("Frequency".into(), freq);
        dict.put("Angle".into(), angle);
        dict.put("AccurateScreens".into(), Object::bool(accurate));
    }
    start_halftone(it, below)
}

/// Take the operands above `keep` and start the run; if its frame cannot be
/// pushed (`execstackoverflow`) they are put back, as `settransfer` leaves its
/// operand.
fn begin_taking(it: &mut Interp, keep: usize, run: Run) -> Result<(), PsError> {
    let taken = it.ostack.split_off(keep);
    match it.begin_screen(run) {
        Ok(()) => Ok(()),
        Err(e) => {
            it.ostack.extend(taken);
            Err(e)
        }
    }
}

/// `freq angle proc setscreen`, the operands checked and left on the stack.
pub(crate) fn set_screen(it: &mut Interp) -> Result<(), PsError> {
    let len = it.ostack.len();
    if len < 3 {
        return Err(PsError::StackUnderflow);
    }
    let [f, a, p] = &it.ostack[len - 3..] else {
        return Err(PsError::StackUnderflow);
    };
    if matches!(p.value, Value::Dict(_)) {
        return set_screen_dict(it, 2);
    }
    let freq = number(f)?;
    let angle = number(a)?;
    if !is_spot_function(p) {
        return Err(PsError::Typecheck);
    }
    let freq = check_frequency(freq)?;
    let params = ScreenParams {
        freq: Object::real(freq),
        angle: Object::real(angle),
        spot: p.clone(),
    };
    let job = Job::new(it.gfx.device_dpi(), freq, p.clone());
    it.check_alloc(std::mem::size_of::<Run>() + std::mem::size_of::<Job>())?;
    let halftone = Halftone::new(
        type1_dict(&params),
        true,
        Some(std::array::from_fn(|_| params.clone())),
    );
    begin_taking(it, len - 3, Run::new(halftone, vec![job], None))
}

/// `rf ra rp gf ga gp bf ba bp yf ya yp setcolorscreen`.
pub(crate) fn set_color_screen(it: &mut Interp) -> Result<(), PsError> {
    let len = it.ostack.len();
    if len < 12 {
        return Err(PsError::StackUnderflow);
    }
    if matches!(it.ostack[len - 1].value, Value::Dict(_)) {
        return set_screen_dict(it, 11);
    }
    // Every typecheck, in all four groups, before any rangecheck (gs).
    let mut numbers = [(0.0f64, 0.0f64); 4];
    for (slot, group) in numbers.iter_mut().zip(it.ostack[len - 12..].chunks(3)) {
        let [f, a, p] = group else {
            return Err(PsError::StackUnderflow);
        };
        *slot = (number(f)?, number(a)?);
        if !is_spot_function(p) {
            return Err(PsError::Typecheck);
        }
    }
    let mut screens = Vec::with_capacity(4);
    let mut jobs = Vec::with_capacity(4);
    for ((freq, angle), group) in numbers.into_iter().zip(it.ostack[len - 12..].chunks(3)) {
        let freq = check_frequency(freq)?;
        let p = &group[2];
        jobs.push(Job::new(it.gfx.device_dpi(), freq, p.clone()));
        screens.push(ScreenParams {
            freq: Object::real(freq),
            angle: Object::real(angle),
            spot: p.clone(),
        });
    }
    let Ok(four) = <[ScreenParams; 4]>::try_from(screens) else {
        return Err(PsError::StackUnderflow);
    };
    it.check_alloc(std::mem::size_of::<Run>() + 4 * std::mem::size_of::<Job>())?;
    let halftone = Halftone::new(type2_dict(&four), true, Some(four));
    begin_taking(it, len - 12, Run::new(halftone, jobs, None))
}

/// `- currentscreen freq angle proc`.
pub(crate) fn current_screen(it: &mut Interp) -> Result<(), PsError> {
    let h = current(it);
    match h.screens() {
        Some(s) => {
            let gray = &s[3];
            it.push(gray.freq.clone());
            it.push(gray.angle.clone());
            it.push(gray.spot.clone());
        }
        None => {
            it.push(Object::real(60.0));
            it.push(Object::real(0.0));
            it.push(h.readback());
        }
    }
    Ok(())
}

/// `- currentcolorscreen rf ra rp gf ga gp bf ba bp yf ya yp`.
pub(crate) fn current_color_screen(it: &mut Interp) -> Result<(), PsError> {
    let h = current(it);
    match h.screens() {
        Some(s) => {
            for p in s {
                it.push(p.freq.clone());
                it.push(p.angle.clone());
                it.push(p.spot.clone());
            }
        }
        None => {
            let dict = h.readback();
            for _ in 0..4 {
                it.push(Object::real(60.0));
                it.push(Object::real(0.0));
                it.push(dict.clone());
            }
        }
    }
    Ok(())
}

/// The `/HalftoneName of the halftone dictionary in force, if it has one
/// (`findcolorrendering` names a CRD after it, #1269).
pub(crate) fn halftone_name(it: &Interp) -> Option<Object> {
    let h = current(it);
    let Value::Dict(d) = &h.dict.value else {
        return None;
    };
    d.borrow().get("HalftoneName")
}

/// `- currenthalftone dict`.
pub(crate) fn current_halftone(it: &mut Interp) -> Result<(), PsError> {
    let h = current(it);
    it.push(h.readback());
    Ok(())
}

/// What a screen run asks of the machine next.
pub(crate) enum Step {
    /// Call `spot` with x and y on the stack.
    Call(f64, f64, Object),
    /// Every spot function sampled: the screen to install.
    Done(Rc<Halftone>),
}

/// A screen operator sampling its spot functions: the state of the loop the
/// interpreter keeps on its execution stack (`PostOp::Screen`).
///
/// `setscreen` and `setcolorscreen` take each result as the top of the stack
/// (extra values a function leaves stay there, as in gs); `sethalftone`
/// (`strict`) wants exactly one result above its dictionary, which stays on
/// the stack until it is installed, and answers a `typecheck` for any other
/// number, as gs does. Either way a result is a number from -1 to 1.
pub(crate) struct Run {
    halftone: Rc<Halftone>,
    jobs: Vec<Job>,
    job: usize,
    /// Calls made so far to the current job.
    k: usize,
    awaiting: bool,
    /// `sethalftone`: the operand stack's depth with the dictionary on it,
    /// and how many operands under the dictionary go with it when the screen
    /// is installed (`setscreen` and `setcolorscreen` given a dictionary).
    strict: Option<(usize, usize)>,
}

impl Run {
    /// What a stopped `sethalftone` leaves on the operand stack: gs leaves
    /// just the dictionary, whatever the spot function left. `setscreen` and
    /// `setcolorscreen` have taken their operands and leave what the function
    /// left (the cleanup does nothing for them).
    pub(crate) fn settle_after_error(&self, ostack: &mut Vec<Object>) {
        let Some((base, _)) = self.strict else {
            return;
        };
        if ostack.len() < base {
            // The function took the dictionary with it: put it back.
            ostack.truncate(base.saturating_sub(1));
            ostack.push(self.halftone.dict.clone());
        } else {
            ostack.truncate(base);
        }
    }
}

impl Run {
    fn new(halftone: Halftone, jobs: Vec<Job>, strict: Option<(usize, usize)>) -> Self {
        Run {
            halftone: Rc::new(halftone),
            jobs,
            job: 0,
            k: 0,
            awaiting: false,
            strict,
        }
    }

    /// The next call to make, or the finished screen. An error leaves the
    /// operand stack as the spot functions left it.
    pub(crate) fn step(&mut self, ostack: &mut Vec<Object>) -> Result<Step, PsError> {
        loop {
            if self.awaiting {
                if let Some((base, _)) = self.strict
                    && ostack.len() != base + 1
                {
                    return Err(PsError::Typecheck);
                }
                let top = ostack.last().ok_or(PsError::StackUnderflow)?;
                let v = top.num().ok_or(PsError::Typecheck)?.to_f64();
                if !(-1.0..=1.0).contains(&v) {
                    return Err(PsError::Rangecheck);
                }
                ostack.pop();
                self.awaiting = false;
            }
            let Some(job) = self.jobs.get(self.job) else {
                if let Some((base, below)) = self.strict {
                    ostack.truncate(base.saturating_sub(1 + below));
                }
                return Ok(Step::Done(self.halftone.clone()));
            };
            if self.k >= job.n * job.n {
                self.job += 1;
                self.k = 0;
                continue;
            }
            // Strictly inside the cell, and never exactly 0 or on a cell's
            // edge: a spot function may divide by a coordinate.
            let n = job.n as f64;
            let x = -1.0 + 2.0 * ((self.k % job.n) as f64 + 0.4) / n;
            let y = -1.0 + 2.0 * ((self.k / job.n) as f64 + 0.6) / n;
            let spot = job.spot.clone();
            self.k += 1;
            self.awaiting = true;
            return Ok(Step::Call(x, y, spot));
        }
    }
}

/// A type 1 dictionary the program gave that already has `/ActualFrequency`
/// or `/ActualAngle` gets the values the screen was made with, as gs fills
/// them in (never added). pscat's screen is exactly the one asked for. Written
/// through the save journal, so a `restore` undoes it.
fn fill_actuals(it: &mut Interp, d: &Rc<RefCell<Dict>>) {
    let wanted = {
        let d = d.borrow();
        if !matches!(
            d.get("HalftoneType").map(|o| o.value),
            Some(Value::Integer(1))
        ) {
            return;
        }
        let mut wanted = Vec::new();
        for (key, source) in [("ActualFrequency", "Frequency"), ("ActualAngle", "Angle")] {
            if d.get(key).is_some()
                && let Some(v) = d.get(source).and_then(|o| o.num())
            {
                wanted.push((key, v.to_f64()));
            }
        }
        wanted
    };
    if wanted.is_empty() {
        return;
    }
    it.journal_dict(d);
    for (key, v) in wanted {
        d.borrow_mut().put(key.into(), Object::real(v));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_default_screen_follows_gss_by_resolution() {
        // (dpi, frequency, angle) as gs 10.07.1 `png16m -r<dpi>` reports them.
        for (dpi, freq, angle) in [
            (36.0, 2.24986, 0.0),
            (72.0, 4.49972, 0.0),
            (100.0, 6.24961, 0.0),
            (144.0, 8.99944, 0.0),
            (150.0, 37.4065, 45.0),
            (180.0, 44.8878, 45.0),
            (216.0, 46.0, 45.0),
            (300.0, 60.0, 45.0),
            (500.0, 60.0, 45.0),
            (600.0, 106.0, 45.0),
            (1200.0, 133.0, 45.0),
            (2400.0, 150.0, 45.0),
        ] {
            let (f, a) = default_frequency_angle(dpi);
            assert!((f - freq).abs() < 2e-3, "{dpi} dpi: {f} vs gs {freq}");
            assert_eq!(a, angle, "{dpi} dpi");
        }
        // A broken resolution falls back to 72 dpi's.
        assert_eq!(default_frequency_angle(f64::NAN).1, 0.0);
        assert!(default_frequency_angle(0.0).0 > 4.0);
    }

    #[test]
    fn the_grid_is_the_cell_clamped() {
        let spot = Object::procedure(Vec::new());
        assert_eq!(Job::new(72.0, 4.5, spot.clone()).n, 16);
        assert_eq!(Job::new(72.0, 60.0, spot.clone()).n, 1);
        assert_eq!(Job::new(72.0, 0.1, spot.clone()).n, MAX_GRID);
        assert_eq!(Job::new(300.0, 60.0, spot.clone()).n, 5);
        assert_eq!(Job::new(72.0, f64::INFINITY, spot).n, 1);
    }
}
