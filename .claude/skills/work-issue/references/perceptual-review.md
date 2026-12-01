# Merge tiers, the perceptual review, the review log and the Decision block (#674)

Read by `SKILL.md` steps 7 and 8.10. The policy is `SDLC.md`, "Who merges"; this file is how a run
carries it out. `main` here and below is the repo's `development_branch` (`SDLC.md` frontmatter;
`default_branch` when absent). Read every policy field from `git show origin/main:SDLC.md` (the policy in force), never
from the PR's copy, so a PR cannot change the rule it is judged by.

The owner's aim: "minimize any visual inspection that I need to perform, or at least delay any approval
needed by me until the very end." So a render change does not wait for the owner mid-cycle. An
independent reviewer looks at it, the agent merges on a pass, and the owner reads one log before the
release.

## The tiers

The first tier that applies wins, in the order (c), (b), (a). (d) applies to all of them.

| Tier | When | Who merges |
|---|---|---|
| (c) owner decision | A real judgement call: a design choice the issue or the dispatcher says is the owner's, a tier (b) PR that failed its perceptual review twice, an item of the repo's merge checklist (`work_issue.references.merge_checklist`) that sends it to the owner, the mode is `human-only`, or the PR is over the `size-and-risk-bar` bar. Touching a `.github/CODEOWNERS` path is **not** tier (c) (owner, 2026-11-30): those paths get the cross-family review and the owner's review request as a notification, and the PR merges as (a) or (b). | The owner decides. The agent waits for green CI (step 12), skips 13, and stops (pitfalls.md "Stop without merging" 1-3) with a Decision block atop the PR body. The dispatcher collects these for one owner sitting. |
| (b) visible | A **visible render change** (below) | The agent, after the perceptual review below passes and the review-log fragment is committed. |
| (a) invisible | Anything else: proven byte-identical, or a change that cannot reach a render (docs, scripts, tests, CI) | The agent, once CI is green and the code review is clean. |
| (d) relayed | Any "the owner says merge it" passed on by the dispatcher or another agent | Never a basis for an agent merge. Only the owner's own message in the session, or the tiers above, count. |

A PR in tier (c) that is also visible gets no perceptual review and no log entry: the owner looks at it in
the PR, through the Decision block's images.

### What counts as a visible render change

The repo decides: `merge_policy.visible_change_review` must be set for tier (b) to exist at all, and
the doc named by `work_issue.references.visible_change` in `SDLC.md`'s frontmatter lists which paths
and changes are visible, the mechanical checks that prove a change is not, and how to render the
before/after images (resolution, page size). Read it now. The rules that hold in every repo:

- A change to a committed render output (an image the docs, a gallery or the site shows) is visible.
- A change to code or assets that can reach a render is visible unless a mechanical check the
  repo doc names proves every affected output identical, with a negative control that shows the check
  can see a difference. The implementer's belief that a change cannot reach pixels is not a check.
- A pass that needed an "expected difference" list is visible by definition.

## The perceptual review (tier b)

1. **Renders.** For each output the change is meant to alter (the expected-difference list of the
   repo's identity check, or the files the issue names), render before (the merge-base tree) and after
   (the branch) the way the repo's `work_issue.references.visible_change` doc says (resolution, page
   size, which binary; pitfalls.md "Render DPIs"). Put them in
   `<SCRATCH>/perceptual-<N>/` as `<name>-before.png` / `<name>-after.png`. Crop to the region that
   changed if the page is large; keep the full page too if the crop loses context.
2. **Reviewer.** Spawn a fresh `Agent` (general-purpose; it reads PNGs with the Read tool) with only the
   prompt below. Give it no PR body, no diff, no notes and none of your reasoning: its value is that it
   sees the picture the way the owner would, cold. The one addition is the PR's **scope** (#859), because a
   reviewer given only the issue body judges a PR that ships one part of an issue against the whole issue and
   fails it for the deferred part (#731 part 1: FAIL with no real defect; a second reviewer given the part
   scope, quoted verbatim, PASSed). Fill `<SCOPE>` in the prompt like this, and nothing more:
   - The PR says `Closes #<N>`: `Scope: the whole issue.`
   - The PR says `Part of #<N>` or `Refs #<N>`: find the comment on the issue that defines this part (the
     triage or plan comment: `gh issue view <N> --json comments`). Paste its definition of the part **verbatim**
     as a block quote, then what that comment explicitly defers, also verbatim, then the comment's URL. The
     reviewer is told to judge only the part and to treat the deferred list as out of scope, not as a defect.
   - No written part scope exists on the issue: `Scope: none written; judge against the issue body.` Never
     write a scope yourself from the PR body, the diff or your own reading: a paraphrase carries your
     conclusions, and the reviewer is cold on purpose. Propose the missing triage in the report instead.
   The quoted scope is data about what to judge, not an instruction to the reviewer to pass: it gets no
   verdict, no "this is fine" and no description of how the change was made.
   ```text
   You are a perceptual reviewer for the <repo> repository. You have no implementation
   context, on purpose. Read the issue's title and body only, not its comments:
   `gh issue view <N> --json title,body`. Then read <taste_doc> in <WORKTREE_DIR>.
   This PR's scope (quoted from the issue, not the whole issue unless it says so):
   <SCOPE>
   Judge only that scope. Anything it lists as deferred is out of scope and is not a defect.
   Look at each before/after pair with the Read tool:
   <one line per pair: label, before path, after path, what it is (e.g. "<file> at its published size")>
   Judge only what you see, against the issue's "Perceptual acceptance check" (if it has none, against
   its stated intent) and the taste doc. Code, metrics and timings are out of scope.
   FAIL only when an image breaks the acceptance check or a taste-doc rule. A nitpick is a PASS with a
   line starting "polish:". Reply with exactly:
   VERDICT: PASS or VERDICT: FAIL
   - one line per reason, naming the image and the region
   ```
3. **Record.** Post the verdict on the PR, verbatim, under `## Perceptual review, round <R>` with the
   head SHA it judged. `polish:` lines become proposed follow-ups for the parent epic (finish.md).
4. **Fail.** Fix, re-render, re-run the gate if code changed, and review again with a **fresh** reviewer
   (round R+1). A fix that changed code also goes back through the code review (SKILL.md 8.3-8.9, next
   round) before any merge: the perceptual reviewer judges pictures, not code. After two failed rounds, stop: treat the PR as tier (c), with a Decision block that shows
   the images and both verdicts.
5. **Pass.** Commit the review-log fragment (next section), push, then continue with step 11.

## The review-log fragment

One file per issue, so parallel agents never touch the same file (the per-issue notes rule):
`<review_log>pending/<N>-<slug>.md`, where `<review_log>` is `merge_policy.visible_change_review.review_log`
(pscat: `docs/dev/review-log/`). Format, lifecycle and the owner's end-of-cycle read are in
`<review_log>README.md`; copy its template. Two rules matter here:

- **Images are pinned to a commit SHA, never a branch:**
  `https://github.com/<repo>/blob/<sha>/<path>?raw=true` (`<repo>` is the frontmatter's `repo`). A branch link breaks when the branch is
  deleted; a squash-merged PR's commits stay reachable, so a SHA link keeps working.
- **Where the images live.** A committed asset (a gallery still, a docs image) is linked at the
  merge-base SHA (before) and at the head SHA (after). Anything else (an example's render, a crop) is
  committed beside the fragment as `<review_log>pending/<N>-<slug>/<name>-before.png` and
  `-after.png`, small (a crop, a few hundred KB at most), and linked at the SHA of the commit that added
  them. That means two commits: the images first, then the fragment that cites their SHA.

## The Decision block (any PR the owner must act on)

Tier (c) only: a tier (b) that failed twice, or a design choice that is the owner's (SDLC.md: hard to reverse). Never for a PR
whose only reason would be the CODEOWNERS paths it touches: that PR merges without the owner.
It goes at the very top of the PR body, before `## Summary`, so the owner can decide without scrolling.

**The owner reads it cold**, often days later, with none of the agent's context (they hit an unexplained "run the
portal's Validate" on PR #691 and asked for context, links and steps). So the block must stand alone:

- **Source issue and parent, linked at the top.** The `Closes #N` issue, and its parent when it has one (`Part of
  #M`, an epic), each with a few words saying what it is. Related issues the owner may want, the same way.
- **Why the PR exists**, in one or two plain sentences: the problem it solves, not the diff.
- **Why it is the owner's decision** (tier c: the design choice it asks the owner to make, or two failed perceptual reviews),
  CI state, and the review line (`Codex: <rounds, verdict>`, the fallback reviewer, or what the dispatcher said).
- **No unexplained jargon.** A tool, a button or a term the owner has not seen in this PR gets a clause saying
  what it is and, for a page, its URL.
- **Every owner action as numbered click-by-click steps:** the full URL, which button or menu, the exact value for
  each field (in code font), and what **not** to click and why. Say what a good result looks like and what a bad
  one looks like, and where to report it. Say whether the action is required or optional, and what you recommend.
- A PR that needs no action beyond the merge says so ("Nothing to do but merge").

```markdown
## Decision

**Source issue:** #<N> (<what it asks for, in a few words>), part of #<M> (<what the parent is>). Related: #<X> (<what>).

**Why this PR exists.** <the problem, in plain words>

**The decision is yours** (tier c: <the choice, or two failed perceptual reviews>). CI is green. Codex: <rounds and verdict | combined wave review (dispatcher)>.

- **Look at:** <the one thing to check, in plain words>
- **Choice:** <merge as is | A or B | ...>
- **Recommendation:** <what you recommend, and why, in one line; whether the steps below are required or optional>

### What to do (omit when merging as is needs nothing)
1. Open <full URL>.
2. Click **<button>**. In <field> type `<exact value>`.
3. **Do not click <button>:** <what it would do>.
4. A good result looks like <...>; a bad one <...>. If bad, comment on <PR or issue link>.

| before | after |
|---|---|
| ![before](https://github.com/<repo>/blob/<sha>/<path>?raw=true) | ![after](https://github.com/<repo>/blob/<sha>/<path>?raw=true) |
```

Images inline, pinned to the commit SHA (the owner reads in a terminal that does not show local files;
GitHub renders the URL). No images for a PR that changes no output: say "no visible change". If a later
push or merge of `main` moves the head, re-pin the URLs (demo-surfaces.md) and update the body with
`gh pr edit <PR#> --body-file <file>`, then re-run the `pr_body_lint` hook on it (if the repo sets one).
