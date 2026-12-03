## Shown text: Interp::shown_text and pscat --text-json, the strings a render drew with device boxes (PR #1645, issue #1563, 2026-12-02)

- **What changed / what to look at:** a new opt-in host feature (`Interp::set_text_recording`, `Interp::shown_text`, `pscat --text-json FILE`). Look at the overlay: each red rectangle is a box the API returned for one string. No existing render changes (two-binary identity over the whole corpus: 214 of 214 identical, and 214 of 214 identical with recording on versus off).
- **Perceptual check:** "Render a page with three `show` strings at known positions to PNG, and overlay the returned boxes on the image. Each box covers its text."
- **Reviewer:** PASS, round 1 (https://github.com/PSCatLabs/pscat/pull/1645#issuecomment-7365105315)

| before | after |
|---|---|
| (new feature, no before) | ![three strings with their boxes](https://github.com/PSCatLabs/pscat/blob/6d0e560f9db934d498265ba64718c4a90c736e0a/docs/dev/review-log/pending/1563-shown-text/three-strings-boxes.png?raw=true) |
