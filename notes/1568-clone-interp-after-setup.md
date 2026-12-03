## Cloning an `Interp` after setup: measured, not needed (issue #1568, 2026-12-02)

psanim's widget note (PSCatLabs/psanim `docs/widgets.md`, item 8) asked for
an `Interp` clone so many widgets in one process need not each repeat their
setup (library loads, prelude). The issue said to measure first. The numbers
say a clone is not worth building now, so this note records them and the
issue closes as not planned.

### Method

A throwaway Rust program (not committed) linked the library, built with
`--release --no-default-features` on an Apple M4, and counted heap bytes with
a counting global allocator. For each case it made a fresh
`Interp::with_page(300, 120)`, ran the setup program (the library loads)
and a `/redraw` definition (the "setup"), and separately timed `redraw_named("redraw", &[])` on one
set-up interpreter (the "frame"). Process-wide caches (the bundled font faces,
parsed once per process) were warmed first, as they are in a long-lived host.
The machine was heavily loaded by other builds (load average about 200), so
medians are inflated and noisy. **The minimum over 41 runs is the best guide
to an idle machine**, and both are given.

### Results

| Case | Setup, min | Setup, median | Live heap after setup | Frame |
|---|---|---|---|---|
| no libraries, a text button | 0.04 ms | 0.05 ms | 0.21 MB | 0.05 ms |
| `artkit`, a text button | 1.2 ms | 1.4 to 2.8 ms | 0.75 MB | 0.05 ms |
| chalk stack: `artkit paintkit drykit handscript strokeglyphs drychalk`, a chalk board and label | 13.4 ms | 49 to 107 ms | 4.4 MB | 320 to 1100 ms |
| the same stack, a plain rectangle and label | 13.3 ms | 15 to 107 ms | 4.4 MB | 0.06 ms |

`Interp::new`/`with_page` alone is 0.03 to 0.07 ms. Per library on the chalk
stack (minimum): artkit 1.2 ms, paintkit 3.7 ms, drykit 1.1 ms, handscript
0.2 ms, strokeglyphs 6.1 ms, drychalk 0.9 ms. Scanning paintkit's source
alone (wrapped in `{ } pop`) takes 3.4 to 3.9 ms, so its load is mostly
scanning; strokeglyphs scans in 0.8 ms, so its load is mostly the table
fill it runs at load time (`sgtab`, `sgcmap`). Dropping a set-up chalk-stack
interpreter takes 0.6 to 0.8 ms, a rough floor for one walk of its object graph.

### What the numbers mean

- **psanim's widgets load none of these libraries.** Each of its 28
  catalog entries (`crates/psanim/catalog/*.ps`) loads psanim's prelude
  (`crates/psanim/src/prelude.ps`, 1213 lines) and at most one psanim
  library directly (`/pkchart use`, `/pktype use`, `/pkpixel use` or
  `/pkfigure use`), which pulls in its own dependencies. That is about
  1200 to 4000 lines of setup per widget (the most for the pkchart
  widgets). artkit is 3680 lines and loads in about 1.2 ms, so a catalog
  widget's library setup is a few milliseconds natively (not measured
  here: psanim's prelude needs psanim's operators). psanim measured those
  widgets' frames at 0.1 to 6 ms.
- **Some setup depends on the widget's parameters.** A catalog widget's
  own top-level code can do real work once (`turing.ps` runs its
  simulation before the declaration; `dotmatrix.ps` plans its whole print
  run at the start). That work differs per widget instance, so a clone
  taken after the library loads could not share it.
- **Setup is paid once per widget, frames are paid forever.** The
  `/redraw` convention already reuses one interpreter for every frame, so a
  clone saves setup only when a widget is opened, not per frame.
- **Only one PSCat case makes setup large next to its frame**: the full
  chalk stack (about 13 ms, 4.4 MB) drawing something cheap. Its real
  frames (a chalk board) cost 320 to 1100 ms, 25 to 80 times its setup
  (that ratio divides loaded-machine frame medians by the idle setup
  minimum, so it is rough).
- **A clone would save time, not memory.** An `Interp` is an
  `Rc<RefCell<..>>` object graph plus a save journal, save stack, host
  operator closures and per-interpreter host identity. A sound clone is a
  deep copy that remaps every shared object, which costs about as much memory
  as the original (most of its 4.4 MB live heap). Sharing that memory would need copy-on-write
  through the VM, much larger than this issue.
- **A clone cannot spread widgets across threads**, since `Interp` is not
  `Send` (it holds `Rc`). psanim's web widgets each run in their own wasm
  instance today, which a clone cannot reach. (psanim's widget note names
  "one engine, many movies", one instance shared by several widgets, as
  its way to share fonts and libraries; under that design an in-process
  clone could become reachable, and wasm setup is likely slower than the
  native numbers here. That is the case to re-measure.)

### Recommendation

Do not build `Interp` clone/fork now. If a host later shows setup that
matters (many widgets on the heavy art stack), two cheaper steps come
first:

1. Make `lib/strokeglyphs.ps`'s load-time table fill lazy or precomputed;
   it is about half of the chalk stack's setup.
2. Measure and speed up the scanner on large libraries (paintkit's load is
   mostly scanning). That helps every program, not only hosts with many
   interpreters.

Reopen this issue with a host's measured numbers if either is not enough.
