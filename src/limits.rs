//! Execution limits for running a program you do not trust: [`Limits`].
//!
//! A [`Limits`] caps how much work and memory one program may use. Give it
//! to an interpreter with [`Interp::set_limits`](crate::Interp::set_limits);
//! when a program passes a cap, the run stops with
//! [`PsError::StepsExceeded`](crate::PsError::StepsExceeded) (or `TimeExceeded`,
//! `MemoryExceeded`) and the page it
//! had drawn so far is still there to read. Nothing is limited by default:
//! `Limits::default()` changes nothing, so existing programs and renders are
//! unaffected.
//!
//! ```
//! use pscat::{Interp, Limits, PsError};
//!
//! let mut interp = Interp::new();
//! interp.set_limits(Limits::none().with_max_steps(10_000))?;
//! // A runaway loop stops with a structured error instead of hanging.
//! let err = interp.run_str("{ } loop").unwrap_err();
//! assert_eq!(err, PsError::StepsExceeded);
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```
//!
//! The limits apply to one program, from [`Interp::begin_source`] (or
//! [`run_str`](crate::Interp::run_str)) to its end; the step count and the
//! clock start again for the next program run on the same interpreter. A
//! program cannot catch a limit error with `stopped`.
//!
//! The time limit stops work still to do: a program that has run its last
//! object succeeds, even when its last object took it past the limit
//! (when the end can be seen without running more; [`ErrorDetails::completed`](crate::host::ErrorDetails::completed)
//! says when it cannot). The
//! step and memory limits measure what the program used, so a program that
//! finishes over one of them still fails, and
//! [`ErrorDetails::completed`](crate::host::ErrorDetails::completed) says
//! every object ran (#1736). A host's own checkpoints, which no limit
//! should cut short, use [`Interp::host_save`](crate::Interp::host_save)
//! and [`Interp::host_restore`](crate::Interp::host_restore).
//!
//! What a limit can and cannot stop is spelled out in `SECURITY.md`: steps
//! are counted between objects, so a single long-running operator (one
//! enormous fill) finishes before the time or step limit is looked at. The
//! operators whose one call can do far more work than its operands or its
//! allocation suggest look at the limits themselves as they go: a
//! whole-file read (`file`, `run`) after each 64 KiB it reads, charging one
//! step per KiB, and `bind`, `arc`/`arcn` and `flushfile` on a filter
//! likewise (#1176).
//!
//! Thread note for a library embedder: a whole-file read of something that is
//! not a regular file (a FIFO, a device) runs on a helper thread, so the
//! limits can be looked at while it blocks. When a limit fires the read is
//! abandoned but its thread stays blocked in the kernel, so an embedder that
//! repeatedly reads a stalled FIFO under a limit leaks one helper thread per
//! read (`SECURITY.md` has the same note).
//!
//! [`Interp::begin_source`]: crate::Interp::begin_source

use std::cell::Cell;
use std::time::Duration;

use thiserror::Error;

/// Which limit a program passed: [`PsError::limit`](crate::PsError::limit)
/// returns it for a limit error.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Limit {
    /// More than [`Limits::max_steps`] interpreter steps.
    Steps,
    /// Ran longer than [`Limits::max_time`].
    Time,
    /// Grew the heap by more than [`Limits::max_memory`] bytes, or this
    /// interpreter's share of it by more than [`Limits::max_interp_memory`].
    Memory,
}

impl Limit {
    /// The limit's short name: `steps`, `time` or `memory`. It is what the
    /// CLI's error report and the MCP server's `limit` field carry.
    pub fn name(self) -> &'static str {
        match self {
            Limit::Steps => "steps",
            Limit::Time => "time",
            Limit::Memory => "memory",
        }
    }
}

impl std::fmt::Display for Limit {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.name())
    }
}

/// Caps on one program's work and memory. `None` means no cap.
///
/// Build one from [`Limits::none`] with the `with_*` methods, or take
/// [`Limits::untrusted`], the preset the MCP server uses. The struct is
/// `#[non_exhaustive]`, so a new kind of limit is not a breaking change.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[non_exhaustive]
pub struct Limits {
    /// The most interpreter steps (objects executed, including every pass
    /// round a loop body, and one for each KiB a `file` or `run` reads) a
    /// program may run.
    pub max_steps: Option<u64>,
    /// The longest wall-clock time a program may run. Not enforced in the
    /// WebAssembly build, which has no clock. Any value is taken as given:
    /// one too long for the clock to reach (`Duration::MAX`) is a limit that
    /// never fires, the same as no limit (#1661).
    pub max_time: Option<Duration>,
    /// The most heap, in bytes, the whole process may grow by while the
    /// program runs: every thread's allocations count, other interpreters'
    /// included. The process-wide backstop, and what `pscat --max-memory`
    /// sets. Needs [`TrackingAllocator`](crate::TrackingAllocator) installed
    /// as the global allocator: [`Interp::set_limits`](crate::Interp::set_limits)
    /// returns [`LimitsError::AllocatorNotInstalled`] without it.
    pub max_memory: Option<usize>,
    /// The most heap, in bytes, this interpreter may grow by: its own
    /// budget, which other interpreters in the process do not spend (#1567).
    /// For a host that runs many interpreters (widgets, documents) in one
    /// process and wants one heavy program stopped without the others.
    ///
    /// What counts is the heap allocated, less the heap freed, on the
    /// interpreter's thread while it is running: inside
    /// [`run_str`](crate::Interp::run_str), [`begin_source`](crate::Interp::begin_source),
    /// [`step_n`](crate::Interp::step_n) and the other calls that run
    /// PostScript, from [`set_limits`](crate::Interp::set_limits) on. So:
    ///
    /// - Allocations the host makes between those calls (a value it pushes,
    ///   a canvas it swaps in) are not counted; the frees of what a program
    ///   made, when the host drops it between calls (pops a result, clears
    ///   the shown text, swaps a canvas out), are not counted either. So the
    ///   count of a long-lived interpreter whose host frees its output that
    ///   way only climbs: [`set_limits`](crate::Interp::set_limits) starts
    ///   it again from zero, and [`redraw`](crate::Interp::redraw), which
    ///   runs inside the count, clears its regions and text there.
    /// - A nested interpreter that a host operator runs counts towards the
    ///   outer one too, since the outer one is running.
    /// - Memory other threads allocate on the interpreter's behalf counts
    ///   once it is handed over (a FIFO read's chunks, what the shading
    ///   kernel's worker threads leave behind); what they hold only while
    ///   they work (a bounded working set for one call) does not.
    ///   [`max_memory`](Self::max_memory) sees all of it.
    ///
    /// Interpreters on different threads count exactly and separately; one
    /// thread's count never lags. Both limits may be set: either stops the
    /// program with [`PsError::MemoryExceeded`](crate::PsError::MemoryExceeded).
    /// Needs [`TrackingAllocator`](crate::TrackingAllocator), as
    /// `max_memory` does.
    pub max_interp_memory: Option<usize>,
}

impl Limits {
    /// No limits at all. Same as `Limits::default()`.
    pub const fn none() -> Self {
        Limits {
            max_steps: None,
            max_time: None,
            max_memory: None,
            max_interp_memory: None,
        }
    }

    /// The preset for programs from strangers, which the MCP server applies
    /// by default: [`UNTRUSTED_MAX_STEPS`] steps, [`UNTRUSTED_MAX_TIME`] and
    /// [`UNTRUSTED_MAX_MEMORY`] bytes. Chosen from the heaviest gallery
    /// pieces with about ten times of headroom (`SECURITY.md`).
    pub const fn untrusted() -> Self {
        Limits {
            max_steps: Some(UNTRUSTED_MAX_STEPS),
            max_time: Some(UNTRUSTED_MAX_TIME),
            max_memory: Some(UNTRUSTED_MAX_MEMORY),
            max_interp_memory: None,
        }
    }

    /// Cap the step count.
    pub const fn with_max_steps(mut self, steps: u64) -> Self {
        self.max_steps = Some(steps);
        self
    }

    /// Cap the wall-clock time.
    pub const fn with_max_time(mut self, time: Duration) -> Self {
        self.max_time = Some(time);
        self
    }

    /// Cap the process's heap growth, in bytes ([`max_memory`](Self::max_memory)).
    pub const fn with_max_memory(mut self, bytes: usize) -> Self {
        self.max_memory = Some(bytes);
        self
    }

    /// Cap this interpreter's own heap growth, in bytes
    /// ([`max_interp_memory`](Self::max_interp_memory)).
    ///
    /// ```
    /// # #[global_allocator]
    /// # static ALLOC: pscat::TrackingAllocator = pscat::TrackingAllocator;
    /// use pscat::{Interp, Limits, PsError};
    ///
    /// let mut widget = Interp::new();
    /// widget.set_limits(Limits::none().with_max_interp_memory(4 << 20))?;
    /// let mut other = Interp::new();
    /// other.run_str("/big 12000000 string def")?; // 12 MB, not the widget's
    /// widget.run_str("1 2 add pop")?;
    /// assert_eq!(widget.run_str("10000000 string").unwrap_err(), PsError::MemoryExceeded);
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    pub const fn with_max_interp_memory(mut self, bytes: usize) -> Self {
        self.max_interp_memory = Some(bytes);
        self
    }

    /// True when no limit is set (the interpreter's fast path).
    pub const fn is_none(&self) -> bool {
        self.max_steps.is_none()
            && self.max_time.is_none()
            && self.max_memory.is_none()
            && self.max_interp_memory.is_none()
    }

    /// Either memory limit is set.
    pub(crate) const fn limits_memory(&self) -> bool {
        self.max_memory.is_some() || self.max_interp_memory.is_some()
    }
}

/// Steps in [`Limits::untrusted`]: 25 billion, about ten times the heaviest
/// gallery piece (2.3 billion). At the interpreter's speed (about 60 million
/// steps a second) that is minutes, so with the default time limit the clock
/// is what stops a runaway first; the step cap is the bound that does not
/// depend on how fast the machine is, and the one that binds once the time
/// limit is raised.
pub const UNTRUSTED_MAX_STEPS: u64 = 25_000_000_000;
/// Wall-clock time in [`Limits::untrusted`].
pub const UNTRUSTED_MAX_TIME: Duration = Duration::from_secs(55);
/// Heap growth in [`Limits::untrusted`]: 1 GiB.
pub const UNTRUSTED_MAX_MEMORY: usize = 1 << 30;

/// The limits as a value a loop deep inside one operator can look at
/// without the interpreter (#1176): code in `Gfx` that cannot borrow the
/// [`Interp`](crate::Interp) it belongs to. Made by `Interp::limit_probe`;
/// [`LimitProbe::NONE`] where no limit applies. The loop says how many steps
/// its work so far comes to; the operator charges them with
/// `Interp::poll_limits` when it returns.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct LimitProbe {
    /// Steps the program has left when the operator started.
    pub(crate) steps_left: Option<u64>,
    /// The time limit as a `Clock::mono_ns` instant.
    pub(crate) deadline_ns: Option<u64>,
    /// The memory caps, process-wide and the interpreter's own.
    pub(crate) memory: MemBudget,
}

/// Where an interpreter's own heap count stands (#1567, [`Limits::max_interp_memory`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum InterpMeter {
    /// The interpreter is running: its growth is
    /// [`thread_net_bytes`](crate::memtrack::thread_net_bytes) less `base`.
    Running { base: isize },
    /// It is not: its growth is `used`, fixed until it runs again, so a look
    /// between runs never counts what other interpreters on the thread did.
    Parked { used: isize },
}

impl InterpMeter {
    /// The interpreter's heap growth now, signed.
    pub(crate) fn growth(self) -> isize {
        match self {
            InterpMeter::Running { base } => crate::memtrack::thread_net_bytes() - base,
            InterpMeter::Parked { used } => used,
        }
    }

    /// Start running: from now on, this thread's allocations count.
    pub(crate) fn run(self) -> Self {
        match self {
            InterpMeter::Parked { used } => InterpMeter::Running {
                base: crate::memtrack::thread_net_bytes() - used,
            },
            running => running,
        }
    }

    /// Stop running: freeze the count where it is.
    pub(crate) fn park(self) -> Self {
        InterpMeter::Parked {
            used: self.growth(),
        }
    }
}

/// The memory caps a look at the limits compares with (#1567): the
/// process-wide one ([`Limits::max_memory`]) as `(heap base, max growth)`,
/// and the interpreter's own ([`Limits::max_interp_memory`]) as its meter
/// and max growth. Either, both or neither.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) struct MemBudget {
    pub(crate) process: Option<(usize, usize)>,
    pub(crate) interp: Option<(InterpMeter, usize)>,
}

impl From<Option<(usize, usize)>> for MemBudget {
    /// A process-wide cap alone, as `(heap base, max growth)`.
    fn from(process: Option<(usize, usize)>) -> Self {
        MemBudget {
            process,
            interp: None,
        }
    }
}

impl MemBudget {
    /// No memory cap.
    pub(crate) const NONE: MemBudget = MemBudget {
        process: None,
        interp: None,
    };

    /// Whether taking `bytes` more heap would pass either cap (`bytes` 0:
    /// whether the heap is past one now).
    pub(crate) fn exceeded_by(&self, bytes: usize) -> bool {
        if let Some((base, max)) = self.process
            && crate::memtrack::live_bytes()
                .saturating_sub(base)
                .saturating_add(bytes)
                > max
        {
            return true;
        }
        if let Some((meter, max)) = self.interp
            && (meter.growth().max(0) as usize).saturating_add(bytes) > max
        {
            return true;
        }
        false
    }

    /// The heap growth the caps still allow, the smaller of the two, or
    /// `None` with no cap.
    pub(crate) fn left(&self) -> Option<usize> {
        let process = self.process.map(|(base, max)| {
            max.saturating_sub(crate::memtrack::live_bytes().saturating_sub(base))
        });
        let interp = self
            .interp
            .map(|(meter, max)| max.saturating_sub(meter.growth().max(0) as usize));
        match (process, interp) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (a, b) => a.or(b),
        }
    }

    /// The smaller of the caps themselves (not what is left), or `None`.
    pub(crate) fn tightest_max(&self) -> Option<usize> {
        match (self.process.map(|p| p.1), self.interp.map(|i| i.1)) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (a, b) => a.or(b),
        }
    }

    /// Both caps raised by `margin` bytes.
    pub(crate) fn with_margin(self, margin: usize) -> Self {
        MemBudget {
            process: self
                .process
                .map(|(base, max)| (base, max.saturating_add(margin))),
            interp: self
                .interp
                .map(|(meter, max)| (meter, max.saturating_add(margin))),
        }
    }

    /// The interpreter's meter counting from now if it is parked: for work
    /// done between runs on the interpreter's behalf (writing its PDF), so
    /// what that work allocates counts.
    pub(crate) fn running_now(self) -> Self {
        MemBudget {
            interp: self.interp.map(|(meter, max)| (meter.run(), max)),
            ..self
        }
    }

    /// The same caps with the interpreter's meter replaced.
    pub(crate) fn with_meter(self, meter: InterpMeter) -> Self {
        MemBudget {
            interp: self.interp.map(|(_, max)| (meter, max)),
            ..self
        }
    }
}

// Looks at the limits this thread made through `LimitProbe::check`: a
// unit test of a loop's polling counts them (each test runs on its own
// thread, so the count is its own).
#[cfg(test)]
thread_local! {
    pub(crate) static CHECKS: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

impl LimitProbe {
    /// Nothing to look at: `check` always passes.
    pub(crate) const NONE: LimitProbe = LimitProbe {
        steps_left: None,
        deadline_ns: None,
        memory: MemBudget::NONE,
    };

    /// No limit at all: the same as `== LimitProbe::NONE`, without
    /// comparing every field's value.
    #[inline]
    pub(crate) fn is_none(&self) -> bool {
        self.steps_left.is_none()
            && self.deadline_ns.is_none()
            && self.memory.process.is_none()
            && self.memory.interp.is_none()
    }

    /// Only the memory caps, as `Gfx` holds them (or a process cap alone,
    /// `(heap base, max growth)`). For the PDF writer, which runs after the
    /// program (#1107).
    pub(crate) fn memory_only(budget: impl Into<MemBudget>) -> LimitProbe {
        LimitProbe {
            steps_left: None,
            deadline_ns: None,
            memory: budget.into(),
        }
    }

    /// `StepsExceeded` once `steps` (the work done so far, in steps) passes
    /// what was left, `TimeExceeded` past the deadline, `MemoryExceeded`
    /// past the heap cap: the errors the interpreter's own check between
    /// slices raises.
    pub(crate) fn check(&self, steps: u64) -> Result<(), crate::PsError> {
        #[cfg(test)]
        CHECKS.with(|c| c.set(c.get() + 1));
        if let Some(left) = self.steps_left
            && steps > left
        {
            return Err(crate::PsError::StepsExceeded);
        }
        if let Some(d) = self.deadline_ns
            && crate::clock::Clock::mono_ns() >= d
        {
            return Err(crate::PsError::TimeExceeded);
        }
        if self.memory.exceeded_by(0) {
            return Err(crate::PsError::MemoryExceeded);
        }
        Ok(())
    }

    /// `MemoryExceeded` if taking `bytes` more heap would pass the cap,
    /// before they are taken (`Interp::check_alloc` for a probe).
    pub(crate) fn check_alloc(&self, bytes: usize) -> Result<(), crate::PsError> {
        if self.memory.exceeded_by(bytes) {
            return Err(crate::PsError::MemoryExceeded);
        }
        Ok(())
    }
}

/// Decoded bytes between two looks at the limits from inside a decode filter.
const DECODE_CHECK_EVERY: u64 = 64 * 1024;

/// The limits as every decode filter an interpreter makes sees them (#1187).
///
/// A filter can turn a few KB into gigabytes (FlateDecode, and filters
/// stack), and one operator call can drain it: `image` reading to EOD,
/// `readhexstring` or the scanner skipping whitespace, `flushfile`. The
/// interpreter holds one budget and gives every filter it makes a handle
/// to it, so every read of every layer counts, whoever reads it, and a
/// filter made before `set_limits` obeys the limits set after it. Each
/// pull adds the bytes it decoded; every 64 KiB the filter looks at the
/// probe (time, memory, and the steps left counting a step per KiB). The
/// interpreter takes the whole KiB as steps when it next looks at its
/// limits and refreshes the probe then.
#[derive(Debug)]
pub(crate) struct DecodeBudget {
    /// Some limit is set: the one thing a pull reads when none is.
    active: Cell<bool>,
    probe: Cell<LimitProbe>,
    /// Decoded bytes the interpreter has not taken as steps yet.
    bytes: Cell<u64>,
}

impl Default for DecodeBudget {
    fn default() -> Self {
        DecodeBudget {
            active: Cell::new(false),
            probe: Cell::new(LimitProbe::NONE),
            bytes: Cell::new(0),
        }
    }
}

impl DecodeBudget {
    /// Point the filters at `probe` ([`LimitProbe::NONE`]: no limits).
    pub(crate) fn set_probe(&self, probe: LimitProbe) {
        self.active.set(!probe.is_none());
        self.probe.set(probe);
    }

    /// Give the filters the interpreter's memory meter, now running or
    /// parked (#1567); the rest of the probe stays.
    pub(crate) fn set_interp_meter(&self, meter: InterpMeter) {
        let mut probe = self.probe.get();
        probe.memory = probe.memory.with_meter(meter);
        self.probe.set(probe);
    }

    /// Forget the bytes not yet taken: a new program, or new limits.
    pub(crate) fn reset(&self, probe: LimitProbe) {
        self.set_probe(probe);
        self.bytes.set(0);
    }

    /// Whether any limit is set; with none, a filter skips the budget.
    #[inline]
    pub(crate) fn active(&self) -> bool {
        self.active.get()
    }

    /// Count `n` bytes a filter just decoded. Each whole KiB is a step, and
    /// the step cap is checked as each one is counted, so a drain that runs
    /// past the steps left stops inside the operator doing it, however short
    /// (Codex, PR #1208: a 31 KiB drain under a 20-step cap used to let the
    /// next operator run and take the blame). The clock and the heap cost a
    /// read each, so they are looked at every 64 KiB. Free with no limits.
    #[inline]
    pub(crate) fn charge(&self, n: usize) -> Result<(), crate::PsError> {
        if !self.active.get() {
            return Ok(());
        }
        let before = self.bytes.get();
        let after = before.saturating_add(n as u64);
        self.bytes.set(after);
        if before / 1024 != after / 1024 {
            let probe = self.probe.get();
            if let Some(left) = probe.steps_left
                && after / 1024 > left
            {
                return Err(crate::PsError::StepsExceeded);
            }
            if before / DECODE_CHECK_EVERY != after / DECODE_CHECK_EVERY {
                probe.check(after / 1024)?;
            }
        }
        Ok(())
    }

    /// `MemoryExceeded` if `bytes` more heap would pass the cap: asked
    /// before a read grows its buffer.
    pub(crate) fn check_alloc(&self, bytes: usize) -> Result<(), crate::PsError> {
        self.probe.get().check_alloc(bytes)
    }

    /// The whole KiB decoded since the last call, as steps; the rest stays.
    pub(crate) fn take_steps(&self) -> u64 {
        let b = self.bytes.get();
        self.bytes.set(b % 1024);
        b / 1024
    }
}

/// Why [`Interp::set_limits`](crate::Interp::set_limits) refused a set of
/// limits.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
#[non_exhaustive]
pub enum LimitsError {
    /// `max_memory` was set but [`TrackingAllocator`](crate::TrackingAllocator)
    /// is not the global allocator, so heap use cannot be measured. A limit
    /// that cannot be enforced is refused rather than silently ignored.
    #[error("a memory limit needs pscat::TrackingAllocator installed as the #[global_allocator]")]
    AllocatorNotInstalled,
}

/// What `pscat handwrite --max-pixels N` prints, after `pscat handwrite: `,
/// for an auto-sized page of `w`x`h` device pixels over the cap `limit`.
/// The MCP server reads it back with [`parse_pixel_cap_message`] to answer
/// `output_too_large` with the numbers; the one definition keeps the two in
/// step. Internal: not part of the library's stable surface.
#[doc(hidden)]
pub fn pixel_cap_message(w: u64, h: u64, limit: u64) -> String {
    format!(
        "output too large: {w}x{h} pixels ({}); at most 8000 a side and --max-pixels {limit}",
        w.saturating_mul(h)
    )
}

/// `(width_px, height_px, limit)` from a stderr that holds a
/// [`pixel_cap_message`], or `None`. Internal, like it.
#[doc(hidden)]
pub fn parse_pixel_cap_message(stderr: &str) -> Option<(u64, u64, u64)> {
    let rest = stderr.split_once("output too large: ")?.1;
    let (dims, rest) = rest.split_once(" pixels (")?;
    let (w, h) = dims.split_once('x')?;
    let limit = rest.split_once("--max-pixels ")?.1.lines().next()?.trim();
    Some((w.parse().ok()?, h.parse().ok()?, limit.parse().ok()?))
}

#[cfg(test)]
mod pixel_cap_tests {
    use super::*;

    #[test]
    fn the_pixel_cap_message_reads_back() {
        let m = pixel_cap_message(1700, 4000, 5_000_000);
        assert_eq!(
            m,
            "output too large: 1700x4000 pixels (6800000); at most 8000 a side and --max-pixels 5000000"
        );
        assert_eq!(
            parse_pixel_cap_message(&format!("pscat handwrite: {m}\n")),
            Some((1700, 4000, 5_000_000))
        );
        assert_eq!(parse_pixel_cap_message("something else"), None);
    }
}

#[cfg(test)]
mod interp_memory_tests {
    use super::*;

    /// The library's unit tests run without `TrackingAllocator`: an
    /// interpreter cap is refused as the process one is, and changes nothing.
    #[test]
    fn an_interpreter_cap_needs_the_allocator() {
        assert!(!crate::memtrack::installed());
        let mut it = crate::Interp::new();
        assert_eq!(
            it.set_limits(Limits::none().with_max_interp_memory(1 << 20)),
            Err(LimitsError::AllocatorNotInstalled)
        );
        assert_eq!(it.limits(), Limits::none());
        assert!(!Limits::none().with_max_interp_memory(1).is_none());
    }

    /// A parked meter's growth is fixed; a running one follows the thread.
    #[test]
    fn a_parked_meter_stays_put() {
        let parked = InterpMeter::Parked { used: 100 };
        assert_eq!(parked.growth(), 100);
        assert_eq!(parked.run().park(), InterpMeter::Parked { used: 100 });
        let budget = MemBudget {
            process: None,
            interp: Some((parked, 150)),
        };
        assert!(!budget.exceeded_by(50));
        assert!(budget.exceeded_by(51));
        assert_eq!(budget.left(), Some(50));
        assert_eq!(budget.with_margin(10).left(), Some(60));
        assert_eq!(budget.tightest_max(), Some(150));
    }
}
