## Transparency groups: where a group's time goes (issue #1495, 2026-11-28)

psanim measured painting inside a group (`begingroup`/`endgroup`, #1406) at
2 to 3 times the same painting on a psanim layer (psanim PR #117). This note
gives the split and the one change made. Output is byte-identical, except near a tight `--max-memory` cap ("Memory preflight" below).

### Measurement

The programs are 1280x720 pages, each iteration an opaque white
full-canvas `rectfill`, then the body: a full-canvas `rectfill`, or 24
overlapping discs of radius 150. They use a release build and CPU seconds
(user+sys). Each figure is the minimum of 5 to 7 runs, divided by the
iteration count. Load average was 8 to 110 (other agents), so the
figures are loose and nothing was tuned on them.

| what (per 1280x720 iteration) | ms |
|---|---|
| opaque full-canvas `rectfill` on the page | about 0.15 |
| `0.5 setalpha` full-canvas fill on the page (16-bit integer loop) | about 2.3 |
| `<< /Alpha 0 >> begingroup body endgroup` (layer made, painted, dropped: no scan, no composite) | about the page's cost |
| empty group (layer made, blank layer scanned) | about 0.2 |
| the same opaque fill on a page whose shadow is allocated (after a group) | about 0.1 more |
| group with an opaque full-canvas body: the composite at `endgroup` | about 3.2 |
| group with a `0.5 setalpha` body: the translucent paint into the layer | about 1.6 |
| group with a `0.5 setalpha` body: the composite (layer has a 16-bit shadow) | about 4.5 |

The macOS `sample` profiler agrees. `Gfx::finish_group`, which has the
composite inlined, holds about 90% of the samples of the full-canvas group
program. It holds 1912 samples against 802 for all fills of the disc
program.

**Cause.** Making and clearing the layer costs almost nothing (`Pixmap::new`
is a zeroed allocation). The painting inside a group costs what it costs on
the page. The extra is the composite at `endgroup`. Every pixel of every
painted row goes once more through the page's 16-bit shadow (#731), as
an f32 blend, with the bucket check on both shadows. That moves about 12
bytes a pixel each way. Whether 8 bits would be cheaper is measured below
(within pscat it is not). The 16-bit composite is what makes a stack of faint groups
reach the arithmetic colour (`notes/1406-transparency-groups.md`), so it
stays. After a group the page's shadow covers every row it touched, and
later opaque fills there also note their colour in it (`note_opaque`). That
costs about 0.1 ms on a full canvas.

### Change (byte-identical but for a tight memory cap)

- **The scan records each painted row's span:** the first to the last
  pixel that is not transparent at 8 bits or in the layer's shadow. Only that span is
  composited, through the 16-bit path and the 8-bit fallback alike. A pixel
  outside it is transparent in both. The old loop skipped such a pixel
  without writing anything (`sa <= 0`, and `s[3] == 0` in `composite_row8`),
  so the result is the same.
- **The composite loop is now one loop per case:** with or without the
  layer's shadow, Normal or Multiply. Bounds checks are gone. The four lanes
  of a pixel run one formula, since source-over's alpha is the same
  expression as its colours. Every float operation is the old one, in the
  old order: `f32(v) * FROM_U16 * g` is not refactored, there is no `mul_add`,
  and `.round()` is unchanged. Only `1 - sa` and `1 - da` are computed once
  per pixel instead of once per channel, which gives the same value. The
  old loop is kept, under `#[cfg(test)]`, as `composite_layer_reference`.
  `deep::tests::the_group_composite_matches_the_reference_loop` holds the new
  loop to it bit for bit, on both the 8-bit page and the 16-bit shadow. It
  covers 400 random rows, both blends, with and without a layer shadow, fresh,
  faint and stale shadows on both sides, group alphas from 0.001 to 1, and a
  transparent margin for the span. Hoisting `FROM_U8 * g` makes it fail.
- **Step limit: unchanged.** The work charged to `--max-steps` is still
  every scanned pixel plus a whole row per painted row, not the span, and it
  is looked at in the same places (every `GROUP_POLL_ROWS` rows). A run under
  `--max-steps` therefore stops at the same row, with the same page.
- **Time limit: same cadence, not the same stopping point.** `--max-time` is
  looked at in the same places, but it reads the clock
  (`LimitProbe::check`). A faster composite can get further through its rows
  before the deadline passes, so a run stopped by time inside `endgroup` can
  leave a different, further-composited page. That was true of any speed
  change; a time-limited render was never reproducible.
- **Memory limit: one exception to byte identity.** See "Memory preflight"
  below.

### After

`scripts/bench_compare.sh`, base = `feature/0.8.0` at ac349eba, CPU seconds,
min / median of 5. The control is the base binary run again.

Two sessions. "Quiet" is load average 8 to 34. "Loaded" is load 55, with the test
suite running beside it. The programs are 1280x720: 200 iterations of the
full-canvas body, or 100 of the 24 discs.

| program | quiet: base / head / control (min) | loaded: base / head / control (min) |
|---|---|---|
| group, opaque full-canvas body | 0.70 / 0.67 / 0.70 | 1.21 / 1.19 / 1.28 |
| group, `0.5 setalpha` full-canvas body | 1.25 / 1.06 / 1.25 | 1.32 / 1.30 / 1.36 |
| group, 24 discs | 1.06 / 0.86 / 1.04 | 0.55 / 0.48 / 0.57 |
| group, 24 discs at `0.5 setalpha` | n.m. | 0.72 / 0.62 / 0.72 |
| page only, 24 discs (no group) | n.m. | 0.26 / 0.26 / 0.26 |

Figures are CPU seconds for the whole run. The disc groups gain 13 to 19%
in both sessions. The translucent full-canvas group gains 15% quiet but
sits inside the control's spread loaded. The opaque full-canvas group does
not move beyond noise: its span is the whole row, and what remains is the
16-bit pass itself (loads, stores, per-channel rounding).

**The 8-bit question.** Is the 16-bit shadow why a pscat group costs more
than a psanim layer? This was measured inside pscat. `--max-memory 16` turns
the shadow off at 1280x720 (a page of it is 7.4 MB, over a quarter of the
cap) but leaves room for the layer, so `endgroup` takes the 8-bit fallback
(`composite_row8`). Head binary, load 90, CPU seconds over 5 runs:

| program | 16-bit (plain) | 8-bit (`--max-memory 16`) |
|---|---|---|
| group, opaque full-canvas body | 1.23 to 1.39 | 1.38 to 1.44 |
| group, `0.5 setalpha` body | 1.75 to 1.89 | 1.57 to 1.84 |
| group, 24 discs | 0.70 to 0.79 | 0.97 to 1.04 |

pscat's 8-bit composite is no cheaper. It is also a scalar f32 loop per
pixel. With this change it composites only each row's span too, but it has
no per-case loops. So the 16-bit shadow is not
what separates a pscat group from a psanim layer. The likelier difference is
that psanim's 8-bit composite runs through tiny-skia's SIMD (lowp) pipeline.
That is a guess: it was not profiled from here.

**Identity.** `scripts/identity_check.sh --base-bin/--head-bin` over all
173 tracked `examples/`, `gallery/` and `selftest/drivers/` files: 212 of
212 pages identical. Four files were skipped because they fail identically
in both trees: `examples/hybrid/compare_{ferry,menu_card,panel,sky_talk}.ps`.
That corpus has **no** groups (`begingroup` appears only under `tests/`), so
it shows only that the paths outside a group are unchanged. The group path
rests on the oracle test above and on 13 probe programs, each rendered by
both binaries under 7 options: plain, `--dpi 144`, `--max-memory 32`
(shadow on), `--max-memory 4` (shadow off, the 8-bit path), `--bands 3`,
`--transparent` and `--max-steps 20000`. All 91 renders are
byte-identical, errors included. The probes cover faint marks in a group, a
stroke over a translucent fill in a group (a stale layer shadow),
Multiply, nesting, a clipped group, a group in a pattern `PaintProc`, text,
and a 1000-group faint stack. A single 1280x720 group was also run under
`--max-steps` 900 to 5000. At 1500, 2000, 2400 and 2700 the limit fires
inside `endgroup`, and the partly composited PNGs and the error text are
identical in both binaries, so the poll cadence and the charging are
unchanged. The change has no head-only behaviour, so `identity_check` had
no negative control (`--control`). The two binaries differ (SHA-1
`fcb5ca7a...` base, `3d5830a9...` head), which shows each tree ran its own.

**Memory preflight: the exception to byte identity.** The row list's
element grew from one `usize` to three, so it holds about 11 KB more at 720
rows. Two things follow under a tight `--max-memory`.

1. `endgroup` asks for the larger list before making it, so a run whose
   remaining budget falls in that window gets `limitexceeded (memory)` where
   it did not.
2. The list is still held when `endgroup` asks whether the page's 16-bit
   shadow rows fit (Codex round 1, finding 1). Under a cap that the larger
   list tips over, head takes the 8-bit fallback where base allocates the
   shadow. The run then holds less memory, so a later allocation can succeed
   in head where it failed in base, and stacked faint groups composite at 8
   bits instead of 16.

Measured with Codex's repro: a 32x720 page under `--max-memory 1`, a 695,000
byte string as padding, then one `<< /Alpha 0.001 >>` white group over black.
- **Repro with the later 180,000 byte string:** base prints `group-done` and
  then fails with `limitexceeded (memory)` at that `string`; head finishes
  with exit 0. The PNGs are pixel-identical (0 of 23,040 pixels differ). One
  group at alpha 0.001 rounds to 0 on both paths.
- **Without the later string:** both binaries exit 0, and the PNGs are
  identical (0 of 23,040).
- **1000 such groups under the same cap:** base fails with
  `limitexceeded (memory)` at a `rectfill` inside one of the groups. Head
  finishes at 8 bits, with the page still black. Uncapped, both binaries
  reach level 161, identical. The PNGs of the capped runs are identical,
  both black, but the outcomes differ: base errors, head completes with the
  8-bit result (161 levels short of the uncapped page).

So no completed render in both binaries was found to differ by a pixel.
What changes is where a run near the cap stops, and whether it completes
on the 8-bit path. Behaviour is left as it is: the allocation is checked
before it is made in both cases.

### Not done

- An integer composite (as `over_span` does for a translucent fill) would
  round differently by up to a level. That is a visible-output change
  (tier b), and the page's own translucent fill, already integer, measured
  only about a third cheaper than the composite. It is not worth it on these
  numbers.
- An 8-bit composite for groups would trade the 16-bit design (a correctness
  choice, #731/#1406) for speed. Not done.
- Cropping the layer to the clip or the painted box (#1406's "Not done")
  would save the blank-row scan, about 0.2 ms a group at 1280x720. Not done.
