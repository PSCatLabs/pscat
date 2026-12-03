//! Transfer functions (`settransfer`, `setcolortransfer`, #1267).
//!
//! A transfer function maps a colour value to the value the device is
//! driven with. Ghostscript (10.07.1, which this follows where the PLRM
//! leaves room) samples each procedure once, when it is set: 256 calls with
//! the inputs `k/255`, the 256 results taken off the operand stack, clamped
//! to 0..1 and kept as a table. Painting then reads the table, never the
//! procedure, so a procedure with side effects runs 256 times at the
//! `settransfer` and never again (`setcolortransfer` samples its four in the
//! order gray, blue, green, red). pscat's device is RGB, so, as in gs on
//! `png16m`, the red, green and blue tables drive every colour (a
//! `setgray`, a `setcmykcolor`, an image sample) once it is RGB; the gray
//! procedure is sampled and read back, and drives nothing.
//!
//! The tables apply where a device colour is made (`Gfx::paint_rgb`, an
//! image's samples, a shading's stops), never where the colour is set: the
//! colour stays what the program set (`currentgray` and the rest read back
//! the source colour). With no transfer set nothing is computed, so a
//! program that never calls `settransfer` renders as it always did.

use crate::error::PsError;
use crate::object::{Object, Value};

/// Samples in a transfer table, as in gs (`transfer_map_size`).
pub(crate) const SAMPLES: usize = 256;

/// What a transfer needs to be held in a graphics state: the four
/// procedures as the program gave them (for `currenttransfer` and
/// `currentcolortransfer`: red, green, blue, gray) and the red, green and
/// blue tables sampled from them.
#[derive(Clone)]
pub(crate) struct Transfer {
    procs: [Object; 4],
    maps: [[f32; SAMPLES]; 3],
}

/// The sample input `k/255` as gs hands it to the procedure: a 32-bit real.
pub(crate) fn sample_input(k: usize) -> f64 {
    f64::from(k as f32 / (SAMPLES - 1) as f32)
}

impl Transfer {
    pub(crate) fn new(procs: [Object; 4], maps: [[f32; SAMPLES]; 3]) -> Self {
        Transfer { procs, maps }
    }

    /// The procedures as set: red, green, blue, gray.
    pub(crate) fn procs(&self) -> &[Object; 4] {
        &self.procs
    }

    /// The value the red (0), green (1) or blue (2) table gives `v`: linear
    /// between the two samples around `v`, as gs interpolates its map.
    #[inline]
    fn lookup(&self, channel: usize, v: f32) -> f32 {
        let map = &self.maps[channel];
        let v = if v.is_nan() { 0.0 } else { v.clamp(0.0, 1.0) };
        let x = v * (SAMPLES - 1) as f32;
        let i = (x as usize).min(SAMPLES - 1);
        let j = (i + 1).min(SAMPLES - 1);
        map[i] + (map[j] - map[i]) * (x - i as f32)
    }

    /// An RGB colour through the three tables.
    #[inline]
    pub(crate) fn apply(&self, (r, g, b): (f32, f32, f32)) -> (f32, f32, f32) {
        (self.lookup(0, r), self.lookup(1, g), self.lookup(2, b))
    }

    /// One 8-bit colour channel `v` of `channel` through its table, to the
    /// nearest 8-bit level.
    #[inline]
    pub(crate) fn apply_u8(&self, channel: usize, v: u8) -> u8 {
        let out = self.lookup(channel, f32::from(v) / 255.0);
        (out * 255.0 + 0.5) as u8
    }

    /// Premultiplied RGBA8 pixels (part of a shading's layer) through the
    /// tables: each is un-premultiplied, mapped and premultiplied again.
    /// Transparent pixels stay as they are.
    pub(crate) fn apply_pixels(&self, pixels: &mut [tiny_skia::PremultipliedColorU8]) {
        for px in pixels {
            let a = px.alpha();
            if a == 0 {
                continue;
            }
            let un = |c: u8| -> u8 {
                if a == 255 {
                    c
                } else {
                    ((u32::from(c) * 255 + u32::from(a) / 2) / u32::from(a)).min(255) as u8
                }
            };
            let (r, g, b) = (
                self.apply_u8(0, un(px.red())),
                self.apply_u8(1, un(px.green())),
                self.apply_u8(2, un(px.blue())),
            );
            let pre = |c: u8| -> u8 { ((u32::from(c) * u32::from(a) + 127) / 255) as u8 };
            if let Some(p) = tiny_skia::PremultipliedColorU8::from_rgba(pre(r), pre(g), pre(b), a) {
                *px = p;
            }
        }
    }

    /// A gradient's stops through the tables: each stop's colour is mapped
    /// and the ramp stays linear between the mapped stops. That is what gs
    /// paints: it shades a leg that is linear in the source colour (a
    /// `/FunctionType 2` with `/N 1`) linearly between the device colours of
    /// its two ends, so `{dup mul}` leaves a 0 to 1 ramp a straight line and
    /// `{.5 sub abs 2 mul}` makes it constant 1 (gs 10.07.1, #1595). A leg
    /// that is not linear in the source already has many stops
    /// (`shading::build_stops` samples it), and each is mapped. A hard step
    /// (two stops at one position) stays a step.
    pub(crate) fn apply_stops(&self, stops: &[(f32, f32, f32, f32)]) -> Vec<(f32, f32, f32, f32)> {
        stops
            .iter()
            .map(|&(t, r, g, b)| {
                let (r, g, b) = self.apply((r, g, b));
                (t, r, g, b)
            })
            .collect()
    }
}

/// A black-generation or undercolor-removal function (#1269): the procedure
/// as the program gave it (for `currentblackgeneration` and
/// `currentundercolorremoval`) and the 256 samples gs keeps of it. They apply
/// where an RGB colour is converted to CMYK, which here is
/// `currentcmykcolor` (`Gfx::cmyk`); nothing painted goes through them.
pub(crate) struct Table {
    proc: Object,
    map: [f32; SAMPLES],
    /// The procedure is `{}`. gs treats an empty procedure as the identity
    /// and passes the value through exactly, where any other procedure is
    /// looked up in its 256 samples.
    identity: bool,
}

impl Table {
    /// The procedure as set.
    pub(crate) fn proc(&self) -> &Object {
        &self.proc
    }

    /// The sample gs reads for `v` (0..1). gs looks a value up in its 256
    /// entries without interpolating, with `v` as a 15-bit fraction and the
    /// index `(fraction + 64) >> 7`: so entry j answers from `v` = j/256, not
    /// j/255 (0.1 through `{dup mul}` is 0.010409, entry 26 squared; 0.75 is
    /// 0.5669, entry 192 squared, where the nearest entry to 0.75 is 191;
    /// 0.99 through `{1 exch sub}` is 0.00784, entry 253, and 1.0 is entry
    /// 255). Probed on gs 10.07.1 at 0.1, 0.25, 0.4, 0.5, 0.6, 0.75, 0.9,
    /// 0.95, 0.99 and 1.0. An empty procedure is exact (below).
    pub(crate) fn lookup(&self, v: f32) -> f32 {
        let v = if v.is_nan() { 0.0 } else { v.clamp(0.0, 1.0) };
        if self.identity {
            return v;
        }
        let frac = (f64::from(v) * 32767.0).round() as usize;
        self.map[((frac + 64) >> 7).min(SAMPLES - 1)]
    }
}

/// What a sampling run is for.
#[derive(Clone, Copy, PartialEq)]
enum Mode {
    /// `settransfer` and `setcolortransfer`: results clamped to 0..1.
    Transfer,
    /// `setblackgeneration`: results clamped to 0..1.
    BlackGeneration,
    /// `setundercolorremoval`: results clamped to -1..1 (a negative one adds
    /// ink).
    UndercolorRemoval,
}

/// What a run installs when its last procedure has run.
pub(crate) enum Done {
    Transfer(std::rc::Rc<Transfer>),
    BlackGeneration(std::rc::Rc<Table>),
    UndercolorRemoval(std::rc::Rc<Table>),
}

/// What a transfer run asks of the machine next.
pub(crate) enum Step {
    /// Call `proc` with this one operand.
    Call(f64, Object),
    /// All procedures sampled: what to install.
    Done(Done),
}

/// `settransfer`, `setcolortransfer`, `setblackgeneration` or
/// `setundercolorremoval` sampling its procedures: the state of the loop the
/// interpreter keeps on its execution stack (`PostOp::Transfer`).
///
/// It follows gs: each procedure is called 256 times with `k/255`, its
/// results left on the operand stack as they come, and once the 256 calls
/// are done the top 256 operands are its table, taken as they are (a
/// procedure that leaves more or fewer than one result a call is not told
/// off, and the stack shows it, as in gs). The procedures of a
/// `setcolortransfer` run in the order gray, blue, green, red. Nothing is
/// installed until all have run, so a procedure that fails leaves the
/// transfer in force as it was.
pub(crate) struct Run {
    /// The procedures as given: red, green, blue, gray.
    given: [Object; 4],
    /// `settransfer`: one procedure, its table used for all three channels.
    single: bool,
    /// Which procedure is being sampled: an index into `order`.
    which: usize,
    /// Calls made so far to it.
    k: usize,
    /// The operand stack's depth when its first call was made.
    base: usize,
    /// Tables collected so far (the gray one is sampled and dropped).
    tables: [[f32; SAMPLES]; 3],
    mode: Mode,
}

/// The order `setcolortransfer` samples in, as indexes into `given`.
const COLOR_ORDER: [usize; 4] = [3, 2, 1, 0];

impl Run {
    /// `settransfer`: `proc` for all four.
    pub(crate) fn single(proc: Object) -> Self {
        Run {
            given: [proc.clone(), proc.clone(), proc.clone(), proc],
            single: true,
            which: 0,
            k: 0,
            base: 0,
            tables: [[0.0; SAMPLES]; 3],
            mode: Mode::Transfer,
        }
    }

    /// `setblackgeneration` (#1269): sampled as `settransfer` is.
    pub(crate) fn black_generation(proc: Object) -> Self {
        Run {
            mode: Mode::BlackGeneration,
            ..Self::single(proc)
        }
    }

    /// `setundercolorremoval` (#1269).
    pub(crate) fn undercolor_removal(proc: Object) -> Self {
        Run {
            mode: Mode::UndercolorRemoval,
            ..Self::single(proc)
        }
    }

    /// `setcolortransfer`: red, green, blue, gray.
    pub(crate) fn color(given: [Object; 4]) -> Self {
        Run {
            given,
            single: false,
            which: 0,
            k: 0,
            base: 0,
            tables: [[0.0; SAMPLES]; 3],
            mode: Mode::Transfer,
        }
    }

    fn count(&self) -> usize {
        if self.single { 1 } else { COLOR_ORDER.len() }
    }

    /// The next call to make, or the finished transfer. An error leaves the
    /// operand stack as the procedures left it.
    pub(crate) fn step(&mut self, ostack: &mut Vec<Object>) -> Result<Step, PsError> {
        loop {
            let index = if self.single {
                0
            } else {
                COLOR_ORDER[self.which]
            };
            if self.k < SAMPLES {
                if self.k == 0 {
                    self.base = ostack.len();
                }
                let input = sample_input(self.k);
                self.k += 1;
                return Ok(Step::Call(input, self.given[index].clone()));
            }
            // The 256 calls are done: take the table off the stack.
            let pending = self.count() - self.which - 1;
            let len = ostack.len();
            // gs keeps the loops still to run, four operands each, on the
            // operand stack; they count toward its stack-depth check.
            if len.saturating_add(4 * pending) < SAMPLES {
                return Err(PsError::StackUnderflow);
            }
            // A procedure that is not the last to run must leave exactly its
            // 256 results: gs finds the next loop's operands displaced.
            if pending > 0 && len != self.base + SAMPLES {
                return Err(PsError::Typecheck);
            }
            if len < SAMPLES {
                return Err(PsError::StackUnderflow);
            }
            let top = &ostack[len - SAMPLES..];
            let low = if self.mode == Mode::UndercolorRemoval {
                -1.0
            } else {
                0.0
            };
            let mut table = [0.0f32; SAMPLES];
            for (slot, o) in table.iter_mut().zip(top) {
                let v = o.num().ok_or(PsError::Typecheck)?.to_f64();
                *slot = if v.is_nan() {
                    0.0
                } else {
                    v.clamp(low, 1.0) as f32
                };
            }
            ostack.truncate(len - SAMPLES);
            if self.mode != Mode::Transfer {
                let proc = self.given[0].clone();
                let identity = matches!(&proc.value, Value::Array(a) if a.is_empty());
                let t = std::rc::Rc::new(Table {
                    proc,
                    map: table,
                    identity,
                });
                return Ok(Step::Done(if self.mode == Mode::BlackGeneration {
                    Done::BlackGeneration(t)
                } else {
                    Done::UndercolorRemoval(t)
                }));
            }
            if self.single {
                self.tables = [table; 3];
            } else if index < 3 {
                self.tables[index] = table;
            }
            self.which += 1;
            self.k = 0;
            if self.which == self.count() {
                return Ok(Step::Done(Done::Transfer(std::rc::Rc::new(Transfer::new(
                    self.given.clone(),
                    self.tables,
                )))));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn invert() -> Transfer {
        let mut map = [0.0; SAMPLES];
        for (k, v) in map.iter_mut().enumerate() {
            *v = 1.0 - k as f32 / (SAMPLES - 1) as f32;
        }
        let p = Object::procedure(Vec::new());
        Transfer::new([p.clone(), p.clone(), p.clone(), p], [map, map, map])
    }

    #[test]
    fn inversion_inverts_every_level() {
        let t = invert();
        for v in 0..=255u8 {
            assert_eq!(t.apply_u8(0, v), 255 - v, "level {v}");
        }
        let (r, g, b) = t.apply((0.25, 0.5, 1.0));
        assert!((r - 0.75).abs() < 1e-6 && (g - 0.5).abs() < 1e-6 && b.abs() < 1e-6);
    }

    #[test]
    fn a_lookup_clamps_and_survives_nan() {
        let t = invert();
        assert_eq!(t.lookup(0, -3.0), 1.0);
        assert_eq!(t.lookup(0, 7.0), 0.0);
        assert_eq!(t.lookup(0, f32::NAN), 1.0);
    }

    #[test]
    fn stops_are_mapped_where_they_are_and_a_step_is_kept() {
        let t = invert();
        let two = t.apply_stops(&[(0.0, 0.0, 0.0, 0.0), (1.0, 1.0, 1.0, 1.0)]);
        assert_eq!(two.len(), 2, "no piece is added between two stops (as gs)");
        assert_eq!(two[0], (0.0, 1.0, 1.0, 1.0));
        assert_eq!(*two.last().expect("stops"), (1.0, 0.0, 0.0, 0.0));
        let step = t.apply_stops(&[
            (0.0, 0.0, 0.0, 0.0),
            (0.5, 0.0, 0.0, 0.0),
            (0.5, 1.0, 1.0, 1.0),
            (1.0, 1.0, 1.0, 1.0),
        ]);
        assert_eq!(step.len(), 4);
        assert!(step.iter().any(|s| s.0 == 0.5 && s.1 == 1.0));
        assert!(step.iter().any(|s| s.0 == 0.5 && s.1 == 0.0));
        // A ramp stays straight between its mapped stops: {dup mul} keeps
        // the ends of a 0 to 1 ramp where they were.
        let mut sq = invert();
        for (k, v) in sq.maps[0].iter_mut().enumerate() {
            let x = k as f32 / (SAMPLES - 1) as f32;
            *v = x * x;
        }
        let two = sq.apply_stops(&[(0.0, 0.0, 0.0, 0.0), (1.0, 1.0, 1.0, 1.0)]);
        assert_eq!((two[0].1, two[1].1), (0.0, 1.0));
    }

    #[test]
    fn a_layer_keeps_its_transparency() {
        let t = invert();
        let mut pm = tiny_skia::Pixmap::new(2, 1).expect("pixmap");
        pm.pixels_mut()[0] =
            tiny_skia::PremultipliedColorU8::from_rgba(0, 0, 0, 255).expect("opaque");
        t.apply_pixels(pm.pixels_mut());
        assert_eq!(pm.pixels()[0].red(), 255);
        assert_eq!(pm.pixels()[1].alpha(), 0);
    }
}
