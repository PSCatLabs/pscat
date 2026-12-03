/*
 * The C ABI from real C (#1562): two handles, different programs in each,
 * /redraw called with new inputs, pixels read back, errors read, closed.
 * scripts/capi_smoke.sh builds and runs it; it exits nonzero on the first
 * check that fails. tests/capi.rs checks the same pixels against the
 * pscat command.
 */
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#include "pscat.h"

static int failures = 0;

#define CHECK(cond)                                                        \
    do {                                                                   \
        if (!(cond)) {                                                     \
            fprintf(stderr, "%s:%d: check failed: %s\n", __FILE__,         \
                    __LINE__, #cond);                                      \
            failures++;                                                    \
        }                                                                  \
    } while (0)

static int run(pscat_interp *h, const char *src) {
    return pscat_run(h, src, strlen(src));
}

/* Columns of the top row whose red channel is `red`. */
static size_t columns(pscat_interp *h, uint8_t red) {
    size_t len = 0;
    const uint8_t *px = pscat_pixels(h, &len);
    uint32_t w = pscat_width(h);
    size_t n = 0;
    if (px == NULL || len < (size_t)w * 4) return 0;
    for (uint32_t x = 0; x < w; x++)
        if (px[x * 4] == red) n++;
    return n;
}

int main(void) {
    printf("pscat %s\n", pscat_version());

    pscat_options bar_opts;
    memset(&bar_opts, 0, sizeof bar_opts);
    bar_opts.width = 40;
    bar_opts.height = 20;
    pscat_interp *bar = pscat_open(&bar_opts);
    CHECK(bar != NULL);

    pscat_options disc_opts;
    memset(&disc_opts, 0, sizeof disc_opts);
    disc_opts.width = 60;
    disc_opts.height = 60;
    disc_opts.flags = PSCAT_CAPTURE_OUTPUT;
    pscat_interp *disc = pscat_open(&disc_opts);
    CHECK(disc != NULL);
    if (bar == NULL || disc == NULL) {
        fprintf(stderr, "open: %s\n", pscat_open_error());
        return 1;
    }

    CHECK(run(bar, "/value 0 def /redraw { 0.2 0.5 0.8 setrgbcolor "
                   "0 0 value 40 mul 20 rectfill } def") == PSCAT_OK);
    CHECK(run(disc, "/r 5 def /redraw { (drawing) = 1 0 0 setrgbcolor "
                    "30 30 r 0 360 arc fill } def") == PSCAT_OK);

    /* The bar grows with its input: 10, 20 and 40 of 40 columns. */
    double values[] = {0.25, 0.5, 1.0};
    size_t want[] = {10, 20, 40};
    for (int i = 0; i < 3; i++) {
        CHECK(pscat_define_number(bar, "value", values[i]) == PSCAT_OK);
        CHECK(pscat_call(bar, "redraw") == PSCAT_OK);
        CHECK(columns(bar, 51) == want[i]);
    }

    /* The disc, in its own handle, is unaffected by the bar's inputs. */
    CHECK(pscat_define_number(disc, "r", 25) == PSCAT_OK);
    CHECK(pscat_call(disc, "redraw") == PSCAT_OK);
    size_t len = 0;
    const uint8_t *px = pscat_pixels(disc, &len);
    CHECK(len == 60 * 60 * 4);
    if (px != NULL && len == 60 * 60 * 4) {
        const uint8_t *centre = px + (30 * 60 + 30) * 4;
        CHECK(centre[0] == 255 && centre[1] == 0 && centre[2] == 0);
        CHECK(px[0] == 255 && px[1] == 255 && px[2] == 255); /* corner */
    }
    const uint8_t *out = pscat_output(disc, &len);
    CHECK(out != NULL && len == 8 && memcmp(out, "drawing\n", 8) == 0);

    /* A copy, sized first. */
    size_t size = pscat_copy_pixels(bar, NULL, 0);
    CHECK(size == 40 * 20 * 4);
    uint8_t *copy = malloc(size);
    CHECK(copy != NULL && pscat_copy_pixels(bar, copy, size) == size);
    free(copy);

    /* Text the picture shows, from a string input. */
    CHECK(pscat_set_text_recording(bar, 1) == PSCAT_OK);
    CHECK(pscat_define_string(bar, "word", "hi", 2) == PSCAT_OK);
    CHECK(run(bar, "/Helvetica findfont 10 scalefont setfont "
                   "/redraw { 2 5 moveto word show } def") == PSCAT_OK);
    CHECK(pscat_call(bar, "redraw") == PSCAT_OK);
    const char *text = NULL;
    CHECK(pscat_shown_text(bar, &text) == PSCAT_OK);
    CHECK(text != NULL && strstr(text, "\"text\":\"hi\"") != NULL);
    if (text != NULL) printf("shown text: %s\n", text);

    /* Errors: a code, then the details. */
    CHECK(pscat_call(bar, "nosuch") == PSCAT_ERROR);
    printf("error text: %s\n", pscat_error_text(bar));
    printf("error json: %s\n", pscat_error(bar));
    CHECK(strstr(pscat_error(bar), "\"kind\":\"undefined\"") != NULL);
    CHECK(run(bar, "1 0 div") == PSCAT_ERROR);
    CHECK(strstr(pscat_error_text(bar), "undefinedresult") != NULL);
    CHECK(run(bar, "1 pop") == PSCAT_OK);
    CHECK(strcmp(pscat_error(bar), "") == 0);

    /* Null and closed handles are refused, not dereferenced. */
    CHECK(pscat_call(NULL, "redraw") == PSCAT_BAD_HANDLE);
    CHECK(pscat_close(NULL) == PSCAT_OK);
    CHECK(pscat_close(bar) == PSCAT_OK);
    CHECK(pscat_call(bar, "redraw") == PSCAT_BAD_HANDLE);
    CHECK(pscat_close(disc) == PSCAT_OK);

    /* A bad option is refused with a reason. */
    pscat_options bad;
    memset(&bad, 0, sizeof bad);
    bad.width = 40;
    CHECK(pscat_open(&bad) == NULL);
    CHECK(strlen(pscat_open_error()) > 0);

    if (failures) {
        fprintf(stderr, "%d check(s) failed\n", failures);
        return 1;
    }
    printf("ok\n");
    return 0;
}
