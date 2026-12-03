# #1567: a memory limit per interpreter

psanim asked for it (widgets, PSCatLabs/psanim#162): a host with many
interpreters in one process could not give each its own memory budget, because
`Limits::max_memory` counts the whole process heap (`TrackingAllocator`).

## What shipped

- `Limits::max_interp_memory` / `with_max_interp_memory`: one interpreter's own
  heap growth. `Limits::max_memory` is unchanged and stays the process-wide
  backstop; both may be set, either stops a program with `MemoryExceeded`.
  `Limits::untrusted()`, the CLI's `--max-memory`, `--bands` and the MCP server
  are unchanged (process-wide only).
- `Interp::interp_memory_used()`: the count, `None` without the cap.
- `memtrack::thread_net_bytes()` (crate-private): the calling thread's exact
  net heap bytes.

## How it counts

The allocator already keeps a per-thread running total (`PENDING`, folded into
the shared count every 64 KiB, #844). A second thread-local, `FOLDED`, adds up
what the thread has folded, so `FOLDED + PENDING` is the thread's exact net
bytes. It is touched only in the fold path, so the allocation path pays
nothing more.

An interpreter counts the change in that total while it is inside its
outermost `contained` entry (`run_str`, `begin_source`, `step_n`, `redraw`,
...): `limits::InterpMeter` is `Running { base }` there and `Parked { used }`
between entries (`Interp::meter_run` / `meter_park` in `host.rs::contained`).
On each change the meter is pushed to the copies of the caps that live past a
look at the limits: `Gfx` (its budget and group probe) and the decode filters'
`DecodeBudget`. Show and image frames take a fresh probe at every step, so they
need nothing. A parked meter is fixed: a host read between runs (shown text,
hit regions) is never charged for another interpreter's work. Writing the PDF
between runs runs the meter from the start of the write (`MemBudget::running_now`),
so the writer's own buffers count.

Every memory look goes through `Interp::mem_budget()` -> `limits::MemBudget`
(process `(base, max)` and interp `(meter, max)`); nothing reads
`limits.max_memory` directly any more.

## Attribution rules (and gaps)

- Counted: what is allocated less what is freed on the interpreter's thread
  while it runs. Signed; clamped at zero when compared.
- Not counted: what the host allocates between runs, and the frees of a
  program's values the host drops between runs.
- A nested interpreter run by a host operator counts towards the outer one too.
- Memory another thread allocates and this thread frees would make the count
  drift low, so it is adopted (`memtrack::adopt`): a FIFO read's chunks
  (`file::read_path_limited`), and what the shading kernel's worker threads
  leave behind (`kernel::run`, the retired-pixel lists, about 4 MB per run of a
  512x512 image that retires every pixel). The other way round, the
  interpreter's thread allocates each worker's spawn bookkeeping and the
  worker frees it after its closure returns, which made the count creep up
  about 1.3 KB a run with 10 workers; so the kernel sets this thread's count
  across the scope to exactly what the workers left behind. What workers hold
  only while they work is not counted; the process-wide cap still sees it.
- Interpreters on different threads count separately and exactly (an `Interp`
  is not `Send`).

## Tests

`tests/interp_memory_1567.rs` (own allocator, one lock): the acceptance case
(two interpreters on one thread, one over and one under, state kept, with the
process-wide cap as the contrast), programs run by turns with `step_n`, a
parked interpreter's host reads, a paused show, separate threads, the FIFO
read, a refused allocation never made (peak watcher), the count itself, and the
kernel workers' carry. Mutation-checked: dropping the park push (PDF write
refused), the meter's run (nothing stops), `adopt` in the FIFO read and the
kernel carry, and asking only the process cap in `check_alloc` (peak 400 MB)
each fail a test.

## Follow-ups

- C ABI: a setter for the interpreter cap belongs with #1562's limits setter
  (not done here to keep off `src/capi.rs`).
- A CLI flag is not needed: the CLI runs one interpreter.
