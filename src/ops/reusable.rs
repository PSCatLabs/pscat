//! The `ReusableStreamDecode` filter (PLRM 3.13.3, #1739).
//!
//! `source [dict] /ReusableStreamDecode filter` reads its source to the end
//! when it is made, through the filters its dictionary names, and gives back
//! a file of the result that can be read again from the start
//! (`setfileposition`, `resetfile`). It is Ghostscript 10.07.1's
//! `gs_frsd.ps` and `.rsdparams` (`zfrsd.c`), and what is observable of them
//! is pinned in `tests/data/reusable_cases.txt`; `notes/1739-reusable-stream-
//! decode.md` says how.
//!
//! Everything is checked before anything is built, and an error leaves
//! `source [dict]` on the stack (the filter name is gone, as in gs). The
//! stages are the ordinary decode filters, one `filter` call each. Reading a
//! procedure source needs the interpreter to run the procedure between the
//! reads, so then the drain is [`collect`], an operator queued to run after
//! `filter` and run again each time the source runs dry; what it has decoded
//! waits in the filter's buffer, as for `readstring` (`notes/1697-...`).

use super::file::{decode_source, filter};
use crate::error::PsError;
use crate::file::{Decoder, FileHandle, PsFile};
use crate::interp::Interp;
use crate::name::PsName;
use crate::object::{Dict, Object, Operator, Value};
use std::cell::RefCell;
use std::rc::Rc;

/// How many `ReusableStreamDecode` stages may be nested through their own
/// `/Filter` entries (a dictionary can name itself): past it the program
/// has run out of execution stack, as in gs.
const MAX_NESTING: usize = 64;

/// The most filters one `ReusableStreamDecode` may build, nested ones
/// included. A chain is read through recursively, so one a few thousand deep
/// overflows the native stack (as it does built by hand with `filter`); a
/// real stream has two or three.
const MAX_STAGES: usize = 1000;

/// The first read of a drain, and the least it asks of the memory cap.
const FIRST_ROUND: usize = 16 * 1024;

/// What the dictionary asks for, checked as gs's `.rsdparams` checks it.
struct Params {
    /// The filters in order, each with its `DecodeParms` entry (a
    /// dictionary, or `None` for null or absent).
    stages: Vec<(PsName, Option<Rc<RefCell<Dict>>>)>,
    async_read: bool,
}

/// `Intent` takes any number (gs swallows the `rangecheck` of one outside
/// 0 to 2) and `AsyncRead` a boolean; anything else is a `typecheck`.
fn check_flags(d: &Dict) -> Result<bool, PsError> {
    match d.get("Intent").map(|o| o.value) {
        None | Some(Value::Integer(_) | Value::Real(_)) => {}
        Some(_) => return Err(PsError::Typecheck),
    }
    match d.get("AsyncRead").map(|o| o.value) {
        None => Ok(false),
        Some(Value::Boolean(b)) => Ok(b),
        Some(_) => Err(PsError::Typecheck),
    }
}

/// An array or a single value, read element by element (no copy of the
/// array: it can be as long as memory allows).
enum Items {
    One(Object),
    Many(crate::object::PsArray),
}

impl Items {
    fn len(&self) -> usize {
        match self {
            Items::One(_) => 1,
            Items::Many(a) => a.len(),
        }
    }

    fn get(&self, i: usize) -> Option<Object> {
        match self {
            Items::One(o) => (i == 0).then(|| o.clone()),
            Items::Many(a) => a.get(i),
        }
    }
}

/// gs's `.rsdparams`: `Filter` (a name or an array of names), `DecodeParms`
/// (with a single `Filter` name, its own entry; with an array, an array of
/// the same length of dictionaries and nulls), then `Intent` and
/// `AsyncRead`. A name must end in `Decode` (`rangecheck`: an encode filter
/// is no use here); whether the filter exists is for the stage to say.
fn params(d: &Dict) -> Result<Params, PsError> {
    let filter = d.get("Filter").map(|o| o.value);
    let filters = match &filter {
        None => None,
        Some(Value::Name(n)) => Some(Items::One(Object::lit(Value::Name(n.clone())))),
        Some(Value::Array(a)) => Some(Items::Many(a.clone())),
        Some(_) => return Err(PsError::Typecheck),
    };
    // Absent `Filter`: `DecodeParms` is not looked at (gs).
    let parms = match (&filters, d.get("DecodeParms").map(|o| o.value)) {
        (None, _) | (_, None) => None,
        (Some(Items::One(_)), Some(v)) => Some(Items::One(Object::lit(v))),
        (Some(Items::Many(f)), Some(Value::Array(a))) => {
            if a.len() != f.len() {
                return Err(PsError::Rangecheck);
            }
            Some(Items::Many(a))
        }
        (Some(_), Some(_)) => return Err(PsError::Typecheck),
    };
    let count = filters.as_ref().map_or(0, Items::len);
    if count > MAX_STAGES {
        return Err(PsError::Limitcheck);
    }
    // alloc-checked: at most MAX_STAGES entries, a few KiB.
    let mut stages = Vec::with_capacity(count);
    for i in 0..count {
        let name = match filters.as_ref().and_then(|f| f.get(i)).map(|o| o.value) {
            Some(Value::Name(n)) => n,
            _ => return Err(PsError::Typecheck),
        };
        if !name.ends_with("Decode") {
            return Err(PsError::Rangecheck);
        }
        let parm = match parms.as_ref().and_then(|p| p.get(i)).map(|o| o.value) {
            None | Some(Value::Null) => None,
            Some(Value::Dict(d)) => Some(d),
            Some(_) => return Err(PsError::Typecheck),
        };
        stages.push((name, parm));
    }
    let async_read = check_flags(d)?;
    Ok(Params { stages, async_read })
}

/// `filter`'s `ReusableStreamDecode` branch, the filter name popped.
pub(super) fn reusable_stream_decode(it: &mut Interp) -> Result<(), PsError> {
    // The name is gone and stays gone if this fails, as in gs: what is left
    // is `source [dict]` (an error after the pops puts those back).
    it.forget_operands();
    let len = it.ostack.len();
    let dict = match it.ostack.last().map(|o| &o.value) {
        Some(Value::Dict(d)) => Some(d.clone()),
        _ => None,
    };
    let has_dict = dict.is_some();
    let src_at = len
        .checked_sub(1 + usize::from(has_dict))
        .ok_or(PsError::StackUnderflow)?;
    let src = it.ostack[src_at].clone();
    let empty = Dict::new();
    let want = match &dict {
        Some(d) => params(&d.borrow())?,
        None => params(&empty)?,
    };
    // `CloseSource` is read at the end of the chain: with a filter it is
    // never consulted (gs); without one it must be a boolean.
    let close_source = match dict.as_ref().and_then(|d| d.borrow().get("CloseSource")) {
        None => false,
        Some(o) => match o.value {
            Value::Boolean(b) => b,
            _ if want.stages.is_empty() => return Err(PsError::Typecheck),
            _ => false,
        },
    };
    let base = it.ostack.len();
    let done = stream(it, &src, &want, close_source);
    it.ostack.truncate(base);
    let (data, view) = match done? {
        Made::Stream(data, view) => (data, view),
        Made::Drain(f) => {
            if f.borrow().starves() {
                // The source is a procedure: read it as the interpreter runs
                // it. `source [dict]` stay under the filter until it is done.
                it.push(Object::lit(Value::File(f)));
                return it.queue_operator(Operator {
                    name: "filter",
                    func: collect,
                });
            }
            (drain(it, &f)?, None)
        }
    };
    it.look_before_publish(data.len())?;
    it.pop()?;
    if has_dict {
        it.pop()?;
    }
    it.push(Object::lit(Value::File(PsFile::reusable_stream(
        data, view,
    ))));
    Ok(())
}

/// What the source and the filters came to.
enum Made {
    /// The stream's bytes (and, for `AsyncRead` over a file, what closes with
    /// it): nothing is left to read.
    Stream(Vec<u8>, Option<Option<FileHandle>>),
    /// A file to read to its end.
    Drain(FileHandle),
}

/// The source, through every stage; reads nothing from a filter yet.
fn stream(
    it: &mut Interp,
    src: &Object,
    want: &Params,
    close_source: bool,
) -> Result<Made, PsError> {
    if want.stages.is_empty() {
        match &src.value {
            // A string is its own data, copied once.
            Value::String(s) => {
                src.check_readable()?;
                it.charge_copy(s.len())?;
                return Ok(Made::Stream(s.to_vec(), None));
            }
            Value::File(f) => {
                let f = f.clone();
                let (closed, output, rest) = {
                    let file = f.borrow();
                    (
                        !file.is_open(),
                        file.is_output() || file.is_encoder(),
                        file.unread().map(<[u8]>::len),
                    )
                };
                if output {
                    return Err(PsError::InvalidAccess);
                }
                if closed {
                    // Nothing to read, and no error (gs).
                    return Ok(Made::Stream(Vec::new(), None));
                }
                if let (true, Some(n)) = (want.async_read, rest) {
                    // The file is not read: the stream is a view of it from
                    // where it is, and keeps it open (gs).
                    it.charge_copy(n)?;
                    let data = f.borrow().unread().map(<[u8]>::to_vec).unwrap_or_default();
                    return Ok(Made::Stream(
                        data,
                        Some((close_source && !f.borrow().is_reusable()).then_some(f)),
                    ));
                }
                return Ok(Made::Drain(f));
            }
            _ => {}
        }
    }
    let source = decode_source(it, src)?;
    let mut top = source;
    if want.stages.is_empty() {
        if !top.borrow().is_filter() && top.borrow().starves() {
            // A procedure with no filter over it is read through the
            // pass-through `SubFileDecode`, as gs reads it.
            top =
                PsFile::filtered_limited(top, Decoder::subfile(Vec::new(), 0), it.decode_budget());
        }
        return Ok(Made::Drain(top));
    }
    let top = chain(it, top, &want.stages, 0, &mut 0)?;
    Ok(Made::Drain(top))
}

/// One decode filter per stage over `top`. A nested `ReusableStreamDecode`
/// is its own `Filter` chain over what it is given: what it reads at once
/// it passes on whole, so nothing is observable but when the reads happen.
fn chain(
    it: &mut Interp,
    mut top: FileHandle,
    stages: &[(PsName, Option<Rc<RefCell<Dict>>>)],
    depth: usize,
    total: &mut usize,
) -> Result<FileHandle, PsError> {
    for (i, (name, parm)) in stages.iter().enumerate() {
        // Every stage of the whole chain counts, nested ones included.
        *total += 1;
        if *total > MAX_STAGES {
            return Err(PsError::Limitcheck);
        }
        // A stage is a few hundred bytes: a step each, and `poll_limits`
        // looks at the heap, so a chain stops at the cap (at most MAX_STAGES).
        it.poll_limits(1)?;
        if &**name == "ReusableStreamDecode" {
            if depth >= MAX_NESTING {
                return Err(PsError::ExecStackOverflow);
            }
            let nested = match parm {
                Some(d) => params(&d.borrow())?,
                None => params(&Dict::new())?,
            };
            top = chain(it, top, &nested.stages, depth + 1, total)?;
            // gs reads a nested stream whole before the next stage, so a stage
            // after it that stops early leaves its source read to the end. (A
            // procedure source cannot be read from here: it stays lazy.)
            if i + 1 < stages.len() && !top.borrow().starves() {
                let data = drain(it, &top)?;
                it.look_before_publish(data.len())?;
                top = PsFile::reusable_stream(data, None);
            }
            continue;
        }
        let dict = parm
            .clone()
            .unwrap_or_else(|| Rc::new(RefCell::new(Dict::new())));
        let base = it.ostack.len();
        it.push(Object::lit(Value::File(top)));
        it.push(Object::lit(Value::Dict(dict)));
        it.push(Object::lit(Value::Name(name.clone())));
        let made = filter(it).and_then(|()| match it.pop()?.value {
            Value::File(f) => Ok(f),
            _ => Err(PsError::Typecheck),
        });
        it.ostack.truncate(base);
        top = made?;
    }
    Ok(top)
}

/// Read `f` to its end into memory, a doubling number of bytes made ready at
/// a time. The filter charges what it decodes as it decodes it (a step a
/// KiB, the clock and the heap looked at every 64 KiB, `DecodeBudget`). `NeedInput` is for a procedure source and loses nothing: the
/// bytes are in `f`'s buffer, where the next round finds them.
fn drain(it: &mut Interp, f: &FileHandle) -> Result<Vec<u8>, PsError> {
    if !f.borrow().is_filter() {
        // alloc-checked: `charge_copy` of what is left, before `take_rest`.
        let rest = f.borrow().unread().map_or(0, <[u8]>::len);
        it.charge_copy(rest)?;
        return f.borrow_mut().take_rest();
    }
    let mut want = FIRST_ROUND;
    loop {
        // The buffer's growth is asked of the cap before it is decoded; the
        // filter's own look comes every 64 KiB after, which with a buffer that
        // doubles can be a doubling late. A retry finds the earlier bytes
        // buffered (`have`) and asks only for what is still to come.
        let have = f.borrow().buffered();
        it.check_alloc(want.saturating_sub(have))?;
        let got = f.borrow_mut().bytes_ahead(want)?;
        if got < want {
            // The end (or an error that waits behind its bytes: `take_rest`
            // raises it, as the read that reached it would).
            return f.borrow_mut().take_rest();
        }
        want = want.saturating_mul(2);
    }
}

/// The queued drain of a procedure source: `source [dict] file` on the
/// stack. `NeedInput` runs the procedure and this again; any other error
/// leaves `source [dict]` as it was before the filter.
fn collect(it: &mut Interp) -> Result<(), PsError> {
    let f = match it.ostack.last().map(|o| &o.value) {
        Some(Value::File(f)) => f.clone(),
        _ => return Err(PsError::Typecheck),
    };
    let data = match drain(it, &f) {
        Ok(data) => data,
        Err(PsError::NeedInput) => return Err(PsError::NeedInput),
        Err(e) => return Err(give_up(it, e)),
    };
    if let Err(e) = it.look_before_publish(data.len()) {
        return Err(give_up(it, e));
    }
    it.pop()?;
    if matches!(it.ostack.last().map(|o| &o.value), Some(Value::Dict(_))) {
        it.pop()?;
    }
    it.pop()?;
    it.push(Object::lit(Value::File(PsFile::reusable_stream(
        data, None,
    ))));
    Ok(())
}

/// Drop the file from the stack for good, so an error leaves `source [dict]`.
fn give_up(it: &mut Interp, e: PsError) -> PsError {
    it.ostack.pop();
    e
}
