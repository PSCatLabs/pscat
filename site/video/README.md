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
