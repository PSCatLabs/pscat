## oop 3e: retire the phase 1 prototype (PR #1809, issue #1788, 2026-12-13)

- **What changed / what to look at:** the three phase 1 sketches under `examples/oop/` are deleted and the gallery "Objects" group shows the `lib/oop.ps` programs instead, as 2x renders: the frame (morning and evening), the invoice and the font-functor classes. The scene graph is the existing Still Water piece. "Before" is the old sketch (1x, from the 1774 entry).
- **Perceptual check:** the issue has none; the reviewer judged against its intent (the sketches run on `lib/oop.ps`) and `TASTE.md`.
- **Reviewer:** PASS, round 1 (https://github.com/PSCatLabs/pscat/pull/1809#issuecomment-7675138540). Two polish notes: the evening agenda's "School run" row has no venue line or divider, and Still Water's cattails run to the bottom-left corner.

| before: old sketch | after |
|---|---|
| ![before](https://github.com/PSCatLabs/pscat/blob/46218e93acc6ba5c8519e08300d230c7bbd8a5a5/docs/dev/review-log/pending/1774-oop-postscript-sketches/frame_widgets-after.png?raw=true) | ![morning](https://github.com/PSCatLabs/pscat/blob/a583a656f7e3849476fcd76d790a013cbdde632e/gallery/specimens/oop_frame_morning.png?raw=true) ![evening](https://github.com/PSCatLabs/pscat/blob/a583a656f7e3849476fcd76d790a013cbdde632e/gallery/specimens/oop_frame_evening.png?raw=true) |
| ![before](https://github.com/PSCatLabs/pscat/blob/46218e93acc6ba5c8519e08300d230c7bbd8a5a5/docs/dev/review-log/pending/1774-oop-postscript-sketches/invoice-after.png?raw=true) | ![after](https://github.com/PSCatLabs/pscat/blob/a583a656f7e3849476fcd76d790a013cbdde632e/gallery/specimens/oop_invoice.png?raw=true) |
| ![before](https://github.com/PSCatLabs/pscat/blob/46218e93acc6ba5c8519e08300d230c7bbd8a5a5/docs/dev/review-log/pending/1774-oop-postscript-sketches/scene_graph-after.png?raw=true) | ![after](https://github.com/PSCatLabs/pscat/blob/a583a656f7e3849476fcd76d790a013cbdde632e/gallery/renders/still_water.png?raw=true) |
| (new) | ![after](https://github.com/PSCatLabs/pscat/blob/a583a656f7e3849476fcd76d790a013cbdde632e/gallery/specimens/oop_fontkit.png?raw=true) |
