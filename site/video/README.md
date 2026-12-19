# The explainer films

`news-explainer.mp4` and `news-product.mp4` (issue #1817) are the two films
on `site/news-on-pscat.html`, each with a poster frame. They are rendered by
[psanim](https://github.com/PSCatLabs/psanim) from
`examples/oop_psanim/news_explainer.ps` and `news_product.ps`. The site build
has no psanim, so the files are committed and `scripts/build_site.sh` copies
them to `assets/video/`.

To make them again, from the repository root, with psanim 0.2.0 and ffmpeg on
the PATH:

```sh
psanim render --read-root . examples/oop_psanim/news_explainer.ps \
  -o site/video/news-explainer.mp4 --crf 22 \
  --poster site/video/news-explainer.png --poster-at 16.5
psanim render --read-root . examples/oop_psanim/news_product.ps \
  -o site/video/news-product.mp4 --crf 22 \
  --poster site/video/news-product.png --poster-at 2.9
```

A change to the films also needs the reference frames in
`tests/data/oop_psanim/` made again (`notes/1817-news-explainer-videos.md`
has the commands).

## The live-surfaces films

`live-surfaces.mp4` (issue #1828) is the film on `site/live-surfaces.html`:
78 seconds, 1280 by 720, no sound. `live-frame.mp4`, `live-board.mp4` and
`live-radio.mp4` are the three loops on the same page, 960 by 600. All four
are the programs in `examples/` running; none is a screen recording.

```sh
psanim render --read-root . examples/live_film/film.ps \
  -o site/video/live-surfaces.mp4 --crf 22 \
  --poster site/video/live-surfaces.png --poster-at 36
psanim render --read-root . examples/live_frame.ps \
  -o site/video/live-frame.mp4 --crf 22 \
  --poster site/video/live-frame.png --poster-at 6
psanim render --read-root . examples/timeline_board.ps \
  -o site/video/live-board.mp4 --crf 22 \
  --poster site/video/live-board.png --poster-at 4.4
psanim render --read-root . examples/live_film/radio_loop.ps \
  -o site/video/live-radio.mp4 --crf 22 \
  --poster site/video/live-radio.png --poster-at 5
```

A change to the film also needs the reference frames in
`tests/data/live_film/` made again (`notes/1828-live-surface-showcases.md`
has the commands).
