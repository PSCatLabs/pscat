# pscat from C

pscat can be built as a C library: a static library and one header,
[`include/pscat.h`](../../include/pscat.h). A host written in C, C++, Swift,
Python (`ctypes`, `cffi`), Go, or anything else that can call C opens
interpreters by handle, runs a program, sets its inputs, calls one of its
procedures again and again, and reads the pixels. Typical hosts are a desktop
widget, a native app's live preview, or a server that renders from another
language. The header is the contract and says who owns every pointer; this
page is the tour.

It is the same interpreter as the `pscat` command and the Rust crate, so the
same program and inputs give the same bytes. `tests/capi.rs` compares the
library's pixels with `pscat --call redraw --define value=0.7 --png` for the
same file.

## Build it

The C library is the crate's off-by-default `capi` feature. The crate is
an rlib for every Rust user, so the static library is something you ask
cargo for:

```sh
cargo rustc --lib --release --no-default-features --features capi \
  --crate-type staticlib -- --print native-static-libs
```

This writes `target/release/libpscat.a` and prints the system libraries to
link with it (on macOS `-liconv -lSystem -lc -lm`). Then:

```sh
cc -Iinclude my_host.c target/release/libpscat.a -liconv -lSystem -lc -lm -o my_host
```

[`scripts/capi_smoke.sh`](../../scripts/capi_smoke.sh) does both steps for
[`tests/c/capi_smoke.c`](../../tests/c/capi_smoke.c) and runs it. CI runs it
too.

## A widget in thirty lines

The program follows [the `/redraw` convention](interactive-programs.md): setup
defines names and a `/redraw` procedure and paints nothing; each call to
`/redraw` draws one picture from the inputs.

```c
#include <stdio.h>
#include <string.h>
#include "pscat.h"

static const char *BAR =
    "/value 0 def\n"
    "/redraw { 0.2 0.5 0.8 setrgbcolor 0 0 value 40 mul 20 rectfill } def\n";

int draw_bar(double value, uint8_t *rgba, size_t cap) {
    pscat_options opts;
    memset(&opts, 0, sizeof opts);     /* zero is the default */
    opts.width = 40;                   /* points; a page the program cannot resize */
    opts.height = 20;
    opts.max_steps = 1000000;          /* each run or call */
    pscat_interp *h = pscat_open(&opts);
    if (h == NULL) return -1;          /* pscat_open_error() says why */

    if (pscat_run(h, BAR, strlen(BAR)) != PSCAT_OK ||
        pscat_define_number(h, "value", value) != PSCAT_OK ||
        pscat_call(h, "redraw") != PSCAT_OK) {
        fprintf(stderr, "%s\n", pscat_error_text(h));
        pscat_close(h);
        return -1;
    }
    size_t n = pscat_copy_pixels(h, rgba, cap);   /* straight RGBA */
    pscat_close(h);
    return n <= cap ? 0 : -1;
}
```

A real widget opens the handle once, runs the program once (and
`pscat_init` once, if the program has an `/init`), and then for every change
calls `pscat_define_*` and `pscat_call`. It reads the canvas in place with
`pscat_pixels`, which makes no copy.

## The calls

| Call | What it does |
|---|---|
| `pscat_open(&opts)` / `pscat_close(h)` | a new interpreter / free it |
| `pscat_run(h, src, len)` | run program text to completion |
| `pscat_define_number`, `_int`, `_bool`, `_string`, `_numbers` | set an input: a name in the current dictionary |
| `pscat_call(h, "redraw")` | the `/redraw` convention: fresh page, the procedure between `save` and `restore` |
| `pscat_init(h, &ran)` | the program's `/init`, if it has one |
| `pscat_width`, `pscat_height`, `pscat_pixels`, `pscat_copy_pixels` | the canvas |
| `pscat_error`, `pscat_error_text` | the last error as JSON and as text |
| `pscat_output` | what the program printed, with `PSCAT_CAPTURE_OUTPUT` |
| `pscat_set_text_recording`, `pscat_shown_text`, `pscat_clear_shown_text` | the strings the picture shows, with angle, line box and ink box, and each page's strings, as JSON (the keys of `pscat --text-json`) |
| `pscat_poisoned`, `pscat_version`, `pscat_open_error` | the rest |

Options (`pscat_options`, all zeros for the defaults):

- `width`, `height` in points, and `scale` (device pixels per point, dpi / 72).
  With no size, the page is US Letter and a program's `setpagedevice` may
  change it.
- `max_steps` and `timeout_ms` limit every run and call separately.
- `flags`:
  - `PSCAT_CONFINE_READS` keeps reads inside `read_roots` (and the embedded
    `lib/`).
  - `PSCAT_CAPTURE_OUTPUT` keeps printed text off your process's stdout.
  - `PSCAT_PREMULTIPLIED` makes `pscat_copy_pixels` copy premultiplied
    pixels, as CoreGraphics wants.
  - `PSCAT_TRANSPARENT` gives a clear page instead of white.
- `reserved` must be zero.

## Errors

Every call that does work returns `int32_t`:

- `0`: success.
- `1`: an error, described on the handle.
- `-1`: a null pointer, or one that is not a live handle.
- `-2`: the handle belongs to another thread.

After `-1` or `-2` nothing happened. After `1`, read the details:

```text
pscat_error_text(h)  %%[ Error: undefined; OffendingCommand: nosuch ]%%
pscat_error(h)       {"kind":"undefined","command":"nosuch","line":null,"backtrace":[],...}
```

`kind` is the PostScript error name (`undefined`, `typecheck`,
`limitexceeded` with `limit` set to `steps` or `time`, ...). It is `panic`
for a bug in pscat, and `argument` for a bad argument (a NULL pointer, text
that is not UTF-8, a number that is not finite). A refused call changes
nothing. After an error inside the program, the handle is still usable, as
it is after any error in the `pscat` command.

## Threads, ownership, panics

- **One thread per handle.** An interpreter is not thread-safe and shares
  its thread's name table, so a handle is used, and closed, only on the
  thread that opened it. Other threads get `-2`. Handles on different threads
  run in parallel. psanim's library (PSCatLabs/psanim#166) gives each handle
  a worker thread instead; a host that wants that model can build it on top
  of this one.
- **The library owns what it returns.** Never free a returned pointer.
  - `pscat_pixels` stays valid until the next run, call, init or close.
  - The error strings stay valid until the next call that returns a status.
  - `pscat_output` stays valid until the next `pscat_output`.
  - What you pass in is copied before the call returns.
- **No panic crosses the boundary.** A panic comes back as an error of kind
  `panic` and poisons that handle: every later call on it fails the same way
  until you close it. Other handles carry on.

## What is not here yet

- **Host operators.** Callbacks from PostScript into C have no C ABI yet;
  the Rust API has `register_operator`.
- **Stopping a call from another thread.** There is no interrupt call yet;
  use `timeout_ms`.
- **A memory cap.** It needs pscat's tracking allocator as the process's
  Rust global allocator.
- **SVG and PDF output, and fonts added at run time.** These are not in the
  C ABI yet.
- **The browser build.** The wasm module (`src/wasm.rs`) keeps its own
  single-interpreter ABI.
