## drychalk: cut each /Tilt lane where the stroke is cut (PR #1579, issue #1420, 2026-11-30)

- **What changed / what to look at:** a `/Tilt` chalk stroke drawn as adjacent `/From`/`/To` pieces against the same stroke drawn whole. Before, a lane was cut at a fraction of its own trimmed length, so the cuts were scattered along the mark (dark patches at joins, a ragged growing tip). After, one line cuts every lane; only a faint hairline is left at the cut.
- **Perceptual check:** "A /Tilt stroke drawn as two or three adjacent pieces looks like the same stroke drawn whole: no visible change in the lane dropouts at the joins."
- **Reviewer:** PASS, round 1 (https://github.com/PSCatLabs/pscat/pull/1579#issuecomment-7302412342)

| before | after |
|---|---|
| ![before](https://github.com/PSCatLabs/pscat/blob/bd030520770a013f82c87890825f369cf84cc899/docs/dev/review-log/pending/1420-drychalk-tilt-lanes-by-position/tilt-joins-before.png?raw=true) | ![after](https://github.com/PSCatLabs/pscat/blob/bd030520770a013f82c87890825f369cf84cc899/docs/dev/review-log/pending/1420-drychalk-tilt-lanes-by-position/tilt-joins-after.png?raw=true) |
| ![before](https://github.com/PSCatLabs/pscat/blob/bd030520770a013f82c87890825f369cf84cc899/docs/dev/review-log/pending/1420-drychalk-tilt-lanes-by-position/tilt-growth-before.png?raw=true) | ![after](https://github.com/PSCatLabs/pscat/blob/bd030520770a013f82c87890825f369cf84cc899/docs/dev/review-log/pending/1420-drychalk-tilt-lanes-by-position/tilt-growth-after.png?raw=true) |
