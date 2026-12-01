## Hit regions: hitregion/eohitregion, Interp::hit_regions_at, pscat --hit (PR #1600, issue #1565, 2026-12-01)

- **What changed / what to look at:** a new feature. Programs name shapes as they paint (`/ok hitregion fill`), and a host asks which names hold a point. Look at the overlays: each marked point is labelled with the names the query returned. There is also a new example, `examples/buttons.ps`. Existing renders are unchanged (two-binary identity check: 213 of 213 identical).
- **Perceptual check:** "Two overlapping named regions drawn in different colours. A query at points in each region, in the overlap and outside returns the expected names. An overlay image marks the query points."
- **Reviewer:** PASS, round 1 (https://github.com/PSCatLabs/pscat/pull/1600#issuecomment-7324558140)

| before | after |
|---|---|
| (new feature, no before) | ![overlap](https://github.com/PSCatLabs/pscat/blob/b10236c760dab6561de69f57be64edba9db8c8ce/docs/dev/review-log/pending/1565-hit-regions/overlap-overlay-after.png?raw=true) |
| (new feature, no before) | ![dialog](https://github.com/PSCatLabs/pscat/blob/b10236c760dab6561de69f57be64edba9db8c8ce/docs/dev/review-log/pending/1565-hit-regions/dialog-overlay-after.png?raw=true) |
| (new example) | ![buttons](https://github.com/PSCatLabs/pscat/blob/b10236c760dab6561de69f57be64edba9db8c8ce/docs/dev/review-log/pending/1565-hit-regions/buttons-after.png?raw=true) ![pressed](https://github.com/PSCatLabs/pscat/blob/b10236c760dab6561de69f57be64edba9db8c8ce/docs/dev/review-log/pending/1565-hit-regions/buttons-pressed-after.png?raw=true) |
