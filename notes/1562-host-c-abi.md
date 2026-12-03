## A C ABI over `Interp`, by handle (issue #1562, 2026-12-02)

psanim's widgets work (PSCatLabs/psanim#58, #162) wants a program written
against pscat alone to be driven from C, Swift, JS or Python. The browser ABI
(`src/wasm.rs`) keeps one interpreter in a `thread_local` and runs one program
once, so it cannot do that.

**What was built.**

- **The `capi` cargo feature** (off by default) compiles `src/capi.rs`: `extern
  "C"` functions over an opaque `pscat_interp` handle (a `Box` of an `Interp`
  plus its error strings). The calls are `pscat_open`/`pscat_close`,
  `pscat_run`, `pscat_define_number`/`_int`/`_bool`/`_string`/`_numbers`,
  `pscat_call` (= `redraw_named`, the `/redraw` convention), `pscat_init`
  (= `redraw_init`), `pscat_width`/`_height`/`_pixels`/`_copy_pixels`,
  `pscat_error` (JSON) / `pscat_error_text` (the CLI's report), `pscat_output`,
  `pscat_poisoned`, `pscat_version` and `pscat_open_error`. Shown text
  (#1563, merged while this was in progress) is in too:
  `pscat_set_text_recording`, `pscat_shown_text` (JSON with `--text-json`'s
  keys, written by serde_json, so numbers print as `20.0` where the CLI writes
  `20`; owned by the handle like the error strings, not the caller-buffer
  shape `notes/1563-shown-text.md` sketched, so the ABI has one ownership
  rule) and `pscat_clear_shown_text`. No `crate-type`
  change (#565): `scripts/capi_smoke.sh` asks for `--crate-type staticlib`, as
  `build_wasm.sh` asks for its cdylib. A build without the feature compiles
  nothing new; only `procedure_named` and `panic_message` in `src/host.rs`
  became `pub(crate)`.
- **The header `include/pscat.h`**, written by hand (in the crate's `include`
  list). Its top comment is the contract: return codes, threads, panics, and
  how long every returned pointer lives. `tests/capi.rs` fails when the header
  and the exports name different functions.
- **Shape taken from psanim's library** (PSCatLabs/psanim#166) where it was
  cheap: an options struct where zeros are the defaults; codes 0 / 1 (error on
  the handle) / -1 (null or unknown handle); the error as JSON and as text,
  valid until the next status call; pixels by pointer or by copy, straight
  unless `PSCAT_PREMULTIPLIED`. Added here: -2 for a call from another thread,
  `reserved[4]` in the options (must be zero) so fields can be added without a
  layout change, and `PSCAT_CONFINE_READS`, `PSCAT_CAPTURE_OUTPUT` and
  `PSCAT_TRANSPARENT`.
- **Threads: a handle stays on the thread that opened it.** That is what the
  issue asked for, and `Interp` is not `Send`, because it shares the thread's
  name table. psanim gives each handle a worker thread instead. A process-wide
  `Mutex<BTreeMap<address, ThreadId>>` of live handles is checked before any
  dereference, which catches several mistakes:
  - a null pointer is -1;
  - a closed handle or a pointer that never was one is -1, until the address
    is reused by a later open;
  - another thread gets -2, `pscat_close` included, so an interpreter is never
    dropped off its thread.
  The lock is held only for that check.
- **Panics.** Every body runs under `catch_unwind`, and the payload is dropped
  under a catch of its own. The run entries already contain their own panics
  and poison the `Interp` (#1560). A panic anywhere else poisons the handle.
  After either, every status call fails with kind `panic` and the getters give
  0 or NULL. The error strings and `pscat_poisoned` still answer.
- **Refusals carry no stale details.** `pscat_call` checks
  `procedure_named` itself before calling `redraw_named`, because a refused
  call runs no program and `error_details` would report the previous run's
  command and line. The same goes for a non-procedure `/init` and for bad
  arguments: NULL, non-UTF-8, a non-finite number, or a source that is NULL
  with a length. Interior NULs in error text become U+FFFD.
- **Docs**: `docs/guides/c-api.md` (the issue named a
  `docs/pscat-integration.md` that does not exist), linked from the guides
  index and `library.md`'s build table. There is also an entry in
  `docs/STABILITY.md` (Experimental) and a line in HANDOFF.

**Tests.**

- `tests/capi.rs` (`--features capi`) calls the exports as C would:
  - two handles with different programs, redrawn with new inputs, byte-equal
    to `Interp::redraw`;
  - the issue's acceptance check, the same pixels as
    `pscat --call redraw --define value=0.7 --png`;
  - straight vs premultiplied copies on a transparent page;
  - null, fake, closed and other-thread handles;
  - refusals with no stale details;
  - bad arguments that change nothing;
  - every define type reaching the program;
  - `/init`;
  - step and time limits per call;
  - confined reads and every refused option;
  - captured output;
  - the header check.
- Unit tests in `src/capi.rs` use `failpoint`: a panic inside a run (the
  `dict-put` site), with a bystander handle that carries on, and a panic
  outside a run (a new `capi-copy` site in `pscat_copy_pixels`, a no-op outside
  the crate's tests).
- `tests/c/capi_smoke.c` is real C against the static library: two handles,
  `/redraw` with new inputs, pixels, output, errors, null and closed handles,
  and a bad option.
- The new `capi` CI job (Linux and macOS, not required) runs clippy and both
  test sets with the feature, then the smoke script.

**Deferred.**

- **`src/wasm.rs` as a layer over the handle ABI.** The issue allowed it but
  did not need it. The wasm ABI is unchanged and still works.
- **Host operators from C** (callbacks).
- **An interrupt** callable from another thread.
- **A memory cap.** It needs `TrackingAllocator` as the Rust global allocator,
  which a C host cannot install.
- **SVG/PDF output and `ps_add_font`'s equivalent.**
- **psanim's worker-thread model.** A host can build it on this.
