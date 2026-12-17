## canvas: lib/canvas.ps, nested canvases that paint and hit-test themselves (PR #1829, issue #1825, 2026-12-16)

- **What changed / what to look at:** two new stills of a new specimen, `examples/canvas_frame.ps` (an evening picture frame built from 21 nested canvases): its first frame, and tick 128 of its script (lamp lit, the weather card brought forward, a doorbell notice). There is no "before": both images are new, and no existing render changed.
- **Perceptual check:** the issue has none; judged against its body: "runnable attractive composite widget specimen", with nested transformed and clipped surfaces, overlap and visibility on show.
- **Reviewer:** PASS, round 1 (https://github.com/PSCatLabs/pscat/pull/1829#issuecomment-7792654065). Four `polish:` notes: in the first frame the agenda card cuts the weather card's bar chart; at tick 128 the raised weather card's edge crowds the agenda's "NEXT" label, the doorbell notice sits close to the weather card's corner, and the second hand crosses the numeral 9.

| first frame | tick 128 |
|---|---|
| ![first frame](https://github.com/PSCatLabs/pscat/blob/c76a314ade85b2d165807c511e751ceb3576bebc/gallery/specimens/canvas_frame.png?raw=true) | ![tick 128](https://github.com/PSCatLabs/pscat/blob/c76a314ade85b2d165807c511e751ceb3576bebc/gallery/specimens/canvas_frame_later.png?raw=true) |
