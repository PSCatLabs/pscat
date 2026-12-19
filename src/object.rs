//! The PostScript object model.
//!
//! Every PostScript value is an [`Object`]: a [`Value`] plus the
//! literal/executable attribute. The attribute lives as a flag on the
//! object rather than as doubled-up enum variants because *any* type can
//! carry it (`cvx` can mark an integer executable), and because it keeps
//! the "same value, different behavior" pairs — name vs. executable name,
//! array vs. procedure — as one representation each.
//!
//! Composite objects (strings, arrays, dictionaries) use `Rc<RefCell<..>>`
//! because PostScript composites have *reference* semantics: `dup` on an
//! array yields a second handle to the same storage, and mutations through
//! one handle are visible through the other. The interpreter core is
//! single-threaded (live rendering steps the machine rather than sharing
//! it across threads), so `Rc` rather than `Arc`.
//!
//! Arrays and strings are **views** ([`PsArray`], [`PsString`]): a shared
//! backing store plus offset/length. That's what makes `getinterval`
//! return a window onto the same storage — mutate the parent and the
//! interval sees it — which real PostScript code relies on (`cvs`
//! returning a prefix of its buffer, prologs slicing tables).

use std::cell::{Cell, Ref, RefCell, RefMut};
use std::collections::HashMap;
use std::fmt;
use std::rc::Rc;

use crate::error::PsError;
use crate::file::FileHandle;
use crate::interp::Interp;
use crate::name::{self, IdHashBuilder, PsName};

pub type OpFn = fn(&mut Interp) -> Result<(), PsError>;

/// A built-in operator: its systemdict name (kept for error reporting and
/// `==` output) and the function that implements it.
#[derive(Clone, Copy)]
pub struct Operator {
    pub name: &'static str,
    pub func: OpFn,
}

/// The VM epoch: one more for every `save` any interpreter takes (#1762).
/// Each array store and dictionary records the epoch it was made in
/// ([`ArrayStore::born`], [`Dict::born`]), and each save the epoch it opened,
/// so the save/restore journal can tell a container made after the innermost
/// save from one that existed when it was taken: a `restore` of that save
/// leaves the first unreachable (or, in global VM, unrestored), so its changes
/// need no copy. One process-wide counter, never reset, so the order holds
/// across interpreters; an atomic rather than a thread-local because the read
/// sits on every array and dictionary made, and only its own thread's order
/// matters (a relaxed load sees that thread's own earlier `fetch_add`).
static VM_EPOCH: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// The current VM epoch, which a container made now is stamped with.
#[inline(always)]
pub(crate) fn vm_epoch() -> u64 {
    VM_EPOCH.load(std::sync::atomic::Ordering::Relaxed)
}

/// Open a new VM epoch for a `save`; returns it. Every container made from
/// now on is stamped with it or a later one, every container made before with
/// an earlier one.
pub(crate) fn next_vm_epoch() -> u64 {
    VM_EPOCH.fetch_add(1, std::sync::atomic::Ordering::Relaxed) + 1
}

/// An array's backing store: its elements (behind the `RefCell` every view
/// shares, which `Deref` hands out) and the VM epoch it was made in. The stamp
/// sits outside the cell so replacing the elements wholesale (a `restore`)
/// cannot change it; only [`hold`] lowers it.
pub(crate) struct ArrayStore {
    born: Cell<u64>,
    items: RefCell<Vec<Object>>,
}

impl ArrayStore {
    #[inline]
    fn new(items: Vec<Object>) -> Self {
        ArrayStore {
            born: Cell::new(vm_epoch()),
            items: RefCell::new(items),
        }
    }

    /// The VM epoch the store was made in.
    #[inline]
    pub(crate) fn born(&self) -> u64 {
        self.born.get()
    }

    fn into_inner(self) -> Vec<Object> {
        self.items.into_inner()
    }
}

impl std::ops::Deref for ArrayStore {
    type Target = RefCell<Vec<Object>>;

    #[inline(always)]
    fn deref(&self) -> &Self::Target {
        &self.items
    }
}

/// Stamp every array and dictionary reachable from `obj` as older than every
/// save (#1762), so the journal copies them like any container that existed
/// when a save was taken. For what the interpreter itself holds and makes on
/// first use (a built-in resource layer, the default colour rendering
/// dictionary): it outlives every save, so a program's change to it must roll
/// back even when the first use came after the save. The walk visits each
/// container once; these structures are fixed tables, made by the operator
/// that already paid for building them. A container borrowed for writing is
/// left as it is (none is, at the call sites).
pub(crate) fn hold(obj: &Object) {
    let mut seen = std::collections::HashSet::new();
    let mut todo = vec![obj.clone()];
    while let Some(o) = todo.pop() {
        match &o.value {
            Value::Array(a) => {
                let store = a.data_rc();
                if seen.insert(Rc::as_ptr(store) as usize) {
                    store.born.set(0);
                    if let Ok(items) = store.try_borrow() {
                        todo.extend(items.iter().filter(|el| is_container(el)).cloned());
                    }
                }
            }
            Value::Dict(d) => {
                if seen.insert(Rc::as_ptr(d) as usize)
                    && let Ok(mut d) = d.try_borrow_mut()
                {
                    d.born = 0;
                    for (_, v) in d.pairs() {
                        if is_container(&v) {
                            todo.push(v);
                        }
                    }
                }
            }
            _ => {}
        }
    }
}

/// A view into shared array storage.
#[derive(Clone)]
pub struct PsArray {
    data: Rc<ArrayStore>,
    off: usize,
    len: usize,
}

impl PsArray {
    pub fn from_vec(items: Vec<Object>) -> Self {
        let len = items.len();
        PsArray {
            data: Rc::new(ArrayStore::new(items)),
            off: 0,
            len,
        }
    }

    pub fn len(&self) -> usize {
        self.len
    }

    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    /// Where element `i` lives, for the lint's table of source lines
    /// (#1338): the address of the shared storage (a loop body's clones and
    /// a `getinterval` view all share it) and the element's index in it.
    pub(crate) fn storage_site(&self, i: usize) -> (usize, usize) {
        (Rc::as_ptr(&self.data) as usize, self.off + i)
    }

    /// A weak handle on the storage: held by that table so the address in
    /// its key is never reused while the entry exists.
    pub(crate) fn storage_weak(&self) -> std::rc::Weak<ArrayStore> {
        Rc::downgrade(&self.data)
    }

    #[inline]
    pub fn get(&self, i: usize) -> Option<Object> {
        if i < self.len {
            Some(self.data.borrow()[self.off + i].clone())
        } else {
            None
        }
    }

    /// Apply `f` to element `i` in place, under one borrow that ends
    /// before this returns (so `f` must not try to execute anything).
    /// The interpreter's procedure fetch uses it to avoid cloning
    /// elements it only needs to look at (#323).
    #[inline(always)]
    pub(crate) fn peek<R>(&self, i: usize, f: impl FnOnce(&Object) -> R) -> Option<R> {
        if i < self.len {
            Some(f(&self.data.borrow()[self.off + i]))
        } else {
            None
        }
    }

    /// The view's elements, borrowed for the length of `f`: a look at
    /// several neighbouring elements under one borrow (#864).
    #[inline(always)]
    pub(crate) fn with_slice<R>(&self, f: impl FnOnce(&[Object]) -> R) -> R {
        f(&self.data.borrow()[self.off..self.off + self.len])
    }

    pub fn put(&self, i: usize, obj: Object) -> Result<(), PsError> {
        if i >= self.len {
            return Err(PsError::Rangecheck);
        }
        self.data.borrow_mut()[self.off + i] = obj;
        Ok(())
    }

    /// A sub-view sharing this view's storage.
    pub fn interval(&self, off: usize, len: usize) -> Result<PsArray, PsError> {
        if off > self.len || len > self.len - off {
            return Err(PsError::Rangecheck);
        }
        Ok(PsArray {
            data: self.data.clone(),
            off: self.off + off,
            len,
        })
    }

    /// PostScript `eq`: composites are equal only as identical objects —
    /// same storage *and* same window onto it.
    pub fn same_object(&self, other: &PsArray) -> bool {
        Rc::ptr_eq(&self.data, &other.data) && self.off == other.off && self.len == other.len
    }

    pub fn snapshot(&self) -> Vec<Object> {
        let b = self.data.borrow();
        b[self.off..self.off + self.len].to_vec()
    }

    /// Run `f` over each element in place; returns false (doing nothing)
    /// if the storage is already borrowed — the self-referential case.
    pub fn for_each_mut(&self, mut f: impl FnMut(&mut Object)) -> bool {
        let Ok(mut data) = self.data.try_borrow_mut() else {
            return false;
        };
        for el in &mut data[self.off..self.off + self.len] {
            f(el);
        }
        true
    }

    /// Identity of this view (storage, offset, length), for caches keyed
    /// by object identity (also the kernel compiler's table snapshots).
    pub(crate) fn identity(&self) -> (usize, usize, usize) {
        (Rc::as_ptr(&self.data) as usize, self.off, self.len)
    }

    /// Slots in the whole backing store, which a view may be a small part
    /// of: what a `journal_array` copy costs.
    pub(crate) fn storage_len(&self) -> usize {
        self.data.try_borrow().map_or(self.len, |d| d.len())
    }

    pub(crate) fn data_rc(&self) -> &Rc<ArrayStore> {
        &self.data
    }
}

/// A view into shared string (byte) storage.
#[derive(Clone)]
pub struct PsString {
    data: Rc<RefCell<Vec<u8>>>,
    off: usize,
    len: usize,
}

impl PsString {
    pub fn from_bytes(bytes: Vec<u8>) -> Self {
        let len = bytes.len();
        PsString {
            data: Rc::new(RefCell::new(bytes)),
            off: 0,
            len,
        }
    }

    pub fn len(&self) -> usize {
        self.len
    }

    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    pub fn borrow_bytes(&self) -> Ref<'_, [u8]> {
        Ref::map(self.data.borrow(), |v| &v[self.off..self.off + self.len])
    }

    pub fn borrow_bytes_mut(&self) -> RefMut<'_, [u8]> {
        RefMut::map(self.data.borrow_mut(), |v| {
            &mut v[self.off..self.off + self.len]
        })
    }

    /// [`Self::borrow_bytes_mut`], or `None` while the bytes are borrowed
    /// (an operator reading this string is writing to it through a filter).
    pub(crate) fn borrow_bytes_mut_checked(&self) -> Option<RefMut<'_, [u8]>> {
        let data = self.data.try_borrow_mut().ok()?;
        Some(RefMut::map(data, |v| &mut v[self.off..self.off + self.len]))
    }

    /// Identity of this view, as [`PsArray::identity`].
    pub(crate) fn identity(&self) -> (usize, usize, usize) {
        (
            Rc::as_ptr(&self.data) as *const () as usize,
            self.off,
            self.len,
        )
    }

    pub fn to_vec(&self) -> Vec<u8> {
        self.borrow_bytes().to_vec()
    }

    pub fn byte(&self, i: usize) -> Option<u8> {
        if i < self.len {
            Some(self.data.borrow()[self.off + i])
        } else {
            None
        }
    }

    pub fn put_byte(&self, i: usize, b: u8) -> Result<(), PsError> {
        if i >= self.len {
            return Err(PsError::Rangecheck);
        }
        self.data.borrow_mut()[self.off + i] = b;
        Ok(())
    }

    pub fn interval(&self, off: usize, len: usize) -> Result<PsString, PsError> {
        if off > self.len || len > self.len - off {
            return Err(PsError::Rangecheck);
        }
        Ok(PsString {
            data: self.data.clone(),
            off: self.off + off,
            len,
        })
    }

    /// Copy `bytes` into this view starting at `at`; rangecheck if they
    /// don't fit.
    pub fn write_at(&self, at: usize, bytes: &[u8]) -> Result<(), PsError> {
        if at > self.len || bytes.len() > self.len - at {
            return Err(PsError::Rangecheck);
        }
        self.borrow_bytes_mut()[at..at + bytes.len()].copy_from_slice(bytes);
        Ok(())
    }

    pub fn same_object(&self, other: &PsString) -> bool {
        Rc::ptr_eq(&self.data, &other.data) && self.off == other.off && self.len == other.len
    }

    pub fn text(&self) -> String {
        String::from_utf8_lossy(&self.borrow_bytes()).into_owned()
    }
}

/// What a `save` object points at. The record of what to roll back
/// lives in the interpreter's save stack; the handle only carries
/// identity (restore finds its record by `Rc::ptr_eq`) and validity
/// (restoring an outer save invalidates the inner handles — a later
/// restore on one is `invalidrestore`). Design writeup: `docs/dev/VM.md`.
pub struct SaveHandle {
    pub(crate) valid: Cell<bool>,
}

#[derive(Clone)]
pub enum Value {
    /// PLRM specifies 32-bit integers; we use 64-bit as the implementation
    /// limit (documented deviation — more headroom, no downside for
    /// hand-written programs). Arithmetic that overflows still promotes to
    /// a real, matching the spec's *behavior* if not its exact threshold.
    Integer(i64),
    Real(f64),
    Boolean(bool),
    Mark,
    Null,
    Name(PsName),
    String(PsString),
    Array(PsArray),
    Dict(Rc<RefCell<Dict>>),
    Operator(Operator),
    File(FileHandle),
    Save(Rc<SaveHandle>),
    /// A Level 2 `gstate` object (#394): a whole graphics state held by
    /// reference, so `eq` is identity. The clip inside it is the live
    /// chain's `Rc` (mask, paths and rules), so `setgstate` brings a
    /// clip back exactly, nested and `eoclip` links included.
    GState(Rc<RefCell<crate::gfx::GraphicsState>>),
    /// A CMap's code map (#1655): the `CodeMap` entry of a CMap dictionary,
    /// which `show` decodes a Type 0 font's strings through. Opaque to a
    /// program, as gs's `gs_cmap_adobe1_t` structure is, and immutable: the
    /// CIDInit operators replace it, so `eq` is identity.
    CMap(Rc<crate::cmap::CMap>),
}

#[derive(Clone)]
pub struct Object {
    pub value: Value,
    pub executable: bool,
    /// The write-protect attribute of an array (#1189) or a string (#1499).
    /// Like `executable` it belongs to the reference, not the storage: `bind`
    /// makes the slot that holds a nested procedure read-only and the
    /// dictionary's own reference to the same array stays writable, as in
    /// Ghostscript. Only arrays and strings ever carry it; see
    /// [`Object::is_readonly`].
    pub(crate) readonly: bool,
    /// A packed array (`packedarray`). Read-only like any other, but `bind`
    /// still enters it and the procedures nested in it, as Ghostscript does.
    pub(crate) packed: bool,
    /// `noaccess` was applied to this string or file reference (#1321):
    /// executing it raises `invalidaccess`, as in Ghostscript, and so do
    /// `copy`, `cvs`, `cvrs`, `search`, `anchorsearch` and `token` (#1362),
    /// `cvi`, `cvr`, `cvn`, `get`, `getinterval`, `put`, `putinterval` and the
    /// file reads into a string (#1499); `rcheck` and `wcheck` say false. The
    /// string reads that are not listed (`length`, `forall`, `eq`, `=`, ...)
    /// still succeed, see `ops/misc.rs`. Only strings and files carry it.
    pub(crate) noaccess: bool,
}

impl Object {
    pub fn lit(value: Value) -> Self {
        Object {
            value,
            executable: false,
            readonly: false,
            noaccess: false,
            packed: false,
        }
    }

    pub fn exec(value: Value) -> Self {
        Object {
            value,
            executable: true,
            readonly: false,
            noaccess: false,
            packed: false,
        }
    }

    /// True for an array or string whose reference was made read-only
    /// (`readonly`, `executeonly`, `packedarray`, or by `bind` as a nested
    /// procedure; `noaccess` too, but only for an array). Access is modelled
    /// for arrays (#1189) and strings (#1499), and only the write half. A
    /// `noaccess` string is not marked read-only (it has its own flag, so
    /// this is false for it): ask [`Object::is_unwritable`] to include it, and
    /// [`Object::check_readable`] for its read half.
    pub fn is_readonly(&self) -> bool {
        self.readonly && matches!(self.value, Value::Array(_) | Value::String(_))
    }

    /// True if a write into this array, string or file is refused: it is
    /// read-only, or a `noaccess` string (gs refuses to write one too).
    pub(crate) fn is_unwritable(&self) -> bool {
        self.is_readonly() || self.noaccess
    }

    /// `invalidaccess` if this is a read-only array or string, or a
    /// `noaccess` string: the check `put`, `putinterval`, `astore`, `copy`,
    /// `cvs`, `cvrs` and the file reads make before writing one.
    pub(crate) fn check_writable(&self) -> Result<(), PsError> {
        if self.is_unwritable() {
            Err(PsError::InvalidAccess)
        } else {
            Ok(())
        }
    }

    /// `invalidaccess` if this is a `noaccess` string: the check every
    /// operator that reads a string's bytes makes first (#1362, #1499).
    pub(crate) fn check_readable(&self) -> Result<(), PsError> {
        if self.noaccess && matches!(self.value, Value::String(_)) {
            Err(PsError::InvalidAccess)
        } else {
            Ok(())
        }
    }

    /// This reference as `noaccess` leaves it: write-protected like
    /// `readonly` if it is an array, and not executable if it is a string
    /// or file (#1321).
    pub(crate) fn into_noaccess(mut self) -> Self {
        if matches!(self.value, Value::String(_) | Value::File(_)) {
            self.noaccess = true;
            self
        } else {
            self.into_readonly()
        }
    }

    /// This reference with its write attribute set: a no-op unless it is
    /// an array or a string.
    pub(crate) fn into_readonly(mut self) -> Self {
        if matches!(self.value, Value::Array(_) | Value::String(_)) {
            self.readonly = true;
        }
        self
    }

    /// This reference with its write attribute set to `readonly`, as it is
    /// (for a view made from another reference, #1499).
    pub(crate) fn with_readonly(mut self, readonly: bool) -> Self {
        self.readonly = readonly;
        self
    }

    pub fn int(i: i64) -> Self {
        Self::lit(Value::Integer(i))
    }

    pub fn real(r: f64) -> Self {
        Self::lit(Value::Real(r))
    }

    pub fn bool(b: bool) -> Self {
        Self::lit(Value::Boolean(b))
    }

    pub fn name(n: &str) -> Self {
        Self::lit(Value::Name(name::intern(n)))
    }

    pub fn array(items: Vec<Object>) -> Self {
        Self::lit(Value::Array(PsArray::from_vec(items)))
    }

    pub fn procedure(items: Vec<Object>) -> Self {
        Self::exec(Value::Array(PsArray::from_vec(items)))
    }

    pub fn string(bytes: Vec<u8>) -> Self {
        Self::lit(Value::String(PsString::from_bytes(bytes)))
    }

    /// `clone`, with the numbers copied inline. The derived `clone` is an
    /// out-of-line call that switches on the variant; the step loop and the
    /// stack operators copy numbers far more often than anything else, so
    /// they skip that call (#863). Same result as `clone` for every value.
    #[inline(always)]
    pub(crate) fn clone_inline(&self) -> Object {
        let value = match self.value {
            Value::Integer(i) => Value::Integer(i),
            Value::Real(r) => Value::Real(r),
            _ => return self.clone(),
        };
        Object {
            value,
            executable: self.executable,
            readonly: self.readonly,
            noaccess: self.noaccess,
            packed: self.packed,
        }
    }

    /// `drop`, with the plain-data case decided inline. The compiler's
    /// drop glue for `Value` is an out-of-line call that switches on the
    /// variant; nearly every operand an operator pops is a number, which
    /// owns nothing, so the stack and arithmetic operators skip that call
    /// for them (#863). Every other value is dropped as usual.
    #[inline(always)]
    pub(crate) fn drop_inline(self) {
        match self.value {
            Value::Integer(_)
            | Value::Real(_)
            | Value::Boolean(_)
            | Value::Mark
            | Value::Null
            | Value::Operator(_) => std::mem::forget(self),
            _ => drop(self),
        }
    }

    /// The number this object holds, if it is one.
    #[inline(always)]
    pub(crate) fn num(&self) -> Option<Num> {
        match self.value {
            Value::Integer(i) => Some(Num::Int(i)),
            Value::Real(r) => Some(Num::Real(r)),
            _ => None,
        }
    }

    /// The `type` operator's name for this object.
    pub fn type_name(&self) -> &'static str {
        match &self.value {
            Value::Integer(_) => "integertype",
            Value::Real(_) => "realtype",
            Value::Boolean(_) => "booleantype",
            Value::Mark => "marktype",
            Value::Null => "nulltype",
            Value::Name(_) => "nametype",
            Value::String(_) => "stringtype",
            Value::Array(_) => "arraytype",
            Value::Dict(_) => "dicttype",
            Value::Operator(_) => "operatortype",
            Value::File(_) => "filetype",
            Value::Save(_) => "savetype",
            Value::GState(_) => "gstatetype",
            // Ghostscript's name for the structure (`CodeMap type`).
            Value::CMap(_) => "gs_cmap_adobe1_t",
        }
    }

    /// Text form, as the `=` operator prints it: the "natural" rendering
    /// for scalars and string contents, an operator's name (as in
    /// Ghostscript, which `cvs` and `$error /command` also give), and
    /// `--nostringval--` for everything else that has no string value.
    /// A string's bytes above 127 come out as U+FFFD here; `=` and `cvs`
    /// use [`Object::text_bytes`], which keeps them.
    pub fn text(&self) -> String {
        match &self.value {
            Value::Integer(i) => i.to_string(),
            Value::Real(r) => format_real(*r),
            Value::Boolean(b) => b.to_string(),
            Value::Name(n) => n.to_string(),
            Value::String(s) => s.text(),
            Value::Operator(op) => op.name.to_string(),
            Value::Mark
            | Value::Null
            | Value::Array(_)
            | Value::Dict(_)
            | Value::File(_)
            | Value::Save(_)
            | Value::GState(_)
            | Value::CMap(_) => "--nostringval--".to_string(),
        }
    }

    /// `text()` as the bytes `=`, `cvs` and `stack` write: a string's own
    /// bytes, unchanged (Ghostscript writes a byte above 127 raw), the
    /// `text()` of everything else.
    pub(crate) fn text_bytes(&self) -> Vec<u8> {
        match &self.value {
            Value::String(s) => s.borrow_bytes().to_vec(),
            _ => self.text().into_bytes(),
        }
    }

    /// `text_bounded` as bytes: a string is cut to `max` bytes (then
    /// ` ... truncated`) without decoding it.
    pub(crate) fn text_bytes_bounded(&self, max: usize) -> Vec<u8> {
        match &self.value {
            Value::String(s) => {
                let bytes = s.borrow_bytes();
                let shown = &bytes[..bytes.len().min(max)];
                let mut out = shown.to_vec();
                if shown.len() < bytes.len() {
                    out.push(b' ');
                    out.extend_from_slice(TRUNCATED.as_bytes());
                }
                out
            }
            _ => self.text_bounded(max).into_bytes(),
        }
    }

    /// `text()` with strings and names cut to `max` bytes (then
    /// ` ... truncated`), for `stack`. Everything else is already short.
    pub fn text_bounded(&self, max: usize) -> String {
        match &self.value {
            Value::String(s) => {
                let bytes = s.borrow_bytes();
                let shown = &bytes[..bytes.len().min(max)];
                let mut text = String::from_utf8_lossy(shown).into_owned();
                if shown.len() < bytes.len() {
                    text.push(' ');
                    text.push_str(TRUNCATED);
                }
                text
            }
            Value::Name(n) => cap_text(n, max),
            _ => self.text(),
        }
    }

    /// Syntactic form, as `==` prints it before its output bound: valid
    /// PostScript source where possible (`/name`, `(string)`, `[array]`,
    /// `{proc}`). Unbounded except for nesting depth (32), so a
    /// pathological `[[[[...` prints `... truncated` instead of
    /// overflowing the Rust stack. The operators print `repr_bounded`.
    pub fn repr(&self) -> String {
        self.repr_bounded(&UNBOUNDED_LIMITS)
    }

    /// `repr()` under `limits`. Output and work are both bounded.
    pub fn repr_bounded(&self, limits: &DumpLimits) -> String {
        let mut out = String::new();
        self.write_repr(0, limits, limits.max_bytes, &mut out);
        out
    }
}

impl Object {
    /// The one place that spells an object in `==` syntax, appended to
    /// `out`; `repr()`, `==`, `pstack` and the error dump all come here, so
    /// they cannot drift. Once `out` holds `cap` bytes no further element
    /// is started, so the output and the work are bounded whatever the
    /// object's size (shared arrays can hold exponentially many leaves).
    /// True if anything was elided.
    fn write_repr(&self, depth: usize, lim: &DumpLimits, cap: usize, out: &mut String) -> bool {
        match &self.value {
            Value::Integer(i) => {
                out.push_str(&i.to_string());
                false
            }
            Value::Real(r) => {
                out.push_str(&format_real(*r));
                false
            }
            Value::Boolean(b) => {
                out.push_str(if *b { "true" } else { "false" });
                false
            }
            Value::Mark => {
                out.push_str("-mark-");
                false
            }
            Value::Null => {
                out.push_str("null");
                false
            }
            Value::Dict(_) => {
                out.push_str("-dict-");
                false
            }
            Value::Operator(op) => {
                out.push_str("--");
                out.push_str(op.name);
                out.push_str("--");
                false
            }
            Value::File(_) => {
                out.push_str("-file-");
                false
            }
            Value::Save(_) => {
                out.push_str("-save-");
                false
            }
            Value::GState(_) => {
                out.push_str("-gstate-");
                false
            }
            Value::CMap(_) => {
                out.push_str("-gs_cmap_adobe1_t-");
                false
            }
            Value::Name(n) => {
                if self.executable {
                    push_cut(out, n, lim.max_string)
                } else {
                    push_cut(out, &format!("/{n}"), lim.max_string)
                }
            }
            Value::String(s) => {
                let bytes = s.borrow_bytes();
                let shown = &bytes[..bytes.len().min(lim.max_string)];
                out.push('(');
                out.push_str(&escape_string(shown));
                let cut = bytes.len() > shown.len();
                if cut {
                    out.push(' ');
                    out.push_str(TRUNCATED);
                }
                out.push(')');
                cut
            }
            Value::Array(a) => {
                if depth >= lim.max_depth {
                    out.push_str(TRUNCATED);
                    return true;
                }
                let (open, close) = if self.executable {
                    ("{", "}")
                } else {
                    ("[", "]")
                };
                out.push_str(open);
                let mut cut = false;
                for i in 0..a.len() {
                    if i > 0 {
                        out.push(' ');
                    }
                    if i >= lim.max_elements || out.len() >= cap {
                        out.push_str(TRUNCATED);
                        cut = true;
                        break;
                    }
                    if let Some(item) = a.get(i)
                        && item.write_repr(depth + 1, lim, cap, out)
                    {
                        cut = true;
                        // Budget spent inside the child: stop here, and
                        // mark this level's own elision if siblings remain.
                        if out.len() >= cap {
                            if i + 1 < a.len() {
                                out.push(' ');
                                out.push_str(TRUNCATED);
                            }
                            break;
                        }
                    }
                }
                out.push_str(close);
                cut
            }
        }
    }
}

impl fmt::Debug for Object {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.repr())
    }
}

thread_local! {
    /// Shared placeholder storage for the teardown swap below. Its
    /// refcount is always ≥ 1 (this handle), so it can never be
    /// try_unwrapped and never recurses.
    static EMPTY_STORE: Rc<ArrayStore> = Rc::new(ArrayStore {
        born: Cell::new(0),
        items: RefCell::new(Vec::new()),
    });
}

/// The placeholder the teardown swaps in. A thread's local destructors run
/// in no fixed order, so an `Interp` kept in a `thread_local!` of its own
/// can be dropped after `EMPTY_STORE` is gone, and `with` would then panic
/// inside a destructor and abort the process (#1404). `try_with` costs the
/// same as `with` (both check the slot's state) and falls back to a fresh
/// empty store, as `memtrack::fold_thread` falls back for its own slot. The
/// fallback has a refcount of 1, so the swapped-out handle's own `drop`
/// unwraps it and runs `teardown_last` once more over an empty vector; that
/// next placeholder is again a plain `Rc` that the field's drop glue frees,
/// so the recursion is one level deep, never a loop.
#[inline(always)]
fn empty_store() -> Rc<ArrayStore> {
    EMPTY_STORE
        .try_with(Rc::clone)
        .unwrap_or_else(|_| Rc::new(ArrayStore::new(Vec::new())))
}

/// Deeply nested arrays (10k levels of `[`) would drop recursively — one
/// Rust stack frame per level — and abort the process. When this view is
/// the last handle to an array's backing store, tear it down iteratively
/// instead, reusing the store's own element vector as the worklist.
///
/// The impl lives on `PsArray`, not `Object`, so every non-array value
/// (the overwhelming majority of drops — every popped operand) keeps
/// the compiler's plain drop glue; profiling fib showed a custom
/// `Drop for Object` taxing ~18% of the whole run (docs/archive/NOTES.md, Stage 11).
impl Drop for PsArray {
    /// The shared-storage check is inline, so dropping one of several
    /// handles (a procedure frame's body, every loop iteration) costs no
    /// call (#863); the last handle's teardown is out of line.
    #[inline(always)]
    fn drop(&mut self) {
        if Rc::strong_count(&self.data) != 1 {
            return;
        }
        self.teardown_last();
    }
}

impl PsArray {
    #[inline(never)]
    fn teardown_last(&mut self) {
        let data = std::mem::replace(&mut self.data, empty_store());
        let Ok(cell) = Rc::try_unwrap(data) else {
            return;
        };
        let mut pending = cell.into_inner();
        while let Some(obj) = pending.pop() {
            // `Object` has no Drop of its own, so the value can be
            // moved out and destructured freely.
            if let Value::Array(mut inner) = obj.value
                && Rc::strong_count(&inner.data) == 1
            {
                let d = std::mem::replace(&mut inner.data, empty_store());
                if let Ok(cell) = Rc::try_unwrap(d) {
                    pending.extend(cell.into_inner());
                }
            }
        }
    }
}

/// A deep chain of dictionaries (10000 levels of `<< /n << ... >> >>`) would
/// drop recursively, one Rust stack frame per level, and abort the process,
/// exactly as `PsArray` guards against for arrays. Dict is the container
/// that gets this guard rather than `Object` (HANDOFF: no `Drop for
/// Object`), and it also covers a dict that holds arrays that hold dicts:
/// the worklist below unwraps uniquely held dicts and arrays alike, so the
/// stack depth stays constant however the chain alternates. It runs
/// wherever a dictionary is freed, so `Drop for Interp` needs no list of
/// the places a program could have hung a chain.
impl Drop for Dict {
    fn drop(&mut self) {
        if self.names.is_empty() && self.exotic.is_empty() {
            return;
        }
        let mut pending: Vec<Object> = Vec::new();
        self.drain_nested_into(&mut pending);
        while let Some(obj) = pending.pop() {
            match obj.value {
                Value::Dict(rc) => {
                    if let Ok(cell) = Rc::try_unwrap(rc) {
                        // Emptied here, so its own `drop` returns at once.
                        cell.into_inner().drain_nested_into(&mut pending);
                    }
                }
                Value::Array(mut inner) if Rc::strong_count(&inner.data) == 1 => {
                    let d = std::mem::replace(&mut inner.data, empty_store());
                    if let Ok(cell) = Rc::try_unwrap(d) {
                        pending.extend(cell.into_inner().into_iter().filter(is_container));
                    }
                }
                Value::GState(rc) => {
                    // A gstate keeps the current font's dictionary and the
                    // colour space's operand objects alive, so a chain can
                    // run dict -> gstate -> font dict (or colour space
                    // operand) -> gstate.
                    if let Ok(cell) = Rc::try_unwrap(rc) {
                        cell.into_inner().drain_objects_into(&mut pending);
                    }
                }
                _ => {}
            }
        }
    }
}

fn is_container(o: &Object) -> bool {
    matches!(o.value, Value::Dict(_) | Value::Array(_) | Value::GState(_))
}

/// `{:?}` rather than `{}` so whole reals keep their decimal point
/// (`2.0`, not `2`) — the type distinction is meaningful in PostScript.
/// An exponent is spelled as Ghostscript's `=` and `==` both spell it, with
/// a sign and at least two digits (`1e+20`, `1e-05`; Rust gives `1e20`,
/// `1e-5`). Only the spelling follows gs (#1428): pscat keeps all of an f64's
/// digits and its own point of switching to an exponent (1e16), where gs
/// prints a float32 and its two printers disagree with each other.
pub(crate) fn format_real(r: f64) -> String {
    let s = format!("{r:?}");
    let Some(e) = s.find('e') else {
        return s;
    };
    let (mantissa, exp) = (&s[..e], &s[e + 1..]);
    let (sign, digits) = match exp.strip_prefix('-') {
        Some(d) => ('-', d),
        None => ('+', exp),
    };
    format!("{mantissa}e{sign}{digits:0>2}")
}

pub(crate) fn escape_string(bytes: &[u8]) -> String {
    let mut out = String::new();
    for &b in bytes {
        match b {
            b'(' => out.push_str("\\("),
            b')' => out.push_str("\\)"),
            b'\\' => out.push_str("\\\\"),
            b'\n' => out.push_str("\\n"),
            b'\r' => out.push_str("\\r"),
            b'\t' => out.push_str("\\t"),
            0x08 => out.push_str("\\b"),
            0x0c => out.push_str("\\f"),
            0x20..=0x7e => out.push(b as char),
            _ => out.push_str(&format!("\\{b:03o}")),
        }
    }
    out
}

/// Bounds for printing an operand or the operand stack (issues #703,
/// #745): the `--pstack-on-error` dump uses `STACK_DUMP_LIMITS`, the
/// `==`, `pstack` and `stack` operators use `OPERATOR_LIMITS`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DumpLimits {
    /// Container nesting shown; a deeper container prints `... truncated`.
    pub max_depth: usize,
    /// Elements shown per array; the rest are elided.
    pub max_elements: usize,
    /// Bytes of a string or name shown, cut before escaping.
    pub max_string: usize,
    /// Approximate bytes for the whole value (or stack dump).
    pub max_bytes: usize,
}

/// The limits `--pstack-on-error` uses. Ordinary stacks print unchanged.
pub const STACK_DUMP_LIMITS: DumpLimits = DumpLimits {
    max_depth: 32,
    max_elements: 256,
    max_string: 512,
    max_bytes: 8192,
};

/// What `repr()` uses: no size cap, but the depth cap that keeps a
/// pathologically nested array from overflowing the Rust stack.
pub(crate) const UNBOUNDED_LIMITS: DumpLimits = DumpLimits {
    max_depth: 32,
    max_elements: usize::MAX,
    max_string: usize::MAX,
    max_bytes: usize::MAX,
};

/// What `==`, `pstack` and `stack` print per operand: generous (a
/// hundreds-of-elements debugging array or a page of text prints in
/// full), but a million-element array or a megabyte string prints a few
/// KB ending in `... truncated`, not 4 MiB of output.
pub const OPERATOR_LIMITS: DumpLimits = DumpLimits {
    max_depth: 32,
    max_elements: 1024,
    max_string: 4096,
    max_bytes: 16 * 1024,
};

/// Total bytes `pstack` and `stack` print across the whole stack (top
/// first); items below the budget are elided with one `... truncated` line.
/// Half of `STDOUT_CAPTURE_LIMIT`, so a captured run normally keeps the whole dump.
pub(crate) const OPERATOR_STACK_BYTES: usize = 32 * 1024;

/// Bytes of an offending name an error line prints.
pub(crate) const ERROR_NAME_LIMIT: usize = 512;

/// The elision marker every bounded print uses.
pub(crate) const TRUNCATED: &str = "... truncated";

/// The operand stack in `==` syntax, bottom to top, under `limits`.
/// Elements are taken from the top down, so the newest operands survive a
/// cut; when bottom elements are elided the text starts with `... truncated`.
/// Empty for an empty stack. Under the limits this equals `repr()` per element.
pub fn stack_repr_bounded(stack: &[Object], limits: &DumpLimits) -> String {
    let mut kept: Vec<String> = Vec::new();
    let mut used = 0;
    for obj in stack.iter().rev() {
        if used >= limits.max_bytes {
            break;
        }
        let mut text = String::new();
        obj.write_repr(0, limits, limits.max_bytes - used, &mut text);
        used += text.len() + 1;
        kept.push(text);
    }
    let mut parts: Vec<String> = Vec::new();
    if kept.len() < stack.len() {
        parts.push(TRUNCATED.to_string());
    }
    parts.extend(kept.into_iter().rev());
    parts.join(" ")
}

/// `text` cut at a char boundary to `max` bytes, then ` ... truncated`.
/// The marker has no `; ` or ` ]%%`, so an error line stays parseable.
pub(crate) fn cap_text(text: &str, max: usize) -> String {
    let mut out = String::new();
    push_cut(&mut out, text, max);
    out
}

/// Push `text`, cut at a char boundary to `max` bytes; true if cut.
fn push_cut(out: &mut String, text: &str, max: usize) -> bool {
    if text.len() <= max {
        out.push_str(text);
        return false;
    }
    let mut end = max;
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    out.push_str(&text[..end]);
    out.push(' ');
    out.push_str(TRUNCATED);
    true
}

/// A numeric operand: most arithmetic operators accept either integer or
/// real and promote as needed.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Num {
    Int(i64),
    Real(f64),
}

impl Num {
    pub fn to_f64(self) -> f64 {
        match self {
            Num::Int(i) => i as f64,
            Num::Real(r) => r,
        }
    }
}

/// Non-name dictionary keys. Names (and strings, which convert to names
/// per the PLRM) stay in a dedicated name-keyed map — that's the hot path
/// for every operator lookup — while numbers, booleans, marks, and
/// composites-by-identity land here.
#[derive(Clone, PartialEq, Eq, Hash)]
enum ExoticKey {
    Int(i64),
    /// Reals with no exact integer value, keyed by bit pattern. Reals
    /// that *are* whole numbers normalize to `Int` so `3` and `3.0` are
    /// the same key, as the PLRM requires.
    RealBits(u64),
    Bool(bool),
    Mark,
    /// Arrays/strings-as-array-likes by identity: (storage ptr, off, len).
    ArrayId(usize, usize, usize),
    DictId(usize),
    /// An operator by the name it is registered under, never by its
    /// function's address (#881): addresses are not unique or stable, and
    /// operators may share one function body.
    OperatorName(&'static str),
    FileId(usize),
    SaveId(usize),
    GStateId(usize),
    CMapId(usize),
}

enum KeyClass {
    Name(PsName),
    Exotic(ExoticKey),
}

fn classify_key(key: &Object) -> Result<KeyClass, PsError> {
    Ok(match &key.value {
        Value::Name(n) => KeyClass::Name(n.clone()),
        // Strings convert to names when used as keys, per the PLRM.
        Value::String(s) => KeyClass::Name(name::intern(&s.text())),
        Value::Integer(i) => KeyClass::Exotic(ExoticKey::Int(*i)),
        Value::Real(r) => {
            if r.fract() == 0.0 && (i64::MIN as f64..=i64::MAX as f64).contains(r) {
                KeyClass::Exotic(ExoticKey::Int(*r as i64))
            } else {
                KeyClass::Exotic(ExoticKey::RealBits(r.to_bits()))
            }
        }
        Value::Boolean(b) => KeyClass::Exotic(ExoticKey::Bool(*b)),
        Value::Mark => KeyClass::Exotic(ExoticKey::Mark),
        Value::Array(a) => {
            let (p, o, l) = a.identity();
            KeyClass::Exotic(ExoticKey::ArrayId(p, o, l))
        }
        Value::Dict(d) => KeyClass::Exotic(ExoticKey::DictId(Rc::as_ptr(d) as usize)),
        Value::Operator(op) => KeyClass::Exotic(ExoticKey::OperatorName(op.name)),
        Value::File(f) => KeyClass::Exotic(ExoticKey::FileId(Rc::as_ptr(f) as usize)),
        Value::Save(h) => KeyClass::Exotic(ExoticKey::SaveId(Rc::as_ptr(h) as usize)),
        Value::GState(g) => KeyClass::Exotic(ExoticKey::GStateId(Rc::as_ptr(g) as usize)),
        Value::CMap(m) => KeyClass::Exotic(ExoticKey::CMapId(Rc::as_ptr(m) as usize)),
        // The one type the PLRM forbids as a key.
        Value::Null => return Err(PsError::Typecheck),
    })
}

/// A PostScript dictionary. `Clone` is shallow (values are `Rc`
/// handles) — it's what the save/restore journal snapshots.
#[derive(Clone)]
pub struct Dict {
    /// Name-keyed entries, keyed by interned id — the hot path. One
    /// u32 multiply per probe instead of hashing the name's text.
    names: HashMap<u32, Object, IdHashBuilder>,
    /// Exotic entries keep the original key object so `forall` and
    /// `copy` can hand it back, plus the sequence number of the key's
    /// first insertion. The map itself has a randomly seeded hasher (and
    /// pointer-keyed entries move with ASLR), so `pairs` re-sorts by
    /// that sequence number to give `forall` a run-to-run stable order.
    exotic: HashMap<ExoticKey, ExoticEntry>,
    /// Next insertion sequence number for `exotic`.
    next_seq: u64,
    /// The most slots each table (`names`, `exotic`) held at the moment of
    /// an `undef`. A table never shrinks, and walking it costs its size, but
    /// `capacity()` is `len` plus the free slots, and removals leave
    /// tombstones that are not free: after emptying a table it can read a
    /// fraction of the size. The table is tombstone-free whenever it has
    /// just grown, and the next `undef` reads it then, so this is its size
    /// without asking the allocator. See [`name_overhead`](Self::name_overhead).
    peak_slots: [usize; 2],
    /// The VM epoch the dictionary was made in ([`vm_epoch`], #1762): the
    /// journal makes no copy of a dictionary made after the innermost save.
    /// A clone keeps it, so the clone the journal takes, put back by
    /// `restore`, leaves it as it was; [`restore_contents`](Self::restore_contents)
    /// keeps it whatever it is handed.
    born: u64,
}

impl Default for Dict {
    fn default() -> Self {
        Dict {
            names: HashMap::default(),
            exotic: HashMap::new(),
            next_seq: 0,
            peak_slots: [0; 2],
            born: vm_epoch(),
        }
    }
}

/// One non-name dictionary entry: insertion sequence, key object, value.
#[derive(Clone)]
struct ExoticEntry {
    seq: u64,
    key: Object,
    value: Object,
}

impl Dict {
    pub fn new() -> Self {
        Self::default()
    }

    /// A dictionary the interpreter itself holds (a resource category's
    /// instance table, made on first use), which `restore` must roll back
    /// whenever it is made: it outlives every save, so it is stamped as if
    /// made before all of them (#1762).
    pub(crate) fn new_held() -> Self {
        let mut d = Self::default();
        d.born = 0;
        d
    }

    /// The VM epoch the dictionary was made in.
    #[inline]
    pub(crate) fn born(&self) -> u64 {
        self.born
    }

    /// Put back contents the journal took (`restore`), keeping this
    /// dictionary's own epoch stamp.
    pub(crate) fn restore_contents(&mut self, old: Dict) {
        let born = self.born;
        *self = old;
        self.born = born;
    }

    /// String-keyed convenience lookup. Uses the interner's read-only
    /// probe so misses don't grow the name table.
    #[inline]
    pub fn get(&self, key: &str) -> Option<Object> {
        self.names.get(&name::lookup(key)?).cloned()
    }

    /// Interned fast path (name execution, `load`).
    pub fn get_name(&self, key: &PsName) -> Option<Object> {
        self.names.get(&key.id()).cloned()
    }

    /// [`get_id`](Self::get_id) by reference, for a caller that only
    /// needs to look (name execution, #863).
    #[inline(always)]
    pub(crate) fn get_id_ref(&self, id: u32) -> Option<&Object> {
        self.names.get(&id)
    }

    /// The value under the interned name `id`, to change in place (a
    /// caller that journals the dictionary first, #1655).
    pub(crate) fn get_id_mut(&mut self, id: u32) -> Option<&mut Object> {
        self.names.get_mut(&id)
    }

    #[inline]
    pub(crate) fn get_id(&self, id: u32) -> Option<Object> {
        self.names.get(&id).cloned()
    }

    pub fn put(&mut self, key: Rc<str>, value: Object) {
        self.names.insert(name::intern_rc(key).id(), value);
    }

    pub fn put_name(&mut self, key: &PsName, value: Object) {
        // A test's panic while the caller holds this dictionary's `RefMut`.
        crate::failpoint::hit("dict-put");
        self.names.insert(key.id(), value);
    }

    /// General lookup with any PostScript key object.
    pub fn get_obj(&self, key: &Object) -> Result<Option<Object>, PsError> {
        Ok(match classify_key(key)? {
            KeyClass::Name(n) => self.names.get(&n.id()).cloned(),
            KeyClass::Exotic(k) => self.exotic.get(&k).map(|e| e.value.clone()),
        })
    }

    pub fn put_obj(&mut self, key: &Object, value: Object) -> Result<(), PsError> {
        // A test's panic while the caller holds this dictionary's `RefMut`.
        crate::failpoint::hit("dict-put");
        if let Value::Name(n) = &key.value {
            self.names.insert(n.id(), value);
            return Ok(());
        }
        self.put_other(key, value)
    }

    /// The non-name half of `put_obj`, kept out of line so the name-key
    /// `def` hot path stays small.
    #[inline(never)]
    fn put_other(&mut self, key: &Object, value: Object) -> Result<(), PsError> {
        match classify_key(key)? {
            KeyClass::Name(n) => {
                self.names.insert(n.id(), value);
            }
            KeyClass::Exotic(k) => {
                // Redefining a key keeps its original slot in `forall`
                // order; `undef` then `put` moves it to the end.
                let seq = self.next_seq;
                match self.exotic.entry(k) {
                    std::collections::hash_map::Entry::Occupied(mut o) => {
                        let e = o.get_mut();
                        e.key = key.clone();
                        e.value = value;
                    }
                    std::collections::hash_map::Entry::Vacant(v) => {
                        v.insert(ExoticEntry {
                            seq,
                            key: key.clone(),
                            value,
                        });
                        self.next_seq += 1;
                    }
                }
            }
        }
        Ok(())
    }

    pub fn known(&self, key: &Object) -> Result<bool, PsError> {
        Ok(match classify_key(key)? {
            KeyClass::Name(n) => self.names.contains_key(&n.id()),
            KeyClass::Exotic(k) => self.exotic.contains_key(&k),
        })
    }

    /// Empty the dictionary, moving every key and value that can hold more
    /// objects (a dict or an array) into `out`; the rest drop here.
    fn drain_nested_into(&mut self, out: &mut Vec<Object>) {
        out.extend(self.names.drain().map(|(_, v)| v).filter(is_container));
        for (_, e) in self.exotic.drain() {
            if is_container(&e.key) {
                out.push(e.key);
            }
            if is_container(&e.value) {
                out.push(e.value);
            }
        }
    }

    pub fn undef(&mut self, key: &Object) -> Result<(), PsError> {
        match classify_key(key)? {
            KeyClass::Name(n) => {
                self.peak_slots[0] = self.peak_slots[0].max(self.names.capacity());
                self.names.remove(&n.id());
            }
            KeyClass::Exotic(k) => {
                self.peak_slots[1] = self.peak_slots[1].max(self.exotic.capacity());
                self.exotic.remove(&k);
            }
        }
        Ok(())
    }

    pub fn len(&self) -> usize {
        self.names.len() + self.exotic.len()
    }

    pub fn is_empty(&self) -> bool {
        self.names.is_empty() && self.exotic.is_empty()
    }

    /// The values under name keys, in the map's (fixed) order.
    pub(crate) fn name_values(&self) -> impl Iterator<Item = &Object> {
        self.names.values()
    }

    /// Empty slots the name-keyed table keeps beyond what a table that only
    /// ever grew has. Such a table is at least 7/16 full, so it holds fewer
    /// than its length in empty slots; only `undef` leaves more, and a walk
    /// over this table costs its size, not its length (#1422). Counting
    /// only the excess over twice the length leaves every dictionary that
    /// never lost many entries uncharged, so an existing program is
    /// untouched.
    pub(crate) fn name_overhead(&self) -> usize {
        Self::overhead(
            self.names.capacity().max(self.peak_slots[0]),
            self.names.len(),
        )
    }

    /// [`name_overhead`](Self::name_overhead) for both tables: the retained
    /// slots a walk over every entry ([`pairs`](Self::pairs)) passes over.
    pub(crate) fn slot_overhead(&self) -> usize {
        self.name_overhead()
            + Self::overhead(
                self.exotic.capacity().max(self.peak_slots[1]),
                self.exotic.len(),
            )
    }

    fn overhead(table_slots: usize, len: usize) -> usize {
        (table_slots - len).saturating_sub(2 * len)
    }

    /// The name-keyed entries as (interned id, value), in the order
    /// [`pairs`](Self::pairs) gives them, without copying any.
    pub(crate) fn name_entries(&self) -> impl Iterator<Item = (u32, &Object)> {
        self.names.iter().map(|(k, v)| (*k, v))
    }

    /// Snapshot of (key, value) pairs for `forall`/`copy`. Name keys come
    /// back as literal name objects. The PLRM leaves the order
    /// unspecified, but it is stable from run to run: name keys first, in
    /// the fixed-hasher order of their interned ids (deterministic for a
    /// given program, not insertion order -- name lookups are the hot
    /// path and carry no sequence number), then every other key in
    /// insertion order.
    pub fn pairs(&self) -> Vec<(Object, Object)> {
        let mut out: Vec<(Object, Object)> = self
            .names
            .iter()
            .map(|(k, v)| (Object::lit(Value::Name(name::resolve(*k))), v.clone()))
            .collect();
        if self.exotic.len() < 2 {
            out.extend(
                self.exotic
                    .values()
                    .map(|e| (e.key.clone(), e.value.clone())),
            );
        } else {
            let mut ex: Vec<&ExoticEntry> = self.exotic.values().collect();
            ex.sort_unstable_by_key(|e| e.seq);
            out.extend(ex.into_iter().map(|e| (e.key.clone(), e.value.clone())));
        }
        out
    }
}
