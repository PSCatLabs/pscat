//! The CIDInit procedure set (#1655, part 1 of `composefont`, #1272): the
//! operators a CMap resource file runs between `begincmap` and `endcmap`,
//! as Ghostscript 10.07.1 defines them in `gs_cmap.ps`, and the CMap
//! category's `DefineResource`, which checks and builds the code map as
//! gs's `.buildcmap` does (`zfcmap.c`). `/CIDInit /ProcSet findresource`
//! answers the dictionary of these operators; they are not in systemdict.
//!
//! `begincmap` puts an open code map (`crate::cmap::CMap`) in the current
//! dictionary as `CodeMap`, with `FontMatrices []` and `.FontIndex 0`; each `end...` call adds
//! its block to the `CodeMap` found on the dictionary stack; `endcmap`
//! closes it. gs keeps the blocks in `.TempMaps` and `.CodeMapData` and sets
//! `CodeMap` from `null` at `defineresource`; pscat keeps them inside the one
//! opaque `CodeMap` (deviation: the dictionary has no `.CodeMapData` or
//! `.TempMaps`, and `CodeMap` is not `null` before the resource is defined).
//! `usefont` does what gs's does, `/.FontIndex exch def`; each `end...` call
//! reads `.FontIndex` through the dictionary stack, and its records carry
//! that font (#1680).
//!
//! Limits: an `end...` call copies its operands' codes (charged first),
//! polls the clock as it makes the records, and asks for every copy of the
//! code map it makes (the journal's under a `save`, or a copy because the map
//! is shared) before it makes it. Nothing is popped or written until every
//! check has passed, so a refused call leaves the operands and the map as
//! they were. A range is kept as its two ends, so `<00000000> <ffffffff>`
//! costs what a one-code range does.

use std::cell::RefCell;
use std::rc::Rc;

use crate::cmap::{self, CMap, Item, Target, ValueKind};
use crate::error::PsError;
use crate::interp::Interp;
use crate::object::{Dict, Object, Value};

/// The CIDInit procedure set's dictionary.
pub(crate) fn procset() -> Dict {
    let mut d = Dict::new();
    let ops: &[(&'static str, crate::object::OpFn)] = &[
        ("begincmap", begincmap),
        ("endcmap", endcmap),
        ("usecmap", usecmap),
        ("begincodespacerange", begin_block),
        ("endcodespacerange", endcodespacerange),
        ("begincidrange", begin_block),
        ("endcidrange", endcidrange),
        ("begincidchar", begin_block),
        ("endcidchar", endcidchar),
        ("beginnotdefrange", begin_block),
        ("endnotdefrange", endnotdefrange),
        ("beginnotdefchar", begin_block),
        ("endnotdefchar", endnotdefchar),
        ("beginbfchar", begin_block),
        ("endbfchar", endbfchar),
        ("beginbfrange", begin_block),
        ("endbfrange", endbfrange),
        ("usefont", usefont),
    ];
    for &(name, func) in ops {
        super::op(&mut d, name, func);
    }
    d
}

/// The `CodeMap` of a CMap dictionary `Identity-H` or `Identity-V`, as gs's
/// `Resource/CMap` files define them.
pub(crate) fn identity_cmap(vertical: bool) -> Object {
    let mut d = Dict::new();
    let mut info = Dict::new();
    info.put("Registry".into(), Object::string(b"Adobe".to_vec()));
    info.put("Ordering".into(), Object::string(b"Identity".to_vec()));
    info.put("Supplement".into(), Object::int(0));
    d.put(
        "CIDSystemInfo".into(),
        Object::lit(Value::Dict(Rc::new(RefCell::new(info)))),
    );
    let (name, xuid) = if vertical {
        ("Identity-V", 9991)
    } else {
        ("Identity-H", 9999)
    };
    d.put("CMapName".into(), Object::name(name));
    d.put("CMapVersion".into(), Object::real(10.005));
    d.put("CMapType".into(), Object::int(1));
    d.put(
        "XUID".into(),
        Object::array(vec![
            Object::int(1),
            Object::int(10),
            Object::int(25404),
            Object::int(xuid),
        ]),
    );
    d.put("WMode".into(), Object::int(i64::from(vertical)));
    d.put("FontMatrices".into(), Object::array(Vec::new()));
    d.put(".FontIndex".into(), Object::int(0));
    d.put(
        "CodeMap".into(),
        Object::lit(Value::CMap(Rc::new(cmap::identity()))),
    );
    Object::lit(Value::Dict(Rc::new(RefCell::new(d))))
}

/// The dictionary on the dictionary stack that holds a `CodeMap`, and
/// whether that map is open for blocks.
type MapDict = (Rc<RefCell<Dict>>, bool);

/// The [`MapDict`] the CIDInit operators work on, if any.
fn code_map_dict(it: &Interp) -> Result<Option<MapDict>, PsError> {
    let Some(d) = it.find_defining_dict(&Object::name("CodeMap"))? else {
        return Ok(None);
    };
    let open = match d.borrow().get("CodeMap") {
        Some(Object {
            value: Value::CMap(m),
            ..
        }) => Some(m.is_open()),
        _ => None,
    };
    Ok(open.map(|open| (d, open)))
}

/// The open code map's dictionary, or gs's `undefined` (its `.TempMaps`
/// exists only between `begincmap` and `endcmap`).
fn open_code_map(it: &Interp) -> Result<Rc<RefCell<Dict>>, PsError> {
    match code_map_dict(it)? {
        Some((d, true)) => Ok(d),
        _ => Err(PsError::Undefined(".TempMaps".to_string())),
    }
}

/// Slots of the copy `edit_code_map` makes of `d`'s `CodeMap` if it is
/// shared (held elsewhere, or about to be held by the journal), else 0.
fn copy_slots(it: &Interp, d: &Rc<RefCell<Dict>>) -> usize {
    // The journal's snapshot of `d` will hold the map too.
    let journal = it.dict_snapshot_slots(d) > 0;
    let Some(id) = crate::name::lookup("CodeMap") else {
        return 0;
    };
    match d.borrow().get_id_ref(id) {
        Some(Object {
            value: Value::CMap(m),
            ..
        }) if journal || Rc::strong_count(m) > 1 => m.slots(),
        _ => 0,
    }
}

/// Charge what `edit_code_map(d, ..)` will copy: the journal's copy of `d`
/// under a `save`, and the code map itself when it is shared. Call before
/// any change, after every other check.
fn charge_edit(it: &mut Interp, d: &Rc<RefCell<Dict>>, extra: usize) -> Result<(), PsError> {
    let slots = it
        .dict_snapshot_slots(d)
        .saturating_add(copy_slots(it, d))
        .saturating_add(extra);
    it.charge_slots(slots)?;
    // The last look before anything changes.
    it.poll_limits(0)
}

/// Change `d`'s `CodeMap` in place (copied first if it is shared), with
/// `d` journaled so a `restore` brings the old map back. Charged by
/// [`charge_edit`] beforehand.
fn edit_code_map(it: &mut Interp, d: &Rc<RefCell<Dict>>, f: impl FnOnce(&mut CMap)) {
    it.journal_dict(d);
    let Some(id) = crate::name::lookup("CodeMap") else {
        return;
    };
    let mut b = d.borrow_mut();
    if let Some(Object {
        value: Value::CMap(m),
        ..
    }) = b.get_id_mut(id)
    {
        f(Rc::make_mut(m));
    }
}

/// The current dictionary, once a `def` into it is known to succeed: refused
/// in systemdict as `def` is, and (as gs's read-only built CMap dictionary
/// refuses it) in a dictionary whose `CodeMap` `defineresource` has built,
/// `Identity-H`'s included; the journal's copy charged. Nothing is changed.
fn definable(it: &mut Interp) -> Result<Rc<RefCell<Dict>>, PsError> {
    if it.def_targets_systemdict() {
        return Err(PsError::InvalidAccess);
    }
    let top = it.current_dict();
    refuse_built(&top)?;
    it.charge_slots(it.dict_snapshot_slots(&top))?;
    it.poll_limits(0)?;
    Ok(top)
}

/// `invalidaccess` for a dictionary holding a built code map: gs makes a
/// CMap dictionary read-only when `defineresource` builds it (deviation:
/// pscat refuses only the CIDInit operators there, not `def` or `put`).
fn refuse_built(d: &Rc<RefCell<Dict>>) -> Result<(), PsError> {
    match d.borrow().get("CodeMap").map(|o| o.value) {
        Some(Value::CMap(m)) if m.is_built() => Err(PsError::InvalidAccess),
        _ => Ok(()),
    }
}

/// Write `entries` into `top` (from [`definable`]), journaled. Cannot fail.
fn put_entries(it: &mut Interp, top: &Rc<RefCell<Dict>>, entries: Vec<(&str, Object)>) {
    it.journal_dict(top);
    let mut b = top.borrow_mut();
    for (key, value) in entries {
        b.put(key.into(), value);
    }
}

/// `- begincmap -`: an empty code map, open for blocks, and no font
/// matrices.
fn begincmap(it: &mut Interp) -> Result<(), PsError> {
    let top = definable(it)?;
    put_entries(
        it,
        &top,
        vec![
            ("CodeMap", Object::lit(Value::CMap(Rc::new(CMap::begin())))),
            ("FontMatrices", Object::array(Vec::new())),
            (".FontIndex", Object::int(0)),
        ],
    );
    Ok(())
}

/// `- endcmap -`: the open blocks join the code map.
fn endcmap(it: &mut Interp) -> Result<(), PsError> {
    let d = open_code_map(it)?;
    // Closing walks the open blocks and moves them into the maps, which may
    // grow (a copy of what they hold): charged by the whole map.
    let slots = match d.borrow().get("CodeMap").map(|o| o.value) {
        Some(Value::CMap(m)) => m.slots(),
        _ => 0,
    };
    charge_edit(it, &d, slots)?;
    edit_code_map(it, &d, |m| {
        m.end();
    });
    Ok(())
}

/// `name usecmap -`: the code map becomes a copy of CMap `name`'s (and the
/// font matrices of its), as gs's `usecmap` copies its `.CodeMapData`.
/// Blocks added before or after stay the program's own and win over it.
fn usecmap(it: &mut Interp) -> Result<(), PsError> {
    let key = it.pop()?;
    let category: Rc<str> = "CMap".into();
    let Some(parent) = super::level2::lookup_instance(it, &category, &key)? else {
        return Err(PsError::UndefinedResource);
    };
    let Value::Dict(parent) = &parent.value else {
        return Err(PsError::Typecheck);
    };
    let (map, matrices) = {
        let p = parent.borrow();
        (p.get("CodeMap"), p.get("FontMatrices"))
    };
    let Some(Object {
        value: Value::CMap(map),
        ..
    }) = map
    else {
        return Err(PsError::Undefined(".CodeMapData".to_string()));
    };
    let Some(matrices) = matrices else {
        return Err(PsError::Undefined("FontMatrices".to_string()));
    };
    let matrices = match &matrices.value {
        Value::Array(a) => {
            it.charge_slots(a.len())?;
            Object::array((0..a.len()).filter_map(|i| a.get(i)).collect())
        }
        _ => matrices,
    };
    // Every refusal and charge first, then the changes.
    let top = definable(it)?;
    match code_map_dict(it)? {
        Some((d, _)) => {
            refuse_built(&d)?;
            charge_edit(it, &d, map.slots())?;
            edit_code_map(it, &d, |m| m.use_cmap(&map));
            put_entries(it, &top, vec![("FontMatrices", matrices)]);
        }
        None => {
            it.charge_slots(map.slots())?;
            it.poll_limits(0)?;
            let mut own = CMap::default();
            own.use_cmap(&map);
            put_entries(
                it,
                &top,
                vec![
                    ("CodeMap", Object::lit(Value::CMap(Rc::new(own)))),
                    ("FontMatrices", matrices),
                ],
            );
        }
    }
    Ok(())
}

/// `font usefont -`: the records the next `end...` calls make select
/// descendant `font` of the Type 0 font (gs: `/.FontIndex exch def`). The
/// operand is anything; `defineresource` refuses a bad one if a record
/// carries it.
fn usefont(it: &mut Interp) -> Result<(), PsError> {
    if it.operand_stack().is_empty() {
        return Err(PsError::StackUnderflow);
    }
    let top = definable(it)?;
    let font = it.pop()?;
    put_entries(it, &top, vec![(".FontIndex", font)]);
    Ok(())
}

/// The font the next record carries: `.FontIndex` as the dictionary stack
/// has it (`undefined` if nothing does, as gs's `load`).
fn current_font(it: &Interp) -> Result<cmap::Font, PsError> {
    let Some(o) = it.load(".FontIndex") else {
        return Err(PsError::Undefined(".FontIndex".to_string()));
    };
    Ok(match o.value {
        Value::Integer(i) if (0..=255).contains(&i) => cmap::Font::Index(i as u8),
        Value::Integer(_) => cmap::Font::Bad(cmap::Defect::Range),
        _ => cmap::Font::Bad(cmap::Defect::Type),
    })
}

/// count begin...range -: the count is ignored, as in gs; a mark opens the
/// block.
fn begin_block(it: &mut Interp) -> Result<(), PsError> {
    it.pop()?;
    it.push(Object::lit(Value::Mark));
    Ok(())
}

/// An operand of an `end...` call, copied off the stack.
enum Owned {
    Code(Vec<u8>),
    Int(i64),
    Other,
}

impl Owned {
    fn item(&self) -> Item<'_> {
        match self {
            Owned::Code(c) => Item::Code(c),
            Owned::Int(i) => Item::Int(*i),
            Owned::Other => Item::Other,
        }
    }
}

/// The number of operands above the topmost mark; `unmatchedmark` without
/// one (gs's `counttomark`, its first step). Charged by [`block_items`].
fn mark_depth(it: &Interp) -> Result<usize, PsError> {
    it.operand_stack()
        .iter()
        .rev()
        .position(|o| matches!(o.value, Value::Mark))
        .ok_or(PsError::UnmatchedMark)
}

/// The `depth` operands above the mark, copied, with the walk and the copy
/// charged first; the stack is not changed.
fn block_items(it: &mut Interp, depth: usize) -> Result<Vec<Owned>, PsError> {
    let stack = it.operand_stack();
    let items = &stack[stack.len() - depth..];
    let bytes: usize = items
        .iter()
        .map(|o| match &o.value {
            Value::String(s) => s.len(),
            _ => 0,
        })
        .sum();
    // The walk to the mark, and one record (a lookup and its entry) a
    // group at most.
    it.poll_limits(1 + depth as u64 / 64)?;
    it.check_alloc(depth.saturating_mul(
        std::mem::size_of::<Owned>()
            + std::mem::size_of::<cmap::Lookup>()
            + 2 * cmap::MAX_CODE_SIZE
            + 2,
    ))?;
    it.charge_copy(bytes)?;
    let stack = it.operand_stack();
    let items: Vec<Owned> = stack[stack.len() - depth..]
        .iter()
        .map(|o| match &o.value {
            Value::String(s) => Owned::Code(s.to_vec()),
            Value::Integer(i) => Owned::Int(*i),
            _ => Owned::Other,
        })
        .collect();
    it.look_before_publish(depth)?;
    Ok(items)
}

/// Drop the block and its mark from the stack: the call has succeeded.
fn drop_block(it: &mut Interp, depth: usize) {
    let len = it.ostack.len();
    it.ostack.truncate(len - depth - 1);
}

/// mark code_lo code_hi ... endcodespacerange -
fn endcodespacerange(it: &mut Interp) -> Result<(), PsError> {
    let depth = mark_depth(it)?;
    let d = open_code_map(it)?;
    let owned = block_items(it, depth)?;
    let items: Vec<Item<'_>> = owned.iter().map(Owned::item).collect();
    let (ranges, defect) = cmap::codespace(&items);
    charge_edit(it, &d, 0)?;
    edit_code_map(it, &d, |m| m.add_codespace(ranges, defect));
    drop_block(it, depth);
    Ok(())
}

/// The body of the four mapping `end...` calls.
fn end_mapping(it: &mut Interp, target: Target, ranges: bool) -> Result<(), PsError> {
    let depth = mark_depth(it)?;
    let d = open_code_map(it)?;
    // gs reads a code's bytes here (a code space range only at
    // `defineresource`): a `noaccess` one is `invalidaccess`.
    let stack = it.operand_stack();
    if stack[stack.len() - depth..].iter().any(|o| o.noaccess) {
        return Err(PsError::InvalidAccess);
    }
    // A record carries `.FontIndex`: looked up when there is one to make.
    let font = if depth >= if ranges { 3 } else { 2 } {
        current_font(it)?
    } else {
        cmap::Font::DEFAULT
    };
    let owned = block_items(it, depth)?;
    let items: Vec<Item<'_>> = owned.iter().map(Owned::item).collect();
    // The groups were charged with the walk to the mark: the loop reads the
    // clock every 1024.
    let mut groups = 0u64;
    let (records, defect) = cmap::records(&items, ranges, ValueKind::Cid, font, &mut || {
        groups += 1;
        if groups.is_multiple_of(1024) {
            it.poll_limits(0)
        } else {
            Ok(())
        }
    })?;
    charge_edit(it, &d, 0)?;
    edit_code_map(it, &d, |m| m.add_records(target, records, defect));
    drop_block(it, depth);
    Ok(())
}

/// How an operand of a bf call is read.
enum BfCode {
    Str(Vec<u8>),
    Denied,
    Other,
}

enum BfVal {
    One(cmap::Dst),
    List(Vec<cmap::Dst>),
}

/// One group of a bf call, copied off the stack.
struct BfOwned {
    lo: BfCode,
    hi: BfCode,
    eq: bool,
    value: BfVal,
}

fn bf_code(o: &Object) -> BfCode {
    match &o.value {
        Value::String(_) if o.noaccess => BfCode::Denied,
        // alloc-checked: `end_bf` charged the code strings' bytes (`charge_copy`) first.
        Value::String(s) => BfCode::Str(s.to_vec()),
        _ => BfCode::Other,
    }
}

fn bf_view(c: &BfCode) -> cmap::Code<'_> {
    match c {
        BfCode::Str(b) => cmap::Code::Str(b),
        BfCode::Denied => cmap::Code::Denied,
        BfCode::Other => cmap::Code::Other,
    }
}

fn bf_dst(o: &Object) -> cmap::Dst {
    use cmap::Dst;
    match &o.value {
        Value::Name(_) => Dst::Name,
        Value::String(_) if o.noaccess => Dst::Denied,
        Value::String(s) => Dst::Chars(s.len()),
        Value::Array(a) => Dst::Array(a.len()),
        Value::Dict(d) => Dst::Dict(d.borrow().len()),
        _ => Dst::Other,
    }
}

/// The body of `endbfchar` (`ranges` false: `code value` pairs) and
/// `endbfrange` (`lo hi value` triples; an array value gives each code
/// its own destination, so one operand can make many records).
fn end_bf(it: &mut Interp, ranges: bool) -> Result<(), PsError> {
    let depth = mark_depth(it)?;
    let d = open_code_map(it)?;
    let width = if ranges { 3 } else { 2 };
    let stack = it.operand_stack();
    let items = &stack[stack.len() - depth..];
    // Records to make: a group a record, an array value a record an element.
    let mut records = 0usize;
    let mut code_bytes = 0usize;
    for g in items.chunks_exact(width) {
        let (codes, value) = g.split_at(width - 1);
        records += match &value[0].value {
            Value::Array(a) if ranges => a.len(),
            _ => 1,
        };
        for c in codes {
            if let Value::String(s) = &c.value {
                code_bytes += s.len();
            }
        }
    }
    // A record carries `.FontIndex`: looked up when there is one to make.
    let font = if records > 0 {
        current_font(it)?
    } else {
        cmap::Font::DEFAULT
    };
    // The walk to the mark and one copy of a group, and a record (a lookup
    // and its entry) for each of the records made.
    it.poll_limits(1 + (depth as u64 + records as u64) / 64)?;
    it.check_alloc(
        depth
            .saturating_mul(std::mem::size_of::<BfOwned>())
            .saturating_add(records.saturating_mul(
                std::mem::size_of::<cmap::Dst>()
                    + std::mem::size_of::<cmap::Lookup>()
                    + 2 * cmap::MAX_CODE_SIZE
                    + 2,
            )),
    )?;
    it.charge_copy(code_bytes)?;
    let stack = it.operand_stack();
    let items = &stack[stack.len() - depth..];
    let owned: Vec<BfOwned> = items
        .chunks_exact(width)
        .map(|g| {
            let (lo, hi, value) = if ranges {
                (&g[0], &g[1], &g[2])
            } else {
                (&g[0], &g[0], &g[1])
            };
            let value = match &value.value {
                Value::Array(a) if ranges => BfVal::List(
                    (0..a.len())
                        .filter_map(|i| a.get(i))
                        .map(|e| bf_dst(&e))
                        .collect(),
                ),
                _ => BfVal::One(bf_dst(value)),
            };
            BfOwned {
                lo: bf_code(lo),
                hi: bf_code(hi),
                eq: !ranges || crate::ops::logic::objects_equal(lo, hi),
                value,
            }
        })
        .collect();
    it.look_before_publish(depth + records)?;
    let groups: Vec<cmap::BfGroup<'_>> = owned
        .iter()
        .map(|g| cmap::BfGroup {
            lo: bf_view(&g.lo),
            hi: bf_view(&g.hi),
            eq: g.eq,
            value: match &g.value {
                BfVal::One(d) => cmap::BfValue::One(*d),
                BfVal::List(l) => cmap::BfValue::List(l),
            },
        })
        .collect();
    // The records were charged with the walk to the mark: the loop reads the
    // clock every 1024.
    let mut made = 0u64;
    let (recs, defect) = cmap::bf_records(&groups, depth % width != 0, font, &mut || {
        made += 1;
        if made.is_multiple_of(1024) {
            it.poll_limits(0)
        } else {
            Ok(())
        }
    })?;
    charge_edit(it, &d, 0)?;
    edit_code_map(it, &d, |m| m.add_records(Target::Cid, recs, defect));
    drop_block(it, depth);
    Ok(())
}

/// mark code string_or_name ... endbfchar -
fn endbfchar(it: &mut Interp) -> Result<(), PsError> {
    end_bf(it, false)
}

/// mark lo hi string_or_name_or_array ... endbfrange -
fn endbfrange(it: &mut Interp) -> Result<(), PsError> {
    end_bf(it, true)
}

/// mark code_lo code_hi cid ... endcidrange -
fn endcidrange(it: &mut Interp) -> Result<(), PsError> {
    end_mapping(it, Target::Cid, true)
}

/// mark code cid ... endcidchar -
fn endcidchar(it: &mut Interp) -> Result<(), PsError> {
    end_mapping(it, Target::Cid, false)
}

/// mark code_lo code_hi cid ... endnotdefrange -
fn endnotdefrange(it: &mut Interp) -> Result<(), PsError> {
    end_mapping(it, Target::Notdef, true)
}

/// mark code cid ... endnotdefchar -
fn endnotdefchar(it: &mut Interp) -> Result<(), PsError> {
    end_mapping(it, Target::Notdef, false)
}

// --- the CMap category's DefineResource ---------------------------------

/// gs's `dict_int_param`: absent is `default` (`undefined` if that is out of
/// range), an integer or an integral real in `min..=max`, else `rangecheck`
/// (`typecheck` for any other type).
fn int_param(d: &Dict, key: &str, min: i64, max: i64, default: i64) -> Result<(), PsError> {
    let v = match d.get(key).map(|o| o.value) {
        None => {
            return if (min..=max).contains(&default) {
                Ok(())
            } else {
                Err(PsError::Undefined(key.to_string()))
            };
        }
        Some(Value::Integer(i)) => i,
        Some(Value::Real(r)) => {
            if r < min as f64 || r > max as f64 || r.fract() != 0.0 {
                return Err(PsError::Rangecheck);
            }
            r as i64
        }
        Some(_) => return Err(PsError::Typecheck),
    };
    if (min..=max).contains(&v) {
        Ok(())
    } else {
        Err(PsError::Rangecheck)
    }
}

/// gs's `cid_system_info_param` for one element of `CIDSystemInfo`.
fn check_system_info(o: &Object) -> Result<(), PsError> {
    let Value::Dict(d) = &o.value else {
        return match o.value {
            Value::Null => Ok(()),
            _ => Err(PsError::Typecheck),
        };
    };
    let d = d.borrow();
    let (Some(registry), Some(ordering)) = (d.get("Registry"), d.get("Ordering")) else {
        return Err(PsError::Rangecheck);
    };
    if !matches!(registry.value, Value::String(_)) || !matches!(ordering.value, Value::String(_)) {
        return Err(PsError::Typecheck);
    }
    int_param(&d, "Supplement", 0, i64::from(i32::MAX), -1)
}

/// gs's `dict_uid_param`: an `XUID` is a non-empty array of integers, else
/// a `UniqueID` is an integer from 0 to 0xffffff.
fn check_uid(it: &mut Interp, d: &Dict) -> Result<(), PsError> {
    if let Some(xuid) = d.get("XUID") {
        let Value::Array(a) = &xuid.value else {
            return Err(PsError::Typecheck);
        };
        if a.is_empty() {
            return Err(PsError::Rangecheck);
        }
        // The scan: a step per 64 elements, and the clock every 4096.
        it.poll_limits(a.len() as u64 / 64)?;
        for i in 0..a.len() {
            if i % 4096 == 4095 {
                it.poll_limits(0)?;
            }
            if !matches!(a.get(i).map(|o| o.value), Some(Value::Integer(_))) {
                return Err(PsError::Typecheck);
            }
        }
        return Ok(());
    }
    match d.get("UniqueID").map(|o| o.value) {
        None => Ok(()),
        Some(Value::Integer(i)) if (0..=0xff_ffff).contains(&i) => Ok(()),
        Some(Value::Integer(_)) => Err(PsError::Rangecheck),
        Some(_) => Err(PsError::Typecheck),
    }
}

/// `.buildcmap`'s checks of a CMap dictionary, in gs's order, with
/// `name` and `info` standing for the `CMapName` and `CIDSystemInfo` the
/// define is about to supply.
fn check_build(it: &mut Interp, d: &Dict, name: &Object, info: &Object) -> Result<(), PsError> {
    if !matches!(name.value, Value::Name(_)) {
        return Err(PsError::Typecheck);
    }
    let infos: Vec<Object> = match &info.value {
        Value::Dict(_) => vec![info.clone()],
        Value::Array(a) => {
            it.charge_slots(a.len())?;
            (0..a.len()).filter_map(|i| a.get(i)).collect()
        }
        _ => return Err(PsError::Typecheck),
    };
    int_param(d, "CMapType", 0, 1, 0)?;
    if let Some(v) = d.get("CMapVersion")
        && !matches!(v.value, Value::Integer(_) | Value::Real(_))
    {
        return Err(PsError::Typecheck);
    }
    check_uid(it, d)?;
    int_param(d, "WMode", 0, 1, 0)?;
    if let Some(v) = d.get("UIDOffset")
        && !matches!(v.value, Value::Integer(_))
    {
        return Err(PsError::Typecheck);
    }
    for (n, o) in infos.iter().enumerate() {
        if n % 4096 == 4095 {
            it.poll_limits(64)?;
        }
        check_system_info(o)?;
    }
    Ok(())
}

/// The CMap category's `DefineResource` before the generic one (gs's
/// `gs_cmap.ps`): a dictionary with no `CMapName` gets the key, one with no
/// `CIDSystemInfo` gets `[null]`, and an unbuilt `CodeMap` (one `begincmap`
/// made, gs's `null`) is checked as `.buildcmap` checks it and built.
/// Everything is checked, and every copy charged, before the dictionary is
/// changed.
pub(crate) fn prepare_cmap(
    it: &mut Interp,
    key: &Object,
    instance: &Object,
) -> Result<Object, PsError> {
    let Value::Dict(d) = &instance.value else {
        return Err(PsError::Typecheck);
    };
    // What `.buildcmap` would say of the maps, read without holding the map.
    let (name, info, build) = {
        let b = d.borrow();
        let build = match b.get("CodeMap").map(|o| o.value) {
            Some(Value::CMap(m)) if !m.is_built() => Some(m.check()),
            // A `null` `CodeMap` is built from a `.CodeMapData` pscat does
            // not keep: gs refuses one that has none.
            Some(Value::Null) => return Err(PsError::Rangecheck),
            _ => None,
        };
        (b.get("CMapName"), b.get("CIDSystemInfo"), build)
    };
    let fill_name = name.is_none();
    let fill_info = info.is_none();
    let name = name.unwrap_or_else(|| key.clone());
    let info = info.unwrap_or_else(|| Object::array(vec![Object::lit(Value::Null)]));
    if let Some(maps) = build {
        // Read in place: the checks charge the interpreter, never touch `d`.
        let b = d.borrow();
        check_build(it, &b, &name, &info)?;
        drop(b);
        if let Err(cmap::BuildError(defect)) = maps {
            return Err(defect.error());
        }
    }
    if !fill_name && !fill_info && build.is_none() {
        return Ok(instance.clone());
    }
    if it.is_systemdict(d) {
        // gs fills in (and defines) a copy of a dictionary it cannot write.
        // systemdict holds no `CodeMap`, so there is nothing to build.
        let len = d.borrow().len();
        it.charge_slots(len.saturating_mul(2))?;
        it.poll_limits(0)?;
        let mut copy = d.borrow().clone();
        if fill_name {
            copy.put("CMapName".into(), name);
        }
        if fill_info {
            copy.put("CIDSystemInfo".into(), info);
        }
        return Ok(Object::lit(Value::Dict(Rc::new(RefCell::new(copy)))));
    }
    charge_edit(it, d, 0)?;
    it.journal_dict(d);
    {
        let mut b = d.borrow_mut();
        if fill_name {
            b.put("CMapName".into(), name);
        }
        if fill_info {
            b.put("CIDSystemInfo".into(), info);
        }
    }
    if build.is_some() {
        edit_code_map(it, d, CMap::set_built);
    }
    Ok(instance.clone())
}
