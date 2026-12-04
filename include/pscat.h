/*
 * pscat.h: the pscat PostScript interpreter as a C library, by handle.
 *
 * Written by hand; tests/capi.rs fails if it and the exports in
 * src/capi.rs name different functions. Built with the `capi` cargo
 * feature: scripts/capi_smoke.sh builds the static library, prints the
 * link flags and runs tests/c/capi_smoke.c. Guide: docs/guides/c-api.md.
 *
 * A handle is one interpreter. A process can hold many; each keeps its own
 * dictionaries, page and limits. The usual widget loop is: pscat_open,
 * pscat_run (the program defines /redraw, and maybe /init and defaults),
 * pscat_init, then for every frame pscat_define_* the inputs, pscat_call
 * "redraw", and read pscat_pixels; pscat_close at the end. pscat_call is
 * the `/redraw` convention (docs/guides/interactive-programs.md): each call
 * starts from a fresh page and graphics state and runs the procedure
 * between a save and a restore.
 *
 * Return codes. Calls that return int32_t: 0 success; 1 an error, which
 * pscat_error / pscat_error_text describe; -1 a null pointer or one that is
 * not a live handle (never dereferenced); -2 a handle of another thread.
 * After -1 or -2 nothing was done and the handle's error is unchanged.
 *
 * Threads. A handle belongs to the thread that opened it: every call on it,
 * pscat_close included, must come from that thread (others get -2), one
 * call at a time. Handles on different threads run in parallel. Close a
 * handle before its thread ends; a handle whose thread has ended can no
 * longer be closed and its memory stays allocated.
 *
 * Closed handles. A closed handle is -1, until its address is reused by a
 * later pscat_open: then it names that handle (or is -2, if another thread
 * opened it).
 * Set the pointer to NULL when you close it.
 *
 * Panics. None crosses this boundary. A panic (a bug in pscat) is an error
 * of kind `panic` and poisons the handle: every later call on it fails the
 * same way, the getters return 0 or NULL, pscat_poisoned says 1. Close it
 * and open another; other handles are unaffected. The message is also
 * printed on stderr when the panic happens.
 *
 * Ownership. Every pointer the library returns is owned by the library;
 * never free it. How long each stays valid:
 *   - pscat_version: the life of the process.
 *   - pscat_open_error: until the next pscat_open on the same thread.
 *   - pscat_pixels: until the next pscat_run, pscat_call, pscat_init or
 *     pscat_close on the handle (a program may resize the page).
 *   - pscat_error, pscat_error_text: until the next call on the handle that
 *     returns int32_t, or pscat_close.
 *   - pscat_output: until the next pscat_output or pscat_close.
 *   - pscat_shown_text's *json: until the next pscat_shown_text or
 *     pscat_close.
 * The library copies everything passed in (source, names, strings,
 * arrays) before the call returns; the caller keeps ownership of them.
 *
 * Strings. Names and paths are NUL-terminated UTF-8. Program source and
 * string values are byte buffers with a length (binary data is fine).
 *
 * Files and limits. By default a program reads files wherever the search
 * order finds them (as the pscat command does) and writes no files at all.
 * PSCAT_CONFINE_READS limits reads to read_roots plus the embedded lib/.
 * max_steps and timeout_ms bound every pscat_run, pscat_call and
 * pscat_init separately; past either the call fails with kind
 * `limitexceeded` and the handle stays usable. There is no memory cap
 * here: the interpreter's memory limit needs its tracking allocator
 * installed as the process's Rust global allocator, which a C host cannot
 * do. Values the host defines are not charged to the limits.
 *
 * Pixels. Rows from the top, 4 bytes per pixel. pscat_pixels is the live
 * canvas, premultiplied (for an opaque page, the same bytes as straight
 * RGBA; PSCAT_TRANSPARENT makes the page clear). pscat_copy_pixels gives
 * straight RGBA unless the handle was opened with PSCAT_PREMULTIPLIED (what
 * CoreGraphics wants).
 */
#ifndef PSCAT_H
#define PSCAT_H

#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

#define PSCAT_OK 0
#define PSCAT_ERROR 1
#define PSCAT_BAD_HANDLE (-1)
#define PSCAT_WRONG_THREAD (-2)

/* pscat_options.flags */
#define PSCAT_CONFINE_READS 1u  /* reads only inside read_roots and lib/ */
#define PSCAT_CAPTURE_OUTPUT 2u /* collect printed output for pscat_output */
#define PSCAT_PREMULTIPLIED 4u  /* pscat_copy_pixels copies premultiplied */
#define PSCAT_TRANSPARENT 8u    /* a transparent page instead of opaque white */

/* An interpreter: opaque. */
typedef struct pscat_interp pscat_interp;

/* How a handle is opened. All zeros (or a NULL pointer) is the default. */
typedef struct pscat_options {
    uint32_t width;     /* page in points; with height, a fixed page. Both 0:  */
    uint32_t height;    /*   US Letter, which the program's setpagedevice may change */
    double scale;       /* device pixels per point (dpi / 72); 0 for 1 */
    uint64_t max_steps; /* steps per run or call; 0 for no cap */
    uint64_t timeout_ms; /* wall-clock budget per run or call; 0 for none;
                            more than a year counts as a year */
    uint32_t flags;     /* PSCAT_* bits above */
    const char *const *read_roots; /* with PSCAT_CONFINE_READS: directories */
    size_t read_root_count;
    uint64_t reserved[4]; /* must be zero */
} pscat_options;

/* The library's version (static). */
const char *pscat_version(void);

/* A new interpreter, or NULL with the reason in pscat_open_error(). */
pscat_interp *pscat_open(const pscat_options *opts);
const char *pscat_open_error(void);

/* Free the handle. NULL is a no-op (0). */
int32_t pscat_close(pscat_interp *h);

/* Run program text to completion. On an error the page and operand stack
 * keep what the program did so far; the handle stays usable. */
int32_t pscat_run(pscat_interp *h, const char *source, size_t len);

/* Define `name` in the current dictionary: the inputs a procedure reads.
 * A non-finite number is refused (kind `argument`). */
int32_t pscat_define_number(pscat_interp *h, const char *name, double value);
int32_t pscat_define_int(pscat_interp *h, const char *name, int64_t value);
int32_t pscat_define_bool(pscat_interp *h, const char *name, int32_t value);
int32_t pscat_define_string(pscat_interp *h, const char *name, const char *bytes, size_t len);
int32_t pscat_define_numbers(pscat_interp *h, const char *name, const double *values, size_t count);

/* Call the procedure `name` by the /redraw convention; the picture is left
 * on the canvas. A name that is not defined is kind `undefined`, one that
 * is not a procedure `typecheck`; both change nothing. */
int32_t pscat_call(pscat_interp *h, const char *name);

/* Run the program's /init, if any; *ran (if ran is not NULL) is 1 if it
 * ran, 0 if the program has none. */
int32_t pscat_init(pscat_interp *h, int32_t *ran);

/* The canvas size in pixels; 0 for a bad, foreign or poisoned handle. */
uint32_t pscat_width(pscat_interp *h);
uint32_t pscat_height(pscat_interp *h);

/* The canvas, premultiplied RGBA, borrowed; *len (if len is not NULL) is
 * width * height * 4. NULL for a bad, foreign or poisoned handle. */
const uint8_t *pscat_pixels(pscat_interp *h, size_t *len);

/* Copy the canvas into buf when cap is large enough; returns the byte
 * count either way (pass NULL, 0 to ask). */
size_t pscat_copy_pixels(pscat_interp *h, uint8_t *buf, size_t cap);

/* The last error as JSON: {"kind", "message", "command", "line", "file",
 * "limit", "completed", "detail", "backtrace": [{"procedure", "element",
 * "excerpt", "line", "file"}]}; kind is the PostScript error name
 * (`undefined`, `limitexceeded`, ...), `panic`, or `argument` for a bad
 * argument. "completed" is true for a step or memory limit read after the
 * program had run to its end: every object ran, the count is over the cap. And as
 * the text the pscat command prints. Both empty after a success; NULL for
 * a bad or foreign handle. */
const char *pscat_error(pscat_interp *h);
const char *pscat_error_text(pscat_interp *h);

/* With PSCAT_CAPTURE_OUTPUT: what the program printed since the last call,
 * *len bytes, not NUL-terminated (at most 64 KiB, then a note). */
const uint8_t *pscat_output(pscat_interp *h, size_t *len);

/* The text a program draws (#1563). Recording is off until turned on, and
 * on stays on; pscat_call starts each picture with no text. pscat_shown_text
 * sets *json to the page's strings as JSON with pscat --text-json's keys:
 * {"width", "height", "strings": [{"text", "font", "size", "angle",
 * "box": [x0, y0, x1, y1], "ink": [x0, y0, x1, y1] or null}], "pages":
 * [{"width", "height", "strings"}]}, boxes in device pixels, y down from the
 * top (as hit regions take points); "pages" has one entry for each page the
 * program emitted (#1652), and text the clip hides is not listed. pscat_clear_shown_text forgets them, for a
 * host that draws again without erasing. */
int32_t pscat_set_text_recording(pscat_interp *h, int32_t on);
int32_t pscat_shown_text(pscat_interp *h, const char **json);
int32_t pscat_clear_shown_text(pscat_interp *h);

/* 1 if a panic poisoned the handle, 0 if not; -1 or -2 as above. */
int32_t pscat_poisoned(pscat_interp *h);

#ifdef __cplusplus
}
#endif

#endif /* PSCAT_H */
