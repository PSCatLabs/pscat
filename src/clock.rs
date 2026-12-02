//! The two wall clocks (`usertime`, `realtime`), shimmed for wasm32.
//!
//! `Instant::now()` and `SystemTime::now()` panic on
//! wasm32-unknown-unknown (no clock without an imported host
//! function). In the browser both clocks read 0 — a documented Stage
//! 16 deviation: timing loops still run, they just measure nothing —
//! until the page sets one with `ps_set_clock_ms` (`setClock(ms)` in
//! `web/pscat.js` and the npm package, #1583), which is a [`ClockSource`]
//! fixed at that value.
//!
//! What `usertime` and `realtime` read is a [`ClockSource`] (#1566): the
//! wall clock by default, or a value or a closure the host supplies. Only
//! those two operators read it. The run's time limit, the profiler and the
//! `--spool` pacing stay on the real clock, so a frozen program clock never
//! stops `--max-time` from firing.

use std::fmt;
use std::rc::Rc;

use crate::interp::Interp;

/// Which of the two PostScript clocks a program read.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum ClockKind {
    /// `usertime`: milliseconds of interpreter run time, from an arbitrary
    /// zero (with the wall clock, the interpreter's start).
    User,
    /// `realtime`: milliseconds since an arbitrary epoch (with the wall
    /// clock, the Unix epoch).
    Real,
}

/// What `usertime` and `realtime` read, set with [`Interp::set_clock_source`]
/// (#1566).
///
/// [`wall`](Self::wall) is the default and leaves both operators as they
/// always were. [`fixed`](Self::fixed) makes both return one value on every
/// read, which is what a reproducible render wants (`pscat --clock
/// fixed:0`). [`host`](Self::host) asks a closure on every read, which is
/// what an animation or an interactive host wants: the movie's or the
/// widget's own time, with no `register_operator` of `realtime` and
/// `usertime`.
///
/// A source is cheap to clone and can be given to several interpreters. It
/// is not `Send`: a closure may share `Rc` state with the host's operators.
#[derive(Clone)]
pub struct ClockSource(Source);

#[derive(Clone)]
enum Source {
    Wall,
    Fixed(i64),
    Host(Rc<dyn Fn(ClockKind) -> i64>),
}

impl ClockSource {
    /// The wall clock: `usertime` counts from the interpreter's start,
    /// `realtime` is the Unix time, both in milliseconds. The default. On
    /// wasm32 both read 0, as they always did (there is no clock there).
    pub fn wall() -> Self {
        ClockSource(Source::Wall)
    }

    /// Both operators return `ms` on every read: time stands still.
    ///
    /// A program that waits for the clock to move (`{ usertime t sub 1000 lt
    /// } loop`) never sees it do so and runs until a limit stops it.
    pub fn fixed(ms: i64) -> Self {
        ClockSource(Source::Fixed(ms))
    }

    /// Each read of `usertime` or `realtime` calls `f` with which one it was,
    /// and pushes the integer it returns, in milliseconds.
    ///
    /// The closure runs inside the operator, so a panic in it unwinds
    /// through the run like one in the interpreter's own code. It has no
    /// access to the interpreter, so it shares the host's time through a
    /// `Cell` or the like. A host whose two clocks agree ignores the
    /// argument.
    pub fn host<F>(f: F) -> Self
    where
        F: Fn(ClockKind) -> i64 + 'static,
    {
        ClockSource(Source::Host(Rc::new(f)))
    }
}

impl Default for ClockSource {
    fn default() -> Self {
        ClockSource::wall()
    }
}

impl fmt::Debug for ClockSource {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.0 {
            Source::Wall => f.write_str("ClockSource::wall()"),
            Source::Fixed(ms) => write!(f, "ClockSource::fixed({ms})"),
            Source::Host(_) => f.write_str("ClockSource::host(..)"),
        }
    }
}

impl Interp {
    /// Choose what `usertime` and `realtime` read (#1566): the wall clock
    /// ([`ClockSource::wall`], the default), one fixed value
    /// ([`ClockSource::fixed`]) or a closure ([`ClockSource::host`]). It
    /// holds for every program the interpreter runs until it is set again.
    ///
    /// Only the two operators change. `--max-time` and the other limits
    /// still count real time, so a frozen clock cannot keep a program
    /// running past its limit. A program that replaced `realtime` or
    /// `usertime` with its own procedure, or a host that registered an
    /// operator by those names, still wins: they shadow or replace the
    /// built-ins as before.
    ///
    /// ```
    /// use std::{cell::Cell, rc::Rc};
    /// use pscat::{Interp, host::{ClockKind, ClockSource}};
    ///
    /// let mut interp = Interp::new();
    /// interp.set_clock_source(ClockSource::fixed(42));
    /// interp.run_str("realtime usertime")?;
    /// assert_eq!((interp.pop_int()?, interp.pop_int()?), (42, 42));
    ///
    /// // A host's own time, read by every `realtime` and `usertime`.
    /// let t = Rc::new(Cell::new(0_i64));
    /// let c = t.clone();
    /// interp.set_clock_source(ClockSource::host(move |kind| match kind {
    ///     ClockKind::Real => 1_000 + c.get(),
    ///     _ => c.get(),
    /// }));
    /// t.set(250);
    /// interp.run_str("realtime usertime")?;
    /// assert_eq!((interp.pop_int()?, interp.pop_int()?), (250, 1_250));
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    pub fn set_clock_source(&mut self, source: ClockSource) {
        self.clock_source = source;
    }

    /// What `usertime` or `realtime` pushes now.
    pub(crate) fn read_clock(&self, kind: ClockKind) -> i64 {
        match &self.clock_source.0 {
            Source::Wall => match kind {
                ClockKind::User => self.clock.elapsed_ms(),
                ClockKind::Real => Clock::wall_ms(),
            },
            Source::Fixed(ms) => *ms,
            Source::Host(f) => f(kind),
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
pub(crate) struct Clock(std::time::Instant);

#[cfg(not(target_arch = "wasm32"))]
impl Clock {
    pub fn start() -> Self {
        Clock(std::time::Instant::now())
    }

    /// Milliseconds since this interpreter started (usertime).
    pub fn elapsed_ms(&self) -> i64 {
        self.0.elapsed().as_millis() as i64
    }

    /// Milliseconds since the Unix epoch (realtime).
    pub fn wall_ms() -> i64 {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_millis() as i64)
            .unwrap_or(0)
    }

    /// Monotonic nanoseconds from a process-wide zero point (the first
    /// call): the profiler's clock (`profile.rs`).
    pub fn mono_ns() -> u64 {
        static ZERO: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();
        ZERO.get_or_init(std::time::Instant::now)
            .elapsed()
            .as_nanos() as u64
    }
}

#[cfg(target_arch = "wasm32")]
pub(crate) struct Clock;

#[cfg(target_arch = "wasm32")]
impl Clock {
    pub fn start() -> Self {
        Clock
    }

    pub fn elapsed_ms(&self) -> i64 {
        0
    }

    pub fn wall_ms() -> i64 {
        0
    }

    pub fn mono_ns() -> u64 {
        0
    }
}
