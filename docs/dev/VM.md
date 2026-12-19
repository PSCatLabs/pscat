# VM.md — save/restore design (Stage 8 task 1)

Written 2026-07-16, before implementation, per the task's
[opus+review] tag. This is the feature flagged since Stage 1 as the
one that could reach into the object model; the framing lives in
`docs/dev/ARCHITECTURE.md` ("Known-hard things"). Everything here was pinned
against gs first (snippets below) and the PLRM second.

## What the feature actually is

`save` captures the state of composite-object *contents* in VM and
the graphics state; `restore` rolls both back. The stacks themselves
are **not** restored — only checked (see deviations). Two facts
discovered by pinning that shape the whole design:

1. **Strings are exempt.** PLRM 3rd ed. §3.7.3.2 resets "all
   composite objects *except strings*", and gs agrees:
   `/s (abc) def save s 0 88 put restore s ==` → `(Xbc)`.
   This removes the scariest part of the mutation audit — the string
   write paths (`readstring`, `cvs`, `putinterval` on buffers, Type 1
   `RD`) need no interception at all.
2. **Arrays and dicts do roll back**, including entries `def`d after
   the save (`/s2 save def s1 restore` then `s2` → `undefined` in gs,
   because userdict itself rolled back).

## The decision: object-granularity copy-on-write journaling

Three candidate designs, judged against this codebase:

- **Deep VM snapshot at save** — walk everything reachable from the
  dict stack and copy it. Rejected: needs an identity map to handle
  cycles (systemdict references itself by design), copies large font
  dicts (hundreds of charstrings) on every save, and costs O(VM) even
  for a save/restore pair that touches three objects.
- **Per-slot undo journal** — log `(target, index, old value)` for
  every mutation. Rejected: a loop that `put`s 100k times into one
  array inside a save context grows a 100k-entry journal for what is
  one object's rollback; the log is unbounded relative to VM size.
- **Object-granularity COW journal** — while at least one save is
  live, the *first* mutation of a given array storage or dict at the
  current save level snapshots that whole object's contents into the
  journal; later mutations of the same object at the same level are
  free. Chosen: journal size is bounded by (objects touched ×
  save depth), zero overhead when no save is live (the common path —
  the Stage 8 perf yardstick stays honest), no cycle problems
  (snapshots are shallow clones; `Object` clones are `Rc` handle
  copies).

### Data model (`src/interp.rs`)

```rust
enum JEntry {
    Array { data: Rc<RefCell<Vec<Object>>>, old: Vec<Object> },
    Dict  { dict: Rc<RefCell<Dict>>,        old: Dict },
}
struct SaveRecord {
    handle: Rc<SaveHandle>,   // the savetype object points here
    journal_mark: usize,      // journal length at save time
    seen: HashSet<usize>,     // storage ptrs already snapshotted at this level
    gfx_depth: usize,         // gsave-stack depth at save time
    gfx_state: Box<GraphicsState>, // the save-time graphics state
}
// on Interp:
journal: Vec<JEntry>,
save_stack: Vec<SaveRecord>,
```

`SaveHandle` is `{ valid: Cell<bool> }` behind an `Rc`; the operand
object is a new `Value::Save(Rc<SaveHandle>)` variant (`savetype`,
prints as `-save-`, `eq` by `Rc::ptr_eq`). This is the object-model
touch the task was flagged for — one variant, no change to existing
representations.

Snapshots capture the **whole backing store** (`Vec<Object>` /
`Dict`), not the view window: array views share storage, so restoring
the store restores every view onto it. The `seen` key is the storage
pointer; ABA reuse is impossible because the journal entry itself
keeps the `Rc` alive.

### Write barriers

`Interp::journal_array(&PsArray)` / `journal_dict(&Rc<RefCell<Dict>>)`
called *before* mutating, from every operator that writes program-
visible array/dict contents: `def`, `put`, `putinterval`, `astore`,
`copy` (array/dict destinations), `undef`, `store`, the matrix
operators that fill a matrix operand (`currentmatrix`,
`identmatrix`, `defaultmatrix`, `invertmatrix`, `concatmatrix`,
matrix-form `transform` variants), and `definefont`'s FID write.
Both helpers are a no-op when `save_stack` is empty. Interpreter-
internal writes to `$error` are journaled too (they're VM dicts);
`errordict` likewise.

**Containers made after the save (#1762).** Each array store and dict
carries the VM epoch it was made in (`born`, from a process-wide counter
that every `save` bumps), and each `SaveRecord` the epoch it opened. A
container born at or after the innermost save's epoch is not journaled at
all: a restore of that save leaves it unreachable in gs (or global, and so
never rolled back), so a copy of it only cost memory. Interpreter-held
tables made on first use outlive every save, so they are stamped 0: the
local resource-category tables are made with `Dict::new_held()`, and the
built-in resource layers and the default CRD are passed through
`object::hold` when made. Pinned:
`true setglobal save globaldict /g [1 2 3] put g 0 99 put restore g ==` →
`[99 2 3]` in gs and now in pscat.

Nested saves: only the **top** record's `seen` gates logging — an
object mutated at an outer level and again after an inner save gets
one entry per level, each holding that level's pre-state. Inner
restore truncates to the inner mark; the outer entry survives.

### restore

1. Pop the operand; must be `Value::Save` whose handle is still
   valid **and** still present in `save_stack` — else
   `invalidrestore`.
2. Invalidate every newer record's handle (restoring an outer save
   discards inner ones; a later `restore` on those → `invalidrestore`,
   per PLRM).
3. Undo the journal in reverse down to `journal_mark`:
   `*data.borrow_mut() = old` (self-referential contents are safe:
   displaced objects with remaining handles are skipped by `Object`'s
   iterative `Drop`).
4. Graphics: truncate the gsave stack to `gfx_depth` and reinstate
   `gfx_state` — i.e. `grestoreall` to the save point. This reuses the
   Type 3 glyph-context snapshot mechanism (`glyph_snapshot` /
   `restore_glyph_snapshot`) rather than pushing an implicit `gsave`:
   the boundary state lives in the record, not on the gsave stack, so
   the program's own unbalanced `grestore`s can't pop it. Pinned:
   `save gsave gsave 5 setlinewidth restore currentlinewidth` → `1.0`
   in gs.
5. Truncate `save_stack`.

`grestoreall` (new operator) restores the innermost save's boundary
state (which stays available for that save's restore). With no save
live it pops everything and brings back the job's initial graphics
state, as gs does (its job server wraps every program in an implicit
save whose boundary is that state); before #505 pscat stopped at the
oldest `gsave`'s copy. `grestore` with nothing to pop does the same
(see `notes/505-grestore-bottom-currentgray.md`).

### Releasing a save from the host (#1762)

`Interp::host_release(&save)` drops a save level without restoring it,
defined as "as if that save had never been taken". The level's journal
entries merge into the level below: an entry is kept (and its storage
pointer added to the lower `seen`) only if the lower level has no copy of
that container yet and the container existed when the lower save was taken;
with no level below, the entries are freed. Newer levels keep their entries,
their `journal_mark`s shifted down. The record's graphics boundary goes with
it, so `grestore`/`grestoreall` stop at the save below; the `VmMode` side
stack drops the level's entry and renumbers the ones above. gs has no such
operator, so the pin is against gs running the program without the save
(`tests/host_release_1762.rs`).

### vmstatus

`level used max` with `level = save_stack.len()` and fixed
`used/max = 1000000/16000000` — real byte accounting is meaningless
here; programs use `vmstatus` for the level or for "is there free
VM", and 15 MB of headroom answers the latter. Documented constant.

### currentglobal / setglobal

A flag, no second VM (#1146): `setglobal` stores it, `currentglobal` reads
it, `false` at start; a non-boolean is `typecheck` and leaves it alone.
`save` records the mode on a small side stack (`VmMode`, keyed by save
level) rather than in `SaveRecord`. `restore` follows gs, not the PLRM's
"reset to the saved value": afterwards the mode is global only if it is
global now AND was global at every save the restore discarded. `vmstatus`
and `gsave`/`grestore` are unaffected.

`globaldict` and `gcheck` (#1159): `globaldict` is a dictionary between systemdict
and userdict on the dictionary stack that `restore` never rolls back (`journal_dict` skips it, as
gs keeps it whichever mode the `save` was made in). `gcheck` is true for
simple objects, `systemdict` and `globaldict`, false for every other
composite; gs also says true for a composite made while the mode was global.

`scheck`, `GlobalFontDirectory` and `SharedFontDirectory` (#1469): `scheck` is `gcheck`
under its PLRM name (gs answers identically); `GlobalFontDirectory` and
`SharedFontDirectory` are one empty dictionary in systemdict that `gcheck` and `scheck`
report global. `statusdict`, `serverdict` and the dictionary `1183615869 internaldict`
returns are local dictionaries (rolled back by `restore`), off the dictionary stack, empty
but for `statusdict`'s device-query entries (#1596) and `serverdict`'s `exitserver`;
`Interp::plrm_dicts` holds them so `Drop` can empty them. Contents and deviations:
`notes/1469-statusdict-internaldict-scheck.md`, `notes/1596-statusdict-device-query.md`.

## Deliberate deviations (all safe under Rc)

- **No invalidrestore stack scan.** gs errors when the operand/dict/
  exec stacks hold composites created after the save
  (`save (x) exch restore` → invalidrestore; `save 3 dict begin
  restore` likewise). Detecting "created after" needs creation
  stamps on every composite; under `Rc` such objects simply remain
  valid and reachable, nothing dangles. Programs that would hit this
  error on Adobe run on here instead — the found-file philosophy
  (render, don't error). Recorded per-op in the module docs.
- **Files/fonts:** restore does not close files opened since the
  save, and does not undo `definefont` registry side effects beyond
  the font dict's own contents (the FID write *is* journaled).
- **`grestore` at a save boundary** stops there since #505, as the
  PLRM and gs say: it brings back the save's state without popping.
- **A post-save container that survives its restore** (through the
  operand, dictionary or execution stack, since there is no stack scan,
  or a host-held `Value`) keeps its changes since #1762: it is not journaled. gs raises `invalidrestore`
  there, so there is nothing to match.
- **Strings are exempt by spec**, not deviation — noted here because
  it surprises people (pinned: gs leaves `(Xbc)` mutated).
- save/restore inside an image data procedure is untested territory.
  Inside a Type 3 BuildChar the glyph machinery snapshots graphics state
  and opens a `gsave` level, as gs does (#500); `save` there is pinned
  in `tests/glyph_cliprestore.rs`.

## gs pins used above

```
/s (abc) def save s 0 88 put restore s ==        % (Xbc)  strings exempt
/a [1 2 3] def save a 0 99 put restore a ==      % [1 2 3]
/d 2 dict def save d /k 1 put restore d /k known == % false
save 5 setlinewidth restore currentlinewidth ==  % 1.0
save gsave gsave 5 setlinewidth restore currentlinewidth == % 1.0 (grestoreall)
/s1 save def /s2 save def s1 restore s2          % undefined (userdict rolled back)
save (newstring) exch restore                    % invalidrestore (we deviate)
save 3 dict begin restore                        % invalidrestore (we deviate)
save dup type ==                                 % savetype
save save restore restore                        % ok (LIFO)
vmstatus                                         % level used max (3 ints)
true setglobal save globaldict /g [1 2 3] put g 0 99 put restore g == % [99 2 3]
true setglobal save false setglobal restore currentglobal == % false (restore only lowers)
true setglobal save true setglobal restore currentglobal ==  % true
```
