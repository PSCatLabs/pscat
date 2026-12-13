//! The error type: [`PsError`].

use thiserror::Error;

/// A PostScript error, named after the PLRM's standard error names.
///
/// A program can catch any of these itself with `stopped`; one that reaches
/// the top level comes back from [`Interp::run_str`](crate::Interp::run_str)
/// and friends. `Display` prints the PLRM name, plus the detail for
/// [`Undefined`](Self::Undefined) and [`Syntax`](Self::Syntax);
/// [`Interp::error_report`](crate::Interp::error_report) gives the full
/// Ghostscript-style report.
///
/// New variants may be added as coverage of the PLRM grows, so the enum is
/// `#[non_exhaustive]`: match on [`name`](Self::name) or keep a `_` arm.
#[derive(Debug, Clone, PartialEq, Error)]
#[non_exhaustive]
pub enum PsError {
    /// An operator needed more operands than the stack held (`stackunderflow`).
    #[error("stackunderflow")]
    StackUnderflow,
    /// Procedure calls nested too deeply, usually runaway recursion (`execstackoverflow`).
    #[error("execstackoverflow")]
    ExecStackOverflow,
    /// An operand had the wrong type (`typecheck`).
    #[error("typecheck")]
    Typecheck,
    /// An operand was out of range (`rangecheck`).
    #[error("rangecheck")]
    Rangecheck,
    /// A name was not found in any dictionary on the dictionary stack (`undefined`); holds the name.
    #[error("undefined in {0}")]
    Undefined(String),
    /// A numeric result could not be represented, such as division by zero (`undefinedresult`).
    #[error("undefinedresult")]
    UndefinedResult,
    /// `counttomark`, `]` or `>>` found no mark on the stack (`unmatchedmark`).
    #[error("unmatchedmark")]
    UnmatchedMark,
    /// A path operator needed a current point and there was none (`nocurrentpoint`).
    #[error("nocurrentpoint")]
    NoCurrentPoint,
    /// `exit` was used outside a loop (`invalidexit`).
    #[error("invalidexit")]
    InvalidExit,
    /// `end` would have popped a permanent dictionary (`dictstackunderflow`).
    #[error("dictstackunderflow")]
    DictStackUnderflow,
    /// `begin` would have made the dictionary stack deeper than `MaxDictStack`
    /// allows, 500 (`dictstackoverflow`, #1789). The dictionary stays on the
    /// operand stack.
    #[error("dictstackoverflow")]
    DictStackOverflow,
    /// A font dictionary was malformed or a font operation was invalid (`invalidfont`).
    #[error("invalidfont")]
    InvalidFont,
    /// A write to a read-only array (`invalidaccess`, #1189).
    #[error("invalidaccess")]
    InvalidAccess,
    /// A file was opened with a mode that is not allowed (`invalidfileaccess`).
    #[error("invalidfileaccess")]
    InvalidFileAccess,
    /// A file named by `run` or `file` was not found (`undefinedfilename`).
    #[error("undefinedfilename")]
    UndefinedFilename,
    /// The scanner could not read the program text (`syntaxerror`); holds a detail message.
    #[error("syntaxerror: {0}")]
    Syntax(String),
    /// An implementation limit was exceeded (`limitcheck`).
    #[error("limitcheck")]
    Limitcheck,
    /// An input/output operation failed (`ioerror`).
    #[error("ioerror")]
    Io,
    /// `restore` was given a save object it cannot restore to (`invalidrestore`).
    #[error("invalidrestore")]
    InvalidRestore,
    /// `findresource` found no resource with that name (`undefinedresource`).
    #[error("undefinedresource")]
    UndefinedResource,
    /// `setpagedevice` cannot make the page asked for: a malformed or
    /// unusable `/PageSize`, or one over the page limits
    /// (`configurationerror`, as Ghostscript raises for it; #909).
    #[error("configurationerror")]
    ConfigurationError,
    /// The program ran more steps than [`Limits::max_steps`](crate::Limits::max_steps)
    /// allows (`limitexceeded`; see [`limit`](Self::limit)). Unlike every error
    /// above, a program **cannot catch this one**: `stopped` does not see it, so
    /// a runaway program cannot loop around the limit. It is also never written
    /// to `$error`.
    #[error("limitexceeded: steps")]
    StepsExceeded,
    /// The program ran longer than [`Limits::max_time`](crate::Limits::max_time)
    /// (`limitexceeded`). Uncatchable, like [`StepsExceeded`](Self::StepsExceeded).
    #[error("limitexceeded: time")]
    TimeExceeded,
    /// The program grew the heap by more than
    /// [`Limits::max_memory`](crate::Limits::max_memory) (`limitexceeded`).
    /// Uncatchable, like [`StepsExceeded`](Self::StepsExceeded).
    #[error("limitexceeded: memory")]
    MemoryExceeded,
    /// The host stopped the program through the flag it gave
    /// [`Interp::set_interrupt`](crate::Interp::set_interrupt) (`interrupt`,
    /// the PLRM's name for an external request to stop). Uncatchable, like a
    /// limit error.
    #[error("interrupt")]
    Interrupted,
    /// pscat itself panicked while running the program: a bug in pscat (or
    /// in a host operator), never in the program. Holds the panic's
    /// message. When it comes from the interpreter's own run, that
    /// interpreter is poisoned
    /// ([`Interp::poisoned`](crate::Interp::poisoned)): every later run on
    /// it returns this error again. A host operator can also return one it
    /// got from another interpreter; then only that other one is poisoned,
    /// so look at `poisoned()`, not the error, to decide what to drop. Uncatchable, like a limit error; not a
    /// PLRM error, so its [`name`](Self::name) is pscat's own `panic`.
    /// Returned only by a build that unwinds on panic (see the `host`
    /// module's "Panics" section).
    #[error("panic: {0}")]
    Panicked(String),
    /// A decode filter whose data source is a procedure ran out of data and
    /// needs the interpreter to call it (#1697). An internal signal between
    /// the file layer and the interpreter, which runs the procedure and
    /// tries again: it never reaches a program, `$error` or a host (the
    /// interpreter turns one that nothing can serve into `ioerror`).
    #[doc(hidden)]
    #[error("needinput")]
    NeedInput,
}

impl PsError {
    /// For a reader that cannot start over when a procedure source runs dry
    /// (#1697: a mesh `DataSource`, a threshold file, `pdfmark` data,
    /// `readreals`): [`NeedInput`](Self::NeedInput) is an `ioerror` there, as
    /// any other read that fails half way is, and everything else is as it
    /// was. Without it the interpreter would run the operator again over a
    /// file that has already given up some of its bytes.
    pub(crate) fn without_feed(self) -> PsError {
        match self {
            PsError::NeedInput => PsError::Io,
            e => e,
        }
    }

    /// Which [`Limit`](crate::Limit) a program passed, if this error is a
    /// limit error ([`StepsExceeded`](Self::StepsExceeded),
    /// [`TimeExceeded`](Self::TimeExceeded) or
    /// [`MemoryExceeded`](Self::MemoryExceeded)); `None` for every other error.
    /// A limit error is never catchable with `stopped`.
    ///
    /// ```
    /// use pscat::{Interp, Limit, Limits};
    /// let mut interp = Interp::new();
    /// interp.set_limits(Limits::none().with_max_steps(1_000))?;
    /// let err = interp.run_str("{ } loop").unwrap_err();
    /// assert_eq!(err.limit(), Some(Limit::Steps));
    /// # Ok::<(), pscat::LimitsError>(())
    /// ```
    pub fn limit(&self) -> Option<crate::Limit> {
        match self {
            PsError::StepsExceeded => Some(crate::Limit::Steps),
            PsError::TimeExceeded => Some(crate::Limit::Time),
            PsError::MemoryExceeded => Some(crate::Limit::Memory),
            _ => None,
        }
    }

    /// Whether `stopped` must let this error through: a limit error, or
    /// [`Interrupted`](Self::Interrupted) however it arose (the flag, or a
    /// host operator returning it). Either stops the program from outside
    /// it, so catching one would let a program carry on past its stop.
    /// [`Panicked`](Self::Panicked) too: a host operator that relays another
    /// interpreter's panic with `?` must not let this program catch it.
    pub(crate) fn is_uncatchable(&self) -> bool {
        self.limit().is_some() || matches!(self, PsError::Interrupted | PsError::Panicked(_))
    }

    /// The bare PLRM error name, without any payload detail — what a real
    /// interpreter would report as the error's name.
    pub fn name(&self) -> &'static str {
        match self {
            PsError::StackUnderflow => "stackunderflow",
            PsError::ExecStackOverflow => "execstackoverflow",
            PsError::Typecheck => "typecheck",
            PsError::Rangecheck => "rangecheck",
            PsError::Undefined(_) => "undefined",
            PsError::UndefinedResult => "undefinedresult",
            PsError::UnmatchedMark => "unmatchedmark",
            PsError::NoCurrentPoint => "nocurrentpoint",
            PsError::InvalidExit => "invalidexit",
            PsError::DictStackUnderflow => "dictstackunderflow",
            PsError::DictStackOverflow => "dictstackoverflow",
            PsError::InvalidFont => "invalidfont",
            PsError::InvalidAccess => "invalidaccess",
            PsError::InvalidFileAccess => "invalidfileaccess",
            PsError::UndefinedFilename => "undefinedfilename",
            PsError::Syntax(_) => "syntaxerror",
            PsError::Limitcheck => "limitcheck",
            PsError::Io => "ioerror",
            PsError::InvalidRestore => "invalidrestore",
            PsError::UndefinedResource => "undefinedresource",
            PsError::ConfigurationError => "configurationerror",
            PsError::StepsExceeded | PsError::TimeExceeded | PsError::MemoryExceeded => {
                "limitexceeded"
            }
            PsError::Interrupted => "interrupt",
            PsError::Panicked(_) => "panic",
            // Never raised to a program; `ioerror` if one leaks.
            PsError::NeedInput => "ioerror",
        }
    }

    /// The inverse of [`PsError::name`], for rebuilding the error a
    /// `stopped` recorded in `$error` (issue #142).
    ///
    /// `$error` is the authority rather than any Rust-side cache,
    /// because it is a VM dict: a `restore` rolls it back like anything
    /// else, and can leave it naming an *earlier* error than the one
    /// last caught. `command` supplies `undefined`'s payload, which
    /// `$error` keeps in its own `/command` entry. `syntaxerror`'s
    /// detail has nowhere to live in `$error`, so it comes back empty —
    /// callers that still hold the original should prefer it.
    #[doc(hidden)]
    pub fn from_name(name: &str, command: Option<String>) -> Option<PsError> {
        Some(match name {
            "stackunderflow" => PsError::StackUnderflow,
            "execstackoverflow" => PsError::ExecStackOverflow,
            "typecheck" => PsError::Typecheck,
            "rangecheck" => PsError::Rangecheck,
            "undefined" => PsError::Undefined(command.unwrap_or_default()),
            "undefinedresult" => PsError::UndefinedResult,
            "unmatchedmark" => PsError::UnmatchedMark,
            "nocurrentpoint" => PsError::NoCurrentPoint,
            "invalidexit" => PsError::InvalidExit,
            "dictstackunderflow" => PsError::DictStackUnderflow,
            "dictstackoverflow" => PsError::DictStackOverflow,
            "invalidfont" => PsError::InvalidFont,
            "invalidaccess" => PsError::InvalidAccess,
            "invalidfileaccess" => PsError::InvalidFileAccess,
            "undefinedfilename" => PsError::UndefinedFilename,
            "syntaxerror" => PsError::Syntax(String::new()),
            "limitcheck" => PsError::Limitcheck,
            "ioerror" => PsError::Io,
            "invalidrestore" => PsError::InvalidRestore,
            "undefinedresource" => PsError::UndefinedResource,
            "configurationerror" => PsError::ConfigurationError,
            // Not here: `limitexceeded`, `interrupt` and `panic` are never caught,
            // so `$error` never holds them and there is nothing to rebuild.
            _ => return None,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::PsError;

    /// A sample of every variant, written as an exhaustive `match` so
    /// that adding a `PsError` variant fails to *compile* until it is
    /// listed here. A hand-written array would silently omit it, and
    /// `from_name`'s `_ => None` would then make a top-level `stop` go
    /// quiet for that error kind — the exact regression the round-trip
    /// test below exists to prevent (review of PR #138).
    fn sample_of(e: &PsError) -> PsError {
        match e {
            PsError::StackUnderflow => PsError::StackUnderflow,
            PsError::ExecStackOverflow => PsError::ExecStackOverflow,
            PsError::Typecheck => PsError::Typecheck,
            PsError::Rangecheck => PsError::Rangecheck,
            PsError::Undefined(n) => PsError::Undefined(n.clone()),
            PsError::UndefinedResult => PsError::UndefinedResult,
            PsError::UnmatchedMark => PsError::UnmatchedMark,
            PsError::NoCurrentPoint => PsError::NoCurrentPoint,
            PsError::InvalidExit => PsError::InvalidExit,
            PsError::DictStackUnderflow => PsError::DictStackUnderflow,
            PsError::DictStackOverflow => PsError::DictStackOverflow,
            PsError::InvalidFont => PsError::InvalidFont,
            PsError::InvalidAccess => PsError::InvalidAccess,
            PsError::InvalidFileAccess => PsError::InvalidFileAccess,
            PsError::UndefinedFilename => PsError::UndefinedFilename,
            PsError::Syntax(d) => PsError::Syntax(d.clone()),
            PsError::Limitcheck => PsError::Limitcheck,
            PsError::Io => PsError::Io,
            PsError::InvalidRestore => PsError::InvalidRestore,
            PsError::UndefinedResource => PsError::UndefinedResource,
            PsError::ConfigurationError => PsError::ConfigurationError,
            PsError::StepsExceeded => PsError::StepsExceeded,
            PsError::TimeExceeded => PsError::TimeExceeded,
            PsError::MemoryExceeded => PsError::MemoryExceeded,
            // Like the limit errors, never caught, so never in `$error`
            // and not in the round trip below.
            PsError::Interrupted => PsError::Interrupted,
            PsError::Panicked(m) => PsError::Panicked(m.clone()),
            PsError::NeedInput => PsError::NeedInput,
        }
    }

    /// Every variant must survive the round trip, or a `stop` re-raise
    /// would silently drop an error kind (issue #142).
    #[test]
    fn every_error_name_rebuilds_into_its_own_variant() {
        for e in [
            PsError::StackUnderflow,
            PsError::ExecStackOverflow,
            PsError::Typecheck,
            PsError::Rangecheck,
            PsError::Undefined("thing".to_string()),
            PsError::UndefinedResult,
            PsError::UnmatchedMark,
            PsError::NoCurrentPoint,
            PsError::InvalidExit,
            PsError::DictStackUnderflow,
            PsError::DictStackOverflow,
            PsError::InvalidFont,
            PsError::InvalidAccess,
            PsError::InvalidFileAccess,
            PsError::UndefinedFilename,
            PsError::Syntax(String::new()),
            PsError::Limitcheck,
            PsError::Io,
            PsError::InvalidRestore,
            PsError::UndefinedResource,
            PsError::ConfigurationError,
        ] {
            // Routing through the exhaustive match is what ties this
            // list to the enum: a new variant stops it compiling.
            let e = sample_of(&e);
            let command = match &e {
                PsError::Undefined(n) => Some(n.clone()),
                _ => None,
            };
            assert_eq!(
                PsError::from_name(e.name(), command).as_ref(),
                Some(&e),
                "{} did not round-trip through its own name",
                e.name()
            );
        }
        assert_eq!(PsError::from_name("notanerror", None), None);
    }

    /// A limit error (issue #604) is not a catchable error: `stopped` never
    /// records it, so `$error` never names it and there is nothing to
    /// rebuild or re-raise.
    #[test]
    fn a_limit_error_has_a_name_but_no_errordict_handler() {
        let e = PsError::MemoryExceeded;
        assert_eq!(e.name(), "limitexceeded");
        assert_eq!(e.to_string(), "limitexceeded: memory");
        assert_eq!(e.limit(), Some(crate::Limit::Memory));
        assert_eq!(PsError::Typecheck.limit(), None);
        assert_eq!(PsError::from_name("limitexceeded", None), None);
        assert!(sample_of(&e) == e);
        let mut errordict = crate::object::Dict::new();
        crate::ops::misc::install_errordict(&mut errordict);
        assert!(errordict.get("limitexceeded").is_none());
    }

    /// `errordict` has a handler for every error the interpreter can
    /// raise (issue #372), or `errordict /name get exec` would be an
    /// `undefined` error again for that name. Same list as above, so a
    /// new variant without a handler fails here.
    #[test]
    fn every_error_name_has_an_errordict_handler() {
        let mut errordict = crate::object::Dict::new();
        crate::ops::misc::install_errordict(&mut errordict);
        for e in [
            PsError::StackUnderflow,
            PsError::ExecStackOverflow,
            PsError::Typecheck,
            PsError::Rangecheck,
            PsError::Undefined("thing".to_string()),
            PsError::UndefinedResult,
            PsError::UnmatchedMark,
            PsError::NoCurrentPoint,
            PsError::InvalidExit,
            PsError::DictStackUnderflow,
            PsError::DictStackOverflow,
            PsError::InvalidFont,
            PsError::InvalidAccess,
            PsError::InvalidFileAccess,
            PsError::UndefinedFilename,
            PsError::Syntax(String::new()),
            PsError::Limitcheck,
            PsError::Io,
            PsError::InvalidRestore,
            PsError::UndefinedResource,
            PsError::ConfigurationError,
        ] {
            let e = sample_of(&e);
            assert!(
                errordict.get(e.name()).is_some(),
                "errordict has no handler for {}",
                e.name()
            );
        }
    }
}
