## oop 3b: picture-frame widgets showcase (PR #1804, issue #1785, 2026-12-13)

- **What changed / what to look at:** a new example, `examples/oop_frame_widgets.ps`, grown from the phase 1 sketch (the "before", at its own 900x520): a 1280x800 smart picture frame of widget classes, painted twice from two data dictionaries with no code change. The three polish notes of #1776's review are fixed: the degree sign is the font's own, the house roof sits on the wall, and the evening agenda card fills from tomorrow.
- **Perceptual check:** the issue has none; the reviewer judged against its stated intent (a picture frame that repaints from data, the three polish notes) and `TASTE.md`.
- **Reviewer:** PASS, round 1 (https://github.com/PSCatLabs/pscat/pull/1804#issuecomment-7672408588). Three polish notes: the "School run" row has no venue line so its row looks looser, the near hills in the night picture are very dark (suits night), and the morning agenda has some space below "Film night".

| before: the sketch (900x520, both states) | after: morning (data file 1) | after: evening (data file 2) |
|---|---|---|
| ![before](https://github.com/PSCatLabs/pscat/blob/17745969b8b36935f4bb6791e6bde355a4f399d1/docs/dev/review-log/pending/1785-oop-frame-widgets/sketch-before.png?raw=true) | ![morning](https://github.com/PSCatLabs/pscat/blob/17745969b8b36935f4bb6791e6bde355a4f399d1/docs/dev/review-log/pending/1785-oop-frame-widgets/frame-morning-after.png?raw=true) | ![evening](https://github.com/PSCatLabs/pscat/blob/17745969b8b36935f4bb6791e6bde355a4f399d1/docs/dev/review-log/pending/1785-oop-frame-widgets/frame-evening-after.png?raw=true) |
