## Panic safety at the Interp boundary (issue #1560, 2026-11-30)

From psanim #159 (PR PSCatLabs/psanim#165): psanim catches panics around
every entry that runs PostScript and poisons that movie. It is the first
step towards a long-running widget host (PSCatLabs/psanim#58), where one
process runs many programs for hours. A C interface with handles (#1562)
will build on the containment here.

**What was built.**

- **Containment at the run entries.** `run_source` (and `run_str`),
  `begin_source` and `step_n` run their bodies through
  `Interp::contained` (`src/host.rs`). A panic there poisons the
  interpreter and comes back as the new `PsError::Panicked(message)`. A
  poisoned interpreter returns that error from every run entry and runs no
  PostScript; `begin_source` queues nothing. `Interp::poisoned()` reads the
  message. `Panicked` is uncatchable like `Interrupted` (`is_uncatchable`),
  its `name()` is `panic` (not a PLRM error), and `from_name` does not
  rebuild it.
- **Only the outermost entry catches** (`contain_depth`). A host operator
  that runs a nested program on its own interpreter cannot drop the error
  and let the outer program run on, half-updated: the panic unwinds through
  the operator to the outer catch.
- **The name interner** (`src/name.rs`) does everything that can panic
  first: the detached cap's assert, then `reserve(1)` on each table it will
  write. Then it does the pushes and inserts, which cannot allocate or
  panic. A panic while interning leaves the table as it was. `detached`'s
  restore guard uses `try_with`/`try_borrow_mut`, so it cannot double-panic
  during unwinding.
- **Process-wide locks.** `contact_sheet::face_available`'s `WARNED` and the
  font `CATALOG` (`RwLock`, every site, through `catalog()` and
  `catalog_mut()`) now recover from poisoning. Three sites (two
  `.read().ok()?`, one `if let Ok`) used to treat a poisoned lock as "no
  such face" without saying so; they now read the list. The sweep found the
  others already tolerant: host `NAMES`, `write_roots::ENTRY_LOCK`,
  `timed_write` `LINE`/`STDERR`, the handwriting cache, mcp's `lock`. No
  `LazyLock` or `Once` exists in `src/`. The GPU context (`kernel/gpu.rs`)
  turns a poisoned lock into a `Failed` stop, after which the kernel falls
  back to the CPU with a note. Left as is: a device that panicked mid-dispatch
  is not trusted again, and the output is still right.
- **Thread-local residue.** The mesh work not yet charged (`mesh::PENDING`)
  is cleared on a contained panic, so a bystander interpreter is not charged
  for it. The shading sample cache, `detached` and `guard::catch` restore
  themselves through drop guards already.
- **Callers that must not hide a bug.** The CLI exits 101, a crash's
  status, when any panic was contained during the run
  (`pscat::contained_panics`, doc-hidden). `fuzzing.rs` panics again on
  `Panicked`, so `tests/fuzz_corpus.rs` replays still fail on a pscat bug.
  Under libFuzzer the hook aborts at the panic, before any containment.
  `pscat-mcp`'s tool calls now get a `panic` render error, not its own
  `-32603` catch, when the panic is inside a run.
- **Docs**: a "Panics" section in the `host` module doc (what an embedder
  may assume) and an "After a panic" paragraph in
  `docs/guides/library.md`.

**Tests.** `src/failpoint.rs` is a thread-local named failpoint, compiled
only into the crate's own tests (a no-op otherwise). It has two sites:
`dict-put` (`Dict::put_name`/`put_obj`, with the caller holding the dict's
`RefMut`) and `intern` (inside the interner with `INTERNER` borrowed,
after the reserve). `host::panic_tests`:

- A victim panics at each site in the middle of a `gsave`, an open group,
  a `begin` and a `forall`, while a bystander is halfway through its own
  program (`begin_source` plus a partial `step_n`). The victim is poisoned
  and its accessors still answer. The bystander finishes, interns new
  names, and keeps working after the victim is dropped, as does a fresh
  interpreter. The name table passes `name::assert_consistent` throughout.
- A nested run from a host operator cannot swallow a panic, even when the
  operator catches the unwind itself.
- `stopped` does not catch a `Panicked` a host operator relays.

`name::tests::a_caught_panic_while_detached_leaves_the_table_whole` fills
the detached range and catches the cap's real panic.
`font::tests::a_poisoned_catalog_still_answers` poisons `CATALOG` from a
thread and looks fonts up. `tests/host_panic_1560.rs` does the victim and
bystander case through the public API only (a panicking host operator), so
it also runs against the packaged crate.

**Mutation check.** I moved the `intern` failpoint to between the
`by_id.push` and the `by_text.insert`, the window the old code had (a
panic there left a slot with no text entry). The intern test then fails in
`assert_consistent`. With the failpoint back after the reserve, it passes.

**Not done / deferred.**

- The constructors, `pages`, `swap_canvas`, `draw_page`, the SVG and PDF
  writers and the value methods are not wrapped: they run no PostScript.
  The host doc says so, and a host that must never unwind wraps them
  itself. #1562's C layer will need a `catch_unwind` at every `extern "C"`
  function anyway (unwinding across FFI is undefined behaviour); it can
  reuse `contained` for the run entries and treat any other caught panic
  as poisoning the handle.
- A poisoned interpreter's `Drop` still flushes its open files and sends
  its buffered stdout line. That is what it wrote before the panic.
- psanim's own guard still works but now sees an `Err(PsError::Panicked)`
  from pscat instead of an unwind for panics inside a run. Its tests that
  panic in a psanim operator (`test_panic`) will see a pscat error, not a
  caught unwind: a psanim follow-up.

**Review round 1** (same-family fallback review, Codex unavailable):

- A contained panic in handwriting's glyph discovery was cached for the
  whole process as "no glyphs". It is now not cacheable, like a memory stop.
- A nested entry now poisons the interpreter as a panic unwinds through
  it. Before, an operator that caught the unwind itself let the outer
  program run on. The run loop checks for poison after every slice, and the
  outer entry fails if the run ended poisoned.
- The panic payload is dropped inside its own `catch_unwind`, where before
  it was leaked.
- The docs are more careful: a poisoned interpreter's accessors are
  memory-safe but may read half-updated state and are not contained. A
  `Panicked` relayed from another interpreter poisons nothing, so the test
  for what to drop is `poisoned()`.

Left as follow-ups: the CLI still writes its PNG/PDF/SVG from a run that
panicked (exit 101 flags it), and the in-repo MCP server reports such a run
as a program error `panic`, not `internal`.

**Review round 2** (the cap, so only correctness fixes were made, then a
confirmation round):

- An operator that catches a nested run's unwind no longer lets the outer
  program run to the end of the slice. The host-operator trampoline returns
  `Panicked` as soon as the operator returns on a poisoned interpreter.
- That path now does the same bookkeeping as the outer catch
  (`note_contained_panic`): the CLI's 101 counter and the mesh reset. Its
  message says only that an operator caught the panic, since the real
  message is in the payload the operator holds.
- A panicking payload `Drop`'s own payload is forgotten, not dropped
  outside any catch.

