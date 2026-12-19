//! File and filter operators. Files share their read position with the
//! scanner (see `src/file.rs`) — that's what `currentfile` is for.

use crate::error::PsError;
use crate::file::{Decoder, DiskSink, EncodeTarget, FileHandle, PsFile, Sink, SubFileState};
use crate::interp::Interp;
use crate::object::{Dict, Object, PsString, Value};
#[cfg(not(target_arch = "wasm32"))]
use crate::paths::Opened;
use crate::paths::Probe;

pub fn install(dict: &mut Dict) {
    use super::op;
    op(dict, "file", file);
    op(dict, "currentfile", currentfile);
    op(dict, "read", read);
    op(dict, "readstring", readstring);
    op(dict, "readhexstring", readhexstring);
    op(dict, "readline", readline);
    op(dict, "closefile", closefile);
    op(dict, "bytesavailable", bytesavailable);
    op(dict, "flushfile", flushfile);
    op(dict, "status", status);
    op(dict, "filter", filter);
    op(dict, "eexec", eexec);
    op(dict, "run", run);
    op(dict, "currentfilename", currentfilename);
    op(dict, "write", write);
    op(dict, "writestring", writestring);
    op(dict, "writehexstring", writehexstring);
    op(dict, "flush", flush);
    op(dict, "renamefile", renamefile);
    op(dict, "deletefile", deletefile);
    op(dict, "filenameforall", filenameforall);
    op(dict, "fileposition", fileposition);
    op(dict, "setfileposition", setfileposition);
    op(dict, "resetfile", resetfile);
}

pub(crate) fn pop_file(it: &mut Interp) -> Result<FileHandle, PsError> {
    match &it.pop()?.value {
        Value::File(f) => Ok(f.clone()),
        _ => Err(PsError::Typecheck),
    }
}

fn pop_ps_string(it: &mut Interp) -> Result<PsString, PsError> {
    match &it.pop()?.value {
        Value::String(s) => Ok(s.clone()),
        _ => Err(PsError::Typecheck),
    }
}

/// The string a read operator fills: a string, and one that can be written
/// (`readonly` and `noaccess` are `invalidaccess`, #1499).
fn pop_writable_string(it: &mut Interp) -> Result<PsString, PsError> {
    let obj = it.pop()?;
    match &obj.value {
        Value::String(s) => {
            obj.check_writable()?;
            Ok(s.clone())
        }
        _ => Err(PsError::Typecheck),
    }
}

/// Read a filename the way a program wrote it: absolute, or relative
/// through the resource resolver (`crate::paths`, whose module doc has
/// the search order). A name that resolves relative to the current
/// directory reads exactly as it always did; the embedded `lib/` and
/// the install locations only answer what would otherwise be an
/// `undefinedfilename`.
///
/// Under execution limits (`Interp::set_limits`) the read looks at them as
/// the bytes arrive, so `(/dev/zero) (r) file` or a FIFO ends in a limit
/// error instead of running on inside this one operator (issue #702).
pub(super) fn read_resource(it: &mut Interp, name: &str) -> Result<Vec<u8>, PsError> {
    // A host's virtual file (#1407) answers before the search order does. It
    // is memory, not disk: read roots do not gate it, and the copy it makes
    // is charged as a read of that size, before it is made.
    if let Some(bytes) = it.virtual_file(name) {
        it.poll_limits((bytes.len() / 1024) as u64)?;
        it.check_alloc(bytes.len())?;
        return Ok(bytes.to_vec());
    }
    // A program reads back what it wrote, closed or not (issue #762). A
    // file whose write failed reports that itself, not through this read.
    let _ = it.flush_files();
    #[cfg(not(target_arch = "wasm32"))]
    if !it.limits().is_none() {
        return read_resource_limited(it, name);
    }
    // The wasm build has no disk to read.
    #[cfg(target_arch = "wasm32")]
    let read = |_: &std::path::Path, _: Probe<'_>| None;
    // A search-order candidate is opened once, non-blocking, and that handle
    // is what is read, to the `lib/` cap at most (issue #1177); an absolute
    // name is read as written.
    #[cfg(not(target_arch = "wasm32"))]
    let read = |p: &std::path::Path, probe: Probe<'_>| match probe.open(p)? {
        Opened::Handle(f) => crate::paths::read_handle(f, p, probe.read_cap()),
        Opened::AsWritten => std::fs::read(p).ok(),
    };
    // Under read roots (issue #763) only files inside them are read.
    crate::read_roots::open_confined(it.read_policy(), name, &read)?
        .map(|r| r.bytes.into_owned())
        .ok_or(PsError::UndefinedFilename)
}

#[cfg(not(target_arch = "wasm32"))]
fn read_resource_limited(it: &mut Interp, name: &str) -> Result<Vec<u8>, PsError> {
    use std::cell::RefCell;
    let policy = it.read_policy().cloned();
    let it = RefCell::new(it);
    let stopped: RefCell<Option<PsError>> = RefCell::new(None);
    let read = |path: &std::path::Path, probe: Probe<'_>| {
        if stopped.borrow().is_some() {
            return None;
        }
        let mut poll = |kib: usize, will_alloc: usize| it.borrow_mut().poll_read(kib, will_alloc);
        // The handle of a search-order candidate goes to the limit-aware
        // reader as it is, never reopened by path (issue #1177).
        let read = match probe.open(path)? {
            Opened::Handle(f) => {
                crate::file::read_file_limited(f, path, probe.read_cap(), &mut poll)
            }
            Opened::AsWritten => crate::file::read_path_limited(path, &mut poll),
        };
        match read {
            Ok(data) => data,
            Err(e) => {
                *stopped.borrow_mut() = Some(e);
                None
            }
        }
    };
    let found = crate::read_roots::open_confined(policy.as_ref(), name, &read);
    // A limit wins over whatever the search found after it: a later place
    // (the embedded copy of `lib/`) must not turn a stopped read into a
    // successful one.
    if let Some(e) = stopped.take() {
        return Err(e);
    }
    found?
        .map(|r| r.bytes.into_owned())
        .ok_or(PsError::UndefinedFilename)
}

/// filename access file → file. `(r)` reads a file through the resource
/// search order. `(w)` (truncate or create) and `(a)` (append or create)
/// write `%stdout`, `%stderr`, or a disk file inside the interpreter's
/// write roots (`Interp::set_write_roots`, the CLI's `--allow-write`;
/// none by default, so every disk path is `invalidfileaccess`). Other
/// modes (`r+`, `w+`, `a+`) are refused. At most `MAX_OPEN_OUTPUT_FILES`
/// disk files can be open at once (`limitcheck`); disk writes are
/// buffered, and flushed as `Interp::flush_outputs` says.
fn file(it: &mut Interp) -> Result<(), PsError> {
    let access = pop_ps_string(it)?.to_vec();
    let name = pop_ps_string(it)?;
    let mode = match access.as_slice() {
        b"r" => {
            let data = read_resource(it, &name.text())?;
            it.push(Object::lit(Value::File(PsFile::from_bytes(data))));
            return Ok(());
        }
        b"w" => crate::write_roots::WriteMode::Truncate,
        b"a" => crate::write_roots::WriteMode::Append,
        _ => return Err(PsError::InvalidFileAccess),
    };
    let name = name.to_vec();
    let mut disk = false;
    let sink = match name.as_slice() {
        b"%stdout" => Sink::Stdout,
        b"%stderr" => Sink::Stderr,
        // Other `%device` names (`%lineedit`, `%printer`) aren't files here.
        [b'%', ..] => return Err(PsError::UndefinedFilename),
        _ => {
            let name = writable_name(&name)?;
            // The cap is looked at first: a refused open truncates nothing.
            it.check_output_slot()?;
            // What an open handle still holds goes to disk before this open
            // can truncate the file, as it did when writes were unbuffered.
            let _ = it.flush_files();
            disk = true;
            let opened = it.write_policy().open(name, mode)?;
            Sink::Disk(DiskSink::new(opened, it.lost_write_note()))
        }
    };
    let f = PsFile::output(sink);
    if disk {
        it.register_output(&f);
    }
    it.push(Object::lit(Value::File(f)));
    Ok(())
}

/// A filename to write, rename or delete, as text. Only exact UTF-8: a
/// lossy conversion would act on a different name than the program gave.
fn writable_name(bytes: &[u8]) -> Result<&str, PsError> {
    std::str::from_utf8(bytes).map_err(|_| PsError::InvalidFileAccess)
}

/// Send bytes to an output file or an encode filter. Writing to an input
/// file or a closed one is an `ioerror`.
pub(super) fn write_bytes(it: &mut Interp, f: &FileHandle, bytes: &[u8]) -> Result<(), PsError> {
    if f.borrow().is_encoder() {
        return write_encoded(it, f, bytes);
    }
    let disk = match f.borrow_mut().sink_mut() {
        None => return Err(PsError::Io),
        Some(Sink::Disk(_)) => true,
        Some(Sink::Stderr) => {
            let fill = &it.gs_stdio_fill[1];
            fill.set(crate::encode::gs_buffer_fill(
                fill.get(),
                bytes.len(),
                crate::encode::GS_STDIO_BUFFER,
            ));
            return it.write_stderr(bytes, false);
        }
        Some(Sink::Stdout) => false,
    };
    if !disk {
        // Through the interpreter, outside the borrow.
        return it.write_stdout(bytes, false);
    }
    // A disk file: count the bytes against the write cap first (issue #762).
    it.charge_write_bytes(bytes.len() as u64)?;
    match f.borrow_mut().sink_mut() {
        Some(Sink::Disk(d)) => d.write(bytes),
        _ => Err(PsError::Io),
    }
}

/// Flush an output file (`flushfile` on one, and `closefile`). An encode
/// filter encodes what it holds (with no end marker) and its target is
/// flushed, down the chain, as gs's `s_filter_write_flush` does.
fn flush_output(it: &mut Interp, f: &FileHandle) -> Result<(), PsError> {
    let mut f = f.clone();
    while f.borrow().is_encoder() {
        if !f.borrow().is_open() {
            return Ok(());
        }
        run_encoder(it, &f, false)?;
        let next = match encode_target(&f)? {
            EncodeTarget::File(g) => g,
            EncodeTarget::String { .. } => return Ok(()),
        };
        f = next;
    }
    let mut file = f.borrow_mut();
    match file.sink_mut() {
        None => Ok(()),
        Some(Sink::Disk(d)) => {
            d.gs_flushed();
            d.flush()
        }
        Some(Sink::Stderr) => {
            drop(file);
            it.gs_stdio_fill[1].set(0);
            it.write_stderr(&[], true)
        }
        Some(Sink::Stdout) => {
            drop(file);
            it.gs_stdio_fill[0].set(0);
            it.write_stdout(&[], true)
        }
    }
}

/// file int write → (one byte, the integer's low 8 bits).
fn write(it: &mut Interp) -> Result<(), PsError> {
    let n = it.pop_int()?;
    let f = pop_file(it)?;
    write_bytes(it, &f, &[n.rem_euclid(256) as u8])
}

/// file string writestring →
fn writestring(it: &mut Interp) -> Result<(), PsError> {
    let s = pop_ps_string(it)?;
    let f = pop_file(it)?;
    if f.borrow().is_encoder() {
        // A buffer's worth at a time, with the string not borrowed while
        // the filter writes: its target may be this string.
        if s.is_empty() {
            return write_bytes(it, &f, &[]);
        }
        let mut at = 0;
        while at < s.len() {
            let end = s.len().min(at + crate::encode::FILTER_BUFFER);
            // alloc-checked: a fixed piece of at most FILTER_BUFFER (2048) bytes
            let chunk = s.borrow_bytes()[at..end].to_vec();
            write_bytes(it, &f, &chunk)?;
            at = end;
        }
        return Ok(());
    }
    // Straight from the string's storage: no copy that the memory limit
    // wouldn't see.
    let bytes = s.borrow_bytes();
    write_bytes(it, &f, &bytes)
}

/// file string writehexstring → (two lowercase hex digits per byte, as
/// Ghostscript writes them).
fn writehexstring(it: &mut Interp) -> Result<(), PsError> {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let s = pop_ps_string(it)?;
    let f = pop_file(it)?;
    // In fixed-size pieces, so a long string never needs a buffer twice
    // its size outside the memory limit's view.
    if s.is_empty() {
        // Still an error on a closed or input file.
        return write_bytes(it, &f, &[]);
    }
    // A disk file's whole write against the byte cap first, so a refusal
    // writes none of it (issue #762).
    if matches!(f.borrow_mut().sink_mut(), Some(Sink::Disk(_))) {
        it.check_write_bytes(2 * s.len() as u64)?;
    }
    // The string is not borrowed while a piece is written: an encode
    // filter's target may be this string.
    let mut buf = [0u8; 8192];
    let mut at = 0;
    while at < s.len() {
        let end = s.len().min(at + buf.len() / 2);
        let n = {
            let bytes = s.borrow_bytes();
            for (i, &b) in bytes[at..end].iter().enumerate() {
                buf[2 * i] = HEX[usize::from(b >> 4)];
                buf[2 * i + 1] = HEX[usize::from(b & 15)];
            }
            end - at
        };
        write_bytes(it, &f, &buf[..2 * n])?;
        at = end;
    }
    Ok(())
}

/// flush — push `print` and `%stdout` output out now, and the buffered
/// bytes of every disk file the program has open.
fn flush(it: &mut Interp) -> Result<(), PsError> {
    it.gs_stdio_fill[0].set(0);
    it.write_stdout(&[], true)?;
    // A file whose write failed reports that from its own `closefile`, not
    // from every `flush` in the program.
    let _ = it.flush_files();
    Ok(())
}

/// oldname newname renamefile → (both inside the write roots).
fn renamefile(it: &mut Interp) -> Result<(), PsError> {
    let new = pop_ps_string(it)?.to_vec();
    let old = pop_ps_string(it)?.to_vec();
    it.write_policy()
        .rename(writable_name(&old)?, writable_name(&new)?)
}

/// filename deletefile → (inside the write roots).
fn deletefile(it: &mut Interp) -> Result<(), PsError> {
    let name = pop_ps_string(it)?.to_vec();
    it.write_policy().delete(writable_name(&name)?)
}

/// template proc scratch filenameforall → . Calls `proc` with each file
/// name matching `template` (`*` any run, `?` one character, `\` quotes
/// the next), copied into `scratch` (`rangecheck` when it doesn't fit).
/// Names are listed where `run` and `(r) file` would look
/// (`crate::filenames::matching_names`), so it can list what a program could
/// read, nothing more; wildcards match within the last path component.
fn filenameforall(it: &mut Interp) -> Result<(), PsError> {
    let scratch = it.pop()?;
    if !matches!(scratch.value, Value::String(_)) {
        return Err(PsError::Typecheck);
    }
    let proc = it.pop()?;
    if !(proc.executable && matches!(proc.value, Value::Array(_))) {
        return Err(PsError::Typecheck);
    }
    let template = pop_ps_string(it)?.to_vec();
    // Under read roots (issue #763) only names inside them are listed.
    let roots = it.read_policy().cloned();
    // A host's virtual files in the template's directory (#1407) are listed
    // whatever the roots say, as they are read whatever they say. The scan
    // over the store is charged (a step per 256 files), and the names are
    // held to the memory cap before they are copied out.
    let virtuals = match crate::filenames::split_template(&template) {
        Some((dir, _)) if it.virtual_files.len() > 0 => {
            it.poll_limits(it.virtual_files.len().div_ceil(256) as u64)?;
            it.check_alloc(it.virtual_files.names_in_bytes(dir))?;
            it.virtual_files.names_in(dir)
        }
        _ => Vec::new(),
    };
    // Under execution limits each entry looked at is a step, and each
    // match's bytes are checked against the memory cap as it is added.
    let limited = !it.limits().is_none();
    #[cfg(not(target_arch = "wasm32"))]
    let mut poll = |n: usize| if limited { it.poll_read(1, n) } else { Ok(()) };
    // The wasm build has no clock and its only limit is the step cap, which
    // is what stops a listing of the files a page registered (#1407).
    #[cfg(target_arch = "wasm32")]
    let mut poll = |n: usize| {
        if limited {
            it.poll_limits(1)?;
            it.check_alloc(n)
        } else {
            Ok(())
        }
    };
    let names =
        crate::filenames::matching_names_with(&template, roots.as_ref(), &virtuals, &mut poll)?;
    let names: Vec<Object> = names.into_iter().map(Object::string).collect();
    // `{ scratch copy proc exec }` over the names, with the operators
    // themselves rather than their names, so a program that redefines
    // `copy` or `exec` doesn't change this one. `forall` gives `exit` its
    // usual meaning inside `proc`.
    let opr = |name, func| Object::exec(Value::Operator(crate::object::Operator { name, func }));
    let body = Object::procedure(vec![
        scratch,
        opr("copy", super::data::copy),
        proc,
        opr("exec", super::control::exec),
    ]);
    it.push(Object::array(names));
    it.push(body);
    super::data::forall(it)
}

/// The file the interpreter is currently executing — or the PLRM's
/// "invalid file object" (a closed file) when there isn't one.
fn currentfile(it: &mut Interp) -> Result<(), PsError> {
    let f = it.current_file().unwrap_or_else(PsFile::closed_file);
    it.push(Object::lit(Value::File(f)));
    Ok(())
}

/// `currentfilename` (`- currentfilename string`; a pscat extension, issue #1056): the name of
/// the file being run, exactly as the program or the command line gave it
/// (`lib/sheet.ps` for a library, the path as written for `run`): the file
/// an error report's `Line:` names. `undefined` when no named file is
/// running (`-e`, stdin, the REPL, a program run from a string). A new
/// string, so the program may modify it.
fn currentfilename(it: &mut Interp) -> Result<(), PsError> {
    let Some(name) = it.current_file_name() else {
        return Err(PsError::Undefined("currentfilename".to_string()));
    };
    it.check_alloc(name.len())?;
    it.push(Object::string(name.as_bytes().to_vec()));
    Ok(())
}

/// file read → byte true | false
fn read(it: &mut Interp) -> Result<(), PsError> {
    let f = pop_file(it)?;
    match f.borrow_mut().read_byte()? {
        Some(b) => {
            it.push(Object::int(i64::from(b)));
            it.push(Object::bool(true));
        }
        None => it.push(Object::bool(false)),
    }
    Ok(())
}

/// A read of `want` bytes from a filter whose data comes from a procedure
/// (#1697) first has them ready: the filter is decoded far enough (calling the
/// procedure as often as that takes, and no oftener, as gs does) before any
/// byte is taken, so the read that follows cannot run dry half way. A read
/// that cannot be ready yet is [`PsError::NeedInput`], with nothing taken;
/// the interpreter runs the procedure and the operator again, and the bytes
/// already decoded are where they were. Any other file is read as before.
pub(crate) fn ready(it: &mut Interp, f: &FileHandle, want: usize) -> Result<(), PsError> {
    if !f.borrow().starves() {
        return Ok(());
    }
    // The decoded bytes wait in the filter's buffer until they are taken:
    // what is asked of the cap is the growth still to come, since a retry
    // finds the bytes of the earlier ones already there (and counted).
    let have = f.borrow().buffered();
    it.check_alloc(want.saturating_sub(have))?;
    f.borrow_mut().bytes_ahead(want).map(|_| ())
}

/// What a line or hex-string read has taken from a filter whose data comes
/// from a procedure (#1697), to give back when the read runs dry: it starts
/// over once the procedure has run. `None` for any other file.
type Taken = Option<(crate::file::ReadMark, Vec<u8>)>;

fn taken_for(f: &FileHandle) -> Taken {
    let file = f.borrow();
    file.starves().then(|| (file.mark(), Vec::new()))
}

/// Read (or only look at) one byte, keeping it in `taken`; `NeedInput` gives
/// back everything `taken` holds first, and the work of reading it again is
/// counted.
fn read_taken(
    it: &mut Interp,
    f: &FileHandle,
    taken: &mut Taken,
    peek: bool,
) -> Result<Option<u8>, PsError> {
    let got = if peek {
        f.borrow_mut().peek_byte()
    } else {
        f.borrow_mut().read_byte()
    };
    match got {
        Ok(Some(b)) if !peek => {
            if let Some((_, bytes)) = taken {
                if bytes.len() == bytes.capacity() {
                    // The log grows with what the read has taken: asked of
                    // the memory cap before it doubles.
                    it.check_alloc(bytes.capacity().max(16))?;
                }
                bytes.push(b);
            }
            Ok(Some(b))
        }
        Err(PsError::NeedInput) => {
            if let Some((mark, bytes)) = taken.take() {
                it.charge_scan(bytes.len())?;
                f.borrow_mut().put_back(&bytes, mark);
            }
            Err(PsError::NeedInput)
        }
        other => other,
    }
}

/// file string readstring → substring filled — the workhorse of image
/// data loops. The bool reports whether the string filled completely.
fn readstring(it: &mut Interp) -> Result<(), PsError> {
    let s = pop_writable_string(it)?;
    let f = pop_file(it)?;
    ready(it, &f, s.len())?;
    let mut n = 0;
    while n < s.len() {
        match f.borrow_mut().read_byte()? {
            Some(b) => {
                s.put_byte(n, b)?;
                n += 1;
            }
            None => break,
        }
    }
    if n > 0 && n == s.len() {
        f.borrow_mut().exact_read_done()?;
    }
    it.push(Object::lit(Value::String(s.interval(0, n)?)));
    it.push(Object::bool(n > 0 && n == s.len()));
    Ok(())
}

/// file string readhexstring → substring filled. Non-hex bytes are
/// ignored, per the PLRM.
fn readhexstring(it: &mut Interp) -> Result<(), PsError> {
    // Both operands are taken before the string is looked at, as gs does
    // (`(s) readonly readline` is `stackunderflow`; `readstring` differs).
    if it.operand_stack().len() < 2 {
        return Err(PsError::StackUnderflow);
    }
    let s = pop_writable_string(it)?;
    let f = pop_file(it)?;
    let mut taken = taken_for(&f);
    let mut n = 0;
    let mut hi: Option<u8> = None;
    loop {
        if n >= s.len() {
            break;
        }
        let Some(b) = read_taken(it, &f, &mut taken, false)? else {
            break;
        };
        if let Some(v) = (b as char).to_digit(16) {
            match hi.take() {
                Some(h) => {
                    s.put_byte(n, (h << 4) | v as u8)?;
                    n += 1;
                }
                None => hi = Some(v as u8),
            }
        }
    }
    it.push(Object::lit(Value::String(s.interval(0, n)?)));
    it.push(Object::bool(n > 0 && n == s.len()));
    Ok(())
}

/// file string readline → substring found — up to (not including) the
/// newline; rangecheck if the line doesn't fit.
fn readline(it: &mut Interp) -> Result<(), PsError> {
    // Both operands are taken before the string is looked at, as gs does
    // (`(s) readonly readline` is `stackunderflow`; `readstring` differs).
    if it.operand_stack().len() < 2 {
        return Err(PsError::StackUnderflow);
    }
    let s = pop_writable_string(it)?;
    let f = pop_file(it)?;
    let mut taken = taken_for(&f);
    let mut n = 0;
    let found = loop {
        let Some(b) = read_taken(it, &f, &mut taken, false)? else {
            break false;
        };
        match b {
            b'\n' => break true,
            b'\r' => {
                if read_taken(it, &f, &mut taken, true)? == Some(b'\n') {
                    read_taken(it, &f, &mut taken, false)?;
                }
                break true;
            }
            _ => {
                if n >= s.len() {
                    return Err(PsError::Rangecheck);
                }
                s.put_byte(n, b)?;
                n += 1;
            }
        }
    };
    it.push(Object::lit(Value::String(s.interval(0, n)?)));
    it.push(Object::bool(found));
    Ok(())
}

fn closefile(it: &mut Interp) -> Result<(), PsError> {
    let f = pop_file(it)?;
    if f.borrow().is_encoder() {
        return close_encoder(it, &f);
    }
    let flushed = flush_output(it, &f);
    f.borrow_mut().close();
    flushed
}

// ------------------------------------------------------------ encode filters

/// Write `bytes` to an encode filter: they wait in its buffer, and the
/// encoder runs when the buffer is full and another byte comes (gs's
/// `spputc`), so a program sees the filter's output reach its target when
/// gs's would.
fn write_encoded(it: &mut Interp, f: &FileHandle, bytes: &[u8]) -> Result<(), PsError> {
    let mut rest = bytes;
    loop {
        let room = {
            let mut file = f.borrow_mut();
            let (filter, _, _) = file.encode_parts()?;
            filter.room()
        };
        if rest.is_empty() {
            return Ok(());
        }
        if room == 0 {
            run_encoder(it, f, false)?;
            // An encoder takes a full buffer but a partial group, except
            // `PixelDifferenceEncode` at a row that ends in less than a
            // pixel, which waits for the end of the data (gs loops forever).
            let mut file = f.borrow_mut();
            if file.encode_parts()?.0.room() == 0 {
                return Err(PsError::Io);
            }
            continue;
        }
        let n = room.min(rest.len());
        let mut file = f.borrow_mut();
        file.encode_parts()?.0.push(&rest[..n]);
        rest = &rest[n..];
    }
}

/// A clone of an open encode filter's target.
fn encode_target(f: &FileHandle) -> Result<EncodeTarget, PsError> {
    let mut file = f.borrow_mut();
    Ok(match file.encode_parts()?.1 {
        EncodeTarget::File(g) => EncodeTarget::File(g.clone()),
        EncodeTarget::String { s, pos } => EncodeTarget::String {
            s: s.clone(),
            pos: *pos,
        },
    })
}

/// Run `f`'s encoder over what it holds (`last`: and end its data), as gs's
/// `s_process_write_buf` does: the encoder writes into its target's buffer,
/// and when that is full the target's own encoder runs first to make room,
/// down the chain (`swritebuf`). A target is compacted before it runs, `f`
/// after. Iterative, so a long chain takes no stack. Each run charges the
/// bytes it took and made to the limits.
fn run_encoder(it: &mut Interp, f: &FileHandle, last: bool) -> Result<(), PsError> {
    // Each entry: the filter, its `last`, and whether it was just moved to
    // (gs compacts a target as it moves to it, and at no other point).
    let mut stack: Vec<(FileHandle, bool, bool)> = vec![(f.clone(), last, false)];
    while let Some((cur, last, fresh)) = stack.last().cloned() {
        if fresh {
            cur.borrow_mut().encode_parts()?.0.compact();
            if let Some(top) = stack.last_mut() {
                top.2 = false;
            }
        }
        match encoder_step(it, &cur, last)? {
            Next::Done => {
                stack.pop();
                // A target filter ran because the filter above had no room
                // in it, and took nothing: the filter above would run against
                // it forever. gs loops; this is an `ioerror` (a predictor
                // whose row ends in less than a pixel, under another filter).
                if !stack.is_empty() && cur.borrow_mut().encode_parts()?.0.stuck() {
                    return Err(PsError::Io);
                }
            }
            Next::Again => {}
            Next::Target(g) => stack.push((g, false, true)),
        }
    }
    f.borrow_mut().encode_parts()?.0.compact();
    Ok(())
}

/// What one run of an encoder costs on top of the bytes it moves, in the
/// decode budget's bytes (a KiB is a step).
const RUN_FLOOR: usize = 256;

/// What [`run_encoder`] does after one [`encoder_step`].
enum Next {
    /// The encoder took what it could and needs nothing.
    Done,
    /// Its file target's buffer was full and was written out: run it again.
    Again,
    /// Its target, this encode filter, is full: run that one first.
    Target(FileHandle),
}

/// One run of `f`'s encoder.
fn encoder_step(it: &mut Interp, f: &FileHandle, last: bool) -> Result<Next, PsError> {
    use crate::encode::GS_STDIO_BUFFER;
    let target = encode_target(f)?;
    // The room gs's encoder is given: what is left at the end of the target
    // filter's buffer, of gs's buffer for the file (128 bytes for `%stdout`
    // and `%stderr`, 2048 for a disk file), or of the string.
    let room = match &target {
        EncodeTarget::File(g) if g.borrow().is_encoder() => {
            let mut g = g.borrow_mut();
            let (filter, _, _) = g.encode_parts()?;
            if filter.ended {
                return Err(PsError::Io);
            }
            filter.room()
        }
        EncodeTarget::File(g) => match g.borrow_mut().sink_mut() {
            Some(Sink::Stdout) => GS_STDIO_BUFFER - it.gs_stdio_fill[0].get(),
            Some(Sink::Stderr) => GS_STDIO_BUFFER - it.gs_stdio_fill[1].get(),
            Some(Sink::Disk(d)) => d.gs_room(),
            // Closed: the write below says so.
            None => usize::MAX,
        },
        EncodeTarget::String { s, pos } => s.len() - pos,
    };
    let mut out = Vec::new();
    let (full, took) = {
        let mut file = f.borrow_mut();
        let (filter, _, budget) = file.encode_parts()?;
        if filter.ended {
            return Ok(Next::Done);
        }
        let (full, took) = filter.run(&mut out, room, last, budget)?;
        // A run that moves nothing (a layer `flushfile` walks past) still
        // costs a floor, so a loop over a deep chain is metered.
        if let Some(b) = budget {
            b.charge(took + out.len() + RUN_FLOOR)?;
        }
        (full, took)
    };
    match target {
        EncodeTarget::File(g) if g.borrow().is_encoder() => {
            g.borrow_mut().encode_parts()?.0.push(&out);
            Ok(if full { Next::Target(g) } else { Next::Done })
        }
        EncodeTarget::File(g) => {
            write_bytes(it, &g, &out)?;
            // gs's buffer for the file was full: it is written out, and the
            // encoder goes on with the room that makes.
            if full {
                // An empty buffer that still has no room for the encoder
                // would loop: no encoder here needs more than it has.
                if took == 0 && out.is_empty() && room >= GS_STDIO_BUFFER {
                    return Err(PsError::Io);
                }
                match g.borrow_mut().sink_mut() {
                    Some(Sink::Stdout) => it.gs_stdio_fill[0].set(0),
                    Some(Sink::Stderr) => it.gs_stdio_fill[1].set(0),
                    Some(Sink::Disk(d)) => d.gs_flushed(),
                    None => {}
                }
                return Ok(Next::Again);
            }
            Ok(Next::Done)
        }
        EncodeTarget::String { s, pos } => {
            // A string read by the operator writing here (`s ... s
            // writestring`) is not written under the reader.
            let wrote = match s.borrow_bytes_mut_checked() {
                Some(mut bytes) => {
                    bytes[pos..pos + out.len()].copy_from_slice(&out);
                    true
                }
                None => false,
            };
            if !wrote {
                return Err(PsError::Io);
            }
            if let EncodeTarget::String { pos: p, .. } = f.borrow_mut().encode_parts()?.1 {
                *p += out.len();
            }
            // The string is full and the encoder has more: gs's string
            // stream refuses to be emptied (`ioerror`).
            if full {
                return Err(PsError::Io);
            }
            Ok(Next::Done)
        }
    }
}

/// `closefile` on an encode filter: the encoder ends its data (the end
/// marker) into the target, which is not flushed (gs's `s_filter_close`),
/// and the filter is closed. With `CloseTarget` the target is closed too,
/// as `closefile` closes it. A failure leaves the filter open, as in gs.
/// Closing a closed filter does nothing.
fn close_encoder(it: &mut Interp, f: &FileHandle) -> Result<(), PsError> {
    let mut f = f.clone();
    loop {
        if !f.borrow().is_open() {
            return Ok(());
        }
        run_encoder(it, &f, true)?;
        // gs ends the data through the buffers it put below (`is_temp`)
        // before it closes anything, so a failure there leaves this filter
        // open too.
        let mut below = f.clone();
        while let Some(t) = temp_target(&below)? {
            run_encoder(it, &t, true)?;
            below = t;
        }
        let target = encode_target(&f)?;
        let close_target = f.borrow_mut().encode_parts()?.0.close_target;
        f.borrow_mut().close();
        let EncodeTarget::File(g) = target else {
            return Ok(());
        };
        // A buffer gs put between is closed with the filter above it.
        let temp = g.borrow_mut().encode_parts().is_ok_and(|(t, _, _)| t.temp);
        if !close_target && !temp {
            return Ok(());
        }
        if !g.borrow().is_encoder() {
            let flushed = flush_output(it, &g);
            g.borrow_mut().close();
            return flushed;
        }
        f = g;
    }
}

/// The target of an open encode filter, when it is a buffer gs put below
/// it (closed with it: the `LZWEncode` under a predictor, the buffer
/// between `RunLengthEncode` and `%stdout`) and still open.
fn temp_target(f: &FileHandle) -> Result<Option<FileHandle>, PsError> {
    let EncodeTarget::File(g) = encode_target(f)? else {
        return Ok(None);
    };
    let temp = g.borrow().is_open() && g.borrow_mut().encode_parts().is_ok_and(|(t, _, _)| t.temp);
    Ok(temp.then_some(g))
}

fn bytesavailable(it: &mut Interp) -> Result<(), PsError> {
    let f = pop_file(it)?;
    let n = f.borrow().bytes_available();
    it.push(Object::int(n.map_or(-1, |n| n as i64)));
    Ok(())
}

/// For an input file, flushfile reads and discards to EOF, per the PLRM;
/// an output file's pending bytes go out.
///
/// The drain looks at the limits every 64 KiB it discards and once at the
/// end, so it stops inside this call when one is passed (#1176). A raw
/// file's bytes are a step per KiB here, as for a whole-file read. A
/// filter's are charged as it decodes them (#1187: a filter can expand its
/// source a thousandfold, and filters stack), so here they only take the
/// look, and are not counted twice.
fn flushfile(it: &mut Interp) -> Result<(), PsError> {
    let f = pop_file(it)?;
    if f.borrow().is_output() {
        return flush_output(it, &f);
    }
    discard_input(it, &f, u64::MAX)
}

/// Read and throw away up to `limit` bytes of the input file `f` (to its end
/// if the file ends first), looking at the limits as `flushfile` does: every
/// 64 KiB and once at the end. Nothing is allocated. `FontSetInit`'s
/// `StartData` uses it to step over the bytes of a font set it does not load
/// (#1740).
pub(crate) fn discard_input(it: &mut Interp, f: &FileHandle, limit: u64) -> Result<(), PsError> {
    const CHUNK: usize = 64 * 1024;
    let raw = !f.borrow().is_filter();
    let steps = |n: usize| if raw { (n / 1024) as u64 } else { 0 };
    let mut n = 0usize;
    let mut left = limit;
    while left > 0 && f.borrow_mut().read_byte()?.is_some() {
        left -= 1;
        n += 1;
        if n == CHUNK {
            n = 0;
            it.poll_limits(steps(CHUNK))?;
        }
    }
    it.poll_limits(steps(n))
}

/// file fileposition → position. The byte offset of the next read or
/// write. `ioerror` for a file that has no position (a filter, `%stdout`,
/// `%stderr`) or is closed.
fn fileposition(it: &mut Interp) -> Result<(), PsError> {
    let f = pop_file(it)?;
    let pos = f.borrow_mut().file_position()?;
    it.push(Object::int(pos as i64));
    Ok(())
}

/// file position setfileposition → . Moves the next read or write to
/// `position`: `rangecheck` unless it is within `0..=length` (so a write
/// file never gets a hole), `ioerror` as for `fileposition`. An input
/// file, `currentfile` included, can be rewound or skipped ahead; a disk
/// file opened for append still writes at its end.
fn setfileposition(it: &mut Interp) -> Result<(), PsError> {
    let pos = it.pop_int()?;
    let f = pop_file(it)?;
    f.borrow_mut().set_file_position(pos)
}

/// file resetfile → . An output file throws away what is buffered and not
/// yet written, and forgets an earlier write error; an input file has no
/// buffer here, so it is unchanged. A closed file is not an error.
fn resetfile(it: &mut Interp) -> Result<(), PsError> {
    pop_file(it)?.borrow_mut().reset();
    Ok(())
}

/// file status → bool | filename status → pages bytes referenced created
/// true | false. A file object answers whether it is open. A filename
/// answers `false` unless it names an existing file that `file`/`run`
/// would find: the same search order and the same read roots
/// ([`status_fields`]). Outside the roots is `false`, never
/// `invalidfileaccess`, so `status` cannot tell a program what exists
/// there (#952).
fn status(it: &mut Interp) -> Result<(), PsError> {
    let top = it.pop()?;
    match &top.value {
        Value::File(f) => it.push(Object::bool(f.borrow().is_open())),
        Value::String(s) => match status_fields(it, &s.text()) {
            Some(fields) => {
                for n in fields {
                    it.push(Object::int(n));
                }
                it.push(Object::bool(true));
            }
            None => it.push(Object::bool(false)),
        },
        _ => return Err(PsError::Typecheck),
    }
    Ok(())
}

/// `[pages, bytes, referenced, created]` for a name `file` would open, as
/// Ghostscript reports them: `pages` is the disk blocks the file uses
/// (`st_blocks`, 512-byte units, so 8 for a 1-byte file on APFS and 0 for an
/// empty one; elsewhere `bytes` in 512-byte units, rounded up), `referenced`
/// the modification time and `created` the status-change time (`st_ctime`,
/// not a birth time), both in seconds since 1970. The embedded `lib/` copy
/// has no times (0). Directories are `None`: `status` is the probe before
/// `run`, which a directory would fail (gs says `true` for one), and a
/// regular file the process cannot open is `None` too (gs says `true`).
/// Anything else `file` could open counts, a FIFO or `/dev/null` named by an
/// absolute path included; a relative name's search-order candidates must be
/// regular files, as for `run` (issue #1177).
///
/// The bytes are never read, only `stat`ted, so a FIFO or `/dev/zero` inside
/// a root costs nothing and the execution limits have nothing to meter.
fn status_fields(it: &mut Interp, name: &str) -> Option<[i64; 4]> {
    use std::cell::RefCell;
    // A host's virtual file (#1407): in memory, no times.
    if let Some(bytes) = it.virtual_file(name) {
        return Some([bytes.len().div_ceil(512) as i64, bytes.len() as i64, 0, 0]);
    }
    // What a program wrote is on disk before it asks.
    let _ = it.flush_files();
    let stat: RefCell<Option<[i64; 4]>> = RefCell::new(None);
    // No disk on the wasm build: only the embedded `lib/` can answer.
    #[cfg(not(target_arch = "wasm32"))]
    let read = |p: &std::path::Path, probe: Probe<'_>| {
        // A search-order candidate is opened once (a regular file, or not
        // here), the way `run` will open it.
        let m = match probe.open(p)? {
            Opened::Handle(f) => f.metadata().ok()?,
            Opened::AsWritten => {
                let m = std::fs::metadata(p).ok().filter(|m| !m.is_dir())?;
                // `file` skips a file it cannot open, so a probe that is
                // followed by `run` must too. Only a regular file is opened
                // here: opening a FIFO would block.
                if m.is_file() && std::fs::File::open(p).is_err() {
                    return None;
                }
                m
            }
        };
        *stat.borrow_mut() = Some(metadata_fields(&m));
        Some(Vec::new())
    };
    #[cfg(target_arch = "wasm32")]
    let read = |_: &std::path::Path, _: Probe<'_>| None;
    // A refusal (`..`, outside the roots, a link leading out) is `false`
    // like a missing file; `file` would say `invalidfileaccess`.
    let found = crate::read_roots::open_confined(it.read_policy(), name, &read)
        .ok()
        .flatten()?;
    let on_disk = stat.take();
    on_disk.or_else(|| {
        Some([
            found.bytes.len().div_ceil(512) as i64,
            found.bytes.len() as i64,
            0,
            0,
        ])
    })
}

#[cfg(all(unix, not(target_arch = "wasm32")))]
fn metadata_fields(m: &std::fs::Metadata) -> [i64; 4] {
    use std::os::unix::fs::MetadataExt;
    [m.blocks() as i64, m.size() as i64, m.mtime(), m.ctime()]
}

#[cfg(all(not(unix), not(target_arch = "wasm32")))]
fn metadata_fields(m: &std::fs::Metadata) -> [i64; 4] {
    // No `st_ctime`: the creation time, else the modification time.
    let secs = |t: std::io::Result<std::time::SystemTime>| {
        t.ok()
            .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
            .map_or(0, |d| d.as_secs() as i64)
    };
    let modified = secs(m.modified());
    let created = secs(m.created());
    [
        m.len().div_ceil(512) as i64,
        m.len() as i64,
        modified,
        if created != 0 { created } else { modified },
    ]
}

/// The `EODString` and `EODCount` operands of `SubFileDecode`, popped from
/// under the filter name, as Ghostscript 10.07.1 takes them. All checks come
/// before the strings are copied or anything is built.
///
/// A dictionary needs an `EODString` that is a string (`rangecheck`
/// otherwise); its `EODCount` is optional (0), a whole number from 0 to
/// 2^31-1 (a real with no fraction counts, below 2^31-1; a number outside the range or
/// with one is `rangecheck`, a non-number is `typecheck`). The operand form
/// is `count string` and takes integers and strings only (`typecheck`).
fn subfile_params(it: &mut Interp) -> Result<(PsString, u64), PsError> {
    const MAX_COUNT: i64 = i32::MAX as i64;
    let top = it
        .ostack
        .last()
        .ok_or(PsError::StackUnderflow)?
        .value
        .clone();
    match top {
        Value::Dict(d) => {
            let (count, eod) = {
                let d = d.borrow();
                (d.get("EODCount"), d.get("EODString"))
            };
            let count = match count.as_ref().map(|o| &o.value) {
                None => 0,
                Some(Value::Integer(n)) if (0..=MAX_COUNT).contains(n) => *n as u64,
                Some(Value::Real(r)) if r.fract() == 0.0 && (0.0..MAX_COUNT as f64).contains(r) => {
                    *r as u64
                }
                Some(Value::Integer(_) | Value::Real(_)) => return Err(PsError::Rangecheck),
                Some(_) => return Err(PsError::Typecheck),
            };
            let eod = match eod.map(|o| o.value) {
                Some(Value::String(s)) => s,
                _ => return Err(PsError::Rangecheck),
            };
            it.pop()?;
            Ok((eod, count))
        }
        Value::String(eod) => {
            let len = it.ostack.len();
            let count = match it.ostack.get(len.wrapping_sub(2)).map(|o| &o.value) {
                Some(Value::Integer(n)) if (0..=MAX_COUNT).contains(n) => *n as u64,
                Some(Value::Integer(_)) => return Err(PsError::Rangecheck),
                Some(_) => return Err(PsError::Typecheck),
                None => return Err(PsError::StackUnderflow),
            };
            it.pop()?;
            it.pop()?;
            Ok((eod, count))
        }
        _ => Err(PsError::Typecheck),
    }
}

/// The parameters of a `CCITTFaxDecode` filter, from the dictionary between
/// the source and the filter name (none: the defaults), as Ghostscript
/// 10.07.1 reads them (`notes/1277-ccittfaxdecode.md`). Each key is checked
/// for its type (`typecheck`: a real is not an integer there) and its range
/// (`rangecheck`), before anything is built. `Uncompressed` and
/// `DamagedRowsBeforeError` are read and checked and then not used.
#[cfg(not(feature = "slim"))]
fn ccitt_params(dict: Option<&Dict>) -> Result<crate::ccitt::FaxParams, PsError> {
    use crate::ccitt::FaxParams;
    let mut p = FaxParams::default();
    let Some(d) = dict else { return Ok(p) };
    let int = |key: &str, lo: i64, hi: i64| -> Result<Option<i64>, PsError> {
        match d.get(key).map(|o| o.value) {
            None => Ok(None),
            Some(Value::Integer(n)) if (lo..=hi).contains(&n) => Ok(Some(n)),
            Some(Value::Integer(_)) => Err(PsError::Rangecheck),
            Some(_) => Err(PsError::Typecheck),
        }
    };
    let flag = |key: &str| -> Result<Option<bool>, PsError> {
        match d.get(key).map(|o| o.value) {
            None => Ok(None),
            Some(Value::Boolean(b)) => Ok(Some(b)),
            Some(_) => Err(PsError::Typecheck),
        }
    };
    if let Some(k) = int("K", -1_000_000, 1_000_000)? {
        p.k = k as i32;
    }
    flag("Uncompressed")?;
    if let Some(b) = flag("EndOfLine")? {
        p.end_of_line = b;
    }
    if let Some(b) = flag("EncodedByteAlign")? {
        p.encoded_byte_align = b;
    }
    // gs refuses Columns 0 with `dictfull`, which no PLRM operator raises;
    // 0 is a `rangecheck` here.
    if let Some(c) = int("Columns", 1, 54_613_333)? {
        p.columns = c as usize;
    }
    if let Some(r) = int("Rows", 0, 1_000_000)? {
        p.rows = r as usize;
    }
    if let Some(b) = flag("EndOfBlock")? {
        p.end_of_block = b;
    }
    if let Some(b) = flag("BlackIs1")? {
        p.black_is_1 = b;
    }
    int("DamagedRowsBeforeError", 0, 1_000_000)?;
    Ok(p)
}

/// source [dict] name filter → file. A decode filter's parameter dict is
/// accepted and ignored by every filter but `SubFileDecode`,
/// `CCITTFaxDecode`, `LZWDecode` and `FlateDecode` (their `Predictor`:
/// [`lzw_flate_decode`]) and `DCTDecode` (`ColorTransform`,
/// [`dct_decode_color_transform`]; the others take no parameters we honor yet); sources:
/// file or string. An encode filter (a name ending `Encode`) is
/// [`encode_filter`]'s.
///
/// `SubFileDecode` takes `EODCount` and `EODString` as a dictionary
/// (`source << /EODString (x) /EODCount n >> /SubFileDecode filter`, the
/// string required) or as two operands (`source n (x) /SubFileDecode
/// filter`). What it refuses is Ghostscript 10.07.1's (`notes/1603-...`).
pub(super) fn filter(it: &mut Interp) -> Result<(), PsError> {
    let name = match &it.pop()?.value {
        Value::Name(n) => n.clone(),
        _ => return Err(PsError::Typecheck),
    };
    if &*name == "ReusableStreamDecode" {
        return super::reusable::reusable_stream_decode(it);
    }
    if name.ends_with("Encode") {
        return encode_filter(it, &name);
    }
    let is_ccitt = &*name == "CCITTFaxDecode";
    let (plain, sub) = match &*name {
        "SubFileDecode" => (None, Some(subfile_params(it)?)),
        #[cfg(not(feature = "slim"))]
        "CCITTFaxDecode" => {
            // The dictionary is optional: `source /CCITTFaxDecode filter`
            // takes every default (1728 columns, no EOLs, G3 1D).
            let params = match it.ostack.last().map(|o| &o.value) {
                Some(Value::Dict(d)) => Some(ccitt_params(Some(&d.borrow()))?),
                _ => None,
            };
            if params.is_some() {
                it.pop()?;
            }
            let params = params.unwrap_or_default();
            it.check_alloc(params.heap_bytes())?;
            (Some(Decoder::ccitt_fax(params)), None)
        }
        "ASCIIHexDecode" => (Some(Decoder::ascii_hex()), None),
        "ASCII85Decode" => (Some(Decoder::ascii85()), None),
        "RunLengthDecode" => (Some(Decoder::RunLength), None),
        "FlateDecode" | "LZWDecode" => return lzw_flate_decode(it, &name),
        "DCTDecode" => {
            // `ColorTransform` (-1 to 2, an integer; gs's `typecheck` and
            // `rangecheck`) is read before the source, as the other
            // parameters are; the dictionary is otherwise ignored.
            let ct = match top_dict(it) {
                Some(d) => dct_decode_color_transform(&d.borrow())?,
                None => -1,
            };
            (Some(Decoder::dct_with(ct)), None)
        }
        _ => return Err(PsError::Undefined(name.to_string())),
    };
    let mut src = it.pop()?;
    if sub.is_none() && !is_ccitt && matches!(src.value, Value::Dict(_)) {
        // A parameter dict between source and name: accept, ignore.
        src = it.pop()?;
    }
    let source = decode_source(it, &src)?;
    let mut made = 0usize;
    let dec = match (plain, sub) {
        (Some(dec), _) => dec,
        (None, Some((eod, count))) => {
            // The string is copied (it may change under the filter) and a
            // match table is built over it: ask the memory cap for both,
            // and count the pass over it, before either.
            made = SubFileState::heap_for(eod.len());
            it.charge_copy(made)?;
            Decoder::subfile(eod.borrow_bytes().to_vec(), count)
        }
        (None, None) => return Err(PsError::Typecheck),
    };
    // The clock or the heap can pass a limit while a long string's table
    // is built, after the last look: look again before publishing.
    it.look_before_publish(made)?;
    let filtered = PsFile::filtered_limited(source, dec, it.decode_budget());
    it.push(Object::lit(Value::File(filtered)));
    Ok(())
}

/// A decode filter's source operand as a file: a file, a string (a
/// snapshot of its contents, charged as a copy), or a procedure (PLRM
/// 3.13.1, #1697: called each time the filter runs out of data, an empty
/// string ending it, and nothing is called until a read needs it);
/// `typecheck` otherwise.
pub(super) fn decode_source(it: &mut Interp, src: &Object) -> Result<FileHandle, PsError> {
    match &src.value {
        Value::File(f) => Ok(f.clone()),
        Value::String(s) => {
            // A `noaccess` string cannot be read (gs: `invalidaccess`).
            src.check_readable()?;
            it.charge_copy(s.len())?;
            Ok(PsFile::from_bytes(s.to_vec()))
        }
        Value::Array(_) if src.executable => Ok(PsFile::proc_source(
            crate::file::ProcFeed::new(src.clone()),
            it.feed_slot(),
        )),
        _ => Err(PsError::Typecheck),
    }
}

/// `source [dict] /LZWDecode filter` and `source [dict] /FlateDecode
/// filter` (#1704). The dictionary is read as gs 10.07.1's `zLZWD`,
/// `zFlateD` and `filter_read_predictor` read it, in their order:
///
/// - `LZWDecode` checks `EarlyChange` (0 or 1), `InitialCodeLength` (2 to
///   11), `FirstBitLowOrder`, `BlockData`, `LowBitFirst` (booleans) and
///   `UnitSize` (3 to 8). They are checked and not used yet: the decoder is
///   always gs's default (EarlyChange 1, 8-bit codes, high bit first).
/// - Then both read `Predictor` (0 to 15; 0 and 1 are none). 2 is
///   `PixelDifferenceDecode`, with `Colors` (1 to 60), `BitsPerComponent`
///   (1, 2, 4, 8, 16) and `Columns` (1 or more, an integral real taken);
///   10 to 15 are `PNGPredictorDecode`, `Colors` up to 256 and `Columns` an
///   integer only. Any other is a `rangecheck`.
/// - A row too wide for gs (a `PixelDifferenceDecode` row past 2^31 bits,
///   gs's `rangecheck`; a `PNGPredictorDecode` row past 7 x 2^32 bits,
///   where gs says `dictfull`, which no PLRM operator raises) is a
///   `rangecheck`.
///
/// With a predictor the result is two filters, as in gs: the predictor's,
/// reading the decompressor's.
fn lzw_flate_decode(it: &mut Interp, name: &str) -> Result<(), PsError> {
    use crate::decode_predict::{PDIFF_MAX_COLORS, PNG_MAX_COLORS, PredictState};
    let mut predictor = None;
    if let Some(d) = top_dict(it) {
        let d = d.borrow();
        if name == "LZWDecode" {
            dict_int(&d, "EarlyChange", 0, 1)?;
            dict_int(&d, "InitialCodeLength", 2, 11)?;
            dict_bool(&d, "FirstBitLowOrder")?;
            dict_bool(&d, "BlockData")?;
            dict_bool(&d, "LowBitFirst")?;
            dict_int(&d, "UnitSize", 3, 8)?;
        }
        let bpc = |d: &Dict| -> Result<u32, PsError> {
            let b = dict_int(d, "BitsPerComponent", 1, 16)?.unwrap_or(8);
            if b & (b - 1) != 0 {
                return Err(PsError::Rangecheck);
            }
            Ok(b as u32)
        };
        predictor = match dict_int(&d, "Predictor", 0, 15)?.unwrap_or(1) {
            0 | 1 => None,
            2 => {
                let colors = dict_int(&d, "Colors", 1, PDIFF_MAX_COLORS)?.unwrap_or(1) as u32;
                let bpc = bpc(&d)?;
                let columns = dict_int(&d, "Columns", 1, i64::from(i32::MAX))?.unwrap_or(1) as u32;
                Some(PredictState::pixel_difference(colors, bpc, columns))
            }
            10..=15 => {
                let colors = dict_int(&d, "Colors", 1, PNG_MAX_COLORS)?.unwrap_or(1) as u32;
                let bpc = bpc(&d)?;
                // gs's `dict_uint_param`: an integer only, no real.
                let columns = match d.get("Columns").map(|o| o.value) {
                    None => 1,
                    Some(Value::Integer(n)) if (1..=i64::from(u32::MAX)).contains(&n) => n as u32,
                    Some(Value::Integer(_)) => return Err(PsError::Rangecheck),
                    Some(_) => return Err(PsError::Typecheck),
                };
                Some(PredictState::png(colors, bpc, columns))
            }
            _ => return Err(PsError::Rangecheck),
        };
    }
    let predictor = match predictor {
        Some(p) => Some(p.ok_or(PsError::Rangecheck)?),
        None => None,
    };
    // Every check is done: now take the operands.
    let len = it.ostack.len();
    let has_dict = top_dict(it).is_some();
    let src_at = len.checked_sub(1 + usize::from(has_dict));
    let Some(src) = src_at.map(|i| it.ostack[i].clone()) else {
        return Err(PsError::StackUnderflow);
    };
    let source = decode_source(it, &src)?;
    if let Some(p) = &predictor {
        it.check_alloc(p.heap_bytes())?;
    }
    if has_dict {
        it.pop()?;
    }
    it.pop()?;
    let inner = if name == "LZWDecode" {
        Decoder::lzw()
    } else {
        Decoder::flate()
    };
    let mut filtered = PsFile::filtered_limited(source, inner, it.decode_budget());
    if let Some(p) = predictor {
        filtered = PsFile::filtered_limited(filtered, Decoder::predict(p), it.decode_budget());
    }
    it.push(Object::lit(Value::File(filtered)));
    Ok(())
}

/// An integer parameter as gs's `dict_int_param` reads it: an integer, or a
/// real with no fraction, from `lo` to `hi` (`rangecheck` outside), anything
/// else `typecheck`; `None` when the key is absent.
fn dict_int(d: &Dict, key: &str, lo: i64, hi: i64) -> Result<Option<i64>, PsError> {
    match d.get(key).map(|o| o.value) {
        None => Ok(None),
        Some(Value::Integer(n)) if (lo..=hi).contains(&n) => Ok(Some(n)),
        Some(Value::Integer(_)) => Err(PsError::Rangecheck),
        Some(Value::Real(r)) if r.fract() == 0.0 && (lo as f64..=hi as f64).contains(&r) => {
            Ok(Some(r as i64))
        }
        Some(Value::Real(_)) => Err(PsError::Rangecheck),
        Some(_) => Err(PsError::Typecheck),
    }
}

/// `DCTDecode`'s `ColorTransform`, as gs 10.07.1's `s_DCT_put_params` reads
/// it: an integer from -1 (unset, the default) to 2; a real or anything else
/// is a `typecheck`, an integer outside the range a `rangecheck`.
fn dct_decode_color_transform(d: &Dict) -> Result<i8, PsError> {
    match d.get("ColorTransform").map(|o| o.value) {
        None => Ok(-1),
        Some(Value::Integer(n)) if (-1..=2).contains(&n) => Ok(n as i8),
        Some(Value::Integer(_)) => Err(PsError::Rangecheck),
        Some(_) => Err(PsError::Typecheck),
    }
}

/// A boolean parameter (`typecheck` if not one); `None` when absent.
fn dict_bool(d: &Dict, key: &str) -> Result<Option<bool>, PsError> {
    match d.get(key).map(|o| o.value) {
        None => Ok(None),
        Some(Value::Boolean(b)) => Ok(Some(b)),
        Some(_) => Err(PsError::Typecheck),
    }
}

/// The dictionary on top of the operand stack, if there is one.
fn top_dict(it: &Interp) -> Option<std::rc::Rc<std::cell::RefCell<Dict>>> {
    match it.ostack.last().map(|o| &o.value) {
        Some(Value::Dict(d)) => Some(d.clone()),
        _ => None,
    }
}

/// `target [dict] name filter` for an encode filter (#1685), as gs 10.07.1
/// takes its operands (`notes/1685-encode-filters.md`):
///
/// - `NullEncode`, `ASCIIHexEncode`, `ASCII85Encode`: `target [dict]`.
/// - `RunLengthEncode`: `target [dict] recordsize`, the record size an
///   integer from 0 (no records) to 2^32-1. The dictionary's `EndOfData`
///   must be a boolean and is not used: the end marker is always written.
/// - `LZWEncode`: `target [dict]`, with `EarlyChange` (0 or 1, default 1).
///   `InitialCodeLength`, `FirstBitLowOrder` and `BlockData` are checked as gs
///   checks them and not used (gs's encoder does not). `Predictor` 2 puts a
///   `PixelDifferenceEncode` above the LZW filter, 10 to 15 a
///   `PNGPredictorEncode` (with `Colors`, `BitsPerComponent` and `Columns`);
///   0 and 1 are none, anything else a `rangecheck`.
/// - `CCITTFaxEncode`: `target dict` (the dictionary is required), with the
///   PLRM's parameters and gs's `FirstBitLowOrder` and `DecodedByteAlign`
///   ([`ccitt_encode_params`]).
///
/// - `FlateEncode`: `target [dict]`, with `Effort` (-1, the default, to 9)
///   and `Predictor` as for `LZWEncode`; deflated by miniz, not zlib
///   ([`crate::encode::flate`]).
///
/// The dictionary's `CloseTarget` makes `closefile` close the target too.
/// The target is a string (filled from its start; `invalidaccess` if
/// read-only) or a file open for writing, an encode filter included
/// (`invalidaccess` otherwise). A procedure target is not done yet
/// (`typecheck`).
/// - `DCTEncode`: `target dict` (the dictionary is required), with gs's
///   parameters ([`dct_encode_params`]).
fn encode_filter(it: &mut Interp, name: &str) -> Result<(), PsError> {
    #[cfg(not(feature = "slim"))]
    use crate::encode::ccitt::{CcittEncodeState, FaxEncodeParams};
    use crate::encode::flate::{FLATE_STATE_BYTES, FlateEncodeState};
    use crate::encode::{
        Ascii85State, AsciiHexState, EncodeFilter, Encoder, FILTER_BUFFER, LzwEncodeState,
        RunLengthState,
    };
    // The parameters first, the encoder itself only after the target is
    // checked and the memory cap has said yes.
    enum Spec {
        Null,
        Hex,
        A85,
        Rle(u64),
        Lzw(bool, Option<Predict>),
        #[cfg(not(feature = "slim"))]
        Ccitt(FaxEncodeParams),
        Flate(i32, Option<Predict>),
        #[cfg(not(feature = "slim"))]
        Dct(Box<crate::encode::dct::DctParams>),
    }
    let spec = match name {
        "NullEncode" => Spec::Null,
        "ASCIIHexEncode" => Spec::Hex,
        "ASCII85Encode" => Spec::A85,
        "RunLengthEncode" => {
            let len = it.ostack.len();
            if len < 2 {
                return Err(PsError::StackUnderflow);
            }
            if let Value::Dict(d) = &it.ostack[len - 2].value {
                dict_bool(&d.borrow(), "EndOfData")?;
            }
            match it.pop()?.value {
                Value::Integer(n) if (0..=i64::from(u32::MAX)).contains(&n) => Spec::Rle(n as u64),
                Value::Integer(_) => return Err(PsError::Rangecheck),
                _ => return Err(PsError::Typecheck),
            }
        }
        "LZWEncode" => {
            let mut early = true;
            let mut predict = None;
            if let Some(d) = top_dict(it) {
                let d = d.borrow();
                if let Some(e) = dict_int(&d, "EarlyChange", 0, 1)? {
                    early = e != 0;
                }
                dict_int(&d, "InitialCodeLength", 2, 11)?;
                dict_bool(&d, "FirstBitLowOrder")?;
                dict_bool(&d, "BlockData")?;
                predict = predictor_params(&d)?;
            }
            Spec::Lzw(early, predict)
        }
        "FlateEncode" => {
            let mut effort = -1;
            let mut predict = None;
            if let Some(d) = top_dict(it) {
                let d = d.borrow();
                if let Some(e) = dict_int(&d, "Effort", -1, 9)? {
                    effort = e as i32;
                }
                predict = predictor_params(&d)?;
            }
            Spec::Flate(effort, predict)
        }
        #[cfg(not(feature = "slim"))]
        "DCTEncode" => {
            if it.ostack.len() < 2 {
                return Err(PsError::StackUnderflow);
            }
            match top_dict(it) {
                Some(d) => Spec::Dct(Box::new(dct_encode_params(it, &d.borrow())?)),
                // gs reads no dictionary: `Columns` 0.
                None => return Err(PsError::Rangecheck),
            }
        }
        #[cfg(not(feature = "slim"))]
        "CCITTFaxEncode" => match top_dict(it) {
            Some(d) => Spec::Ccitt(ccitt_encode_params(&d.borrow())?),
            None if it.ostack.is_empty() => return Err(PsError::StackUnderflow),
            None => return Err(PsError::Typecheck),
        },
        _ => return Err(PsError::Undefined(name.to_string())),
    };
    let (min_out, table) = match &spec {
        Spec::Null => (1, 0),
        Spec::Hex => (3, 0),
        Spec::A85 => (6, 0),
        Spec::Rle(_) => (129, std::mem::size_of::<RunLengthState>()),
        Spec::Lzw(_, None) => (4, std::mem::size_of::<LzwEncodeState>()),
        // The predictor's own input buffer, on top of the LZW filter's.
        Spec::Lzw(_, Some(p)) => (
            4,
            std::mem::size_of::<LzwEncodeState>() + 2 * FILTER_BUFFER + p.heap_bytes(),
        ),
        #[cfg(not(feature = "slim"))]
        Spec::Ccitt(p) => (1, p.heap_bytes()),
        Spec::Flate(_, None) => (1, FLATE_STATE_BYTES),
        Spec::Flate(_, Some(p)) => (1, FLATE_STATE_BYTES + 2 * FILTER_BUFFER + p.heap_bytes()),
        #[cfg(not(feature = "slim"))]
        Spec::Dct(p) => (1, p.heap_bytes()),
    };
    let mut close_target = false;
    if let Some(d) = top_dict(it) {
        close_target = dict_bool(&d.borrow(), "CloseTarget")?.unwrap_or(false);
        it.pop()?;
    }
    let tgt = it.pop()?;
    let target = match &tgt.value {
        Value::String(s) => {
            tgt.check_writable()?;
            EncodeTarget::String {
                s: s.clone(),
                pos: 0,
            }
        }
        Value::File(g) => {
            let writable = {
                let g = g.borrow();
                g.is_open() && g.is_output()
            };
            if !writable {
                return Err(PsError::InvalidAccess);
            }
            EncodeTarget::File(g.clone())
        }
        _ => return Err(PsError::Typecheck),
    };
    // A predictor's row too wide for gs (`PixelDifferenceEncode`: its bits
    // pass an `int`; `PNGPredictorEncode`: 7 x 2^32 bits, gs's `ERRC`).
    let predictor = match &spec {
        Spec::Lzw(_, Some(p)) | Spec::Flate(_, Some(p)) => {
            Some(p.build().ok_or(PsError::Rangecheck)?)
        }
        _ => None,
    };
    // The input buffers and the encoder's tables, asked of the memory cap
    // before any is made.
    it.check_alloc(2 * FILTER_BUFFER + table)?;
    let enc = match spec {
        Spec::Null => Encoder::Null,
        Spec::Hex => Encoder::AsciiHex(AsciiHexState::default()),
        Spec::A85 => Encoder::Ascii85(Ascii85State::default()),
        Spec::Rle(size) => Encoder::RunLength(Box::new(RunLengthState::new(size))),
        Spec::Lzw(early, _) => Encoder::Lzw(LzwEncodeState::new(early)),
        #[cfg(not(feature = "slim"))]
        Spec::Ccitt(p) => Encoder::CcittFax(CcittEncodeState::new(p)),
        Spec::Flate(effort, _) => Encoder::Flate(FlateEncodeState::new(effort)),
        #[cfg(not(feature = "slim"))]
        Spec::Dct(p) => Encoder::Dct(crate::encode::dct::DctEncodeState::new(*p)),
    };
    debug_assert_eq!(enc.min_out(), min_out);
    // gs's `filter_ensure_buf`: a file whose buffer is smaller than the
    // encoder can need at once (`%stdout`'s 128 bytes, under
    // `RunLengthEncode`) gets a buffer between, which decides when the
    // encoder's output reaches the file.
    let target = match target {
        EncodeTarget::File(g)
            if min_out + 2 > crate::encode::GS_STDIO_BUFFER
                && matches!(g.borrow_mut().sink_mut(), Some(Sink::Stdout | Sink::Stderr)) =>
        {
            let between = EncodeFilter::between(min_out, close_target);
            EncodeTarget::File(PsFile::encoder(
                between,
                EncodeTarget::File(g),
                Some(it.decode_budget()),
            ))
        }
        t => t,
    };
    let mut filter = EncodeFilter::new(enc, close_target);
    // gs's `filter_write_predictor`: the predictor is a filter of its own
    // above the LZW or Flate filter, which is closed with it (`filter_mark_strm_temp`)
    // and carries `CloseTarget` up to it.
    let filter = match predictor {
        None => filter,
        Some(pred) => {
            filter.temp = true;
            let lzw = PsFile::encoder(filter, target, Some(it.decode_budget()));
            let top = EncodeFilter::new(pred, close_target);
            let f = PsFile::encoder(top, EncodeTarget::File(lzw), Some(it.decode_budget()));
            it.push(Object::lit(Value::File(f)));
            return Ok(());
        }
    };
    let f = PsFile::encoder(filter, target, Some(it.decode_budget()));
    it.push(Object::lit(Value::File(f)));
    Ok(())
}

/// `LZWEncode`'s or `FlateEncode`'s predictor, from its parameters.
enum Predict {
    /// `Predictor` 2: `PixelDifferenceEncode`.
    Diff { colors: u32, bpc: u32, columns: u32 },
    /// `Predictor` 10 to 15: `PNGPredictorEncode`.
    Png {
        predictor: u8,
        colors: u32,
        bpc: u32,
        columns: u32,
    },
}

impl Predict {
    /// The predictor's state, `None` when gs's init refuses the row size.
    fn build(&self) -> Option<crate::encode::Encoder> {
        use crate::encode::Encoder;
        use crate::encode::predict::{PixelDiffState, PngPredictState};
        Some(match *self {
            Predict::Diff {
                colors,
                bpc,
                columns,
            } => Encoder::PixelDiff(PixelDiffState::new(colors, bpc, columns)?),
            Predict::Png {
                predictor,
                colors,
                bpc,
                columns,
            } => Encoder::PngPredict(PngPredictState::new(predictor, colors, bpc, columns)?),
        })
    }

    /// What the state holds up front (the PNG predictor's previous row grows
    /// with the data, asked of the memory cap as it does).
    fn heap_bytes(&self) -> usize {
        match self {
            Predict::Diff { .. } => std::mem::size_of::<crate::encode::predict::PixelDiffState>(),
            Predict::Png { .. } => {
                std::mem::size_of::<crate::encode::predict::PngPredictState>() + 512
            }
        }
    }
}

/// `LZWEncode`'s or `FlateEncode`'s `Predictor` and the parameters it reads, checked as gs's
/// `filter_write_predictor`, `zpd_setup` and `zpp_setup` check them: each an
/// integer (an integral real is taken) in its range, `BitsPerComponent` a
/// power of 2 (`rangecheck` otherwise). `None` for no predictor (0 or 1).
fn predictor_params(d: &Dict) -> Result<Option<Predict>, PsError> {
    use crate::encode::predict::{PDIFF_MAX_COLORS, PNG_MAX_COLORS};
    let predictor = dict_int(d, "Predictor", 0, 15)?.unwrap_or(1);
    let bpc = |d: &Dict| -> Result<u32, PsError> {
        let b = dict_int(d, "BitsPerComponent", 1, 16)?.unwrap_or(8);
        if b & (b - 1) != 0 {
            return Err(PsError::Rangecheck);
        }
        Ok(b as u32)
    };
    Ok(match predictor {
        0 | 1 => None,
        2 => {
            let colors = dict_int(d, "Colors", 1, PDIFF_MAX_COLORS)?.unwrap_or(1) as u32;
            let bpc = bpc(d)?;
            let columns = dict_int(d, "Columns", 1, i64::from(i32::MAX))?.unwrap_or(1) as u32;
            Some(Predict::Diff {
                colors,
                bpc,
                columns,
            })
        }
        10..=15 => {
            let colors = dict_int(d, "Colors", 1, PNG_MAX_COLORS)?.unwrap_or(1) as u32;
            let bpc = bpc(d)?;
            // gs's `dict_uint_param`: an integer only, no real.
            let columns = match d.get("Columns").map(|o| o.value) {
                None => 1,
                Some(Value::Integer(n)) if (1..=i64::from(u32::MAX)).contains(&n) => n as u32,
                Some(Value::Integer(_)) => return Err(PsError::Rangecheck),
                Some(_) => return Err(PsError::Typecheck),
            };
            Some(Predict::Png {
                predictor: predictor as u8,
                colors,
                bpc,
                columns,
            })
        }
        _ => return Err(PsError::Rangecheck),
    })
}

/// `DCTEncode`'s parameters, as gs 10.07.1's `s_DCTE_put_params` reads them
/// and in its order, so that the libjpeg state it leaves is gs's:
///
/// 1. `Columns`, `Rows`, `Colors`, `Marker` (gs's key, not `Markers`),
///    `NoMarker`, `Resync`, `Blend`: each key's type (`typecheck`; an integer
///    takes no real), then the ranges (`rangecheck`): `Columns` and `Rows`
///    1 to 65535, `Colors` 1, 3 or 4, `Resync` 0 to 65535, `Blend` 0 or 1.
/// 2. `ColorTransform`, `QFactor`, `Picky`, `Relax`, `Height` the same way:
///    `ColorTransform` -1 to 2, `QFactor` 0 to 10^6, `Picky` and `Relax` 0 or 1.
/// 3. `jpeg_set_defaults`, then `HuffTables` (at least 2 x `Colors` tables,
///    DC then AC for each component), then `QuantTables` (at least one a
///    component, 64 values each in zigzag order, scaled by `QFactor` and
///    kept to 1..255) or else the Annex K tables scaled by `QFactor`.
/// 4. The colour transform: 3 colours to YCbCr unless `ColorTransform` is 0,
///    4 colours to YCCK only if it is not 0. `jpeg_set_colorspace` then
///    resets the components' table numbers, as in gs.
/// 5. `HSamples` and `VSamples` (each 1 to 4; all 1 when absent or not a
///    string or an array of numbers) and, unless `Relax`, at most 10 blocks
///    a pixel group.
///
/// `HuffTables` takes the PLRM's layout: 16 counts of codes of lengths 1 to
/// 16, then the symbols. gs copies the counts one byte off (into libjpeg's
/// unused `bits[0]`), so every table it is given is refused or garbled; this
/// is a deliberate difference (`notes/1685-encode-filters.md`).
#[cfg(not(feature = "slim"))]
fn dct_encode_params(it: &mut Interp, d: &Dict) -> Result<crate::encode::dct::DctParams, PsError> {
    use crate::encode::dct::{ColorSpace, DctParams, HuffTable, NATURAL};
    let int = |key: &str| -> Result<Option<i64>, PsError> {
        match d.get(key).map(|o| o.value) {
            None => Ok(None),
            Some(Value::Integer(n)) => Ok(Some(n)),
            Some(_) => Err(PsError::Typecheck),
        }
    };
    let num = |key: &str| -> Result<Option<f64>, PsError> {
        match d.get(key).map(|o| o.value) {
            None => Ok(None),
            Some(Value::Integer(n)) => Ok(Some(n as f64)),
            Some(Value::Real(r)) => Ok(Some(r)),
            Some(_) => Err(PsError::Typecheck),
        }
    };
    // 1. The DCTEncode scalars: every type first.
    let r = [int("Columns"), int("Rows"), int("Colors")];
    // gs's parameter lists read a name as a string. The marker is only
    // typed here; it is copied once every parameter is accepted.
    let marker = match d.get("Marker").map(|o| o.value) {
        None => Ok(None),
        Some(v) => match dct_text_len(&v) {
            Some(n) => Ok(Some((v, n))),
            None => Err(PsError::Typecheck),
        },
    };
    let no_marker = dict_bool(d, "NoMarker");
    let (resync, blend) = (int("Resync"), int("Blend"));
    let [columns, rows, colors] = r;
    let (columns, rows, colors) = (
        columns?.unwrap_or(0),
        rows?.unwrap_or(0),
        colors?.unwrap_or(-1),
    );
    let (marker, no_marker) = (marker?, no_marker?.unwrap_or(false));
    let (resync, blend) = (resync?.unwrap_or(0), blend?.unwrap_or(0));
    if !(1..=0xffff).contains(&columns)
        || !(1..=0xffff).contains(&rows)
        || !matches!(colors, 1 | 3 | 4)
        || !(0..=0xffff).contains(&resync)
        || !(0..=1).contains(&blend)
    {
        return Err(PsError::Rangecheck);
    }
    // 2. The common DCT scalars.
    let (ct, qfactor) = (int("ColorTransform"), num("QFactor"));
    let (picky, relax, height) = (int("Picky"), int("Relax"), int("Height"));
    let (ct, qfactor) = (ct?.unwrap_or(-1), qfactor?.unwrap_or(1.0));
    let (picky, relax) = (picky?.unwrap_or(0), relax?.unwrap_or(0));
    height?;
    if !(0..=1).contains(&picky)
        || !(0..=1).contains(&relax)
        || !(-1..=2).contains(&ct)
        || !(0.0..=1_000_000.0).contains(&qfactor)
    {
        return Err(PsError::Rangecheck);
    }
    let colors = colors as usize;
    // gs keeps `QFactor` as a C `float`.
    let qfactor = qfactor as f32 as f64;
    let mut p = DctParams::defaults(columns as u32, rows as u32, colors);
    // gs reads `HuffTables` and `QuantTables` as collections: anything
    // that is not an array is as if absent.
    let array = |key: &str| match d.get(key).map(|o| o.value) {
        Some(Value::Array(a)) => Some(a),
        _ => None,
    };
    // 3. HuffTables: DC (even) and AC (odd) tables, duplicates shared.
    if let Some(tables) = array("HuffTables") {
        if tables.len() < 2 * colors {
            return Err(PsError::Rangecheck);
        }
        let max_tables = if relax != 0 { colors.max(2) } else { 2 };
        let (mut dc, mut ac): (Vec<HuffTable>, Vec<HuffTable>) = (Vec::new(), Vec::new());
        for i in 0..2 * colors {
            let t = tables.get(i).map(|o| o.value).unwrap_or(Value::Null);
            let t = &t;
            // gs reads no counts from anything else and fails on the
            // leftovers it finds instead: a `rangecheck`.
            let counts = dct_bytes(it, t, 0, 16).unwrap_or(Err(PsError::Rangecheck))?;
            let n: usize = counts.iter().map(|&c| c as usize).sum();
            if n > 256 {
                return Err(PsError::Rangecheck);
            }
            let vals = dct_bytes(it, t, 16, n).unwrap_or(Err(PsError::Rangecheck))?;
            let table = HuffTable {
                bits: counts.try_into().map_err(|_| PsError::Rangecheck)?,
                vals,
            };
            let list = if i & 1 == 1 { &mut ac } else { &mut dc };
            let j = match list.iter().position(|t| *t == table) {
                Some(j) => j,
                None => {
                    if list.len() == 4 {
                        return Err(PsError::Rangecheck);
                    }
                    list.push(table);
                    list.len() - 1
                }
            };
            if let Some(c) = p.comps.get_mut(i >> 1) {
                if i & 1 == 1 {
                    c.ac = j;
                } else {
                    c.dc = j;
                }
            }
        }
        if dc.len() > max_tables || ac.len() > max_tables {
            return Err(PsError::Rangecheck);
        }
        for (j, t) in dc.into_iter().enumerate() {
            p.dc[j] = Some(t);
        }
        for (j, t) in ac.into_iter().enumerate() {
            p.ac[j] = Some(t);
        }
    }
    // QuantTables, or the Annex K tables scaled by QFactor.
    match array("QuantTables") {
        Some(tables) => {
            let n = p.comps.len();
            if tables.len() < n {
                return Err(PsError::Rangecheck);
            }
            let mut out: Vec<[u16; 64]> = Vec::new();
            // alloc-checked: one per component, at most 4.
            let mut quant_for = Vec::with_capacity(n);
            for i in 0..n {
                let t = tables.get(i).map(|o| o.value).unwrap_or(Value::Null);
                let vals: Vec<f64> = match &t {
                    Value::String(_) | Value::Name(_) => {
                        if dct_text_len(&t) != Some(64) {
                            return Err(PsError::Rangecheck);
                        }
                        dct_text(&t, 0, 64).into_iter().map(f64::from).collect()
                    }
                    Value::Array(a) => {
                        // gs reads the whole array's types before its size.
                        it.charge_scan(a.len())?;
                        if a.len() != 64 {
                            for k in 0..a.len() {
                                if !a
                                    .peek(k, |o| {
                                        matches!(o.value, Value::Integer(_) | Value::Real(_))
                                    })
                                    .unwrap_or(false)
                                {
                                    return Err(PsError::Typecheck);
                                }
                            }
                            return Err(PsError::Rangecheck);
                        }
                        // alloc-checked: a fixed 64 values.
                        let mut v = Vec::with_capacity(64);
                        for k in 0..a.len() {
                            v.push(match a.get(k).map(|o| o.value) {
                                // gs's float array: single precision.
                                Some(Value::Integer(n)) => n as f32 as f64,
                                Some(Value::Real(r)) => r as f32 as f64,
                                _ => return Err(PsError::Typecheck),
                            });
                        }
                        v
                    }
                    _ => return Err(PsError::Typecheck),
                };
                if vals.len() != 64 {
                    return Err(PsError::Rangecheck);
                }
                let mut q = [0u16; 64];
                for (zz, &v) in vals.iter().enumerate() {
                    let v = v * qfactor;
                    // A NaN (an infinite value times a `QFactor` of 0; gs
                    // casts it to 0 and divides by it) is taken as 1, what
                    // `QFactor` 0 makes of every other value.
                    q[NATURAL[zz]] = if v.is_nan() || v < 1.0 {
                        1
                    } else if v > 255.0 {
                        255
                    } else {
                        (v + 0.5) as u16
                    };
                }
                let j = match out.iter().position(|t| *t == q) {
                    Some(j) => j,
                    None => {
                        if out.len() == 4 {
                            return Err(PsError::Rangecheck);
                        }
                        out.push(q);
                        out.len() - 1
                    }
                };
                quant_for.push(j);
            }
            for (c, &j) in p.comps.iter_mut().zip(&quant_for) {
                c.quant = j;
            }
            for (j, q) in out.into_iter().enumerate() {
                p.quant[j] = Some(q);
            }
        }
        None => p.set_linear_quality((qfactor.min(100.0) * 100.0 + 0.5) as i32),
    }
    // 4. The colour transform, and what goes in the Adobe marker.
    let ct = match colors {
        3 if ct == 0 => {
            p.set_colorspace(ColorSpace::Rgb);
            0
        }
        3 => 1,
        4 if ct > 0 => {
            p.set_colorspace(ColorSpace::Ycck);
            2
        }
        4 => {
            p.set_colorspace(ColorSpace::Cmyk);
            0
        }
        _ => 0,
    };
    // The marker is copied twice (here and into the output): charged and
    // asked of the memory cap first.
    if let Some((v, n)) = marker {
        it.charge_copy(2 * n)?;
        p.markers = dct_text(&v, 0, n);
    }
    p.adobe = (!no_marker).then_some(ct as u8);
    // 5. Sampling (Adobe's default is 1 for all, which gs always sets).
    for vertical in [false, true] {
        let key = if vertical { "VSamples" } else { "HSamples" };
        let samples = match d.get(key).map(|o| o.value) {
            None => vec![1; colors],
            Some(v) => match dct_bytes(it, &v, 0, colors) {
                Some(r) => r?,
                None => vec![1; colors],
            },
        };
        for (c, &s) in p.comps.iter_mut().zip(&samples) {
            if !(1..=4).contains(&s) {
                return Err(PsError::Rangecheck);
            }
            if vertical {
                c.v = s as usize;
            } else {
                c.h = s as usize;
            }
        }
    }
    p.restart_interval = resync as u32;
    if relax == 0 && p.comps.iter().map(|c| c.h * c.v).sum::<usize>() > 10 {
        return Err(PsError::Rangecheck);
    }
    Ok(p)
}

/// The length of a string parameter as gs reads one: a string or a name.
#[cfg(not(feature = "slim"))]
fn dct_text_len(v: &Value) -> Option<usize> {
    match v {
        Value::String(s) => Some(s.len()),
        Value::Name(n) => Some(n.len()),
        _ => None,
    }
}

/// `count` bytes from `start` of a string or a name (the caller checked the
/// length), copying no more.
#[cfg(not(feature = "slim"))]
fn dct_text(v: &Value, start: usize, count: usize) -> Vec<u8> {
    match v {
        // alloc-checked: `count` is at most 272 (a Huffman table), or the
        // whole marker, which the caller charged with `charge_copy`.
        Value::String(s) => s.borrow_bytes()[start..start + count].to_vec(),
        // alloc-checked: as above.
        Value::Name(n) => n.as_bytes()[start..start + count].to_vec(),
        _ => Vec::new(),
    }
}

/// gs's `s_DCT_byte_params`: `count` bytes from `start` of a string, an
/// array of integers (each taken as a byte) or of numbers (0 to 255,
/// rounded); `None` for anything else. gs reads a whole array to type it,
/// so that walk is charged.
#[cfg(not(feature = "slim"))]
fn dct_bytes(
    it: &mut Interp,
    v: &Value,
    start: usize,
    count: usize,
) -> Option<Result<Vec<u8>, PsError>> {
    if let Some(len) = dct_text_len(v) {
        return Some(if len < start + count {
            Err(PsError::Rangecheck)
        } else {
            Ok(dct_text(v, start, count))
        });
    }
    let Value::Array(a) = v else {
        return None;
    };
    if let Err(e) = it.charge_scan(a.len()) {
        return Some(Err(e));
    }
    let kind = |k: usize| {
        a.peek(k, |o| match o.value {
            Value::Integer(_) => 0,
            Value::Real(_) => 1,
            _ => 2,
        })
    };
    let worst = (0..a.len())
        .map(|k| kind(k).unwrap_or(2))
        .max()
        .unwrap_or(0);
    if worst == 2 {
        return None;
    }
    if a.len() < start + count {
        return Some(Err(PsError::Rangecheck));
    }
    // alloc-checked: `count` is at most 272 (a Huffman table's counts and
    // symbols) or 4 (sampling factors).
    let mut out = Vec::with_capacity(count);
    for k in start..start + count {
        let f = match a.get(k).map(|o| o.value) {
            // An all-integer array: each taken as a byte.
            Some(Value::Integer(n)) if worst == 0 => {
                out.push(n as u8);
                continue;
            }
            Some(Value::Integer(n)) => n as f64,
            Some(Value::Real(r)) => r,
            _ => 0.0,
        };
        if !(0.0..=255.0).contains(&f) {
            return Some(Err(PsError::Rangecheck));
        }
        out.push((f + 0.5) as u8);
    }
    Some(Ok(out))
}

/// `CCITTFaxEncode`'s parameters, as gs's `s_CF_put_params` reads them:
/// every key's type first (`typecheck`: an integer key takes no real), then
/// the ranges (`rangecheck`): `K` and `Rows` within a million, `Columns` up
/// to gs's widest row, `DecodedByteAlign` 1, 2, 4, 8 or 16. `Uncompressed`,
/// `Rows`, `ErrsAsEOD` and `DamagedRowsBeforeError` are checked and not used.
/// `Columns` 0, which gs takes and then loops on forever, is a `rangecheck`.
#[cfg(not(feature = "slim"))]
fn ccitt_encode_params(d: &Dict) -> Result<crate::encode::ccitt::FaxEncodeParams, PsError> {
    use crate::encode::ccitt::{FaxEncodeParams, MAX_COLUMNS};
    let int = |key: &str| -> Result<Option<i64>, PsError> {
        match d.get(key).map(|o| o.value) {
            None => Ok(None),
            Some(Value::Integer(n)) => Ok(Some(n)),
            Some(_) => Err(PsError::Typecheck),
        }
    };
    let flag = |key: &str| dict_bool(d, key);
    let mut p = FaxEncodeParams::default();
    flag("Uncompressed")?;
    let k = int("K")?;
    let eol = flag("EndOfLine")?;
    let eba = flag("EncodedByteAlign")?;
    let columns = int("Columns")?;
    let rows = int("Rows")?;
    let eob = flag("EndOfBlock")?;
    flag("ErrsAsEOD")?;
    let black = flag("BlackIs1")?;
    let damaged = int("DamagedRowsBeforeError")?;
    let fblo = flag("FirstBitLowOrder")?;
    let align = int("DecodedByteAlign")?;
    const MAX_ROWS: i64 = 1_000_000;
    let within = |v: Option<i64>, lo: i64, hi: i64| v.is_none_or(|v| (lo..=hi).contains(&v));
    if !within(k, -MAX_ROWS, MAX_ROWS)
        || !within(columns, 1, MAX_COLUMNS)
        || !within(rows, 0, MAX_ROWS)
        || !within(damaged, 0, MAX_ROWS)
        || !within(align, 1, 16)
        || align.is_some_and(|a| a & (a - 1) != 0)
    {
        return Err(PsError::Rangecheck);
    }
    if let Some(k) = k {
        p.k = k as i32;
    }
    if let Some(c) = columns {
        p.columns = c as u32;
    }
    if let Some(a) = align {
        p.decoded_byte_align = a as u32;
    }
    p.end_of_line = eol.unwrap_or(p.end_of_line);
    p.encoded_byte_align = eba.unwrap_or(p.encoded_byte_align);
    p.end_of_block = eob.unwrap_or(p.end_of_block);
    p.black_is_1 = black.unwrap_or(p.black_is_1);
    p.first_bit_low_order = fblo.unwrap_or(p.first_bit_low_order);
    Ok(p)
}

/// file eexec — execute the encrypted region as program source. The
/// canonical caller is an embedded Type 1 font: `currentfile eexec`.
fn eexec(it: &mut Interp) -> Result<(), PsError> {
    let src = it.pop()?;
    let file = match &src.value {
        Value::File(f) => f.clone(),
        // eexec on a string is legal (fonts are sometimes wrapped).
        Value::String(s) => PsFile::from_bytes(s.to_vec()),
        _ => return Err(PsError::Typecheck),
    };
    // The decrypter sniffs the form of the data from its first bytes and
    // cannot start over when a procedure source runs dry (#1697).
    if file.borrow().starves() {
        return Err(PsError::Io);
    }
    it.begin_eexec(file)
}

/// filename run — execute a program file from disk.
fn run(it: &mut Interp) -> Result<(), PsError> {
    let name = pop_ps_string(it)?.text();
    let mut data = read_resource(it, &name)?;
    // A DOS EPS file runs its PostScript section alone, as in Ghostscript
    // (`file` still reads the raw bytes). The section is cut out in place:
    // no allocation, only a move of bytes already held, charged as a scan.
    match crate::dos_eps::postscript_range(&data) {
        Ok(None) => {}
        Ok(Some(range)) => {
            it.charge_scan(range.len())?;
            data.truncate(range.end);
            data.drain(..range.start);
        }
        Err(e) => return Err(PsError::Syntax(e.to_string())),
    }
    let f = PsFile::from_bytes(data);
    it.run_file(f, name.as_str().into())
}
