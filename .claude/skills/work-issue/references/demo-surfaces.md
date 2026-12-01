# Demo surfaces (step 5)

Read by `SKILL.md` step 5 when the change has something a human could look at (a new capability,
template, chart type, font, image, page).

1. **Give it a demo where it is actually seen**, and meet that surface's real requirements, not just
   its most visible file. Where a repo's demos live (a gallery, a docs page, a site, a specimen) and
   what each needs is repo-specific: read the doc named by `work_issue.references.demo_surfaces` in
   `SDLC.md`'s frontmatter now. No such field: the README or docs page that shows similar features is
   the surface; copy an existing similar entry's pattern rather than guessing.
2. **A demo render is a visible change.** It merges as tier (b) after the perceptual review, or stops
   for the owner as tier (c) (perceptual-review.md). Either way its images are pinned as below.
3. **Pin images to a commit SHA**, never a branch:
   `https://github.com/<repo>/blob/<head sha>/<path>?raw=true`, rendered **after the final rebase**
   (a render taken before it can show code that is no longer the PR's). A PR that stops at the
   no-merge path (pitfalls.md "Stop without merging") commits its render and embeds it in the PR body
   or a comment.
4. **Re-pin after the head moves.** Merging the development branch into the PR (a `DIRTY` resolution,
   8.12) moves the head; a stale SHA still renders, so nobody notices. Re-pin every URL to the new head
   and update the body with `gh pr edit <PR#> --body-file <file>`.

A regression fixture alone is fine as the *only* artifact when the feature genuinely has no visible
surface (an internal fix, a lint check, a refactor), but don't let that be the default reason to skip
this step.
