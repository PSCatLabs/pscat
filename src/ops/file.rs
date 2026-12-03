//! File and filter operators. Files share their read position with the
//! scanner (see `src/file.rs`) — that's what `currentfile` is for.

use crate::error::PsError;
use crate::file::{Decoder, DiskSink, FileHandle, PsFile, Sink, SubFileState};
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

/// Send bytes to an output file. Writing to an input file or a closed
/// one is an `ioerror`.
pub(super) fn write_bytes(it: &mut Interp, f: &FileHandle, bytes: &[u8]) -> Result<(), PsError> {
    let disk = match f.borrow_mut().sink_mut() {
        None => return Err(PsError::Io),
        Some(Sink::Disk(_)) => true,
        Some(Sink::Stderr) => {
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

/// Flush an output file (`flushfile` on one, and `closefile`).
fn flush_output(it: &mut Interp, f: &FileHandle) -> Result<(), PsError> {
    let mut file = f.borrow_mut();
    match file.sink_mut() {
        None => Ok(()),
        Some(Sink::Disk(d)) => d.flush(),
        Some(Sink::Stderr) => {
            drop(file);
            it.write_stderr(&[], true)
        }
        Some(Sink::Stdout) => {
            drop(file);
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
    let mut buf = [0u8; 8192];
    for chunk in s.borrow_bytes().chunks(buf.len() / 2) {
        for (i, &b) in chunk.iter().enumerate() {
            buf[2 * i] = HEX[usize::from(b >> 4)];
            buf[2 * i + 1] = HEX[usize::from(b & 15)];
        }
        write_bytes(it, &f, &buf[..2 * chunk.len()])?;
    }
    Ok(())
}

/// flush — push `print` and `%stdout` output out now, and the buffered
/// bytes of every disk file the program has open.
fn flush(it: &mut Interp) -> Result<(), PsError> {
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
    // Under execution limits each entry looked at is a step, and each
    // match's bytes are checked against the memory cap as it is added.
    #[cfg(not(target_arch = "wasm32"))]
    let limited = !it.limits().is_none();
    #[cfg(not(target_arch = "wasm32"))]
    let mut poll = |n: usize| if limited { it.poll_read(1, n) } else { Ok(()) };
    #[cfg(target_arch = "wasm32")]
    let mut poll = |_: usize| Ok(());
    let names = crate::filenames::matching_names(&template, roots.as_ref(), &mut poll)?;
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

/// file string readstring → substring filled — the workhorse of image
/// data loops. The bool reports whether the string filled completely.
fn readstring(it: &mut Interp) -> Result<(), PsError> {
    let s = pop_writable_string(it)?;
    let f = pop_file(it)?;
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
    let mut n = 0;
    let mut hi: Option<u8> = None;
    loop {
        if n >= s.len() {
            break;
        }
        let Some(b) = f.borrow_mut().read_byte()? else {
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
    let mut n = 0;
    let found = loop {
        let Some(b) = f.borrow_mut().read_byte()? else {
            break false;
        };
        match b {
            b'\n' => break true,
            b'\r' => {
                if f.borrow_mut().peek_byte()? == Some(b'\n') {
                    f.borrow_mut().read_byte()?;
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
    let flushed = flush_output(it, &f);
    f.borrow_mut().close();
    flushed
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
    const CHUNK: usize = 64 * 1024;
    let f = pop_file(it)?;
    if f.borrow().is_output() {
        return flush_output(it, &f);
    }
    let raw = !f.borrow().is_filter();
    let steps = |n: usize| if raw { (n / 1024) as u64 } else { 0 };
    let mut n = 0usize;
    while f.borrow_mut().read_byte()?.is_some() {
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

/// source [dict] name filter → file. Decode filters only; a parameter
/// dict operand is accepted and ignored by every filter but
/// `SubFileDecode` and `CCITTFaxDecode` (the others take no parameters we
/// honor yet). Sources: file or string.
///
/// `SubFileDecode` takes `EODCount` and `EODString` as a dictionary
/// (`source << /EODString (x) /EODCount n >> /SubFileDecode filter`, the
/// string required) or as two operands (`source n (x) /SubFileDecode
/// filter`). What it refuses is Ghostscript 10.07.1's (`notes/1603-...`).
fn filter(it: &mut Interp) -> Result<(), PsError> {
    let name = match &it.pop()?.value {
        Value::Name(n) => n.clone(),
        _ => return Err(PsError::Typecheck),
    };
    let is_ccitt = &*name == "CCITTFaxDecode";
    let (plain, sub) = match &*name {
        "SubFileDecode" => (None, Some(subfile_params(it)?)),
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
        "FlateDecode" => (Some(Decoder::flate()), None),
        "LZWDecode" => (Some(Decoder::lzw()), None),
        "DCTDecode" => (Some(Decoder::dct()), None),
        // The encode filters are undefined.
        _ => return Err(PsError::Undefined(name.to_string())),
    };
    let mut src = it.pop()?;
    if sub.is_none() && !is_ccitt && matches!(src.value, Value::Dict(_)) {
        // A parameter dict between source and name: accept, ignore.
        src = it.pop()?;
    }
    let source = match &src.value {
        Value::File(f) => f.clone(),
        // A string source is a snapshot of its current contents.
        Value::String(s) => {
            it.charge_copy(s.len())?;
            PsFile::from_bytes(s.to_vec())
        }
        _ => return Err(PsError::Typecheck),
    };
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
