## Transfer functions: settransfer, setcolortransfer and their readbacks (PR #1591, issue #1267, 2026-12-01)

- **What changed / what to look at:** programs that call `settransfer`/`setcolortransfer` now run, and paint through the curve as Ghostscript does (before, they stopped at `undefined settransfer`). Rows: plain ramp, inverting transfer, gamma 0.45, per-channel setcolortransfer on a hue ramp.
- **Perceptual check:** "A grey ramp drawn with an inverting transfer function matches the same page in gs, side by side in the review sheet." pscat and gs differ by at most 1 level.
- **Reviewer:** PASS, round 1 (https://github.com/PSCatLabs/pscat/pull/1591, "Perceptual review, round 1")

| before | after | gs 10.07.1 |
|---|---|---|
| ![before](https://github.com/PSCatLabs/pscat/blob/2253331511cbea72fc782efb1b357b8f784d6455/docs/dev/review-log/pending/1267-transfer-functions/ramp-before.png?raw=true) | ![after](https://github.com/PSCatLabs/pscat/blob/2253331511cbea72fc782efb1b357b8f784d6455/docs/dev/review-log/pending/1267-transfer-functions/ramp-after.png?raw=true) | ![gs](https://github.com/PSCatLabs/pscat/blob/2253331511cbea72fc782efb1b357b8f784d6455/docs/dev/review-log/pending/1267-transfer-functions/ramp-gs.png?raw=true) |
