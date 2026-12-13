//! Output and interpreter-control operators: the pieces that make a REPL
//! and `--eval` mode actually demonstrable.

use crate::error::PsError;
use crate::interp::Interp;
use crate::object::{
    Dict, ERROR_NAME_LIMIT, OPERATOR_LIMITS, OPERATOR_STACK_BYTES, Object, TRUNCATED, Value,
    cap_text,
};

pub fn install(dict: &mut Dict) {
    use super::op;
    op(dict, "=", print_text);
    op(dict, "==", print_syntactic);
    // Ghostscript extensions (#1413): `=` and `==` without the newline.
    op(dict, "=only", print_text_only);
    op(dict, "==only", print_syntactic_only);
    op(dict, "stack", stack_dump);
    op(dict, "pstack", pstack_dump);
    op(dict, "print", print_string);
    op(dict, "quit", quit);
    op(dict, "handleerror", handleerror);
    // Access is modelled for arrays (#1189) and strings (#1499), and only the
    // write half: `readonly`, `executeonly` and `noaccess` make an array or
    // string reference unwritable (`put`, `putinterval`, `astore`, `copy`,
    // `cvs`, `cvrs` and the file reads into a string then raise
    // `invalidaccess`, and `bind` leaves an array alone). Reading is never
    // refused, and every other type passes through unchanged, as every real
    // Type 1 font needs: it says `executeonly`/`noaccess` on its way in.
    // The reads `noaccess` does refuse on a string are running it as source
    // (#1321), `cvs`, `cvrs`, `search`, `anchorsearch`, `token` and `copy`
    // (#1362) and `cvi`, `cvr`, `cvn`, `get` and `getinterval` (#1499); the
    // other string operators still read it. `executeonly` stays a plain
    // write-protect: gs also refuses to read an `executeonly` string.
    op(dict, "executeonly", access_restrict);
    op(dict, "readonly", access_restrict);
    op(dict, "noaccess", access_noaccess);
    op(dict, "rcheck", access_check);
    op(dict, "wcheck", wcheck);
}

/// Fill `errordict` (issue #372). Ghostscript's has a handler per error
/// name, and found code re-raises a caught error with
/// `errordict /rangecheck get exec`. Without the entries that lookup is
/// itself an `undefined` error, so the re-raise reported `undefined`
/// where Ghostscript keeps the name.
///
/// Only names the interpreter can raise get an entry: Ghostscript has
/// 13 more (`stackoverflow`, `VMerror`, ...), but a
/// program can only meet them by catching one, and pscat never raises
/// them.
pub(crate) fn install_errordict(dict: &mut Dict) {
    use super::op;
    macro_rules! handlers {
        ($($f:ident => $name:literal),* $(,)?) => {$(
            fn $f(it: &mut Interp) -> Result<(), PsError> {
                reraise(it, $name)
            }
            op(dict, $name, $f);
        )*};
    }
    handlers! {
        h_stackunderflow => "stackunderflow",
        h_execstackoverflow => "execstackoverflow",
        h_typecheck => "typecheck",
        h_rangecheck => "rangecheck",
        h_undefined => "undefined",
        h_undefinedresult => "undefinedresult",
        h_unmatchedmark => "unmatchedmark",
        h_nocurrentpoint => "nocurrentpoint",
        h_invalidexit => "invalidexit",
        h_dictstackunderflow => "dictstackunderflow",
        h_dictstackoverflow => "dictstackoverflow",
        h_invalidfont => "invalidfont",
        h_invalidaccess => "invalidaccess",
        h_invalidfileaccess => "invalidfileaccess",
        h_undefinedfilename => "undefinedfilename",
        h_syntaxerror => "syntaxerror",
        h_limitcheck => "limitcheck",
        h_ioerror => "ioerror",
        h_invalidrestore => "invalidrestore",
        h_undefinedresource => "undefinedresource",
        h_configurationerror => "configurationerror",
    }
    op(dict, "handleerror", handleerror);
}

/// What an `errordict` handler does when run by hand: raise `name`
/// again, with the top operand as the offending command (the PLRM has
/// the interpreter push that object before running the handler). The
/// raised error is the real one, so an enclosing `stopped` records it in
/// `$error` and an uncaught one is reported, both under `name`.
///
/// Deviation, on an empty operand stack: Ghostscript dies with an
/// unrecoverable `stackunderflow`. The handler falls back to the command
/// `$error` already holds instead, which keeps the error name, the thing a
/// re-raise exists to preserve.
fn reraise(it: &mut Interp, name: &'static str) -> Result<(), PsError> {
    // A handler consumes the object it is run on (Ghostscript leaves the
    // stack without it), so it skips the operand ledger (#1047).
    let command = it.pop_settled().or_else(|| {
        it.load("$error").and_then(|e| match &e.value {
            Value::Dict(d) => d.borrow().get("command"),
            _ => None,
        })
    });
    let text = command.as_ref().map(|c| c.text());
    if let Some(c) = command {
        it.set_error_command(c);
    }
    Err(PsError::from_name(name, text).unwrap_or(PsError::Undefined(name.to_string())))
}

/// A CMap's code map has no access attributes: gs raises `typecheck` for
/// it in `readonly`, `executeonly`, `noaccess`, `rcheck` and `wcheck` (#1655).
fn refuse_code_map(obj: &Object) -> Result<(), PsError> {
    match obj.value {
        Value::CMap(_) => Err(PsError::Typecheck),
        _ => Ok(()),
    }
}

/// `readonly`, `executeonly`: the reference loses write
/// access if it is an array and is unchanged otherwise.
fn access_restrict(it: &mut Interp) -> Result<(), PsError> {
    let obj = it.pop()?;
    refuse_code_map(&obj)?;
    // Access can only be given up further, and `noaccess` is the end of
    // it: gs refuses to restrict a string or file again (#1321).
    if obj.noaccess {
        return Err(PsError::InvalidAccess);
    }
    it.push(obj.into_readonly());
    Ok(())
}

/// `noaccess`: as above, and a string or file can no longer be executed
/// (`invalidaccess`, #1321). Reading it is still allowed.
fn access_noaccess(it: &mut Interp) -> Result<(), PsError> {
    let obj = it.pop()?;
    refuse_code_map(&obj)?;
    it.push(obj.into_noaccess());
    Ok(())
}

/// `rcheck` is true except for a `noaccess` string or file (#1499): reads are
/// refused for nothing else. Ghostscript raises `typecheck` on a name or an
/// operator, pscat answers true.
fn access_check(it: &mut Interp) -> Result<(), PsError> {
    let obj = it.pop()?;
    refuse_code_map(&obj)?;
    it.push(Object::bool(!obj.noaccess));
    Ok(())
}

/// `wcheck` is false for a read-only array or string and a `noaccess` string
/// or file, and true for everything else; Ghostscript raises `typecheck` on a
/// name or an operator, pscat answers true.
fn wcheck(it: &mut Interp) -> Result<(), PsError> {
    let obj = it.pop()?;
    refuse_code_map(&obj)?;
    // systemdict is the one dictionary with a write attribute (#1337).
    let writable = match &obj.value {
        Value::Dict(d) => !it.is_systemdict(d),
        _ => !obj.is_unwritable(),
    };
    it.push(Object::bool(writable));
    Ok(())
}

/// The default error reporter: prints from $error the way the CLI does,
/// then clears newerror so the next error is distinguishable.
fn handleerror(it: &mut Interp) -> Result<(), PsError> {
    let Some(obj) = it.load("$error") else {
        return Ok(());
    };
    let Value::Dict(d) = &obj.value else {
        return Ok(());
    };
    let (name, command) = {
        let d = d.borrow();
        (
            d.get("errorname")
                .map(|o| cap_text(&o.text(), ERROR_NAME_LIMIT)),
            // An operator (what a failed operator leaves, #1047) by name,
            // as the CLI report gives it.
            d.get("command")
                .map(|o| cap_text(&o.text(), ERROR_NAME_LIMIT)),
        )
    };
    let line = format!(
        "%%[ Error: {}; OffendingCommand: {} ]%%\n",
        name.unwrap_or_else(|| "--none--".to_string()),
        command.unwrap_or_else(|| "--none--".to_string())
    );
    let _ = it.write_stderr(line.as_bytes(), false);
    let d = d.clone();
    it.journal_dict(&d);
    d.borrow_mut().put("newerror".into(), Object::bool(false));
    Ok(())
}

fn print_text(it: &mut Interp) -> Result<(), PsError> {
    print_top(it, Form::Text, true)
}

fn print_syntactic(it: &mut Interp) -> Result<(), PsError> {
    print_top(it, Form::Syntactic, true)
}

/// `=only` and `==only` (#1413), Ghostscript extensions outside the PLRM:
/// exactly `=` and `==` minus the trailing newline. They share
/// [`print_top`], so the two forms cannot drift apart.
fn print_text_only(it: &mut Interp) -> Result<(), PsError> {
    print_top(it, Form::Text, false)
}

fn print_syntactic_only(it: &mut Interp) -> Result<(), PsError> {
    print_top(it, Form::Syntactic, false)
}

/// Which spelling `print_top` writes.
#[derive(Clone, Copy)]
enum Form {
    /// `=`: `Object::text`, but a string's bytes go out as they are.
    Text,
    /// `==`: `repr_bounded`, which escapes a string.
    Syntactic,
}

/// Pop the top operand and print it in `form`, plus a newline when
/// `newline` is set. An empty stack raises `stackunderflow` before any
/// output. A string under `=` is written straight from its own storage:
/// no byte is decoded (gs writes a byte above 127 raw) and no copy of a
/// large string is made.
fn print_top(it: &mut Interp, form: Form, newline: bool) -> Result<(), PsError> {
    let obj = it.pop()?;
    match (&obj.value, form) {
        (Value::String(s), Form::Text) => {
            // No copy is made, but the write is work in proportion to the
            // string: a step per KiB, as a file read counts.
            it.poll_limits((s.len() / 1024) as u64)?;
            let bytes = s.borrow_bytes();
            out(it, &bytes, false)?;
            if newline {
                out(it, b"\n", false)?;
            }
            Ok(())
        }
        _ => {
            let mut line = match form {
                Form::Text => obj.text(),
                Form::Syntactic => obj.repr_bounded(&OPERATOR_LIMITS),
            };
            if newline {
                line.push('\n');
            }
            out(it, line.as_bytes(), false)
        }
    }
}

/// Print the whole stack, top first, without disturbing it (PLRM `stack`).
/// One item at a time: a stack of many references to one big string must
/// not be expanded into a single buffer first. Bounded (#745): see
/// `print_stack_bounded`.
fn stack_dump(it: &mut Interp) -> Result<(), PsError> {
    print_stack_bounded(it, |o| o.text_bytes_bounded(OPERATOR_LIMITS.max_string))
}

fn pstack_dump(it: &mut Interp) -> Result<(), PsError> {
    print_stack_bounded(it, |o| o.repr_bounded(&OPERATOR_LIMITS).into_bytes())
}

/// One line per operand, top first, each rendered by `render` (already
/// bounded per item). Stops after `OPERATOR_STACK_BYTES` with one
/// `... truncated` line for the items below.
fn print_stack_bounded(it: &mut Interp, render: fn(&Object) -> Vec<u8>) -> Result<(), PsError> {
    let mut used = 0usize;
    for i in (0..it.ostack.len()).rev() {
        if used >= OPERATOR_STACK_BYTES {
            let line = format!("{TRUNCATED}\n");
            return out(it, line.as_bytes(), false);
        }
        let mut line = render(&it.ostack[i]);
        line.push(b'\n');
        used += line.len();
        out(it, &line, false)?;
    }
    Ok(())
}

fn print_string(it: &mut Interp) -> Result<(), PsError> {
    let obj = it.pop()?;
    let Value::String(s) = &obj.value else {
        return Err(PsError::Typecheck);
    };
    // Written from the string's own storage: a copy of a large string would
    // be an allocation the memory cap never saw. A step per KiB is charged.
    it.poll_limits((s.len() / 1024) as u64)?;
    let bytes = s.borrow_bytes();
    out(it, &bytes, true)
}

/// Program output goes through the interpreter, which sends it to stdout
/// or, in the browser build, to a buffer the page reads (issue #252).
fn out(it: &mut Interp, bytes: &[u8], flush: bool) -> Result<(), PsError> {
    it.write_stdout(bytes, flush)
}

fn quit(it: &mut Interp) -> Result<(), PsError> {
    // Buffered disk files go out now (issue #762); a failure is kept on the
    // file and reported by its own `closefile`.
    let _ = it.flush_files();
    it.quit_requested = true;
    Ok(())
}
