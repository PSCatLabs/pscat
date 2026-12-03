//! The C ABI by handle (#1562): one [`Interp`] per opaque handle, so a host
//! written in C, Swift, Python or anything with a C FFI can hold several
//! interpreters, define inputs, call a program's procedure again and again,
//! and read the pixels.
//!
//! Built only with the `capi` feature. The contract a C caller relies on is
//! `include/pscat.h`; the guide is `docs/guides/c-api.md`. This file keeps
//! the two in step: `tests/capi.rs` fails when the header and the exports
//! below name different functions.
//!
//! The shape follows psanim's native library (PSCatLabs/psanim#166) where
//! that is cheap, so a host can drive both the same way: an options struct
//! where zero means the default, return codes 0 (ok), 1 (an error, read with
//! [`pscat_error`]) and -1 (a null or unknown handle), the error as JSON and
//! as text, and pixels by pointer or by copy.
//!
//! Rules every function here keeps:
//!
//! - **No panic crosses the boundary.** Each body runs under
//!   `catch_unwind`. A panic poisons the handle: every later call on it
//!   fails with kind `panic` until it is closed. The run entries
//!   (`run_source`, `redraw_named`, `redraw_init`) contain their own panics
//!   already (#1560) and poison the interpreter; [`pscat_poisoned`] reports
//!   either.
//! - **A handle is checked before it is touched.** The live handles are in
//!   a process-wide table with the thread that opened each, so a null
//!   pointer, a closed handle (until its address is reused by a later
//!   open) and a pointer that never was a handle are -1 without being
//!   dereferenced, and a call from another thread is -2 and does nothing:
//!   [`Interp`] is not `Send` (it shares the thread's name table), so a
//!   handle lives and dies on the thread that opened it.
//! - **A refused call changes nothing** and reads nothing from the
//!   interpreter: a bad argument (a null pointer, text that is not UTF-8, a
//!   number that is not finite) or a call to a name that is not a
//!   procedure leaves the handle as it was, and its error carries no
//!   details from an earlier run.

use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::ffi::{CStr, CString, c_char};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::Mutex;
use std::thread::{self, ThreadId};
use std::time::Duration;

use crate::error::PsError;
use crate::host::{ErrorDetails, Value};
use crate::{Interp, Limits};

/// Success.
pub const PSCAT_OK: i32 = 0;
/// The call failed; [`pscat_error`] and [`pscat_error_text`] say why.
pub const PSCAT_ERROR: i32 = 1;
/// A null pointer, or one that is not a live handle. Nothing was done.
pub const PSCAT_BAD_HANDLE: i32 = -1;
/// The handle belongs to another thread. Nothing was done.
pub const PSCAT_WRONG_THREAD: i32 = -2;

/// [`PscatOptions::flags`]: confine file reads to `read_roots` (none: the
/// embedded `lib/` only).
pub const PSCAT_CONFINE_READS: u32 = 1;
/// [`PscatOptions::flags`]: collect what the program prints for
/// [`pscat_output`] instead of writing it to the process's stdout.
pub const PSCAT_CAPTURE_OUTPUT: u32 = 2;
/// [`PscatOptions::flags`]: [`pscat_copy_pixels`] copies premultiplied RGBA
/// instead of straight.
pub const PSCAT_PREMULTIPLIED: u32 = 4;
/// [`PscatOptions::flags`]: a transparent page instead of opaque white
/// ([`Interp::set_transparent_background`]), for a picture placed over
/// something else.
pub const PSCAT_TRANSPARENT: u32 = 8;

/// The longest `timeout_ms` taken as given: a year.
const MAX_TIMEOUT_MS: u64 = 365 * 24 * 60 * 60 * 1000;

const KNOWN_FLAGS: u32 =
    PSCAT_CONFINE_READS | PSCAT_CAPTURE_OUTPUT | PSCAT_PREMULTIPLIED | PSCAT_TRANSPARENT;

/// How a handle is opened (`pscat_options` in the header). All zeros, or a
/// null pointer, is the default.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct PscatOptions {
    /// Page width in points; with `height`, a page the program cannot
    /// resize. Both 0: US Letter, which `setpagedevice` may change.
    pub width: u32,
    /// Page height in points.
    pub height: u32,
    /// Device pixels per point (dpi / 72); 0 for 1.
    pub scale: f64,
    /// Steps each run or call may take; 0 for no cap.
    pub max_steps: u64,
    /// Wall-clock milliseconds each run or call may take; 0 for no cap.
    /// More than a year counts as a year.
    pub timeout_ms: u64,
    /// `PSCAT_*` flag bits.
    pub flags: u32,
    /// Directories reads are confined to, under [`PSCAT_CONFINE_READS`]:
    /// `read_root_count` NUL-terminated UTF-8 paths.
    pub read_roots: *const *const c_char,
    /// How many entries `read_roots` has.
    pub read_root_count: usize,
    /// Must be zero: room for later options without changing the layout.
    pub reserved: [u64; 4],
}

/// An open interpreter (`pscat_interp` in the header, opaque to C).
pub struct PscatInterp {
    interp: Interp,
    flags: u32,
    /// The message of a panic caught here, outside the run entries' own
    /// containment.
    poisoned: Option<String>,
    /// The last error as JSON and as text; empty after a success.
    error_json: CString,
    error_text: CString,
    /// What [`pscat_output`] handed out last.
    output: Vec<u8>,
    /// What [`pscat_shown_text`] handed out last.
    shown_text: CString,
}

/// Live handles, with the thread that opened each.
static LIVE: Mutex<BTreeMap<usize, ThreadId>> = Mutex::new(BTreeMap::new());

thread_local! {
    /// Why the last [`pscat_open`] on this thread failed.
    static OPEN_ERROR: RefCell<CString> = RefCell::new(CString::default());
}

/// The live-handle table. A panic while it was held (there is no code that
/// can panic there) would not make the table wrong, so a poisoned lock is
/// taken as it is.
fn live() -> std::sync::MutexGuard<'static, BTreeMap<usize, ThreadId>> {
    LIVE.lock().unwrap_or_else(|e| e.into_inner())
}

/// `h` as a handle this thread may use, or the status saying why not.
fn resolve<'a>(h: *mut PscatInterp) -> Result<&'a mut PscatInterp, i32> {
    if h.is_null() {
        return Err(PSCAT_BAD_HANDLE);
    }
    match live().get(&(h as usize)) {
        None => Err(PSCAT_BAD_HANDLE),
        Some(owner) if *owner != thread::current().id() => Err(PSCAT_WRONG_THREAD),
        // SAFETY: the address is in the live table, so it came from
        // `Box::into_raw` in `pscat_open` and has not been closed; the
        // owner is this thread, and the handle is only ever used on it, one
        // call at a time (no call re-enters the library), so no other
        // reference to it exists.
        Some(_) => Ok(unsafe { &mut *h }),
    }
}

/// Run `f` so that no panic leaves this function; the payload is dropped
/// under a catch of its own, and forgotten if dropping it panics too.
fn guarded<T>(f: impl FnOnce() -> T) -> Result<T, String> {
    catch_unwind(AssertUnwindSafe(f)).map_err(|payload| {
        let message = crate::host::panic_message(&*payload);
        if let Err(again) = catch_unwind(AssertUnwindSafe(|| drop(payload))) {
            std::mem::forget(again);
        }
        message
    })
}

/// Text as a C string: an interior NUL (a program's own bytes can reach an
/// error message) becomes U+FFFD rather than cutting the text short.
fn c_string(text: &str) -> CString {
    CString::new(text.replace('\0', "\u{FFFD}")).unwrap_or_default()
}

/// Why a call failed, before it is written into the handle.
struct Failure {
    json: serde_json::Value,
    text: String,
}

impl Failure {
    /// A call refused before any PostScript ran: no run details.
    fn refused(kind: &str, message: &str, command: Option<&str>) -> Failure {
        Failure {
            json: serde_json::json!({
                "kind": kind,
                "message": message,
                "command": command,
                "line": null,
                "file": null,
                "limit": null,
                "detail": null,
                "backtrace": [],
            }),
            text: match command {
                Some(c) => format!("%%[ Error: {kind}; OffendingCommand: {c} ]%%"),
                None => format!("{kind}: {message}"),
            },
        }
    }

    /// A bad argument from the host.
    fn argument(message: &str) -> Failure {
        Failure::refused("argument", message, None)
    }

    /// A program run that failed: its details as the interpreter has them.
    fn run(interp: &Interp, err: &PsError) -> Failure {
        // A poisoned interpreter's state is wherever the panic left it, so
        // its details are not read.
        if let PsError::Panicked(message) = err {
            return Failure::panic(message);
        }
        let ErrorDetails {
            name,
            command,
            line,
            file,
            limit,
            detail,
            backtrace,
            ..
        } = interp.error_details(err);
        let backtrace: Vec<_> = backtrace
            .iter()
            .map(|f| {
                serde_json::json!({
                    "procedure": f.procedure,
                    "element": f.element,
                    "excerpt": f.excerpt,
                    "line": f.line,
                    "file": f.file,
                })
            })
            .collect();
        Failure {
            json: serde_json::json!({
                "kind": name,
                "message": err.to_string(),
                "command": command,
                "line": line,
                "file": file,
                "limit": limit.map(|l| l.name()),
                "detail": detail,
                "backtrace": backtrace,
            }),
            text: interp.error_report(err),
        }
    }

    /// A panic: the handle is poisoned.
    fn panic(message: &str) -> Failure {
        Failure::refused("panic", message, None)
    }
}

impl PscatInterp {
    fn clear_error(&mut self) {
        self.error_json = CString::default();
        self.error_text = CString::default();
    }

    fn set_error(&mut self, failure: Failure) {
        self.error_json = c_string(&failure.json.to_string());
        self.error_text = c_string(&failure.text);
    }

    /// The poison message, from a panic caught here or inside a run.
    fn poison(&self) -> Option<String> {
        self.poisoned
            .clone()
            .or_else(|| self.interp.poisoned().map(str::to_string))
    }
}

/// The body of every call that returns a status: resolve the handle, clear
/// its error, refuse a poisoned one, run `f`, and turn a panic into a
/// poisoned handle.
fn status_call(
    h: *mut PscatInterp,
    f: impl FnOnce(&mut PscatInterp) -> Result<(), Failure>,
) -> i32 {
    // Set once the handle is known good, so a panic can poison it.
    let resolved: Cell<*mut PscatInterp> = Cell::new(std::ptr::null_mut());
    let outcome = guarded(|| {
        let handle = match resolve(h) {
            Ok(handle) => handle,
            Err(status) => return status,
        };
        resolved.set(h);
        handle.clear_error();
        if let Some(message) = handle.poison() {
            handle.set_error(Failure::panic(&message));
            return PSCAT_ERROR;
        }
        match f(handle) {
            Ok(()) => PSCAT_OK,
            Err(failure) => {
                handle.set_error(failure);
                PSCAT_ERROR
            }
        }
    });
    match outcome {
        Ok(status) => status,
        Err(message) => {
            let h = resolved.get();
            if h.is_null() {
                return PSCAT_BAD_HANDLE;
            }
            // SAFETY: `resolved` is set only after `resolve` accepted `h` on
            // this thread, and the closure that borrowed it has unwound.
            let handle = unsafe { &mut *h };
            handle.poisoned = Some(message.clone());
            // Building the error allocates; if even that panics, the
            // handle is still poisoned and says so through the status.
            let _ = guarded(|| handle.set_error(Failure::panic(&message)));
            PSCAT_ERROR
        }
    }
}

/// The body of a getter: the handle resolved and not poisoned, or
/// `fallback`. A panic inside poisons the handle and gives `fallback`.
fn getter<T: Copy>(h: *mut PscatInterp, fallback: T, f: impl FnOnce(&mut PscatInterp) -> T) -> T {
    let resolved: Cell<*mut PscatInterp> = Cell::new(std::ptr::null_mut());
    let outcome = guarded(|| {
        let Ok(handle) = resolve(h) else {
            return fallback;
        };
        resolved.set(h);
        if handle.poison().is_some() {
            return fallback;
        }
        f(handle)
    });
    outcome.unwrap_or_else(|message| {
        let h = resolved.get();
        if !h.is_null() {
            // SAFETY: as in `status_call`.
            let handle = unsafe { &mut *h };
            handle.poisoned = Some(message);
        }
        fallback
    })
}

/// A NUL-terminated UTF-8 argument, or the failure naming it.
///
/// # Safety
/// `p` is null or points at a NUL-terminated string.
unsafe fn utf8_arg<'a>(p: *const c_char, what: &str) -> Result<&'a str, Failure> {
    if p.is_null() {
        return Err(Failure::argument(&format!("{what} is NULL")));
    }
    // SAFETY: the caller's contract.
    unsafe { CStr::from_ptr(p) }
        .to_str()
        .map_err(|_| Failure::argument(&format!("{what} is not UTF-8")))
}

/// `len` bytes at `p` (null is allowed with `len` 0).
///
/// # Safety
/// `p` is null or points at `len` readable bytes.
unsafe fn bytes_arg<'a, T>(p: *const T, len: usize, what: &str) -> Result<&'a [T], Failure> {
    if len == 0 {
        return Ok(&[]);
    }
    if p.is_null() {
        return Err(Failure::argument(&format!(
            "{what} is NULL with a nonzero length"
        )));
    }
    // SAFETY: the caller's contract.
    Ok(unsafe { std::slice::from_raw_parts(p, len) })
}

/// The library's version, a static NUL-terminated string.
#[unsafe(no_mangle)]
pub extern "C" fn pscat_version() -> *const c_char {
    concat!(env!("CARGO_PKG_VERSION"), "\0").as_ptr().cast()
}

/// Open an interpreter. `opts` may be null for the defaults. Returns the
/// handle, or null with the reason in [`pscat_open_error`].
///
/// # Safety
/// `opts` is null or points at a `pscat_options`; its `read_roots` holds
/// `read_root_count` NUL-terminated strings.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pscat_open(opts: *const PscatOptions) -> *mut PscatInterp {
    let opened = guarded(|| {
        // SAFETY: the caller's contract.
        let opts = if opts.is_null() {
            None
        } else {
            Some(unsafe { *opts })
        };
        // SAFETY: the caller's contract.
        let handle = unsafe { open(opts.as_ref()) }?;
        let owner = thread::current().id();
        let h = Box::into_raw(Box::new(handle));
        live().insert(h as usize, owner);
        Ok(h)
    });
    let (h, message) = match opened {
        Ok(Ok(h)) => (h, String::new()),
        Ok(Err(message)) => (std::ptr::null_mut(), message),
        Err(panic) => (std::ptr::null_mut(), format!("panic: {panic}")),
    };
    // `try_with`: nothing to record into while the thread is being torn down.
    let _ = OPEN_ERROR.try_with(|e| *e.borrow_mut() = c_string(&message));
    h
}

/// [`pscat_open`]'s work, every refusal first.
///
/// # Safety
/// As [`pscat_open`].
unsafe fn open(opts: Option<&PscatOptions>) -> Result<PscatInterp, String> {
    let zero = PscatOptions {
        width: 0,
        height: 0,
        scale: 0.0,
        max_steps: 0,
        timeout_ms: 0,
        flags: 0,
        read_roots: std::ptr::null(),
        read_root_count: 0,
        reserved: [0; 4],
    };
    let o = opts.unwrap_or(&zero);
    if o.reserved != [0; 4] {
        return Err("options: reserved must be zero".into());
    }
    if o.flags & !KNOWN_FLAGS != 0 {
        return Err(format!(
            "options: unknown flag bits {:#x}",
            o.flags & !KNOWN_FLAGS
        ));
    }
    if (o.width == 0) != (o.height == 0) {
        return Err("options: give both width and height, or neither".into());
    }
    let scale = if o.scale == 0.0 { 1.0 } else { o.scale };
    if !(scale.is_finite() && scale > 0.0 && scale <= f32::MAX as f64) {
        return Err(format!(
            "options: scale {scale} is not a positive finite number"
        ));
    }
    let roots = if o.flags & PSCAT_CONFINE_READS != 0 {
        // SAFETY: the caller's contract.
        let list = unsafe { bytes_arg(o.read_roots, o.read_root_count, "read_roots") }
            .map_err(|f| f.text)?;
        let mut roots = Vec::with_capacity(list.len());
        for (i, &p) in list.iter().enumerate() {
            // SAFETY: the caller's contract.
            let root = unsafe { utf8_arg(p, &format!("read_roots[{i}]")) }.map_err(|f| f.text)?;
            roots.push(root.to_string());
        }
        Some(roots)
    } else if o.read_root_count != 0 {
        return Err("options: read_roots given without PSCAT_CONFINE_READS".into());
    } else {
        None
    };
    let mut interp = if o.width == 0 {
        Interp::new_scaled(scale as f32)
    } else {
        Interp::with_page_scaled(o.width, o.height, scale as f32)
    }
    .ok_or_else(|| {
        format!(
            "options: the page is unusable at scale {scale} (zero, or over 8000 pixels on a side)"
        )
    })?;
    let mut limits = Limits::none();
    if o.max_steps != 0 {
        limits = limits.with_max_steps(o.max_steps);
    }
    if o.timeout_ms != 0 {
        // A deadline near the top of the clock's range wraps inside the
        // interpreter and fires at once, so a budget past a year (a C
        // host's UINT64_MAX for "forever") is held to a year.
        limits.max_time = Some(Duration::from_millis(o.timeout_ms.min(MAX_TIMEOUT_MS)));
    }
    interp
        .set_limits(limits)
        .map_err(|e| format!("options: {e}"))?;
    if let Some(roots) = roots {
        interp
            .set_read_roots(&roots)
            .map_err(|e| format!("options: read_roots: {e}"))?;
    }
    if o.flags & PSCAT_CAPTURE_OUTPUT != 0 {
        interp.capture_stdout();
    }
    if o.flags & PSCAT_TRANSPARENT != 0 {
        interp.set_transparent_background();
    }
    Ok(PscatInterp {
        interp,
        flags: o.flags,
        poisoned: None,
        error_json: CString::default(),
        error_text: CString::default(),
        output: Vec::new(),
        shown_text: CString::default(),
    })
}

/// Why the last [`pscat_open`] on this thread returned null; empty after
/// one that succeeded. Valid until the next `pscat_open` on this thread.
#[unsafe(no_mangle)]
pub extern "C" fn pscat_open_error() -> *const c_char {
    guarded(|| OPEN_ERROR.with(|e| e.borrow().as_ptr())).unwrap_or(c"".as_ptr())
}

/// Close a handle and free everything it holds. Null is a no-op (0). -1
/// for a pointer that is not a live handle, -2 from another thread (the
/// handle stays open: only its own thread may free it).
///
/// # Safety
/// `h` is null or a pointer `pscat_open` returned.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pscat_close(h: *mut PscatInterp) -> i32 {
    if h.is_null() {
        return PSCAT_OK;
    }
    let taken = guarded(|| {
        let mut live = live();
        match live.get(&(h as usize)) {
            None => Err(PSCAT_BAD_HANDLE),
            Some(owner) if *owner != thread::current().id() => Err(PSCAT_WRONG_THREAD),
            Some(_) => {
                live.remove(&(h as usize));
                Ok(())
            }
        }
    });
    match taken {
        Ok(Ok(())) => {
            // SAFETY: the address was live and is now out of the table, so
            // this is the one place that frees it.
            let handle = unsafe { Box::from_raw(h) };
            // A poisoned interpreter's drop is supported (#1560); a panic in
            // it is caught here and the rest leaks.
            let _ = guarded(|| drop(handle));
            PSCAT_OK
        }
        Ok(Err(status)) => status,
        Err(_) => PSCAT_BAD_HANDLE,
    }
}

/// Run program text (`len` bytes; binary and Latin-1 are fine) to
/// completion. A DOS EPS file runs its PostScript section.
///
/// # Safety
/// `h` is null or a pointer `pscat_open` returned; `source` points at `len`
/// readable bytes (or is null with `len` 0).
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pscat_run(h: *mut PscatInterp, source: *const c_char, len: usize) -> i32 {
    status_call(h, |handle| {
        // SAFETY: the caller's contract.
        let src = unsafe { bytes_arg(source.cast::<u8>(), len, "source") }?;
        handle
            .interp
            .run_source(src)
            .map_err(|e| Failure::run(&handle.interp, &e))
    })
}

/// Define `name` in the current dictionary as `value`.
///
/// # Safety
/// `name` is null or a NUL-terminated string.
unsafe fn define(
    h: *mut PscatInterp,
    name: *const c_char,
    value: impl FnOnce() -> Result<Value, Failure>,
) -> i32 {
    status_call(h, |handle| {
        // SAFETY: the caller's contract.
        let name = unsafe { utf8_arg(name, "name") }?;
        let value = value()?;
        handle
            .interp
            .define_value(name, &value)
            .map_err(|e| Failure::refused(e.name(), &e.to_string(), Some(name)))
    })
}

fn finite(v: f64) -> Result<f64, Failure> {
    if v.is_finite() {
        Ok(v)
    } else {
        Err(Failure::argument("the number is not finite"))
    }
}

/// Define `name` as a real.
///
/// # Safety
/// `h` is null or a pointer `pscat_open` returned; `name` is null or a
/// NUL-terminated string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pscat_define_number(
    h: *mut PscatInterp,
    name: *const c_char,
    value: f64,
) -> i32 {
    // SAFETY: the caller's contract.
    unsafe { define(h, name, || Ok(Value::Real(finite(value)?))) }
}

/// Define `name` as an integer.
///
/// # Safety
/// As [`pscat_define_number`].
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pscat_define_int(
    h: *mut PscatInterp,
    name: *const c_char,
    value: i64,
) -> i32 {
    // SAFETY: the caller's contract.
    unsafe { define(h, name, || Ok(Value::Int(value))) }
}

/// Define `name` as a boolean (`value` nonzero is `true`).
///
/// # Safety
/// As [`pscat_define_number`].
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pscat_define_bool(
    h: *mut PscatInterp,
    name: *const c_char,
    value: i32,
) -> i32 {
    // SAFETY: the caller's contract.
    unsafe { define(h, name, || Ok(Value::Bool(value != 0))) }
}

/// Define `name` as a string of `len` bytes (copied).
///
/// # Safety
/// As [`pscat_define_number`]; `bytes` points at `len` readable bytes (or
/// is null with `len` 0).
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pscat_define_string(
    h: *mut PscatInterp,
    name: *const c_char,
    bytes: *const c_char,
    len: usize,
) -> i32 {
    // SAFETY: the caller's contract.
    unsafe {
        define(h, name, || {
            Ok(Value::String(
                bytes_arg(bytes.cast::<u8>(), len, "bytes")?.to_vec(),
            ))
        })
    }
}

/// Define `name` as an array of `count` reals (copied).
///
/// # Safety
/// As [`pscat_define_number`]; `values` points at `count` doubles (or is
/// null with `count` 0).
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pscat_define_numbers(
    h: *mut PscatInterp,
    name: *const c_char,
    values: *const f64,
    count: usize,
) -> i32 {
    // SAFETY: the caller's contract.
    unsafe {
        define(h, name, || {
            let values = bytes_arg(values, count, "values")?;
            let array = values
                .iter()
                .map(|&v| finite(v).map(Value::Real))
                .collect::<Result<Vec<_>, _>>()?;
            Ok(Value::Array(array))
        })
    }
}

/// Call the program's procedure `name` by the `/redraw` convention
/// ([`Interp::redraw_named`]): a fresh page and graphics state, the
/// procedure between a `save` and a `restore`, the picture left on the
/// canvas for [`pscat_pixels`].
///
/// # Safety
/// `h` is null or a pointer `pscat_open` returned; `name` is null or a
/// NUL-terminated string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pscat_call(h: *mut PscatInterp, name: *const c_char) -> i32 {
    status_call(h, |handle| {
        // SAFETY: the caller's contract.
        let name = unsafe { utf8_arg(name, "name") }?;
        // Refused here, so the error is not dressed in the last run's details.
        if let Err(e) = handle.interp.procedure_named(name) {
            return Err(Failure::refused(e.name(), &e.to_string(), Some(name)));
        }
        handle
            .interp
            .redraw_named(name, &[])
            .map_err(|e| Failure::run(&handle.interp, &e))
    })
}

/// Run the program's `/init` if it has one ([`Interp::redraw_init`]).
/// `*ran` (if `ran` is not null) is 1 if it ran, 0 if there is none.
///
/// # Safety
/// `h` is null or a pointer `pscat_open` returned; `ran` is null or points
/// at a writable `int32_t`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pscat_init(h: *mut PscatInterp, ran: *mut i32) -> i32 {
    status_call(h, |handle| {
        if handle.interp.load("init").is_some()
            && let Err(e) = handle.interp.procedure_named("init")
        {
            return Err(Failure::refused(e.name(), &e.to_string(), Some("init")));
        }
        let did = handle
            .interp
            .redraw_init(&[])
            .map_err(|e| Failure::run(&handle.interp, &e))?;
        if !ran.is_null() {
            // SAFETY: the caller's contract.
            unsafe { *ran = i32::from(did) };
        }
        Ok(())
    })
}

/// The canvas width in pixels; 0 for a bad, foreign or poisoned handle.
///
/// # Safety
/// `h` is null or a pointer `pscat_open` returned.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pscat_width(h: *mut PscatInterp) -> u32 {
    getter(h, 0, |handle| handle.interp.canvas_size().0)
}

/// The canvas height in pixels; 0 as for [`pscat_width`].
///
/// # Safety
/// As [`pscat_width`].
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pscat_height(h: *mut PscatInterp) -> u32 {
    getter(h, 0, |handle| handle.interp.canvas_size().1)
}

/// The canvas as it stands, premultiplied RGBA, rows from the top,
/// `width * height * 4` bytes (`*len`, if `len` is not null), borrowed: no
/// copy. Valid until the next [`pscat_run`], [`pscat_call`],
/// [`pscat_init`] or [`pscat_close`] on the handle. Null (and `*len` 0) for
/// a bad, foreign or poisoned handle.
///
/// # Safety
/// `h` is null or a pointer `pscat_open` returned; `len` is null or points
/// at a writable `size_t`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pscat_pixels(h: *mut PscatInterp, len: *mut usize) -> *const u8 {
    let (ptr, n) = getter(h, (std::ptr::null(), 0), |handle| {
        let data = handle.interp.canvas_premultiplied_rgba8();
        (data.as_ptr(), data.len())
    });
    if !len.is_null() {
        // SAFETY: the caller's contract.
        unsafe { *len = n };
    }
    ptr
}

/// Copy the canvas into `buf`: straight RGBA, or premultiplied under
/// [`PSCAT_PREMULTIPLIED`]. Copies only when `cap` is at least the size,
/// which it returns either way (0 for a bad, foreign or poisoned handle).
///
/// # Safety
/// `h` is null or a pointer `pscat_open` returned; `buf` points at `cap`
/// writable bytes (or is null, to ask the size).
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pscat_copy_pixels(h: *mut PscatInterp, buf: *mut u8, cap: usize) -> usize {
    getter(h, 0, |handle| {
        crate::failpoint::hit("capi-copy");
        let pixmap = handle.interp.gfx().page_pixmap();
        let size = pixmap.data().len();
        if buf.is_null() || cap < size {
            return size;
        }
        // SAFETY: the caller's contract, and `size <= cap`.
        let out = unsafe { std::slice::from_raw_parts_mut(buf, size) };
        if handle.flags & PSCAT_PREMULTIPLIED != 0 {
            out.copy_from_slice(pixmap.data());
        } else {
            // The same conversion as `Page::rgba8`, without its `Vec`.
            for (dst, p) in out.chunks_exact_mut(4).zip(pixmap.pixels()) {
                let c = p.demultiply();
                dst.copy_from_slice(&[c.red(), c.green(), c.blue(), c.alpha()]);
            }
        }
        size
    })
}

/// The last error as JSON (`kind`, `message`, `command`, `line`, `file`,
/// `limit`, `detail`, `backtrace`); empty after a success. Valid until the
/// next call on the handle that returns a status, or its close. Null for a
/// bad or foreign handle; a poisoned handle still answers.
///
/// # Safety
/// `h` is null or a pointer `pscat_open` returned.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pscat_error(h: *mut PscatInterp) -> *const c_char {
    guarded(|| resolve(h).map_or(std::ptr::null(), |handle| handle.error_json.as_ptr()))
        .unwrap_or(std::ptr::null())
}

/// The last error as the command-line tool prints it
/// (`%%[ Error: ...; OffendingCommand: ...; Line: ... ]%%`); empty after a
/// success. Lifetime as [`pscat_error`].
///
/// # Safety
/// As [`pscat_error`].
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pscat_error_text(h: *mut PscatInterp) -> *const c_char {
    guarded(|| resolve(h).map_or(std::ptr::null(), |handle| handle.error_text.as_ptr()))
        .unwrap_or(std::ptr::null())
}

/// What the program printed since the last call, under
/// [`PSCAT_CAPTURE_OUTPUT`] (at most 64 KiB per call, then a note that the
/// rest was dropped): `*len` bytes, not NUL-terminated. Valid until the
/// next `pscat_output` or [`pscat_close`]. Without the flag, empty. Null
/// (and `*len` 0) for a bad, foreign or poisoned handle.
///
/// # Safety
/// `h` is null or a pointer `pscat_open` returned; `len` is null or points
/// at a writable `size_t`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pscat_output(h: *mut PscatInterp, len: *mut usize) -> *const u8 {
    let (ptr, n) = getter(h, (std::ptr::null(), 0), |handle| {
        handle.output.clear();
        if handle.flags & PSCAT_CAPTURE_OUTPUT != 0 {
            handle
                .output
                .extend_from_slice(handle.interp.captured_stdout());
            // Start the next collection empty.
            handle.interp.capture_stdout();
        }
        (handle.output.as_ptr(), handle.output.len())
    });
    if !len.is_null() {
        // SAFETY: the caller's contract.
        unsafe { *len = n };
    }
    ptr
}

/// Record the text the program draws from now on (`on` nonzero) or stop
/// (#1563, [`Interp::set_text_recording`]). Off by default; turning it on
/// keeps what is already recorded.
///
/// # Safety
/// `h` is null or a pointer `pscat_open` returned.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pscat_set_text_recording(h: *mut PscatInterp, on: i32) -> i32 {
    status_call(h, |handle| {
        handle.interp.set_text_recording(on != 0);
        Ok(())
    })
}

/// The strings the page holds, as JSON with the keys of `pscat
/// --text-json`: `{"width", "height", "strings": [{"text", "font", "size",
/// "box": [x0, y0, x1, y1]}]}`, boxes in device pixels with `y` down from
/// the top. `*json` (NUL-terminated) is valid until the next
/// `pscat_shown_text` or [`pscat_close`]. A copy too large for the memory
/// limit is an error and leaves `*json` alone.
///
/// # Safety
/// `h` is null or a pointer `pscat_open` returned; `json` is null or
/// points at a writable `const char *`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pscat_shown_text(h: *mut PscatInterp, json: *mut *const c_char) -> i32 {
    status_call(h, |handle| {
        if json.is_null() {
            return Err(Failure::argument("json is NULL"));
        }
        let strings = handle
            .interp
            .shown_text()
            .map_err(|e| Failure::refused(e.name(), &e.to_string(), None))?;
        let (width, height) = handle.interp.canvas_size();
        let strings: Vec<_> = strings
            .iter()
            .map(|t| {
                serde_json::json!({
                    "text": t.text,
                    "font": t.font,
                    "size": t.size,
                    "box": t.bbox,
                })
            })
            .collect();
        let doc = serde_json::json!({ "width": width, "height": height, "strings": strings });
        handle.shown_text = c_string(&doc.to_string());
        // SAFETY: the caller's contract.
        unsafe { *json = handle.shown_text.as_ptr() };
        Ok(())
    })
}

/// Forget the recorded text, for a host that draws again without erasing
/// the page ([`pscat_call`] starts each picture with none). Recording
/// stays on.
///
/// # Safety
/// `h` is null or a pointer `pscat_open` returned.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pscat_clear_shown_text(h: *mut PscatInterp) -> i32 {
    status_call(h, |handle| {
        handle.interp.clear_shown_text();
        Ok(())
    })
}

/// 1 if a panic poisoned the handle (every call on it fails until it is
/// closed), 0 if not, or -1 / -2 as for any call.
///
/// # Safety
/// `h` is null or a pointer `pscat_open` returned.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pscat_poisoned(h: *mut PscatInterp) -> i32 {
    guarded(|| match resolve(h) {
        Ok(handle) => i32::from(handle.poison().is_some()),
        Err(status) => status,
    })
    .unwrap_or(1)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(h: *mut PscatInterp, src: &str) -> i32 {
        unsafe { pscat_run(h, src.as_ptr().cast(), src.len()) }
    }

    fn error_json(h: *mut PscatInterp) -> serde_json::Value {
        let text = unsafe { CStr::from_ptr(pscat_error(h)) }.to_str().unwrap();
        serde_json::from_str(text).unwrap()
    }

    #[test]
    fn a_panic_inside_a_run_poisons_the_handle_and_others_carry_on() {
        let victim = unsafe { pscat_open(std::ptr::null()) };
        let bystander = unsafe { pscat_open(std::ptr::null()) };
        assert_eq!(run(bystander, "/x 1 def"), PSCAT_OK);
        crate::failpoint::arm(Some("dict-put"));
        // The panic hook prints the message; the call still comes back.
        let status = run(victim, "/a 1 def");
        crate::failpoint::arm(None);
        assert_eq!(status, PSCAT_ERROR);
        assert_eq!(error_json(victim)["kind"], "panic");
        assert_eq!(unsafe { pscat_poisoned(victim) }, 1);
        // Every later call fails the same way and runs nothing.
        assert_eq!(run(victim, "1 1 add pop"), PSCAT_ERROR);
        assert_eq!(error_json(victim)["kind"], "panic");
        assert!(unsafe { pscat_pixels(victim, std::ptr::null_mut()) }.is_null());
        assert_eq!(unsafe { pscat_poisoned(bystander) }, 0);
        assert_eq!(run(bystander, "x 1 add /y exch def"), PSCAT_OK);
        assert_eq!(unsafe { pscat_close(victim) }, PSCAT_OK);
        assert_eq!(run(bystander, "/z y def"), PSCAT_OK);
        assert_eq!(unsafe { pscat_close(bystander) }, PSCAT_OK);
    }

    #[test]
    fn a_panic_outside_a_run_is_caught_and_poisons_the_handle() {
        let h = unsafe { pscat_open(std::ptr::null()) };
        crate::failpoint::arm(Some("capi-copy"));
        let size = unsafe { pscat_copy_pixels(h, std::ptr::null_mut(), 0) };
        crate::failpoint::arm(None);
        assert_eq!(size, 0);
        assert_eq!(unsafe { pscat_poisoned(h) }, 1);
        assert_eq!(run(h, "1 pop"), PSCAT_ERROR);
        let err = error_json(h);
        assert_eq!(err["kind"], "panic");
        assert_eq!(err["message"], "failpoint capi-copy");
        assert_eq!(unsafe { pscat_close(h) }, PSCAT_OK);
    }
}
