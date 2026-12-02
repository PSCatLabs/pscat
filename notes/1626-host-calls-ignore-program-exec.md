## Host procedure calls no longer look up `exec` (issue #1626, 2026-12-02)

Found by the 2026-12-02 Codex batch on #1592. `run_procedure` (`src/host.rs`) pushed the
procedure on the operand stack and ran the source text `exec`, so the word was looked up like any
name: a program with `/exec {} def` (or its own `/exec`) had that run in place of the procedure,
and `redraw`, `redraw_named`, `redraw_init` (`/init`) and `pscat --call` drew a blank page with no
error.

**Fix.** `Interp::run_procedure_object` (`src/interp.rs`) does what `run_str` does with no program
text: `begin_source_unguarded(b"")` (step count, clock and diagnostics restart, as before), then
`exec_object` on the procedure (a `Proc` frame above the empty program's scanner frame), then the
same slice loop `run_str` uses (now `run_queued_unguarded`, shared: interrupt flag before the first
slice and after the last, the limited slice size, the poisoned break). No name is lexed or looked
up, and the procedure is never on the operand stack, so the "take it off again after an interrupt
raised before the first step" cleanup is gone: `unwind_interrupted` pops the frame (pinned).

**Visible difference.** An error inside the procedure no longer reports `Line: 1` (the line of the
one-word program) first; `ErrorDetails::line` is `None` and the backtrace carries the real
position, so `docs/guides/interactive-programs.md` and `notes/1564-redraw-convention.md` say so.
`tests/redraw_1564.rs` pins that a limited call still counts steps; the exact figure is not pinned.

**Tests.** `tests/redraw_1564.rs` (own `/exec {}` for `redraw`, `redraw_named` and `/init`; an own
`/exec` that would fail; steps still counted; interrupt before the first step leaves nothing queued)
and `tests/call_flag_1564.rs` (the issue's exact `--call` repro). Reverting the source change fails
the new tests.
