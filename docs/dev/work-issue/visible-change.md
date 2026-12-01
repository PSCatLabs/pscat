# work-issue: what counts as a visible change in pscat, and how to render it

Repo-local half of the work-issue skill's perceptual review
(`.claude/skills/work-issue/references/perceptual-review.md`), named by `SDLC.md`'s
`work_issue.references.visible_change` (#1547). The skill file says how the tiers, the reviewer and
the review log work in any repo; this file says which pscat changes are visible and how to make the
before/after images. The identity check and its flags are in [`checklist.md`](checklist.md), "Step 5
checklist (pscat)" item 4.

## What counts as a visible render change (pscat)

Mechanical first, judgement only for `src/`:

- It changes a committed render output: `gallery/renders/`, or a specimen image under `docs/` that the
  gallery manifest or a guide shows. Illustrations in `notes/`, design evidence and the review log's own
  crops are not render outputs.
- It touches anything under `lib/fonts/` or `lib/styles/` (faces, style packs, their `specimen*.png`):
  visible. `--loader` does not search those subdirectories.
- It touches `lib/<name>.ps`, `gallery/*.ps`, `examples/*.ps` or `selftest/drivers/`: visible, unless
  `scripts/identity_check.sh` (`docs/dev/work-issue/checklist.md`, "Step 5 checklist (pscat)" item 4) reports every page identical
  **without** `--expect-diff`, over a pick that covers every file the change can reach: `--loader` for
  each changed lib (the pick is transitive), `--files` for each changed `.ps` file. A pass that needed
  `--expect-diff` is visible by definition.
- It touches `src/`: run the two-binary identity check (`--base-bin/--head-bin`) over the whole corpus,
  `--files` listing every tracked `examples/*.ps`, `gallery/*.ps` and `selftest/drivers/*.ps`, whatever
  the change looks like, with a `--control` that only the head binary renders differently. Identical
  with a holding control means tier (a); anything else, or a run without a control, is visible, except for the two cases
  below. The implementer's belief that a change cannot reach pixels is not a check.
  - **A limit-path change** (`--max-time`, `--max-memory`, `--max-steps`; #604, #724) acts only under its flag, so a
    PostScript control cannot differ without it. Pass the flag to every render with `--pscat-args`, for example
    `--pscat-args "--max-steps 10000000"` (high enough that the whole corpus still renders), and write the control to
    hit that limit. The negative control then carries the limit path like any other.
  - **A change confined to non-render strings (#709):** MCP tool metadata (`tools/list` descriptions), `--help` or
    error text, or a subcommand that never runs PostScript. No PostScript driver can render differently, so the
    `--control` rule cannot be met and must not be argued around by hand. The route is: (1) an out-of-band control
    that proves the two binaries are the ones you think: run both on the surface that changed and show they differ
    (the base binary rejects the new subcommand or flag with a nonzero exit and the head accepts it, or a
    `tools/list` or `--help` diff), commands and outputs pasted into the PR; (2) a reduced two-binary identity run,
    `--files` with the always-on image drivers (`%%IdentityCorpus: always`) plus about ten representative `examples/`,
    `gallery/` and `selftest/drivers/` files, run without `--control` (the script warns and still exits 0); (3) the PR
    names the changed functions or modules and says none is on the render path. With all three it is tier (a). Without
    the out-of-band control, or with a changed function the render path calls, the whole-corpus rule above applies.
- It touches `fonts/`: visible. No loader picks the files a font reaches.

## Render DPIs

Render at the resolution the output is judged at, or a before/after comparison and an identity check
disagree with what the owner sees. Where each number comes from:

| Output | DPI and page | Source |
|---|---|---|
| `gallery/*.ps` stills (`gallery/renders/*.png`) | 2x supersampled: 144 effective; page from the file's `%%BoundingBox: 0 0 W H` (the manifest's `page` matches) | `gallery/README.md` "Re-rendering the stills"; `identity_check.sh --gallery-dpi` (default 144) |
| `examples/*.ps` | 72; page from the file's `%%BoundingBox: 0 0 W H` | `identity_check.sh --dpi` (default 72) |
| `selftest/drivers/*.ps` | 72; page from `%%SelfTestPage: WxH` | `docs/dev/SELFTEST.md`; `identity_check.sh` |
| Site "Learn" examples | 144 | `scripts/build_site.sh` |
| A test's own render | whatever the test passes (`--dpi` in `tests/*.rs`) | the test |

A file with none of these headers renders on pscat's default page; `identity_check.sh` warns about it.

## Rendering the before/after pair

Render before (the merge-base tree) and after (the branch) with pscat at the file's own DPI and page
(above): `pscat --png <SCRATCH>/perceptual-<N>/<name>-before.png <file>` from each tree (every
hand-run probe needs `--png`, `-e` or `--headless`, or pscat opens a window). For a `src/` change use
each tree's own binary (`scripts/build_base_bin.sh` builds the base one).
