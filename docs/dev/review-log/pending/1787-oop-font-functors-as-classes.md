## oop 3d: font functors as classes (PR #1801, issue #1787, 2026-12-13)

- **What changed / what to look at:** a new example, `examples/oop_fontkit.ps`, draws each of eight text effects twice, a functor on the left and the same effect written as a class on the right. There is no before: the file is new and changes no existing render. Look for any row where the two columns differ.
- **Perceptual check:** the issue (#1787) states none; judged against its intent (the class version draws the same as the functor) and `docs/dev/TASTE.md`. The exact comparison is a pixel test, not this image.
- **Reviewer:** PASS, round 1 (https://github.com/PSCatLabs/pscat/pull/1801#issuecomment-7671297452), polish only (label alignment, tight bottom rows).

| after |
|---|
| ![after](https://github.com/PSCatLabs/pscat/blob/f52cb423cb35530818ec09d89d1f88098de7671d/docs/dev/review-log/pending/1787-oop-font-functors-as-classes/oop_fontkit-after.png?raw=true) |
