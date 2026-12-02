## A `/redraw` convention for interactive programs (issue #1564, 2026-12-01)

psanim's widget design note (`docs/widgets.md`, "What PSCat would add for a NeWS-style
widget without psanim", item 3) asks for one documented way to draw a program with
inputs, so a gauge or a button runs in any host: pscat, psanim, a browser widget, a
desktop host. The layer rule puts it in PSCat because a host with no timeline needs
it; `pscat::host` stays free of time, scenes and the catalog (psanim's `docs/HANDOFF.md`,
decision 7). Nothing here reads a clock or knows a movie.

**The convention** (full text: `docs/guides/interactive-programs.md`, and the `pscat::host`
module docs, "The `/redraw` convention"). The program defines `/redraw` (and optionally
`/init`); the host runs it once, defines inputs by name, and calls `/init` once and
`/redraw` per frame. A call is one job: `initgraphics`, `erasepage`, `save`, the
procedure, `restore`. So the procedure can assume a fresh page and graphics state, and
what it did to VM, the graphics state and the `gsave` and dictionary stacks is undone.

**API** (`pscat::host`, Experimental like the whole crate API; additive, nothing existing
changed): `Interp::redraw_init(&[(&str, Value)]) -> Result<bool, PsError>`,
`Interp::redraw_named(&str, &[(&str, Value)]) -> Result<(), PsError>`,
`Interp::redraw(&[(&str, Value)]) -> Result<Page, PsError>`. CLI: `--call NAME` and
repeatable `--define NAME=VALUE` (`src/main.rs`, run inside `run_headless` after the
program, so `--png`, `--svg`, `--pdf`, `--lint` and `--pstack-on-error` work with it).
Example: `examples/gauge.ps`.

### Calls made, with the reason

- **`save`/`restore` around the job, not just a reset.** `restore` is a real VM rollback
  in pscat (`docs/dev/VM.md`), so the call is a function of the inputs and of the state
  `/init` left: the same input draws the same pixels on a fresh interpreter and after a
  hundred other calls (pinned by `tests/redraw_1564.rs`, call order A B C A against a
  fresh A). It also truncates the `gsave` stack and restores the page device and the
  current font, so a program that leaks one of those cannot grow a long-lived host.
  Cost, measured on this machine (an optimised build, an empty procedure; a timing
  record, not a goal): about 2.7 us per call over a bare `run_str`, and a `def` into a
  `userdict` that holds artkit and paintkit adds about 4.5 us (the first write after a
  `save` journals the whole dictionary). A 100x100 `rectfill` frame costs 13 us in all.
- **Inputs are defined before the `save`,** so the restore does not undo them: they are
  the host's state and stay set between calls. They are converted all before any is
  defined, so a refused one (a `Value::Other` of another interpreter) sets none.
- **The procedure is looked up once and run as an object, not by name,** not
  built into source text, so the host's name is never lexed (no injection from `--call` or
  a host string), and no name is looked up to run it either (#1626: it was run by the word `exec`, so a program's own `/exec` ran instead; now `run_procedure_object` queues the object itself). `undefined` and
  `typecheck` come before the page is touched.
- **Cleanup happens on every path, native, not as PostScript** (`do_restore`, the dict
  stack popped by depth): so `error_details` and `error_report` still describe the
  failing program. A limit (`StepsExceeded`), an interrupt and an ordinary error all clean up
  (a time limit takes the same path); an interrupt raised before the first step leaves nothing queued (#1626; it used to leave the
  procedure object on the operand stack, taken off again). The operand stack is the one thing an
  error leaves (so `--pstack-on-error` has something to print); a retrying host calls
  `clear_operands()`. An uncaught error does not unwind the dictionary stack (checked:
  setup that leaves `redraw` in an open dictionary still finds it after a failed call).
- **`save`/`restore` go through the operators' own code** (`save_with_mode` and
  `restore_with_mode` in `src/ops/vm.rs`, the operators now call them too), not
  `do_save`/`do_restore` alone: a first version leaked `true setglobal` from one call to
  the next, because the allocation-mode bookkeeping lives in the operators (found by the
  review probe; pinned in `tests/redraw_1564.rs`).
- **The `Line:` of an error report inside the procedure was `1`,** the line of the one-word
  `exec` program the call ran; the backtrace line below it (`in redraw, line 4 (file)`) is
  the real one. Since #1626 the call has no source text, so there is no first line at all
  (`ErrorDetails::line` is `None`) and the backtrace is the position.
- **A refused call changes nothing** (agent review round 1): inputs are converted, the procedure
  found, and only then are the inputs defined, so `undefined`, `typecheck` and a refused input
  set none. The dictionary stack is put back as it was at entry (a job that `end`s the host's
  dictionary gets it back), not just popped down.
- **`quit` in `/redraw` ends that call only** (`Ok`); the next call runs.
- **A job that `restore`s a save older than its own** makes the helper's `restore`
  `invalidrestore`: returned as the error, interpreter still usable (tested).
- **`init` is bare PostScript, not a job,** and the host calls it: the `Interp` keeps no
  "initialised" flag (no new field, no change to `interp.rs`). `redraw_init` returns
  whether there was one.
- **Not undone, and documented:** string contents (`restore` does not journal strings,
  HANDOFF), `rand` state, files. `rand` carries on, so a program that wants repeatable
  noise calls `srand` from its inputs. `showpage` and `copypage` in `/redraw` are outside
  the convention: the call works and the canvas is the picture, but the page they emit is
  kept (`pages()`), and nothing drops it. A tidy fix would be a `Gfx` method that
  truncates `completed` back; not done, to stay in `host.rs` (proposed follow-up if a
  host needs it).
- **`redraw` copies the canvas into a `Page`, charged by `check_alloc` first.** A host
  that draws frame after frame uses `redraw_named` and reads
  `canvas_premultiplied_rgba8()`. The memory test is its own binary
  (`tests/redraw_memory_1564.rs`, `TrackingAllocator`).
- **`--define` values read as psanim's `--param`:** an integer, else a real if finite,
  else a string (`nan` and `inf` are strings). Arrays and booleans cannot be given on
  the command line; a Rust host sends any `Value`. `--define` is applied after the
  program has run (unlike `--sweep NAME=`, which predefines before it), so it overrides
  the program's defaults; `--call` runs `/init` between the two.
- **`--call` does not combine with `--bands`, `--sweep`, `--spool`, `--interactive`.**
  Each runs the program its own way and would never reach the call. A contact sheet of a
  widget's states (`--sweep value=0:1:0.25` with `--call`) is the natural next step; not
  done.

### How #1562 and #1565 build on it

**#1562, the handle ABI.** A handle owns one `Interp` (not `Send`: used only on its
thread). Its calls are the three methods and the existing host API, nothing new in the
core: open = `with_page_scaled` + `set_limits` + read roots; run = `run_source`;
define a value = `define_value` (or the `inputs` of a call); call a procedure =
`redraw_init` / `redraw_named` (the CLI's `--call` name is the argument); render and
read RGBA = `canvas_premultiplied_rgba8()` after the call, no copy; read the error = the
`PsError` of the call through `error_details`; close = drop. Panics at the boundary are
already `PsError::Panicked` and `poisoned()`, which is the ABI's rule (#1560). The
wasm ABI's single global interpreter becomes a table of handles; its `ps_begin`/`ps_step`
stay as they are. A handle that must never unwind wraps the constructors and
`canvas_premultiplied_rgba8` (not contained, see the `Panics` section) in its own
`catch_unwind`. psanim's movie ABI (PSCatLabs/psanim#160) can keep the same call shapes:
open, define, call, read pixels, read error, close.

**#1565, hit regions.** The operator tags the current path with a name while `/redraw`
paints, and the page keeps the tagged paths. The reset point is already there: every
call erases the page first (`gfx.erase()` in `redraw_job`), so a region table that is
cleared where the page is erased holds one call's regions, and a host asks after the
call. The query is a pure read on `&Interp` like `gsave_depth`, built on the `infill`
geometry. A recording must charge the limits (memory checked before it is allocated)
and, being VM-independent state, is not undone by `restore`, so it must be cleared by the
erase and not by the restore. The C ABI exposes the query as one more call on the handle.

### Known limits, from the agent review (round 1), not fixed here

- A refused call reports the previous run's error details (no program ran), and an error in the
  procedure shows `Line: 1` first; the second is fixed (#1626); the first needs `error_chain`/`last_name` reset in `interp.rs`.
- `redraw*` part way through a `begin_source` program, or from inside a host operator, runs the rest of
  that program inside the job: documented as unsupported, not refused.
- `restore_with_mode` skips the allocation-mode update when `do_restore` returns `MemoryExceeded`
  (pre-existing in the `restore` operator).
- `--profile` omits `redraw` itself (it runs as an anonymous object); `--lint` cannot see a `gsave`
  the restore closed; `--fonts` and `--capabilities` ignore `--call`; non-UTF-8 arguments panic in
  `parse_args` (pre-existing).
- Input conversion is not charged (as `define_value`): a host that exposes inputs to untrusted data
  bounds them itself.

### Not done (proposed follow-ups)

- A wasm export (`ps_redraw`) and a JS option: the wasm ABI has one global program; it
  gets handles with #1562.
- `--call` with `--sweep NAME=...` and `--contact-sheet`: one sheet of a widget's states.
- Dropping the pages a `showpage` in `/redraw` emits, if a host cannot rely on the
  documented "do not".
