## gallery: Still Water, a scene graph that draws and hit-tests itself (PR #1802, issue #1784, 2026-12-13)

- **What changed / what to look at:** a new gallery piece, `gallery/still_water.ps` (a lake at dusk built with `lib/oop.ps`; the reflection is painted only from the scene's hit-test answers). A new file, so there is no "before".
- **Perceptual check:** the issue has none; the reviewer judged against its stated intent (a gallery piece whose shapes, groups and transforms draw and hit-test from one `/outline`) and `TASTE.md`.
- **Reviewer:** PASS, round 1 (https://github.com/PSCatLabs/pscat/pull/1802#issuecomment-7671337654). Two polish notes (the reflection under the shore reads a little blocky; two pale streaks in the water, which are the lower clouds' reflections) are left for the parent epic.

| piece | after |
|---|---|
| Still Water | ![after](https://github.com/PSCatLabs/pscat/blob/5221ef323a302d5a878d7792aa7274fb06ab0e7b/gallery/renders/still_water.png?raw=true) |
