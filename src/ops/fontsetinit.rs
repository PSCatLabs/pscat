//! The FontSetInit procedure set and the FontSet resource category's loader
//! (#1740, PLRM Table A.2), as far as pscat can honour it.
//!
//! A FontSet is a bundle of font definitions in CFF form (FontType 2), which a
//! program loads with `/FontSetInit /ProcSet findresource begin
//! <resname> <nbytes> StartData <the bytes>`. Ghostscript 10.07.1 parses the
//! bytes, defines each font and makes the FontSet instance, a dictionary from
//! font name to font (`gs_cff.ps`, the native `.parsecff`).
//!
//! **pscat does not load a font set.** It has no CFF reader and no Type 2
//! charstring interpreter, so it cannot draw a glyph from one, and a font
//! that only looked defined would show as the wrong face. What the procedure
//! set does instead, so a program that finds it stays in step with its input:
//!
//! - `StartData` (`resname nbytes StartData`) reads exactly `nbytes` bytes of
//!   `currentfile` and throws them away, as gs reads them before parsing, and
//!   then stops with `invalidfont`; a length of 0 or less reads none.
//! - `ReadData` (`resname file forceresname forcecid ReadData`, the call a PDF
//!   interpreter makes) reads `file` to its end and stops with `invalidfont`.
//!
//! Both leave the dictionary stack as they found it (gs's `StartData` also
//! ends the procedure set's dictionary and its own work dictionary on success;
//! nothing is begun here). Ghostscript's dictionary also holds a dozen
//! byte-reading helpers (`card8`, `card16`, `offset`, `sid`, ...) that its CFF
//! parser uses; pscat has no parser to use them. `notes/1740-level3-resource-categories.md`
//! has the table of what is and is not done.
//!
//! Limits: nothing is allocated. The bytes are read through
//! `file::discard_input`, which polls the clock and the step limit every
//! 64 KiB and once at the end (a raw file's bytes count a step per KiB), and
//! the operands are taken only after their types are checked, so a refused
//! call leaves them where they were.

use crate::error::PsError;
use crate::interp::Interp;
use crate::object::{Dict, Value};

/// The FontSetInit procedure set's dictionary.
pub(crate) fn procset() -> Dict {
    let mut d = Dict::new();
    super::op(&mut d, "StartData", start_data);
    super::op(&mut d, "ReadData", read_data);
    d
}

/// `resname nbytes StartData -`: step over the font set's bytes in the
/// current file, then `invalidfont` (the module's doc says why).
fn start_data(it: &mut Interp) -> Result<(), PsError> {
    let ops = it.operand_stack();
    if ops.len() < 2 {
        return Err(PsError::StackUnderflow);
    }
    let Value::Integer(n) = ops[ops.len() - 1].value else {
        return Err(PsError::Typecheck);
    };
    // gs reads from `currentfile`; with none (a string being run) there is
    // nothing to read.
    let Some(file) = it.current_file() else {
        return Err(PsError::Io);
    };
    // A file whose data comes from a procedure (#1697) has the bytes ready
    // before any is taken, so the call that retries after the procedure ran
    // starts again with nothing lost; counting down by hand would not
    // survive the retry, which finds the original operands.
    if n > 0 {
        super::file::ready(it, &file, usize::try_from(n).unwrap_or(usize::MAX))?;
    }
    it.pop()?;
    it.pop()?;
    super::file::discard_input(it, &file, n.max(0) as u64)?;
    Err(PsError::InvalidFont)
}

/// `resname file forceresname forcecid ReadData fontset`: read `file` to its
/// end, then `invalidfont`.
fn read_data(it: &mut Interp) -> Result<(), PsError> {
    let ops = it.operand_stack();
    if ops.len() < 4 {
        return Err(PsError::StackUnderflow);
    }
    let Value::File(file) = ops[ops.len() - 3].value.clone() else {
        return Err(PsError::Typecheck);
    };
    if file.borrow().is_output() {
        return Err(PsError::InvalidAccess);
    }
    for _ in 0..4 {
        it.pop()?;
    }
    super::file::discard_input(it, &file, u64::MAX)?;
    Err(PsError::InvalidFont)
}
