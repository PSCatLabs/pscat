## A host-supplied clock for `realtime` and `usertime` (issue #1566, 2026-11-30)

psanim replaced both operators with `register_operator` to give a movie its own
time, and every host that wants deterministic or sandboxed time would do the
same. The layer rule (a host with no timeline needs it) puts the setting in
PSCat. `pscat::host` stays free of animation concepts: the setting carries
milliseconds and nothing else.

**API (`pscat::host`, Experimental like the whole crate API).**
- `Interp::set_clock_source(ClockSource)`; `ClockSource::wall()` (the default),
  `::fixed(ms)` (both operators return `ms` on every read) and
  `::host(Fn(ClockKind) -> i64)` (asked on every read; `ClockKind::{User, Real}`,
  `#[non_exhaustive]`). The representation is private, so it can grow without a
  break. A source is `Clone` and not `Send` (the closure may share `Rc` state with
  the host's operators, as psanim's does).
- Integer milliseconds, matching what the two operators push. psanim's
  replacements push `(global_t * 1000.0) as i64` for both, which is
  `ClockSource::host(move |_| ...)` reading the same cell.
- Nothing else reads it. `run_clock` (the time limit), `Clock::mono_ns` (the
  profiler) and `--spool` pacing stay on the real clock: a program under a
  frozen clock still stops at `--max-time` (pinned in
  `tests/clock_source_1566.rs`). A registered operator or a program's own
  definition named `realtime` still wins over the built-in, as before.
- CLI: `--clock wall|fixed:MS`, applied in `Options::new_interp`, so plain
  renders, `--sweep` frames and every `--bands` band get it. With `fixed`, a
  `realtime srand` piece is identical across bands (the wall clock tears it at
  the seams; checked by hand against `--clock wall`). It does not combine with
  `--spool` (the window builds those interpreters); the tool subcommands
  (`handwrite`, ...) do not take it, nor does `pscat-mcp`.

**Wasm.** The wasm build has no clock: `usertime` and `realtime` read 0, which is
a frozen clock already. `ClockSource::wall()` keeps that. A fixed or host source
works on wasm32 (it reads no platform clock; `cargo check --target
wasm32-unknown-unknown --no-default-features` is clean), but the C ABI in
`src/wasm.rs` and `web/pscat.js` expose no export to set one. A browser host
that wants `Date.now()` in `realtime` would need a `ps_set_clock_ms(f64)` export
and a JS option; not done here (proposed follow-up; done in #1583,
`notes/1583-wasm-host-clock.md`).

**Hosted and sandboxed default (decision for pscat-mcp, not changed here).**
Recommendation: keep the wall clock as the default for the hosted and MCP path,
and offer a fixed clock as an opt-in. Reasons against a fixed default:
- A program that waits on the clock (`{ usertime t sub 1000 lt } loop`, a
  frame-rate limiter) never ends under a frozen clock and runs to the time limit,
  so a hosted default would turn working programs into `limitexceeded (time)`.
- Art seeded from `realtime srand` (a common idiom)
  would give the same picture on every call, which looks like a bug to a user
  who asked for a different one.
Reasons for it: a hosted render is reproducible and cacheable, and a sandboxed
program cannot read the host's wall time (a small leak: the
current date and time). The leak is minor next to the existing
`--max-time`, `--read-root` and `--allow-read` controls. Open question for the
pscat-mcp owner: whether a render tool takes an optional `clock` argument
(`wall` or `fixed:MS`, passed to `pscat --clock`), and whether any hosted
profile wants fixed as its default. Neither needs a pscat change: the flag is
there. Changing a default is for pscat-mcp to adopt.

**Not done.** No `--clock` on the tool subcommands or `--spool`; no wasm export;
no change to the MCP server's arguments.
