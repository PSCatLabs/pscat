//! Level 2 odds and ends — Stage 8 task 5: packedarray, the clocks,
//! languagelevel, and resource-category basics; plus the PLRM's
//! interpreter-identity names `product`, `version`, `revision` and
//! `serialnumber` (issue #1048). As in Ghostscript, `languagelevel`,
//! `product`, `version` and `revision` are values in systemdict, not
//! operators (#1573, #1574): `systemdict /languagelevel get 2 ge` and
//! `version cvr` work. `serialnumber` is an operator, as in Ghostscript.
//!
//! The user-object operators (`defineuserobject`, `execuserobject`,
//! `undefineuserobject`, issue #1265) follow Ghostscript's own PostScript
//! definitions (`gs_dps2.ps`), which the tests pin run for run.
//!
//! Honest fictions, documented: packed arrays are ordinary arrays
//! (access control is identities throughout — AGENTS/NOTES), the
//! packing flag is tracked but changes nothing about how procedures
//! are built, and the resource machinery covers the Font category
//! (delegating to findfont/definefont, sharing FontDirectory) plus a
//! generic per-category registry for everything else. Resource status
//! and size follow Ghostscript (`resourcestatus`).
//!
//! The `Category` category (#1602) lists the categories, each instance
//! being the category's implementation dictionary (`/Category`,
//! `/InstanceType` and the five procedures the PLRM names). Those and the
//! fifteen built-in `Encoding` instances (gs's, #1658) live in a second layer
//! (`builtin_instances`) consulted after the program's own definitions (a
//! local table `restore` rolls back, and a global one it keeps), so
//! `undefineresource` cannot remove them. `resourceforall` (#1218) lists
//! both layers; for `Font` it lists `FontDirectory` and every face `findfont`
//! reaches without a stand-in.

use std::cell::RefCell;
use std::rc::Rc;

use crate::error::PsError;
use crate::interp::Interp;
use crate::object::{Dict, Object, Value};

pub fn install(dict: &mut Dict) {
    use super::op;
    op(dict, "packedarray", packedarray);
    op(dict, "setpacking", setpacking);
    op(dict, "currentpacking", currentpacking);
    op(dict, "usertime", usertime);
    op(dict, "realtime", realtime);
    // Values, not operators, as in Ghostscript: a prolog reads them with
    // `systemdict /languagelevel get` and `version cvr` (#1573, #1574).
    // The strings are read-only, as Ghostscript's are (`version wcheck` is false).
    dict.put("languagelevel".into(), Object::int(LANGUAGE_LEVEL));
    dict.put(
        "product".into(),
        Object::string(b"pscat".to_vec()).into_readonly(),
    );
    dict.put(
        "version".into(),
        Object::string(version_string()).into_readonly(),
    );
    dict.put("revision".into(), Object::int(REVISION));
    op(dict, "serialnumber", serialnumber);
    op(dict, "defineresource", defineresource);
    op(dict, "findresource", findresource);
    op(dict, "resourcestatus", resourcestatus);
    op(dict, "resourceforall", resourceforall);
    op(dict, "undefineresource", undefineresource);
    op(dict, "findencoding", findencoding);
    op(dict, "undefinefont", undefinefont);
    op(dict, "defineuserobject", defineuserobject);
    op(dict, "execuserobject", execuserobject);
    op(dict, "undefineuserobject", undefineuserobject);
}

/// any0..anyn-1 n packedarray → array. Packed arrays here are plain
/// (read-only in spirit; access control is not modeled).
fn packedarray(it: &mut Interp) -> Result<(), PsError> {
    let n = it.pop_int()?;
    if n < 0 {
        return Err(PsError::Rangecheck);
    }
    // The operands come off the stack, so a count past its depth is an
    // underflow; checked first, `with_capacity` below would otherwise try
    // to reserve `n` slots (found by fuzzing, issue #604: a huge `n` panicked
    // with "capacity overflow").
    if n as usize > it.operand_stack().len() {
        return Err(PsError::StackUnderflow);
    }
    let mut items = Vec::with_capacity(n as usize);
    for _ in 0..n {
        items.push(it.pop()?);
    }
    items.reverse();
    // A packed array is read-only, as in Ghostscript (#1189).
    let mut packed = Object::array(items).into_readonly();
    packed.packed = true;
    it.push(packed);
    Ok(())
}

fn setpacking(it: &mut Interp) -> Result<(), PsError> {
    let Value::Boolean(b) = it.pop()?.value else {
        return Err(PsError::Typecheck);
    };
    it.packing = b;
    Ok(())
}

fn currentpacking(it: &mut Interp) -> Result<(), PsError> {
    it.push(Object::bool(it.packing));
    Ok(())
}

/// Milliseconds of interpreter run time, per the PLRM. (On wasm32
/// there is no clock; both timers read 0 — see `src/clock.rs`. A host can
/// supply the value instead: `Interp::set_clock_source`, #1566.)
fn usertime(it: &mut Interp) -> Result<(), PsError> {
    it.push(Object::int(it.read_clock(crate::clock::ClockKind::User)));
    Ok(())
}

/// Milliseconds since an arbitrary epoch (we use the Unix epoch).
fn realtime(it: &mut Interp) -> Result<(), PsError> {
    it.push(Object::int(it.read_clock(crate::clock::ClockKind::Real)));
    Ok(())
}

/// The PostScript language level: what `languagelevel` and `systemdict
/// /languagelevel get` give. Ghostscript reports 3. pscat stays at 2 until every
/// `missing` row of `tests/data/level3_features.txt` is closed (#1280; the operator
/// list in `tests/plrm_operators.rs` is already complete): that test fails if this is
/// 3 while one is left. The switch is this one number, and `version` follows it (the
/// two Level 2 assertions in `tests/level2.rs` move with it).
const LANGUAGE_LEVEL: i64 = 2;

/// `version`: the interpreter's PostScript version as a string `cvr` parses,
/// as Ghostscript's `(3010)` is, so a prolog can write `version cvr 2012 ge`.
/// Adobe's Level 2 interpreters report 2xxx and its Level 3 ones 3xxx; pscat
/// says `(2017)` at Level 2 and Ghostscript's `(3010)` at Level 3. pscat's own
/// release is not here: it is `revision`, and `pscat --version` prints it.
fn version_string() -> Vec<u8> {
    let v: &[u8] = if LANGUAGE_LEVEL >= 3 {
        b"3010"
    } else {
        b"2017"
    };
    // alloc-checked: a fixed four-byte literal, built once when systemdict is installed.
    v.to_vec()
}

/// The crate version as one comparable integer, `major*10000 +
/// minor*100 + patch` (0.7.0 → 700, 1.2.3 → 10203). A pre-release tag is
/// dropped, so 0.7.0-rc.4 is 700 like 0.7.0: test `revision 700 ge` for
/// "0.7.0 or later". Two digits each for minor and patch, which holds
/// while both stay under 100.
pub(crate) const REVISION: i64 = {
    const fn parse(s: &str) -> i64 {
        let b = s.as_bytes();
        let mut n = 0;
        let mut i = 0;
        while i < b.len() {
            n = n * 10 + (b[i] - b'0') as i64;
            i += 1;
        }
        n
    }
    parse(env!("CARGO_PKG_VERSION_MAJOR")) * 10000
        + parse(env!("CARGO_PKG_VERSION_MINOR")) * 100
        + parse(env!("CARGO_PKG_VERSION_PATCH"))
};

/// – serialnumber → 0. There is no device serial number to report; the
/// PLRM allows any integer, and 0 says "none".
fn serialnumber(it: &mut Interp) -> Result<(), PsError> {
    it.push(Object::int(0));
    Ok(())
}

fn pop_category(it: &mut Interp) -> Result<Rc<str>, PsError> {
    match &it.pop()?.value {
        Value::Name(n) => Ok(n.text_rc()),
        _ => Err(PsError::Typecheck),
    }
}

/// The categories pscat lists in `Category` (#1602), each with the
/// `/InstanceType` Ghostscript 10.07.1 gives its implementation dictionary
/// (`None`: none, instances may be anything). A category is listed when pscat
/// has the object family it names, or is the mechanism itself (`Category`,
/// `Generic`). Ghostscript lists 36; the 7 left out belong to machinery pscat
/// does not have: composite fonts (`CIDMap`, `CIDDecoding`,
/// `SubstCID`, `FMapType`, `Decoding`, #1272) and the device categories
/// `IODevice` and `Emulator`. The Level 3 categories of PLRM Table A.2 are
/// listed, but empty (#1740): `IdiomSet`, `ControlLanguage`, `OutputDevice`,
/// `Localization`, `PDL` and `HWOptions` (`dicttype` instances) and `FontSet`
/// (any instance; `ops/fontsetinit.rs` is its loader, which cannot load a CFF
/// font set). gs's `OutputDevice` has an instance per device it was built with
/// and `IdiomSet` two Windows driver idiom sets: pscat has neither devices to
/// select nor idiom recognition, so those two are empty here.
/// A program that wants an unlisted one defines it (`/CIDMap ... /Category defineresource`),
/// as the Adobe prologs do for the ones they find missing.
const BUILTIN_CATEGORIES: &[(&str, Option<&str>)] = &[
    ("Category", Some("dicttype")),
    ("Generic", None),
    ("Font", Some("dicttype")),
    ("Encoding", Some("arraytype")),
    ("CMap", Some("dicttype")),
    ("CIDFont", Some("dicttype")),
    ("ColorRendering", Some("dicttype")),
    ("ColorRenderingType", None),
    ("Form", Some("dicttype")),
    ("FormType", None),
    ("Pattern", Some("dicttype")),
    ("PatternType", None),
    ("ProcSet", Some("dicttype")),
    ("ColorSpace", Some("arraytype")),
    ("ColorSpaceFamily", None),
    ("Halftone", Some("dicttype")),
    ("HalftoneType", None),
    ("ShadingType", Some("integertype")),
    ("FunctionType", Some("integertype")),
    ("ImageType", None),
    ("FontType", None),
    ("Filter", None),
    ("IdiomSet", Some("dicttype")),
    ("ControlLanguage", Some("dicttype")),
    ("OutputDevice", Some("dicttype")),
    ("Localization", Some("dicttype")),
    ("PDL", Some("dicttype")),
    ("HWOptions", Some("dicttype")),
    ("FontSet", None),
];

/// The five procedures of a category implementation dictionary (PLRM 3.9.2),
/// as operators that read the category from the dictionary they are run in
/// (it is the current dictionary when a program `begin`s it, as the PLRM has
/// `findresource` do) and hand over to the real operator. pscat's operators do
/// not call these back, so a program that overrides one in a copy of the
/// dictionary does not change what `findresource` does (deviation, #1602).
const CATEGORY_PROCEDURES: &[(&str, crate::object::OpFn)] = &[
    ("DefineResource", category_define),
    ("UndefineResource", category_undefine),
    ("FindResource", category_find),
    ("ResourceStatus", category_status),
    ("ResourceForAll", category_forall),
];

fn category_instance(name: &str, instance_type: Option<&str>) -> Object {
    let mut d = Dict::new();
    d.put("Category".into(), Object::name(name));
    if let Some(t) = instance_type {
        d.put("InstanceType".into(), Object::name(t));
    }
    for &(key, func) in CATEGORY_PROCEDURES {
        d.put(
            key.into(),
            Object::exec(Value::Operator(crate::object::Operator { name: key, func })),
        );
    }
    Object::lit(Value::Dict(Rc::new(RefCell::new(d))))
}

/// The built-in layer of `category`'s instances (#1602, #1218), made on first
/// use: the implementation dictionary of each listed category for `Category`,
/// the fifteen of gs for `Encoding` (`StandardEncoding` and `ISOLatin1Encoding` are the very arrays of
/// systemdict), `DefaultColorRendering` for `ColorRendering`, `Identity-H` and
/// `Identity-V` for `CMap` and `CIDInit` and `FontSetInit` for `ProcSet` (#1655, #1740). `CIDFont`'s
/// layer starts empty: each catalog CIDFont is added the first time it is
/// found (`cidfont_instance`, #1656). `None` for every other category.
pub(crate) fn builtin_instances(it: &mut Interp, category: &str) -> Option<Rc<RefCell<Dict>>> {
    if !matches!(
        category,
        "Category" | "Encoding" | "ColorRendering" | "CMap" | "ProcSet" | "CIDFont"
    ) {
        return None;
    }
    if let Some(d) = it.builtin_resources.get(category) {
        return Some(d.clone());
    }
    let mut d = Dict::new();
    if category == "Category" {
        for &(name, instance_type) in BUILTIN_CATEGORIES {
            d.put(name.into(), category_instance(name, instance_type));
        }
    } else if category == "CMap" {
        // gs loads these from `Resource/CMap`; pscat builds the two of them.
        d.put("Identity-H".into(), super::cidinit::identity_cmap(false));
        d.put("Identity-V".into(), super::cidinit::identity_cmap(true));
    } else if category == "ProcSet" {
        d.put(
            "CIDInit".into(),
            Object::lit(Value::Dict(Rc::new(
                RefCell::new(super::cidinit::procset()),
            ))),
        );
        d.put(
            "FontSetInit".into(),
            Object::lit(Value::Dict(Rc::new(RefCell::new(
                super::fontsetinit::procset(),
            )))),
        );
    } else if category == "CIDFont" {
        // Filled one font at a time by `cidfont_instance`.
    } else if category == "ColorRendering" {
        // gs defines the default colour rendering dictionary as an instance of
        // its category (#1269).
        d.put(
            "DefaultColorRendering".into(),
            crate::colorrendering::default_crd(it),
        );
    } else {
        for &name in crate::encodings::RESOURCE_ENCODINGS {
            // The two systemdict vectors are the very arrays a program reads
            // by name; every other instance is made here (#1658).
            let shared = matches!(name, "StandardEncoding" | "ISOLatin1Encoding");
            if shared && let Some(o) = it.systemdict().borrow().get(name) {
                d.put(name.into(), o);
            } else if let Some(names) = crate::encodings::resource_encoding(name) {
                // alloc-checked: `encoding_layer_slots` was asked of the cap by `builtin_layer`
                // before this layer was made; the table is fixed, not sized by the program.
                let items = names.into_iter().map(Object::name).collect();
                d.put(name.into(), Object::array(items).into_readonly());
            }
        }
    }
    let d = Rc::new(RefCell::new(d));
    it.builtin_resources.insert(category.into(), d.clone());
    Some(d)
}

/// The slots of the arrays [`builtin_instances`] makes for the `Encoding`
/// layer the first time it is used: every instance but the two systemdict ones.
fn encoding_layer_slots() -> usize {
    256 * (crate::encodings::RESOURCE_ENCODINGS.len() - 2)
}

/// [`builtin_instances`] for a lookup or a listing, which can be refused: the
/// `Encoding` layer is thirteen 256-slot arrays made on first use, so the
/// memory cap is asked for them (and the work counted) before they are made
/// and a refused call leaves the layer unmade (#1658). The other layers are a
/// few small dictionaries (the `CMap` layer's two identity maps are 256
/// records each, fixed) and cost nothing to ask for.
fn builtin_layer(it: &mut Interp, category: &str) -> Result<Option<Rc<RefCell<Dict>>>, PsError> {
    if category == "Encoding" && !it.builtin_resources.contains_key(category) {
        it.charge_slots(encoding_layer_slots())?;
        let layer = builtin_instances(it, category);
        // The closing look: the clock or the heap can pass a limit while the
        // arrays are made. The layer is kept (it is the same every time), and
        // the refused call still leaves its operands where they were.
        it.look_before_publish(encoding_layer_slots())?;
        return Ok(layer);
    }
    Ok(builtin_instances(it, category))
}

/// The dictionary a definition or removal in the current VM mode goes to, and
/// whether `restore` may roll it back. Ghostscript keeps what is defined (or
/// undefined) after `true setglobal` across `restore`, in `.Instances` against
/// `.LocalInstances` (measured, 10.07.1: a category, an instance and an
/// `undefineresource` made in global VM all stay, and a local
/// `undefineresource` does not remove a global instance). pscat has one VM
/// (`ops/vm.rs`), so the flag `setglobal` records picks the table, and only the
/// local one is journaled.
fn writable_table(it: &mut Interp, category: &Rc<str>) -> Rc<RefCell<Dict>> {
    let global = it.vm_mode.global;
    let d = it.resource_category(category, global);
    if !global {
        it.journal_dict(&d);
    }
    d
}

/// The instance `key` of a non-Font `category` as `findresource` and
/// `resourcestatus` see it: in local VM the program's own definition in local
/// VM, then in global VM, then the built-in layer; in global VM only the last
/// two. Ghostscript's `.GetInstance` reads `.Instances` alone when the
/// allocation mode is global, so a local-only instance is `undefinedresource`
/// there (measured, 10.07.1), and `resourceforall` already skips it (#1624).
pub(crate) fn lookup_instance(
    it: &mut Interp,
    category: &Rc<str>,
    key: &Object,
) -> Result<Option<Object>, PsError> {
    lookup_in_tables(it, category, key, it.vm_mode.global)
}

/// `lookup_instance` in whichever VM mode: both tables, then the built-in
/// layer. Only the `Category` lookup of `check_instance_type` uses it.
fn lookup_any_instance(
    it: &mut Interp,
    category: &Rc<str>,
    key: &Object,
) -> Result<Option<Object>, PsError> {
    lookup_in_tables(it, category, key, false)
}

/// The tables in order: the local one unless `global_only`, then the global
/// one, then the built-in layer.
fn lookup_in_tables(
    it: &mut Interp,
    category: &Rc<str>,
    key: &Object,
    global_only: bool,
) -> Result<Option<Object>, PsError> {
    if let Some(found) = lookup_own(it, category, key, global_only)? {
        return Ok(Some(found));
    }
    if &**category == "CIDFont" {
        return cidfont_instance(it, key);
    }
    match builtin_layer(it, category)? {
        Some(b) => b.borrow().get_obj(key),
        None => Ok(None),
    }
}

/// The program's own definition of `key`: the local table unless
/// `global_only`, then the global one.
fn lookup_own(
    it: &mut Interp,
    category: &Rc<str>,
    key: &Object,
    global_only: bool,
) -> Result<Option<Object>, PsError> {
    for global in [false, true] {
        if global_only && !global {
            continue;
        }
        let Some(own) = it.existing_resource_category(category, global) else {
            continue;
        };
        let found = own.borrow().get_obj(key)?;
        if found.is_some() {
            return Ok(found);
        }
    }
    Ok(None)
}

/// The text of a name or string key, as a CIDFont name is matched.
fn key_text(key: &Object) -> Option<String> {
    match &key.value {
        Value::Name(n) => Some(n.to_string()),
        Value::String(s) => Some(s.text()),
        _ => None,
    }
}

/// The built-in CIDFont `key` (#1656): from the layer once it is made, else
/// made now from the catalog face behind it, which is read (and kept for the
/// life of the process, as `findfont` keeps a face) if it is not loaded yet.
/// The read is asked of the memory cap and counted as work, a step per KiB,
/// before it is made; the clock is read again before the font is published.
/// `None` for a name pscat has no CIDFont for, or whose face is not
/// installed or does not parse.
fn cidfont_instance(it: &mut Interp, key: &Object) -> Result<Option<Object>, PsError> {
    let Some(layer) = builtin_instances(it, "CIDFont") else {
        return Ok(None);
    };
    if let Some(found) = layer.borrow().get_obj(key)? {
        return Ok(Some(found));
    }
    let Some(name) = key_text(key) else {
        return Ok(None);
    };
    let Some((stem, file)) = crate::font::cidfont::backing(&name) else {
        return Ok(None);
    };
    let fid = match file {
        crate::font::CatalogFile::Loaded(fid) => fid,
        crate::font::CatalogFile::OnDisk(path, len) => {
            it.charge_copy(usize::try_from(len).unwrap_or(usize::MAX))?;
            match crate::font::load_catalog_file(&path) {
                Some(fid) => fid,
                None => return Ok(None),
            }
        }
        crate::font::CatalogFile::Missing => return Ok(None),
    };
    // The dict is twenty-odd entries whatever the face: free, as a small
    // `dict` is.
    let Some(font) = crate::font::cidfont::build(&name, stem, fid) else {
        return Ok(None);
    };
    // The face may have taken the clock past a limit while it was read.
    it.poll_limits(0)?;
    let font = Object::lit(Value::Dict(Rc::new(RefCell::new(font))));
    layer.borrow_mut().put(name.as_str().into(), font.clone());
    Ok(Some(font))
}

/// `instance` must have the type `/InstanceType` of the category's
/// implementation dictionary names (`typecheck`, as Ghostscript): a `Form` is
/// a dictionary (#1271), an `Encoding` an array. A category that is not in
/// `Category`, or whose dictionary names no type, takes anything. The category
/// is looked up in both tables whatever the VM mode: gs cannot make a local
/// category (`invalidaccess`), pscat can, and a global define into one still
/// gets its type checked (#1636).
fn check_instance_type(
    it: &mut Interp,
    category: &Rc<str>,
    instance: &Object,
) -> Result<(), PsError> {
    let key = Object::name(category);
    let category_category: Rc<str> = "Category".into();
    let Some(Object {
        value: Value::Dict(implementation),
        ..
    }) = lookup_any_instance(it, &category_category, &key)?
    else {
        return Ok(());
    };
    let wanted = implementation.borrow().get("InstanceType");
    match wanted {
        Some(Object {
            value: Value::Name(t),
            ..
        }) if &*t.text_rc() != instance.type_name() => Err(PsError::Typecheck),
        _ => Ok(()),
    }
}

/// key instance category defineresource → instance.
fn defineresource(it: &mut Interp) -> Result<(), PsError> {
    let category = pop_category(it)?;
    if &*category == "Font" {
        // Same registry, same FID plumbing as definefont.
        return super::font::definefont(it);
    }
    let instance = it.pop()?;
    let key = it.pop()?;
    let instance = if &*category == "CMap" {
        super::cidinit::prepare_cmap(it, &key, &instance)?
    } else {
        instance
    };
    check_instance_type(it, &category, &instance)?;
    // Defined in global VM, an instance replaces a local one of the same key
    // (gs keeps the two tables apart, and a local entry would hide the new
    // global one from `findresource`). Decided, and the journal's copy of the
    // local table charged, before anything is written (#1624).
    let shadowed = if it.vm_mode.global {
        match it.existing_resource_category(&category, false) {
            Some(local) if local.borrow().known(&key)? => {
                it.charge_slots(it.dict_snapshot_slots(&local))?;
                Some(local)
            }
            _ => None,
        }
    } else {
        None
    };
    // A new category: the dictionary names itself, as the PLRM has the
    // `Category` category's `DefineResource` do and Ghostscript shows (a copy
    // of `Generic` defined as `/CSA` reads `/Category /CSA`). The key must be
    // a name or a string for that.
    if &*category == "Category"
        && let Value::Dict(implementation) = &instance.value
    {
        let name = match &key.value {
            Value::Name(n) => n.text_rc(),
            Value::String(s) => Rc::from(s.text()),
            _ => return Err(PsError::Typecheck),
        };
        // A built-in implementation dictionary is read-only in gs
        // (`invalidaccess`); pscat models no dictionary access, so it says so
        // here rather than let a program rename a category's own dictionary.
        if let Some(builtin) = builtin_instances(it, "Category")
            && builtin
                .borrow()
                .pairs()
                .iter()
                .any(|(_, v)| matches!(&v.value, Value::Dict(d) if Rc::ptr_eq(d, implementation)))
        {
            return Err(PsError::InvalidAccess);
        }
        it.journal_dict(implementation);
        implementation
            .borrow_mut()
            .put("Category".into(), Object::name(&name));
    }
    let d = writable_table(it, &category);
    d.borrow_mut().put_obj(&key, instance.clone())?;
    if let Some(local) = shadowed {
        // Journaled: a `restore` made before the define brings the local
        // instance back, as it does after a global `undefineresource`.
        it.journal_dict(&local);
        local.borrow_mut().undef(&key)?;
    }
    it.push(instance);
    Ok(())
}

/// key category findresource → instance.
fn findresource(it: &mut Interp) -> Result<(), PsError> {
    let category = pop_category(it)?;
    if &*category == "Font" {
        // findfont semantics, substitution included.
        return super::font::findfont(it);
    }
    let key = it.pop()?;
    match lookup_instance(it, &category, &key)? {
        Some(o) => {
            it.push(o);
            Ok(())
        }
        None => Err(PsError::UndefinedResource),
    }
}

/// key category resourcestatus → status size true | false.
///
/// `status` follows Ghostscript, whose answers the tests pin: 0 for an
/// instance in VM, 2 for a Font that is not in VM but that `findfont` can
/// load (a built-in, standard-35 or catalog/pack face), and `size` -1,
/// "unknown" per the PLRM. A face asked for by name that nothing
/// provides, or whose font pack is not installed (`findfont` would hand
/// back a stand-in), is `false`, so a program can test for a face before
/// it sets text (issue #1214). Deviation: Ghostscript reports a face
/// `findfont` has already loaded as status 1 with its file size; here it
/// is in `FontDirectory`, so status 0, size -1.
fn resourcestatus(it: &mut Interp) -> Result<(), PsError> {
    let category = pop_category(it)?;
    let key = it.pop()?;
    let status = if &*category == "Font" {
        let dir = super::font::font_directory(it)?;
        if dir.borrow().known(&key)? {
            Some(0)
        } else {
            // Not defined yet: available when findfont would load it. The
            // same lookup findfont uses (`font::locate`), so the two agree.
            let name = match &key.value {
                Value::Name(n) => Some(n.to_string()),
                Value::String(s) => Some(s.text()),
                _ => None,
            };
            name.and_then(|n| crate::font::locate(&n)).map(|_| 2)
        }
    } else if &*category == "CIDFont" {
        // A catalog CIDFont is 2 (on disk) until the program defines its
        // own; gs answers 1 once it has loaded one (deviation, as `CMap`).
        // Its face is not read for this (#1656).
        if lookup_own(it, &category, &key, it.vm_mode.global)?.is_some() {
            Some(0)
        } else {
            key_text(&key)
                .filter(|n| crate::font::cidfont::backing(n).is_some())
                .map(|_| 2)
        }
    } else {
        let found = lookup_instance(it, &category, &key)?;
        found.map(|o| builtin_status(it, &category, &o))
    };
    match status {
        Some(status) => {
            it.push(Object::int(status));
            it.push(Object::int(-1));
            it.push(Object::bool(true));
        }
        None => it.push(Object::bool(false)),
    }
    Ok(())
}

/// `resourcestatus`'s status of an instance found outside `Font`: 0, in VM,
/// except a built-in `CMap`, which gs has on disk until it is loaded (2).
/// Deviation: gs answers 1 and its size once one is loaded; pscat keeps 2.
fn builtin_status(it: &mut Interp, category: &Rc<str>, found: &Object) -> i64 {
    if &**category != "CMap" {
        return 0;
    }
    let Value::Dict(found) = &found.value else {
        return 0;
    };
    let builtin = builtin_instances(it, category).is_some_and(|b| {
        b.borrow()
            .pairs()
            .iter()
            .any(|(_, v)| matches!(&v.value, Value::Dict(d) if Rc::ptr_eq(d, found)))
    });
    if builtin { 2 } else { 0 }
}

/// key category undefineresource — removes the program's own definition made
/// in the current VM mode (as the PLRM and gs do: a local undefine leaves a
/// global instance); the built-in layer (the listed categories, the fifteen
/// encodings) stays.
/// Removing a category from `Category` leaves its instances stored and
/// unreachable until the category is defined again.
///
/// A `null` key removes nothing and is no error, as in Ghostscript 10.07.1
/// (`null /Form undefineresource`), although `null` cannot be a key (#1272).
fn undefineresource(it: &mut Interp) -> Result<(), PsError> {
    let category = pop_category(it)?;
    let key = it.pop()?;
    if matches!(key.value, Value::Null) {
        return Ok(());
    }
    if &*category == "Font" {
        return undefine_font(it, &key);
    }
    // Removed in global VM, an instance is gone from local VM too, as in gs
    // (the local one comes back when a `restore` made before the undefine
    // rolls the local table back).
    if it.vm_mode.global {
        let local = it.resource_category(&category, false);
        it.journal_dict(&local);
        local.borrow_mut().undef(&key)?;
    }
    let d = writable_table(it, &category);
    d.borrow_mut().undef(&key)
}

/// Remove `key` from `FontDirectory` (journaled, so a `restore` brings it
/// back): `/Font undefineresource` and `undefinefont`. The journal's copy of
/// `FontDirectory`, the first write to it at a save level, is asked of the
/// limits before it is made.
fn undefine_font(it: &mut Interp, key: &Object) -> Result<(), PsError> {
    let d = super::font::font_directory(it)?;
    it.charge_slots(it.dict_snapshot_slots(&d))?;
    it.journal_dict(&d);
    d.borrow_mut().undef(key)?;
    Ok(())
}

/// A string used as a key is made a name before the lookup, as a dictionary
/// does with it: its text is copied (each byte that is not UTF-8 becoming the
/// three bytes of U+FFFD) and interned. `findencoding` and `undefinefont` make
/// that name here, asking the memory cap for both copies and counting them as
/// work before they are made, and look at the limits again once it is made,
/// before anything is changed or pushed (#1272). Any other key is used as it is.
pub(crate) fn key_as_name(it: &mut Interp, key: Object) -> Result<Object, PsError> {
    let Value::String(s) = &key.value else {
        return Ok(key);
    };
    let len = s.len();
    it.charge_copy(len.saturating_mul(6))?;
    let name = Object::name(&s.text());
    it.look_before_publish(len)?;
    Ok(name)
}

/// key findencoding → array (PLRM 8.2, LanguageLevel 3): the `Encoding`
/// resource `key`, as `key /Encoding findresource` finds it, built-in
/// gs's fifteen included; `undefinedresource`
/// when there is none, as in Ghostscript 10.07.1 (#1272). Ghostscript defines
/// it as a procedure; here it is an operator.
fn findencoding(it: &mut Interp) -> Result<(), PsError> {
    let key = it.pop()?;
    let key = key_as_name(it, key)?;
    let category: Rc<str> = "Encoding".into();
    match lookup_instance(it, &category, &key)? {
        Some(o) => {
            it.push(o);
            Ok(())
        }
        None => Err(PsError::UndefinedResource),
    }
}

/// key undefinefont → – (PLRM 8.2, LanguageLevel 2): `key /Font
/// undefineresource`, as Ghostscript 10.07.1 defines it (#1272): the entry
/// goes from `FontDirectory`, any key type is accepted, a missing key or a
/// `null` is no error. The font dictionary itself is untouched (a program
/// still holding it can `setfont` it).
fn undefinefont(it: &mut Interp) -> Result<(), PsError> {
    let key = it.pop()?;
    if matches!(key.value, Value::Null) {
        return Ok(());
    }
    let key = key_as_name(it, key)?;
    undefine_font(it, &key)
}

/// A name or string key's bytes, for matching a `resourceforall` template.
fn key_bytes(key: &Object) -> Option<Vec<u8>> {
    match &key.value {
        // alloc-checked: the key's own text, no larger than the key already held in the
        // dictionary; `matching_keys` asks the cap for it at once, before the copy is kept.
        Value::Name(n) => Some(n.text_rc().as_bytes().to_vec()),
        Value::String(s) => Some(s.text().into_bytes()),
        _ => None,
    }
}

/// The keys `resourceforall` offers for `category` that match `template`
/// (`*` any run, `?` one character, `\` quotes the next, as
/// `filenameforall`): names and strings as new strings, sorted and without
/// duplicates (Ghostscript's order is a hash order the PLRM leaves open), then
/// any other key as defined, which Ghostscript hands over untouched and, as
/// far as probed, only to the template `*`.
///
/// `Font` lists `FontDirectory` and every name `catalog_entries` reaches
/// (the standard 35, catalog and installed pack faces, and their aliases:
/// the names `findfont` loads without a stand-in, so `resourcestatus` is
/// true of each). Any other category lists the program's definitions (the
/// local ones too, except in global VM mode) and the built-in layer.
fn matching_keys(
    it: &mut Interp,
    category: &Rc<str>,
    template: &[u8],
) -> Result<Vec<Object>, PsError> {
    let mut sources = Vec::new();
    let font = &**category == "Font";
    if font {
        sources.push(super::font::font_directory(it)?);
    } else {
        // In global VM only the global table is listed: gs does not offer a
        // local instance there (#1624).
        if !it.vm_mode.global {
            sources.extend(it.existing_resource_category(category, false));
        }
        sources.extend(it.existing_resource_category(category, true));
        sources.extend(builtin_layer(it, category)?);
    }
    // Collected, then sorted once: a set insert per key costs a cache miss each.
    let mut names: Vec<Vec<u8>> = Vec::new();
    // The non-name keys of each source, deduplicated across sources below.
    let mut others_by_source: Vec<Vec<Object>> = Vec::new();
    for d in &sources {
        // The snapshot of the dictionary's entries: asked of the memory cap
        // and counted before it is made.
        // (`pairs` copies each key and each value: two slots an entry.)
        let len = d.borrow().len();
        it.charge_slots(len.saturating_mul(2))?;
        let mut others = Vec::new();
        for (key, _) in d.borrow().pairs() {
            // Eight steps an entry, whatever its key: the snapshot copies it,
            // and sorting and matching it cost about a microsecond a key at
            // 100 000 keys, which is what a step of the interpreter costs eight
            // times over, measured.
            it.poll_limits(8)?;
            match key_bytes(&key) {
                Some(bytes) => {
                    // The key's text is copied before it can be measured
                    // against the cap, so the cap is asked at once after, and
                    // before it is kept.
                    it.check_alloc(bytes.len() + std::mem::size_of::<Vec<u8>>())?;
                    names.push(bytes);
                }
                None => others.push(key),
            }
        }
        if !others.is_empty() {
            others_by_source.push(others);
        }
    }
    if font {
        // The catalog is bounded by the install (a directory walk and a parse
        // of each face), not by the program, so it can only be charged once
        // it is read.
        let entries = crate::font::catalog_entries();
        it.charge_slots(entries.len())?;
        names.extend(entries.into_iter().map(|e| e.name.into_bytes()));
    } else if &**category == "CIDFont" {
        // The catalog CIDFonts not made yet: named, their faces not read.
        for n in crate::font::cidfont::available_names() {
            // alloc-checked: at most three fixed names, not sized by the program.
            names.push(n.as_bytes().to_vec());
        }
    }
    names.sort_unstable();
    names.dedup();
    // The same number defined in both tables is listed once; the usual case,
    // one source, needs no set.
    let others: Vec<Object> = if others_by_source.len() <= 1 {
        others_by_source.pop().unwrap_or_default()
    } else {
        let mut seen = Dict::new();
        let mut out = Vec::new();
        for key in others_by_source.into_iter().flatten() {
            if !seen.known(&key)? {
                seen.put_obj(&key, Object::bool(true))?;
                out.push(key);
            }
        }
        out
    };
    let mut hits: Vec<&Vec<u8>> = Vec::new();
    for name in &names {
        // Matching costs up to the name times the template (a run of `*`s
        // backtracks), so a long template is paid for by the entry.
        it.poll_limits(1 + (template.len().saturating_mul(name.len()) / 8192) as u64)?;
        // One match can run long (a backtracking template over a huge name),
        // so the clock is read from inside it too.
        if crate::filenames::glob_match_polled(template, name, &mut || it.poll_limits(1))? {
            hits.push(name);
        }
    }
    let every_other = template == b"*";
    let bytes: usize = hits.iter().map(|h| h.len()).sum();
    let count = hits.len() + if every_other { others.len() } else { 0 };
    it.check_alloc(bytes + count * std::mem::size_of::<Object>())?;
    let mut out: Vec<Object> = hits
        .into_iter()
        .map(|h| Object::string(h.clone()))
        .collect();
    if every_other {
        out.extend(others);
    }
    Ok(out)
}

/// key scratch → substring | key: the body of `resourceforall` hands each key
/// over in `scratch` when it is a string and untouched otherwise.
fn copy_key_into_scratch(it: &mut Interp) -> Result<(), PsError> {
    let stack = it.operand_stack();
    let is_string = stack
        .len()
        .checked_sub(2)
        .and_then(|i| stack.get(i))
        .is_some_and(|k| matches!(k.value, Value::String(_)));
    if is_string {
        super::data::copy(it)
    } else {
        it.pop()?;
        Ok(())
    }
}

/// template proc scratch category resourceforall → . Calls `proc` with each
/// resource key of `category` that matches `template`, as a substring of
/// `scratch` (`rangecheck` when a key does not fit), the way `filenameforall`
/// does; `exit` and `stop` work in `proc`. A category nobody has defined
/// anything in lists nothing, as every resource operator takes any category
/// name (deviation from Ghostscript, which says `undefined`).
fn resourceforall(it: &mut Interp) -> Result<(), PsError> {
    let category = pop_category(it)?;
    let scratch = it.pop()?;
    if !matches!(scratch.value, Value::String(_)) {
        return Err(PsError::Typecheck);
    }
    let proc = it.pop()?;
    if !(proc.executable && matches!(proc.value, Value::Array(_))) {
        return Err(PsError::Typecheck);
    }
    let template = match it.pop()?.value {
        Value::String(s) => {
            // The template is copied to be matched against every key: asked
            // of the memory cap and counted before it is made.
            it.charge_copy(s.len())?;
            s.to_vec()
        }
        _ => return Err(PsError::Typecheck),
    };
    let keys = matching_keys(it, &category, &template)?;
    // The last look, before the loop is set up.
    it.poll_limits(0)?;
    // `{ scratch copy-or-keep proc exec }` over the keys, with the operators
    // themselves rather than their names, so a program that redefines `exec`
    // does not change this one, and `forall` gives `exit` its usual meaning.
    let opr = |name, func| Object::exec(Value::Operator(crate::object::Operator { name, func }));
    let body = Object::procedure(vec![
        scratch,
        opr("copy", copy_key_into_scratch),
        proc,
        opr("exec", super::control::exec),
    ]);
    it.push(Object::array(keys));
    it.push(body);
    super::data::forall(it)
}

/// The category the implementation dictionary being run names, pushed for
/// the operator the `ResourceForAll`-style procedures hand over to.
fn push_own_category(it: &mut Interp) -> Result<(), PsError> {
    let own = it.current_dict().borrow().get("Category");
    match own {
        Some(c) if matches!(c.value, Value::Name(_)) => {
            it.push(c);
            Ok(())
        }
        _ => Err(PsError::Undefined("Category".to_string())),
    }
}

/// key instance DefineResource → instance
fn category_define(it: &mut Interp) -> Result<(), PsError> {
    push_own_category(it)?;
    defineresource(it)
}

/// key UndefineResource → –
fn category_undefine(it: &mut Interp) -> Result<(), PsError> {
    push_own_category(it)?;
    undefineresource(it)
}

/// key FindResource → instance
fn category_find(it: &mut Interp) -> Result<(), PsError> {
    push_own_category(it)?;
    findresource(it)
}

/// key ResourceStatus → status size true | false
fn category_status(it: &mut Interp) -> Result<(), PsError> {
    push_own_category(it)?;
    resourcestatus(it)
}

/// template proc scratch ResourceForAll → –
fn category_forall(it: &mut Interp) -> Result<(), PsError> {
    push_own_category(it)?;
    resourceforall(it)
}

/// Shared with `Interp::resource_category` — the per-category dicts
/// live on the interpreter so they survive dict-stack churn.
pub(crate) type CategoryMap = std::collections::HashMap<Rc<str>, Rc<RefCell<Dict>>>;

// --- user objects (#1265) ------------------------------------------------
//
// `UserObjects` is an array in `userdict` that a program fills by index.
// The behaviour below is Ghostscript 10.07.1's (`gs_dps2.ps`, run for run
// in `tests/user_objects.rs`), which duplicates Adobe's array growth.

/// Ghostscript's cap: a larger index is `rangecheck` (its source says the
/// test suite wants `rangecheck` where `.localvmarray` would give
/// `limitcheck`). It also bounds the array at 131070 slots, so a hostile
/// index cannot ask for a huge allocation.
const MAX_USER_OBJECT_INDEX: i64 = 65535;

/// The array starts with at least this many slots.
const MIN_USER_OBJECTS: usize = 10;

/// Elements copied per step charged: growing the array copies it all.
const COPY_PER_STEP: usize = 64;

const USER_OBJECTS: &str = "UserObjects";

/// The reference `/UserObjects` holds (its write flag is on it) and the
/// array under it, or the error Ghostscript gives for a missing or
/// non-array one (`undefined`, `typecheck`).
fn user_objects(it: &Interp) -> Result<(Object, crate::object::PsArray), PsError> {
    let found = it.userdict().borrow().get(USER_OBJECTS);
    match found {
        None => Err(PsError::Undefined(USER_OBJECTS.to_string())),
        Some(o) if matches!(o.value, Value::Array(_)) => {
            let Value::Array(a) = o.value.clone() else {
                return Err(PsError::Typecheck);
            };
            Ok((o, a))
        }
        // Ghostscript reads a string here too (`get` takes one); a
        // program that replaced /UserObjects with a non-array is the
        // only way to see it, so it is a `typecheck` here (notes/1265).
        Some(_) => Err(PsError::Typecheck),
    }
}

/// The slot index of an integer operand: a non-integer is `typecheck`,
/// checked before `UserObjects` is looked at, as Ghostscript does.
fn slot_index(idx: &Object) -> Result<i64, PsError> {
    match idx.value {
        Value::Integer(i) => Ok(i),
        _ => Err(PsError::Typecheck),
    }
}

/// What the memory limit is asked for each table slot of a userdict
/// snapshot: the entry, its key and a control byte, doubled for the load
/// factor. An estimate, as the snapshot is a `HashMap` clone.
const DICT_SLOT_BYTES: usize = 2 * (std::mem::size_of::<Object>() + 8 + 1);

/// Refuse work before any of it is done: `bytes` of new heap against
/// `--max-memory` and `slots` slots copied or initialised against
/// `--max-steps` (one step per 64) and `--max-time`. It runs ahead of every
/// mutation and install, so a refusal leaves `UserObjects`, userdict and
/// (through the operand ledger) the operand stack as they were.
fn preflight(it: &mut Interp, bytes: usize, slots: usize) -> Result<(), PsError> {
    if bytes == 0 && slots == 0 {
        return Ok(());
    }
    it.check_alloc(bytes)?;
    it.poll_limits((slots / COPY_PER_STEP + 1) as u64)
}

/// An array of `n` nulls with `slot` set to `value` when it is in range,
/// holding the first `n` slots of `old` in front. The memory it takes, the
/// first snapshot of userdict that installing it makes inside a `save`, and
/// the slots copied and initialised are all refused here, before the array
/// is made. It is made at its final capacity in one allocation (a copy
/// that was then resized would take up to twice the room it was checked for).
fn new_user_objects(
    it: &mut Interp,
    old: Option<&crate::object::PsArray>,
    n: usize,
    slot: i64,
    value: &Object,
) -> Result<Object, PsError> {
    let dict_slots = it.dict_snapshot_slots(&it.userdict());
    preflight(
        it,
        n.saturating_mul(std::mem::size_of::<Object>())
            .saturating_add(dict_slots.saturating_mul(DICT_SLOT_BYTES)),
        n.saturating_add(dict_slots),
    )?;
    let mut items = Vec::with_capacity(n);
    if let Some(a) = old {
        a.with_slice(|s| items.extend_from_slice(&s[..s.len().min(n)]));
    }
    items.resize(n, Object::lit(Value::Null));
    if let Ok(s) = usize::try_from(slot)
        && s < n
    {
        items[s] = value.clone();
    }
    Ok(Object::array(items))
}

/// Replace `/UserObjects` in userdict (a growth, or the first creation).
fn install_user_objects(it: &mut Interp, array: Object) {
    let userdict = it.userdict();
    it.journal_dict(&userdict);
    userdict.borrow_mut().put(USER_OBJECTS.into(), array);
}

/// The first write to the array's backing store at a save level
/// snapshots all of it (the journal's design), however small the view the
/// program holds: up to 655350 slots, copied again by every
/// `save ... restore` round. Refused against the limits before it is made;
/// free with no save live and for a store already journalled at this level.
fn charge_snapshot(it: &mut Interp, a: &crate::object::PsArray) -> Result<(), PsError> {
    let slots = it.array_snapshot_slots(a);
    if slots == 0 {
        return Ok(());
    }
    preflight(
        it,
        slots.saturating_mul(std::mem::size_of::<Object>()),
        slots,
    )
}

/// index obj defineuserobject → –
///
/// Stores `obj` at `index` of userdict's `UserObjects` array, creating the
/// array (at least 10 slots) or growing it as Ghostscript does: to twice
/// the index when the index is the old length, otherwise to index + 1.
/// An index over 65535 is `rangecheck`; any operand error leaves the
/// operands on the stack.
fn defineuserobject(it: &mut Interp) -> Result<(), PsError> {
    let value = it.pop()?;
    let idx = it.pop()?;
    // Ghostscript compares before anything else, so a real index past the
    // cap is `rangecheck` too and any other non-integer is `typecheck`.
    let slot = match idx.value {
        Value::Integer(i) if i > MAX_USER_OBJECT_INDEX => return Err(PsError::Rangecheck),
        Value::Real(r) if r > MAX_USER_OBJECT_INDEX as f64 => {
            return Err(PsError::Rangecheck);
        }
        Value::Integer(i) => Some(i),
        Value::Real(_) => None,
        _ => return Err(PsError::Typecheck),
    };
    let existing = it.userdict().borrow().get(USER_OBJECTS);
    let Some(existing) = existing else {
        // First use. A real index is `typecheck` once its array is made
        // (it is made only when index + 1 does not pass 10, so that
        // Ghostscript's `max` hands back an integer).
        let size = match (slot, &idx.value) {
            (Some(i), _) => usize::try_from(i + 1).unwrap_or(0).max(MIN_USER_OBJECTS),
            (None, Value::Real(r)) if *r + 1.0 <= MIN_USER_OBJECTS as f64 => MIN_USER_OBJECTS,
            _ => return Err(PsError::Typecheck),
        };
        let array = new_user_objects(it, None, size, slot.unwrap_or(-1), &value)?;
        install_user_objects(it, array);
        // A negative or real index leaves the new array behind, as in
        // Ghostscript, whose `put` is what fails.
        return match slot {
            Some(i) if i >= 0 => Ok(()),
            Some(_) => Err(PsError::Rangecheck),
            None => Err(PsError::Typecheck),
        };
    };
    let Value::Array(a) = &existing.value else {
        return Err(PsError::Typecheck);
    };
    let Some(i) = slot else {
        // A real index is a `typecheck`, the array untouched, whether it
        // would grow or put. The one exception is a put into a read-only
        // array, which Ghostscript refuses first: `0.0`, `-1.0` and `2.0`
        // on three slots are `invalidaccess`, `3.0` (a growth) `typecheck`.
        if let Value::Real(r) = idx.value
            && r < a.len() as f64
        {
            existing.check_writable()?;
        }
        return Err(PsError::Typecheck);
    };
    let len = a.len() as i64;
    if len <= i {
        // Grow: copy into a new array, as Ghostscript's `.localvmarray` +
        // `copy`, and put the slot in before it is installed (nothing in
        // the journal beyond the userdict entry).
        let size = usize::try_from(if i == len { i * 2 } else { i + 1 }).unwrap_or(0);
        let array = new_user_objects(it, Some(a), size, i, &value)?;
        install_user_objects(it, array);
        return if usize::try_from(i).is_ok_and(|i| i < size) {
            Ok(())
        } else {
            // Only an empty array and index 0 (twice nothing is nothing).
            Err(PsError::Rangecheck)
        };
    }
    existing.check_writable()?;
    let Ok(s) = usize::try_from(i) else {
        return Err(PsError::Rangecheck);
    };
    charge_snapshot(it, a)?;
    it.journal_array(a);
    a.put(s, value)
}

/// The object at `index`, for `execuserobject`: `undefined` with no
/// `UserObjects`, `rangecheck` outside it.
fn user_object_at(it: &Interp, index: i64) -> Result<Object, PsError> {
    let (_, a) = user_objects(it)?;
    usize::try_from(index)
        .ok()
        .and_then(|i| a.get(i))
        .ok_or(PsError::Rangecheck)
}

/// index execuserobject → …
///
/// Runs the object `defineuserobject` stored at `index`, as `exec` would:
/// a procedure runs, a literal is pushed. A slot never defined holds
/// `null`, which is pushed.
fn execuserobject(it: &mut Interp) -> Result<(), PsError> {
    let idx = it.pop()?;
    let index = slot_index(&idx)?;
    let obj = user_object_at(it, index)?;
    // The refusals `exec` makes before the object moves to the execution
    // stack, so the index stays on the operand stack for them.
    if obj.executable && obj.noaccess {
        return Err(PsError::InvalidAccess);
    }
    it.exec_room(&obj)?;
    it.exec_object(obj)
}

/// index undefineuserobject → –
///
/// Empties the slot (it holds `null` again). The array does not shrink.
fn undefineuserobject(it: &mut Interp) -> Result<(), PsError> {
    let idx = it.pop()?;
    let index = slot_index(&idx)?;
    let (flagged, a) = user_objects(it)?;
    // Ghostscript's `put` checks the write flag before the index.
    flagged.check_writable()?;
    let slot = usize::try_from(index)
        .ok()
        .filter(|&i| i < a.len())
        .ok_or(PsError::Rangecheck)?;
    charge_snapshot(it, &a)?;
    it.journal_array(&a);
    a.put(slot, Object::lit(Value::Null))
}
