## Polish: oop_desk strip, the evening frame and Still Water (issue #1816, 2026-12-14)

Polish from the reviews of #1811, #1785 and #1784. Output changes only: `gallery/specimens/oop_desk.png`,
`gallery/specimens/oop_frame_evening.png` and `gallery/renders/still_water.png` are re-rendered (2x, byte-for-byte
reproducible from the committed sources before the change). `lib/` and `src/` are untouched.

### `examples/oop_psanim/desk.ps`

| Finding | Fix |
|---|---|
| Status at tick 60 ran ahead of the gauge (66% under "72%") | The gauge eases 13% of the way a tick, so it needs about 30 ticks to read its goal. The `/Build` message now arrives at script tick 35 (heard at 36, it was 45/46), and the strip shows frame 70, the last frame before the Build window is lifted. The gauge reads 72%. Moving the message was needed: with it at 45, the latest frame before the lift would read 70%. |
| Dial hand near one o'clock under "back to twelve" (tick 105) | The strip shows frame 97, one tick after the reset heard at 96 (the hand turns 2.4 degrees a tick and has stepped twice, 4.8 degrees). |
| Pointer covered the "Resume" label (tick 30) | The Pause button is 124 wide (was 92) and the script presses it at x 58, its left end, so the pointer glyph (13 points wide) stops short of the label, which now starts at about x 84. |
| Small type in the windows | Window titles 12 to 16, button captions 12 to 15, gauge number 20 to 24, gauge caption 11 to 14 (and a little darker). The page, the cells and the 0.75 scale are unchanged. |

The strip is now ticks 0, 30, 70, 84, 97, 140. `tests/oop_psanim.rs` only changes the tick the gauge line is heard
(46 to 36). The other tests press by their own coordinates; (97, 195) is still inside the wider button, so the `4.2,97,195,1`
clicks.csv example in the header and in the design note still presses it.

### Evening picture frame

The "School run" row had no venue, so its row looked looser than its neighbours. The data file now gives it one
(`Pebble Lane School`, made up). The widget still draws a venue-less row as before (a row with an empty venue is legal
data; it is only the evening sample that looked uneven). The morning data is unchanged and its render is identical.

### Still Water

The reed blades ran off the left edge (x from -6, with bends of up to 23 points). They now start at x 30 and the three
cattails moved 36 points right. The random sequence is untouched, so the cluster has the same shape.
`tests/oop_scene_graph.rs` (draw and hit agree) passes.

### What depends on the desk

- `site/news-on-pscat.html` and `docs/design/news-on-pscat.md` section 7 show `oop_desk.png` and describe its six
  moments in the same order; both captions still hold. The site copies the committed PNG at build time.
- `examples/oop_psanim/news_scenes.ps` is a separate port of the canvas objects and never runs `desk.ps`, so the films
  (`site/video/*.mp4`) are untouched. They now differ from `desk.ps` in type size and button width, which is harmless.
- The psanim rows of section 7 (150 frames identical to `/DeskFrameAt k`, step counts) are a dated hand run on the old
  file. `psanim` was not available here, so they were not re-run; the change does not touch the psanim hook (`animation`
  branch), only the script, sizes and fonts that both hosts share.

### Left from the issue's comment (films, not re-rendered here)

The five items from #1817's review (dash stubs at card corners, the tight layers row and the empty right half, a parcel
over its arrow and a dim client card, "four phases" in the site page, the frame 436 margin) are in the films' lane
and need the films re-rendered, so this PR says `Refs #1816`.
