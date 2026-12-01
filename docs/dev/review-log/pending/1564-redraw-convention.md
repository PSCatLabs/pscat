## A /redraw convention for interactive programs: redraw_init, redraw_named, redraw and pscat --call (PR #1592, issue #1564, 2026-12-01)

- **What changed / what to look at:** a new example, `examples/gauge.ps`, drawn three times by `pscat --call redraw --define value=...`; nothing existing renders differently.
- **Perceptual check:** "Run the example with three input values and the frames show the three states. A second call with the same input gives the same pixels."
- **Reviewer:** PASS, round 1 (the PR's "Perceptual review, round 1" comment)

| before (no call: a blank page) | after (value 0.15, 0.55, 0.95) |
|---|---|
| ![before](https://github.com/PSCatLabs/pscat/blob/3dec3f8f50347b73824d3065d81c71108810152f/docs/dev/review-log/pending/1564-redraw-convention/gauge-states-before.png?raw=true) | ![after](https://github.com/PSCatLabs/pscat/blob/3dec3f8f50347b73824d3065d81c71108810152f/docs/dev/review-log/pending/1564-redraw-convention/gauge-states-after.png?raw=true) |
