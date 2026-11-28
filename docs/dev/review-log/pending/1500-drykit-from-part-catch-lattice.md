## drykit: a /From part's catch keeps its whole run's thinning lattice (PR #1511, issue #1500, 2026-11-28)

- **What changed / what to look at:** a dry-media stroke drawn in two pieces (`/To c` then `/From c`) on a curve now has the whole stroke's chalk texture along the second piece. Before, the second piece's tooth pattern was shifted along its whole length (77 levels on up to 326 pixels at 432 dpi). Only pieces with `/From` above 0 change; whole strokes and `/From 0 /To t` growth are byte-identical, and no tracked file moves.
- **Perceptual check:** "Crops of the repro cuts: whole stroke, two pieces before, two pieces after."
- **Reviewer:** PASS, round 1 (https://github.com/PSCatLabs/pscat/pull/1511#issuecomment-7246438079)

Constant-touch cubic cut at 0.15, the far end of the second piece (3x of 432 dpi); the whole stroke is the reference:

| whole stroke | before | after |
|---|---|---|
| ![whole](https://github.com/PSCatLabs/pscat/blob/e492941bc30de9a297214bc8b748f2b7ae1124ad/docs/dev/review-log/pending/1500-drykit-from-part-catch-lattice/const-cut0.15-whole.png?raw=true) | ![before](https://github.com/PSCatLabs/pscat/blob/e492941bc30de9a297214bc8b748f2b7ae1124ad/docs/dev/review-log/pending/1500-drykit-from-part-catch-lattice/const-cut0.15-before.png?raw=true) | ![after](https://github.com/PSCatLabs/pscat/blob/e492941bc30de9a297214bc8b748f2b7ae1124ad/docs/dev/review-log/pending/1500-drykit-from-part-catch-lattice/const-cut0.15-after.png?raw=true) |
