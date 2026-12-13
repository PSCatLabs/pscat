## fontkit: font functors (PR #1775, issue #1773, 2026-12-12)

- **What changed / what to look at:** a new library, `lib/fontkit.ps`, turns an outline font into a new font with an effect: foil balloon, metal, outline, shadow, extrude, distress, ink bleed, warp, hand-lettered, typewriter, carved, glass, watercolor, embroidery, animation. Look at the new gallery piece *Hello Balloons*, which should read as silver foil letter balloons, and at the specimen sheet, which has one line per functor. No existing render changes, because the library is new.
- **Perceptual check:** (the issue has no separate check; its gallery criterion) "Gallery: a metallic balloon "HELLO" from Times-Roman as a showcase piece, plus a specimen sheet with one line per functor."
- **Reviewer:** PASS, round 1 (https://github.com/PSCatLabs/pscat/pull/1775#issuecomment-7660274362)

| before | after |
|---|---|
| (new piece, no before) | ![Hello Balloons](https://github.com/PSCatLabs/pscat/blob/aa58c3d94769f8b71aa5d25034b41ddd90ac67ac/gallery/renders/balloon_hello.png?raw=true) |
| (new specimen, no before) | ![fontkit specimen](https://github.com/PSCatLabs/pscat/blob/aa58c3d94769f8b71aa5d25034b41ddd90ac67ac/docs/functional-postscript/fontkit_specimen.png?raw=true) |
