## Release a save level from the host, and no journal copy of containers made after the save (issue #1762, 2026-12-19)

Requested by psanim (PSCatLabs/psanim#358): a stateful widget that runs for
hours keeps a ring of checkpoints as save levels and grew about 15 KB per
checkpoint, and about 1 MB/s when a step `put` into arrays it had just made.

**What was built.**

- `Interp::host_release(&save)` releases a save without restoring it: the
  level merges into the one below and every change made since is kept. The
  definition is "as if that save had never been taken": restoring any other
  save gives exactly the state it gives in a run without the released one,
  `vmstatus` reports one level fewer, `grestore`/`grestoreall` stop at the
  save below (the released save's graphics boundary goes with it), and the
  allocation mode a later restore leaves ignores the released save. The save
  is spent: a second release or a restore of it is `invalidrestore`. Any level
  can go, the oldest, the newest or one in between. The `clipsave` entries
  `save` cleared from its gsave level go back under the ones made since
  (agent review of PR #1838); when the next save was taken at the same level,
  they go under that save's snapshot instead, since its own `save` would have
  cleared them (round 2). Host bookkeeping like
  `host_save`: no steps, no clock, no interrupt, no name lookup.
- The merge (`Interp::do_release`) is one pass over the released level's
  journal entries. An entry is kept, and its container added to the lower
  level's `seen` set, only when the lower level has no copy of the container
  yet and the container existed when the lower save was taken. That is the
  journal a run without the save would have built. With no save below, the
  entries are freed. Newer levels' marks move down by the entries dropped.
- A container made after the innermost save is not copied into the journal.
  Each array store (`ArrayStore`, the `Rc` behind every view) and each `Dict`
  is stamped with the VM epoch it was made in (`object::vm_epoch`, an atomic
  counter `save` bumps), and each save record keeps the epoch it opened. In gs
  a restore makes such a local container unreachable (or the `invalidrestore`
  stack scan fires on it), and a global one is never rolled back, so its
  changes need no copy. The array stamp sits outside the `RefCell`, so a
  wholesale replacement of the elements cannot change it; `Dict::restore_contents`
  keeps a dict's stamp when the journal puts old contents back.
- Tables the interpreter itself holds and makes on first use must still roll
  back whenever they were made: the local resource-category instance tables
  (`Interp::resource_category`) are made with `Dict::new_held()`, stamped 0.
  Without that, a `defineresource` after a save survived the restore (gs:
  gone; pinned in `tests/host_release_1762.rs`). The built-in resource layers
  (and each catalog CIDFont added to one), the default colour rendering
  dictionary and the default black-generation procedure are stamped 0 by
  `object::hold` when made, so a program's write to one still rolls back as
  before (gs makes them read-only; pscat models no dictionary access).

**Evidence.** gs 10.07.1 pins, quoted in the tests:

- `save pop 2 setlinewidth gsave 3 setlinewidth 4 setlinewidth gsave 5 setlinewidth grestore grestore grestore currentlinewidth = grestoreall currentlinewidth =`
  prints `1.0 1.0` (no middle save); with a `save pop` after `3 setlinewidth`
  it prints `3.0 3.0`. pscat with that save taken and released prints `1.0 1.0`.
- `true setglobal save globaldict /g [1 2 3] put g 0 99 put restore g ==`
  prints `[99 2 3]` in gs; pscat printed `[1 2 3]` before, `[99 2 3]` now.
- `save /Foo 5 dict /Generic defineresource pop ... restore /Foo /Generic resourcestatus =`
  prints `false` in both.
- A randomized test (150 programs of 80 steps: arrays, `getinterval` views,
  dicts, `undef`, `gsave`/`grestore`, `setglobal`, saves, releases, restores)
  runs each program twice, once taking every save and releasing some, once
  never taking those, and requires the same state; every restore is checked
  against the state recorded when its save was taken.

Memory (`tests/save_release_memory_1762.rs`, `TrackingAllocator` live bytes):

| Shape | Before | After |
|---|---|---|
| fresh 64-slot array and 40-entry dict per tick under one save, 500 → 5500 ticks | 4.5 → 30.2 MB (array skip removed, before the dict was added) | 2.00 → 2.00 MB |
| checkpoint every 10 ticks, 50 → 550 checkpoints | 3.35 → 16.99 MB (nothing released) | 2.11 → 2.11 MB (ring of 4, `host_release`) |

From the CLI, 200 000 such ticks under one `save` peak at 952 MB resident on
the base binary and 11.5 MB on this one (`/usr/bin/time -l`).

**Deviations and limits.**

| What | Why |
|---|---|
| A local container made after a save and still reachable after its restore (on the operand, dictionary or execution stack, since pscat has no `invalidrestore` stack scan; or held by the host as a `Value`, or a local one stored into `globaldict`) now keeps its changes; it used to be rolled back to its first-changed state. | gs raises `invalidrestore` for the stack cases and `invalidaccess` for the `globaldict` store, so there is no gs answer to match; keeping the changes is what a never-restored object holds. `tests/vm.rs` `a_procedure_made_after_the_save_stays_bound`, `tests/host_release_1762.rs` `a_dictionary_made_after_the_save_keeps_its_entries_on_the_dict_stack`. |
| `lib/oop.ps`: `restore` in a method of a save older than a class made after that save now raises `oop: restore in a method of N undid a save made before the send` (naming the class) instead of the unnamed form. | The class dictionary, still on the dict/exec stack, is no longer rolled back to empty, so the library can name it. The restore is still refused; `tests/data/oop_checks.ps` accepts both texts (gs raises `invalidrestore`). |
| If the gsave level a save was taken at is popped from under it (the end of a Type 3 glyph, or `endgroup` of a group opened before the save) and a new level is made at the same depth before the release, the save's `clipsave` entries go to that new level. | Needs that exact order; bounded effect (clipsave entries only). Round-2 review nitpick, not fixed. |
| A release cannot undo what the program already did against the released save's boundary (a `grestore`/`grestoreall` that stopped there). | Those ran while the save existed; "as if never taken" covers the state from the release on. |
| A global array or dictionary made before a save is still rolled back by its restore. | pscat has one VM and no global flag on containers (VM.md); only the made-after case is fixed here. |
| `gstate` objects carry no stamp and are always journalled. | Rare; the journal copy is still correct. |
| No PostScript operator for a release. | The issue asks for a host API; gs has none either (no `.forgetsave` in 10.07.1). |
