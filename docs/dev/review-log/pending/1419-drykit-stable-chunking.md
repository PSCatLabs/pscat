## drykit: a growing part keeps the whole stroke's chunks (PR #1586, issue #1419, 2026-12-01)

- **What changed / what to look at:** a growing `/From 0 /To t` stroke no longer changes pixels behind the pen when drykit's catch chunks change: crossing strokes at a low budget, and `/Tilt` chalk at its `/To 1` frame. Unchunked growth is byte-identical.
- **Perceptual check:** "Render frames of a growing chalk stroke at 3 to 4% steps and step through them: no frame changes the edge of the already-drawn part" (the 1500-piece clause is out of this PR's scope).
- **Reviewer:** PASS, round 1 (https://github.com/PSCatLabs/pscat/pull/1586#issuecomment-7305043718)

| before | after |
|---|---|
| ![before](https://github.com/PSCatLabs/pscat/blob/daf6e8857c55362a9f56c7c9fd3b71c56fdee26b/docs/dev/review-log/pending/1419-drykit-stable-chunking/growth-dkstroke-chunks-before.png?raw=true) | ![after](https://github.com/PSCatLabs/pscat/blob/daf6e8857c55362a9f56c7c9fd3b71c56fdee26b/docs/dev/review-log/pending/1419-drykit-stable-chunking/growth-dkstroke-chunks-after.png?raw=true) |
| ![before](https://github.com/PSCatLabs/pscat/blob/daf6e8857c55362a9f56c7c9fd3b71c56fdee26b/docs/dev/review-log/pending/1419-drykit-stable-chunking/growth-chalk-chunks-tilt-before.png?raw=true) | ![after](https://github.com/PSCatLabs/pscat/blob/daf6e8857c55362a9f56c7c9fd3b71c56fdee26b/docs/dev/review-log/pending/1419-drykit-stable-chunking/growth-chalk-chunks-tilt-after.png?raw=true) |
