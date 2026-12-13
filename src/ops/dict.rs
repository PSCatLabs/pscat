//! Dictionary and definition operators, plus `bind`.

use std::cell::RefCell;
use std::rc::Rc;

use crate::error::PsError;
use crate::interp::Interp;
use crate::object::{Dict, Object, PsArray, Value};

pub fn install(dict: &mut Dict) {
    use super::op;
    op(dict, "def", def);
    op(dict, "dict", make_dict);
    op(dict, "begin", begin);
    op(dict, "end", end);
    op(dict, "load", load);
    op(dict, "bind", bind);
    op(dict, "known", known);
    op(dict, "where", where_op);
    op(dict, "store", store);
    op(dict, "undef", undef);
    op(dict, "currentdict", currentdict);
    op(dict, "countdictstack", countdictstack);
    op(dict, "dictstack", dictstack);
    op(dict, "cleardictstack", cleardictstack);
    op(dict, "maxlength", maxlength);
    op(dict, ">>", dict_from_mark);
    // `<<` is just a mark, installed as a constant in ops::install_all.
}

/// `key value def`: any non-null key, per the PLRM (`put` has always taken
/// the same keys). Names -- by far the common case -- go straight to the
/// interned-id path; every other key (integer, real, boolean, string, ...)
/// takes the out-of-line general path in `Interp::define_key` so it adds no
/// work to the hot one (#323).
fn def(it: &mut Interp) -> Result<(), PsError> {
    // `systemdict begin ... def` writes to a read-only dictionary (#1337):
    // the slow path pops through the ledger and raises invalidaccess.
    let to_system = it.def_targets_systemdict();
    // `/name value def` cannot fail: its operands skip the ledger (#1047).
    if !to_system
        && let [.., key, _] = it.ostack.as_slice()
        && matches!(key.value, Value::Name(_))
        && let (Some(value), Some(key)) = (it.pop_settled(), it.pop_settled())
        && let Value::Name(n) = &key.value
    {
        it.define_name(n, value);
        return Ok(());
    }
    let value = it.pop()?;
    let key = it.pop()?;
    if to_system {
        return Err(it.refuse_system_write(Some((&key, &value))));
    }
    if let Value::Name(n) = &key.value {
        it.define_name(n, value);
        return Ok(());
    }
    it.define_key(&key, value)
}

fn make_dict(it: &mut Interp) -> Result<(), PsError> {
    let capacity = it.pop_int()?;
    if capacity < 0 {
        return Err(PsError::Rangecheck);
    }
    // Capacity is a Level 1 fiction we don't enforce; Level 2 made
    // dictionaries grow automatically anyway.
    it.push(Object::lit(Value::Dict(Rc::new(RefCell::new(Dict::new())))));
    Ok(())
}

fn pop_dict_operand(it: &mut Interp) -> Result<Rc<RefCell<Dict>>, PsError> {
    match &it.pop()?.value {
        Value::Dict(d) => Ok(d.clone()),
        _ => Err(PsError::Typecheck),
    }
}

fn begin(it: &mut Interp) -> Result<(), PsError> {
    // A refused `begin` puts its operand back: the operand ledger does it
    // for an operator that fails after `pop` (#1047).
    let d = pop_dict_operand(it)?;
    it.push_dict_checked(d)
}

fn end(it: &mut Interp) -> Result<(), PsError> {
    it.pop_dict()
}

fn load(it: &mut Interp) -> Result<(), PsError> {
    let key = it.pop()?;
    let found = match &key.value {
        Value::Name(n) => it.load_id(n.id()),
        _ => it.load_key(&key)?,
    };
    let obj = found.ok_or_else(|| PsError::Undefined(key.text()))?;
    it.push(obj);
    Ok(())
}

fn known(it: &mut Interp) -> Result<(), PsError> {
    // A dictionary and a name cannot fail: no ledger (#1047).
    if let [.., d, key] = it.operand_stack()
        && let (Value::Dict(d), Value::Name(n)) = (&d.value, &key.value)
    {
        let found = d.borrow().get_id_ref(n.id()).is_some();
        it.replace_top2(Value::Boolean(found));
        return Ok(());
    }
    let key = it.pop()?;
    let d = pop_dict_operand(it)?;
    let found = d.borrow().known(&key)?;
    it.push(Object::bool(found));
    Ok(())
}

/// key where -> dict true (topmost defining dict) | false
fn where_op(it: &mut Interp) -> Result<(), PsError> {
    let key = it.pop()?;
    match it.find_defining_dict(&key)? {
        Some(d) => {
            it.push(Object::lit(Value::Dict(d)));
            it.push(Object::bool(true));
        }
        None => it.push(Object::bool(false)),
    }
    Ok(())
}

/// key value store: replace in the topmost dict that defines key, else
/// define in the current dict.
fn store(it: &mut Interp) -> Result<(), PsError> {
    let value = it.pop()?;
    let key = it.pop()?;
    let d = match it.find_defining_dict(&key)? {
        Some(d) => d,
        None => it.current_dict(),
    };
    it.note_store_shadow(&key, &value, &d);
    if it.is_systemdict(&d) {
        return Err(it.refuse_system_write(Some((&key, &value))));
    }
    it.journal_dict(&d);
    d.borrow_mut().put_obj(&key, value)?;
    Ok(())
}

fn undef(it: &mut Interp) -> Result<(), PsError> {
    let key = it.pop()?;
    let d = pop_dict_operand(it)?;
    if it.is_systemdict(&d) {
        return Err(it.refuse_system_write(None));
    }
    it.journal_dict(&d);
    d.borrow_mut().undef(&key)
}

fn currentdict(it: &mut Interp) -> Result<(), PsError> {
    let d = it.current_dict();
    it.push(Object::lit(Value::Dict(d)));
    Ok(())
}

fn countdictstack(it: &mut Interp) -> Result<(), PsError> {
    it.push(Object::int(it.dict_stack_len() as i64));
    Ok(())
}

/// `array dictstack subarray` (#1468): the dictionary stack, bottom first
/// (systemdict, globaldict, userdict, then what `begin` pushed), in the
/// first slots of `array`. The stack has no depth limit, so the entries
/// (and the journal's copy of the array inside a `save`) are charged before
/// anything is written: a refusal or a stop leaves the array as it was.
fn dictstack(it: &mut Interp) -> Result<(), PsError> {
    use super::control::{check_room, preflight_write, push_filled, stack_copy_target};
    let (a, target) = stack_copy_target(it)?;
    let entries = it.dict_stack_len();
    check_room(&target, &a, entries)?;
    preflight_write(it, &a, 0, entries)?;
    it.pop_settled();
    it.journal_array(&a);
    it.forget_positions(&a);
    for (i, d) in it.dict_stack().iter().enumerate() {
        a.put(i, Object::lit(Value::Dict(d.clone())))?;
    }
    push_filled(it, &a, target, entries)
}

fn cleardictstack(it: &mut Interp) -> Result<(), PsError> {
    it.clear_dict_stack();
    Ok(())
}

fn maxlength(it: &mut Interp) -> Result<(), PsError> {
    let d = pop_dict_operand(it)?;
    // Level 2: dictionaries grow, so maxlength just reports capacity
    // "at least current length"; length + slack matches Ghostscript's
    // spirit without modeling capacity.
    let n = d.borrow().len() as i64;
    it.push(Object::int(n.max(1)));
    Ok(())
}

/// `>>`: collect key/value pairs down to the mark into a new dict.
///
/// A key that appears more than once keeps its FIRST value. The PLRM's
/// equivalent code for `>>` (`counttomark 2 idiv dup dict begin {def}
/// repeat pop currentdict end`) pops the pairs from the top of the stack,
/// so it defines the last pair first and the first pair last, and Ghostscript
/// agrees (#1727). Keys that compare equal count as repeats (`1` and `1.0`,
/// `/n` and `(n)`), as in `known`; the key object read back by `forall` is
/// the last repeat's, with the first value, as in gs. Only this constructor
/// works this way: `put` and `def` still replace.
fn dict_from_mark(it: &mut Interp) -> Result<(), PsError> {
    let mut items = Vec::new();
    loop {
        let obj = it.pop().map_err(|_| PsError::UnmatchedMark)?;
        if matches!(obj.value, Value::Mark) {
            break;
        }
        items.push(obj);
    }
    if items.len() % 2 != 0 {
        return Err(PsError::Rangecheck);
    }
    let mut d = Dict::new();
    // `items` holds the operands top-of-stack-first, so popping walks
    // them in original order: key, value, key, value, ...
    while let (Some(key), Some(value)) = (items.pop(), items.pop()) {
        match d.get_obj(&key)? {
            None => d.put_obj(&key, value)?,
            // Keep the first value under the LAST repeat's key object, as gs
            // does (`<< 1 /a 1.0 /b >>` reads back the key `1.0`).
            Some(first) => d.put_obj(&key, first)?,
        }
    }
    it.push(Object::lit(Value::Dict(Rc::new(RefCell::new(d)))));
    Ok(())
}

fn bind(it: &mut Interp) -> Result<(), PsError> {
    let obj = it.pop()?;
    match (&obj.value, obj.executable) {
        (Value::Array(body), true) => {
            // A read-only procedure is left alone, names and all (as in
            // Ghostscript, which still binds a packed one). The procedure itself stays as
            // writable as it was: only the nested procedures `bind`
            // walks into are made read-only (#1189).
            if !obj.is_readonly() || obj.packed {
                // Under limits, `bind` walks the procedure (looking names up,
                // charged as it goes) without changing it, collecting what it
                // would change; then asks the limits for the journal's
                // copies; then makes the changes, which is quick and is not
                // stopped. A limit stops it before it has changed anything,
                // never with the procedure half bound (#1524), as gs's `bind`
                // is never stopped half way.
                if it.limits_set() {
                    let mut plan = BindWalk {
                        plan: Some(Vec::new()),
                        ..BindWalk::default()
                    };
                    bind_proc(it, body, 0, &mut plan)?;
                    it.check_alloc(
                        plan.journal_slots
                            .saturating_mul(std::mem::size_of::<Object>()),
                    )?;
                    it.poll_limits((plan.journal_slots / 64) as u64)?;
                    for (array, i, edit) in plan.plan.unwrap_or_default() {
                        it.journal_array(&array);
                        if let Some(mut el) = array.get(i) {
                            match edit {
                                Some(resolved) => el = resolved,
                                None => el.readonly = true,
                            }
                            array.put(i, el)?;
                        }
                    }
                } else {
                    bind_proc(it, body, 0, &mut BindWalk::default())?;
                }
            }
            it.push(obj);
            Ok(())
        }
        _ => Err(PsError::Typecheck),
    }
}

/// Units of work (`BindWalk::walked`) `bind` does between looks at the
/// limits (#1176).
const BIND_POLL: usize = 1 << 16;

/// One `bind` call's walk (#1176). `seen` is each procedure view already
/// bound, with the shallowest depth it was reached at: a procedure two
/// others share, or one that contains itself, is bound once instead of
/// once per path to it, which made `bind` exponential (a cycle of two
/// references walked 2^100 views). Binding is idempotent while the walk
/// runs (the dictionary stack does not change), so skipping a view seen at
/// the same or a shallower depth binds exactly what walking it again would.
#[derive(Default)]
struct BindWalk {
    seen: std::collections::HashMap<(usize, usize, usize), usize>,
    /// The slots (storage address, index) this walk made read-only. A slot
    /// that is read-only is not entered, unless it is one of these: the walk
    /// set the flag itself, and may meet the slot again from a shallower
    /// depth after a visit that stopped at the depth limit without
    /// recording the procedure in `seen` (#1189).
    restricted: std::collections::HashSet<(usize, usize)>,
    /// Work (elements, and dictionaries searched for names) since the last
    /// look at the limits.
    walked: usize,
    /// A planning walk (under limits): nothing is journalled or changed;
    /// each change is listed instead, as (procedure view, index in it, the
    /// operator a name resolves to, or `None` to make a nested procedure's
    /// slot read-only).
    plan: Option<Vec<(PsArray, usize, Option<Object>)>>,
    /// The journal slots the changes will copy (each backing store once).
    journal_slots: usize,
    journalled: std::collections::HashSet<usize>,
}

/// Replace executable names that currently resolve to operators with the
/// operators themselves, recursing into nested procedures — the classic
/// "immune to later redefinition, and faster" transform.
fn bind_proc(
    it: &mut Interp,
    body: &PsArray,
    depth: usize,
    walk: &mut BindWalk,
) -> Result<(), PsError> {
    if depth > 100 {
        return Ok(());
    }
    match walk.seen.entry(body.identity()) {
        std::collections::hash_map::Entry::Occupied(mut e) => {
            if *e.get() <= depth {
                return Ok(());
            }
            e.insert(depth);
        }
        std::collections::hash_map::Entry::Vacant(e) => {
            e.insert(depth);
        }
    }
    // bind mutates VM contents like any put — journaled so restore
    // un-binds, matching Adobe's VM semantics.
    if walk.plan.is_some() {
        // The list may take an entry per element, in a vector that holds its
        // old buffer and its new one while it grows: asked of the memory cap
        // before the walk adds to it (#1524).
        it.check_alloc(
            body.len()
                .saturating_mul(3 * std::mem::size_of::<(PsArray, usize, Option<Object>)>()),
        )?;
        if walk.journalled.insert(body.identity().0) {
            walk.journal_slots = walk
                .journal_slots
                .saturating_add(it.array_snapshot_slots(body));
        }
    } else {
        it.journal_array(body);
    }
    let mut nested: Vec<PsArray> = Vec::new();
    // Distinct views can still overlap (every suffix of one array), and each
    // name is looked up through the whole dictionary stack, so the walk is
    // not linear in the VM in every case. It looks at the limits as it goes:
    // an element is one unit of work and a lookup one more per dictionary on
    // the stack, a step per 1024 units, as a file read is charged per KiB. A
    // limit stops the walk where it is (the elements after it are skipped).
    let lookup = 1 + it.dict_stack_len();
    let mut stopped: Option<PsError> = None;
    let (storage, first, _) = body.identity();
    let mut slot = first;
    // for_each_mut declines (harmlessly) if the storage is already
    // borrowed — the self-referential case.
    body.for_each_mut(|el| {
        let here = (storage, slot);
        let index = slot - first;
        slot += 1;
        if stopped.is_some() {
            return;
        }
        walk.walked += 1;
        match (&el.value, el.executable) {
            // The planning walk: what the binding walk below does, listed.
            // A slot it would make read-only is left writable, so a second
            // visit enters it as the binding walk's `restricted` lets it.
            (Value::Name(n), true) if walk.plan.is_some() => {
                walk.walked += lookup;
                if let Some(resolved) = it.load_id(n.id())
                    && resolved.executable
                    && matches!(resolved.value, Value::Operator(_))
                    && let Some(plan) = walk.plan.as_mut()
                {
                    plan.push((body.clone(), index, Some(resolved)));
                }
            }
            (Value::Array(inner), true) if walk.plan.is_some() => {
                if !el.readonly || el.packed {
                    nested.push(inner.clone());
                    if !el.readonly
                        && let Some(plan) = walk.plan.as_mut()
                    {
                        plan.push((body.clone(), index, None));
                    }
                }
            }
            (Value::Name(n), true) => {
                walk.walked += lookup;
                // By interned id, as name execution looks it up: through
                // `&str` every dictionary on the stack re-hashed the text,
                // so one 8 MB name under 2,000 dictionaries took seconds
                // between two looks at the limits (#1188).
                if let Some(resolved) = it.load_id(n.id())
                    && resolved.executable
                    && matches!(resolved.value, Value::Operator(_))
                {
                    *el = resolved;
                }
            }
            // A nested procedure is made read-only through this slot, and
            // bound, unless the slot already was read-only: `bind` does not
            // enter those (#1189), except a packed array, which gs binds
            // although it is read-only. A slot this walk restricted itself is
            // entered again (the `seen` check decides if it needs a second
            // look).
            (Value::Array(inner), true)
                if !el.readonly || el.packed || walk.restricted.contains(&here) =>
            {
                nested.push(inner.clone());
                if !el.readonly {
                    walk.restricted.insert(here);
                }
                el.readonly = true;
            }
            _ => {}
        }
        if walk.walked >= BIND_POLL {
            if let Err(e) = it.poll_limits((walk.walked / 1024) as u64) {
                stopped = Some(e);
            }
            walk.walked %= 1024;
        }
    });
    if let Some(e) = stopped {
        return Err(e);
    }
    for inner in nested {
        bind_proc(it, &inner, depth + 1, walk)?;
    }
    Ok(())
}
