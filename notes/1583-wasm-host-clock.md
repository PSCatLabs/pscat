## The browser build's clock is set from JS (issue #1583, 2026-12-02)

#1566 gave the interpreter a host-supplied clock (`ClockSource`, `Interp::set_clock_source`,
`pscat --clock`) and left the wasm build out: `usertime` and `realtime` read 0 there, and nothing in
`src/wasm.rs` or `web/pscat.js` could change that. psanim asked for it for the NeWS-style widget
case (a browser page with no timeline of its own).

**API.**
- C ABI (`src/wasm.rs`): `ps_set_clock_ms(ms: f64) -> i32`. 0 = ok, -1 = NaN, an infinity, or a
  magnitude past 2^53 (what a JS Number holds exactly). A fraction is cut toward zero (a
  `requestAnimationFrame` timestamp is fractional; PostScript reads an integer), a negative value is
  accepted as `ClockSource::fixed` accepts it.
- `web/pscat.js`: `Pscat.setClock(ms)`; a non-number is a `TypeError` (checked in JS, since an f64
  argument would turn `null` into 0 and `'5'` into 5), a refused number a `RangeError`.
- npm: `Renderer.setClock(ms)` (`npm/renderer.js`, `index.d.ts`), a table row and a "Setting the
  clock" section in `npm/README.md`, a section in `docs/guides/browser.md`.

**Decisions, with the reason.**
- **One value for both operators, not a pair.** It is `ClockSource::fixed`, what the issue lists
  first, and what psanim's own replacements push (`(global_t * 1000.0) as i64` for both,
  `notes/1566-host-clock.md`). A `ps_set_clock(real_ms, user_ms)` can be added later without
  breaking this one (proposed follow-up if a page wants `Date.now()` in `realtime` and animation
  time in `usertime`).
- **No reset export.** The default is 0, so `setClock(0)` is the way back.
- **The value outlives each interpreter.** Every `ps_begin*` makes a new `Interp`, so the value is a
  `thread_local` (the pattern of `MAX_STEPS`): `install` applies it to the new interpreter, and
  `ps_set_clock_ms` applies it to the one in progress, so a per-frame update between `ps_step` calls
  reaches the running program. Unlike `maxSteps`, `begin()` does not re-arm it: a clock is the
  page's state, not a per-program limit. Documented in every place it is described.
- **The clock moves only when the page moves it.** A program that waits for `realtime` to advance
  inside one `step()` never sees it do so. That loop is stopped by `maxSteps`, as before; there is
  still no time limit in the browser build (`--max-time` needs a platform clock). Pinned by a test.
- **Nothing else reads it**, as in #1566.

**Tests.** `tests/wasm.rs` (`wasm_host_clock_is_set_from_js_and_read_by_realtime_and_usertime`: the
raw module through `web/pscat.js`) and `npm/test/clock.test.mjs` (through the Renderer): the default
is 0; a value above 2^32; a fraction; a negative; the largest safe integer; set between two `step()`
calls of one program; a `frames()` loop feeding it; held across `begin()`; 0 is the default again; a
refused value changes nothing; two renderers keep their own; the step cap stops a wait. Removing
`install`'s apply of the stored value fails five of the eight npm tests.

**Not done.** No `ps_set_clock(real, user)` pair; no `clock` page option on `begin()`/`render()` (a
setting that survives `begin()` does not fit a per-program option); the site playground
(`web/index.html`, `site/playground.html`) does not set one.
