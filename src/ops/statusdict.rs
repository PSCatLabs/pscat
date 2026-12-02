//! The device-query entries of `statusdict` (issue #1596).
//!
//! `statusdict` holds a printer's settings and read-outs. A prolog asks it
//! what the device is: Photoshop's EPS prolog draws in colour or gray by
//! `statusdict /processcolors get exec 1 gt`, and Illustrator's reads
//! `statusdict /product` to apply a printer workaround. Only the read-outs
//! are defined here, with the values Ghostscript 10.07.1 gives for an RGB
//! device (`png16m`), and with its object types: `processcolors` is an
//! operator, the numeric read-outs are executable packed arrays, the rest
//! are plain values. The tray procedures and the setters, which change a
//! printer's state, are not: see `notes/1596-statusdict-device-query.md`.

use crate::error::PsError;
use crate::interp::Interp;
use crate::object::{Dict, Object};

/// Fill `status` (the `statusdict` dictionary). `system` is `systemdict`,
/// already holding `product` and `revision`: gs's `statusdict` has the same
/// two values under the same names, so they are shared, not repeated.
pub(crate) fn install(status: &mut Dict, system: &Dict) {
    super::op(status, "processcolors", processcolors);
    // `PlrmDicts::install` (src/interp.rs) runs after `install_all` has put both in systemdict; a missing one is skipped.
    for name in ["product", "revision"] {
        if let Some(value) = system.get(name) {
            status.put(name.into(), value);
        }
    }
    status.put("byteorder".into(), Object::bool(true));
    status.put("buildtime".into(), Object::int(0));
    // alloc-checked: four fixed bytes, built once when systemdict is installed.
    status.put(
        "realformat".into(),
        Object::string(b"IEEE".to_vec()).into_readonly(),
    );
    // gs defines these as packed procedures that leave one value.
    status.put("ramsize".into(), proc_of(Object::int(4_194_304)));
    status.put("pagecount".into(), proc_of(Object::int(4711)));
    // alloc-checked: an empty string, built once when systemdict is installed.
    status.put("jobname".into(), proc_of(Object::string(Vec::new())));
}

/// `{ value }`, executable, read-only and packed, as gs's read-out
/// procedures are (`type` says `packedarraytype`, `xcheck` true).
fn proc_of(value: Object) -> Object {
    let mut p = Object::procedure(vec![value]).into_readonly();
    p.packed = true;
    p
}

/// `- processcolors n`: the device's number of colour components. Every
/// pscat device is RGB (PNG, SVG, PDF), so 3, as `png16m` says in gs
/// (`pnggray` says 1 and a CMYK device 4). `--halftone` screens the finished
/// raster and the interpreter still draws in RGB, so it stays 3.
fn processcolors(it: &mut Interp) -> Result<(), PsError> {
    it.push(Object::int(3));
    Ok(())
}
