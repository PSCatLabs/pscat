//! Places where a unit test can make pscat panic on purpose (#1560), to
//! show that a panic deep inside the interpreter, while it holds its own
//! borrows, is contained at the `Interp` boundary and leaves the state it
//! shares with other interpreters whole.
//!
//! [`hit`] is a no-op outside `cargo test` of this crate, so it costs
//! nothing in any build a user runs. A test arms one site by name for the
//! current thread with [`arm`]; the next `hit` of that name panics and
//! disarms it.

#[cfg(test)]
thread_local! {
    static ARMED: std::cell::Cell<Option<&'static str>> = const { std::cell::Cell::new(None) };
}

/// Panic here if a test armed `site` on this thread.
#[inline(always)]
pub(crate) fn hit(site: &'static str) {
    #[cfg(test)]
    if ARMED.with(|a| a.get() == Some(site)) {
        ARMED.with(|a| a.set(None));
        panic!("failpoint {site}");
    }
    #[cfg(not(test))]
    let _ = site;
}

/// Make the next [`hit`] of `site` on this thread panic (`None` disarms).
#[cfg(test)]
pub(crate) fn arm(site: Option<&'static str>) {
    ARMED.with(|a| a.set(site));
}
