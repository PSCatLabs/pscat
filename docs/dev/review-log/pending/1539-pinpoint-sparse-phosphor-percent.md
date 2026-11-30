## pixel faces: /Pinpoint-Sparse, a 6-column 9-pin face; Phosphor's % as two rings (PR #1541, issue #1539, 2026-11-29)

- **What changed / what to look at:** `%` in /Phosphor and /Phosphor-Scan is now two 3x3 rings and a diagonal. The rings' sides are one pixel, not the face's two-pixel stems: two rings with two-pixel sides and a diagonal do not fit in the 7-column glyph box. The diagonal keeps the slash's two-pixel stroke. New face /Pinpoint-Sparse: a 6-column cell, a one-dot period, and dots that stay apart when a host draws them from /Bitmaps. Draft and NLQ are unchanged (only the specimen's layout moved).
- **Perceptual check:** the issue has no separate check section. From its acceptance: "the identity check shows every existing render identical except text containing `%` in Phosphor; the perceptual review passes". Its intent: a `%` that "reads as two rings and a diagonal at the usual terminal cell sizes", and "dot impressions stay visibly separate when a host draws its own dots from the bitmaps".
- **Reviewer:** PASS, round 2 on the final glyphs (https://github.com/PSCatLabs/pscat/pull/1541#issuecomment-7261444819); round 1 also PASS.

| before | after |
|---|---|
| ![before](https://github.com/PSCatLabs/pscat/blob/736d4c20dab6f0dc52b04a34ad4a8a8c610e6bc7/docs/dev/review-log/pending/1539-pinpoint-sparse-phosphor-percent/phosphor-terminal-before.png?raw=true) | ![after](https://github.com/PSCatLabs/pscat/blob/736d4c20dab6f0dc52b04a34ad4a8a8c610e6bc7/docs/dev/review-log/pending/1539-pinpoint-sparse-phosphor-percent/phosphor-terminal-after.png?raw=true) |
| ![before](https://github.com/PSCatLabs/pscat/blob/736d4c20dab6f0dc52b04a34ad4a8a8c610e6bc7/docs/dev/review-log/pending/1539-pinpoint-sparse-phosphor-percent/printer-before.png?raw=true) | ![after](https://github.com/PSCatLabs/pscat/blob/736d4c20dab6f0dc52b04a34ad4a8a8c610e6bc7/docs/dev/review-log/pending/1539-pinpoint-sparse-phosphor-percent/printer-after.png?raw=true) |
| ![before](https://github.com/PSCatLabs/pscat/blob/e219e7dc166247dd343e6153bb4b8b97fbe71621/docs/dev/design/retro_fonts/specimen.png?raw=true) | ![after](https://github.com/PSCatLabs/pscat/blob/736d4c20dab6f0dc52b04a34ad4a8a8c610e6bc7/docs/dev/design/retro_fonts/specimen.png?raw=true) |

## Pinpoint-Sparse: a full-height 7-row # (PR #1542, issue #1539 follow-up, 2026-11-29)

- **What changed / what to look at:** `#` in /Pinpoint-Sparse only is now seven rows tall (it was five dots high) with 20 dots instead of 16, leaning like an italic `#`, so a host that builds big letters from `#` (psanim's Banner film) prints as dark as with its own 7-row `#`. Look at the three regions of the crop: a 64 pt zoom, 9-11 pt running text, and a 13.5 pt banner built from `#`. The cell and every other glyph are unchanged.
- **Perceptual check:** #1539 has no separate check section; its intent is dot impressions that stay visibly separate and legible at small sizes. This PR has no written scope on the issue (the psanim ask came through the dispatcher), so the reviewer judged against the issue body.
- **Reviewer:** PASS, round 1 (https://github.com/PSCatLabs/pscat/pull/1542#issuecomment-7264891984)

| before | after |
|---|---|
| ![before](https://github.com/PSCatLabs/pscat/blob/661ec625656a6a65ef01326e7d2531fb5a6e0dfa/docs/dev/review-log/pending/1539-pinpoint-sparse-phosphor-percent/sparse-hash-before.png?raw=true) | ![after](https://github.com/PSCatLabs/pscat/blob/661ec625656a6a65ef01326e7d2531fb5a6e0dfa/docs/dev/review-log/pending/1539-pinpoint-sparse-phosphor-percent/sparse-hash-after.png?raw=true) |
| ![before](https://github.com/PSCatLabs/pscat/blob/486ba2b7d6349b4a5f988fb1d43929de2e5df0bc/docs/dev/design/retro_fonts/specimen.png?raw=true) | ![after](https://github.com/PSCatLabs/pscat/blob/661ec625656a6a65ef01326e7d2531fb5a6e0dfa/docs/dev/design/retro_fonts/specimen.png?raw=true) |
