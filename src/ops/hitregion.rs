//! `hitregion` and `eohitregion` (#1565): name the current path as a region
//! of the page, so a host can ask afterwards which named regions hold a
//! point. A pscat extension; neither the PLRM nor Ghostscript has it.
//!
//! ```text
//! key hitregion -      % the region `fill` of the current path would paint
//! key eohitregion -    % the same, by the even-odd rule (`eofill`)
//! ```
//!
//! `key` is a name or a string; a string is read as UTF-8, an invalid byte
//! becoming U+FFFD (as `cvn` reads one), so two keys that differ only in
//! invalid bytes are one name. The path is copied as it stands, in device
//! space (the CTM in force applied), and left where it is, so `/ok
//! hitregion fill` tags the shape it fills. Later tags are on top of earlier
//! ones; a name may be tagged more than once (its regions together are the
//! name's). The clip is not part of a region. A stroke's area is tagged with
//! `strokepath` first.
//!
//! The regions belong to the page: `erasepage`, the erase `showpage` arms
//! (lazily, as the picture stays until the next page starts), and a new page
//! device clear them. `grestore` and `restore` do not. A tag with an empty
//! path, with painting off (`nulldevice`, a `stringwidth` of a Type 3
//! glyph), or inside a pattern's `PaintProc` records nothing.
//!
//! The query is a host call, [`Interp::hit_regions_at`]; `pscat --hit X,Y`
//! asks it from the command line.
//!
//! Errors: `stackunderflow`; `typecheck` for a key that is neither a name nor
//! a string; `invalidaccess` for a `noaccess` string. Limits
//! (`docs/dev/DISPATCH.md`, the first-pass limits checklist): the copy is
//! asked of the memory cap before it is made, a step is counted per 64
//! segments of the path (and per KiB of a string key), and the limits are
//! looked at once more on every return, the errors' included, before the
//! region is kept. A refused tag leaves the
//! operand on the stack (the operand ledger) and the page's regions and
//! pixels as they were.

use tiny_skia::FillRule;

use crate::error::PsError;
use crate::interp::Interp;
use crate::object::{Dict, Value};

pub fn install(dict: &mut Dict) {
    use super::op;
    op(dict, "hitregion", hitregion);
    op(dict, "eohitregion", eohitregion);
}

/// Path segments copied per step charged: a segment is about the size of
/// an object, and a copy of objects is a step per 64 (`charge_slots`).
pub(crate) const SEGS_PER_STEP: usize = 64;

fn hitregion(it: &mut Interp) -> Result<(), PsError> {
    tag(it, FillRule::Winding)
}

fn eohitregion(it: &mut Interp) -> Result<(), PsError> {
    tag(it, FillRule::EvenOdd)
}

fn tag(it: &mut Interp, rule: FillRule) -> Result<(), PsError> {
    let made = copy(it);
    // The last look, on every return (checklist item 4): after the copy and
    // before anything is changed, so a refusal drops the copy and leaves the
    // page as it was, and a limit the call passed wins over its own error.
    let looked = it.poll_limits(0);
    if let Some((name, path)) = looked.and(made)? {
        it.gfx.push_hit_region(name, path, rule);
    }
    Ok(())
}

/// The key's text and a copy of the current path, checked and charged, or
/// `None` when a tag records nothing now. Changes nothing but the operand
/// stack (which the ledger puts back on an error) and the step count.
fn copy(it: &mut Interp) -> Result<Option<(String, crate::gfx::PsPath)>, PsError> {
    let key = it.pop()?;
    let name_len = match &key.value {
        Value::Name(n) => n.len(),
        // Read as UTF-8, an invalid byte becomes U+FFFD, three bytes.
        Value::String(s) => {
            key.check_readable()?;
            s.len().saturating_mul(3)
        }
        _ => return Err(PsError::Typecheck),
    };
    let Some((segs, bytes)) = it.gfx.hit_region_cost(name_len) else {
        return Ok(None);
    };
    it.check_alloc(bytes)?;
    it.poll_limits((segs / SEGS_PER_STEP + name_len / 1024) as u64)?;
    Ok(Some((key.text(), it.gfx.hit_region_path())))
}
