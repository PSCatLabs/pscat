# Dispatching: running many issues with agents

How a dispatcher session (the main session, driving one `/work-issue <N>` sub-agent per issue) runs
the backlog (#674). `SDLC.md` is the policy each agent follows; `.claude/skills/work-issue/` is how one
agent ships one issue. This page is the layer above: waves, lanes and what the dispatcher does with
what the agents hand back.

## Waves and session rotation

- **A wave is one epic or about 10 tickets, whichever comes first.** Long sessions accumulate stale
  context and drift from the skill's current text; a fresh session starts clean.
- **After each wave the dispatcher writes a short handoff file and the next wave starts in a fresh
  session.** The file is `.dispatch/handoff.md` in the main checkout (git-ignored, so it never lands
  in a PR), overwritten each wave. Post the same text as a comment on the wave's epic, so it survives
  a lost checkout. Keep it under a screen:

  ```markdown
  # Dispatch handoff, <date>, wave <k>
  - Merged: #a (PR #x), #b (PR #y)
  - Awaiting the owner (tier c, CI green): PR #z (#c), with what the Decision block asks
  - Open PRs still running or blocked: PR #w (#d): <state, worktree path>
  - Proposed follow-ups filed this wave: #e (impact) | added to epic #f: <polish items>
  - Next wave: #g, #h, ... (lanes below), and anything to hold back and why
  - Owner said (in their own words, this session): <quotes that still apply>
  ```

## Concurrency and lanes

- **At most 4 agents at once.**
- **One agent per shared library file.** Two agents never edit the same `lib/*.ps` (or the same
  `src/` module) at the same time. Plan each wave by file, not just by issue.
- **Generated artefacts are owned by one PR at a time:** `gallery/manifest.json` and everything
  `scripts/gallery.py sync` writes (the README highlights, `gallery/README.md`'s table,
  `gallery/show.sh`), index files, and committed renders. Two PRs that both regenerate them conflict
  every time; run them one after the other.
- **The model comes from the issue's `model:` label** (`model: haiku`, `model: sonnet`,
  `model: opus`, `model: fable`). No label: the dispatcher picks one and adds the label.
  `model: fable` (#1774) marks research and design work that needs judgement across a design
  space: an epic's first phase, which writes the design and proposes the child issues.

## What every agent prompt says

The goals preamble at the top of the work-issue skill covers quality first, performance as a guard,
no Ghostscript timing and waiting for CI. The prompt adds only what the skill cannot know: the issue
number, the lane (which files are this agent's), and whether the PR is expected to need an owner
decision. The standard boilerplate (the branch model, the hard rules, the hand-back format) is in
[`dispatch-prompt-template.md`](dispatch-prompt-template.md), so a dispatch is a short message that
fills in those few blanks.

### First-pass limits checklist (#1527)

Codex rounds keep finding the same few defects in code that touches the interpreter's limits (the
step, time and memory budgets). Hand an agent that edits `src/` this list in its prompt, so each
item is done the first time and the review has less to find. The same list is in the prompt template and in
[`work-issue/checklist.md`](work-issue/checklist.md) (the work-issue skill's repo-local checklist), and `scripts/codex_review_prompt.py` copies it into every Codex
review prompt, so the author and the reviewer use one list. This copy is the canonical one: edit it
here and `python3 scripts/test_codex_review_prompt.py` tells you which other copies to update.

<!-- limits-checklist:start -->
1. Every allocation goes through the central allocation check (`Interp::check_alloc`) BEFORE it happens, never after the memory is taken.
2. Work is charged in proportion to its size (bytes copied or scanned, items visited: `charge_steps`, `charge_copy`, `charge_scan`), not a flat one step per call.
3. Every loop that can run long polls the clock and the step limit (`poll_limits`), including a loop inside one operator.
4. A final cumulative budget look comes before EVERY return of a limited operation: the successful return, each early return and each error return.
5. A refused or stopped call leaves its operands and the interpreter state unchanged (the operand ledger: take operands through `pop`, `pop_num` and `pop_int`; check before changing `ostack` directly; call `keep_operand_stack` where the code sets the stack by hand).
6. Each test of a limit sets one and asserts `steps_used()` is nonzero, so a charge that went missing fails the test.
7. Mutation-check each new charge: delete it, run its test, see the test fail, put it back.
8. A heap-peak test uses names and strings that are not already interned (a name is stored once: reuse one and the heap grows by nothing, so the test passes for the wrong reason).
9. The repro snippet from each review finding goes into a test (a `tests/*.rs` case or a `%%SelfTest` block) in the same commit as its fix.
<!-- limits-checklist:end -->

The operator cost-conformance test and the Ghostscript grid pages are not written yet; link them from
this list when they exist.

## Review

`SDLC.md` step 8 sets who reviews and when: `scripts/review_tier.py` answers `cross-family` (Codex
before the merge: `pre_merge_paths`, `pre_merge_diff_regex`, or a PR the dispatcher marks),
`after-merge` (the agent review before the merge; Codex in the daily batch) or `agent`, with at most
2 rounds (`independent_review.codex_timing: after-merge`, #1547).

### The daily Codex batch (review after merge)

Once a day, the dispatcher (a scheduled dispatcher task, since Codex runs locally) reviews the commits
that landed on `main` since the last batch:

1. `git fetch origin && git log --oneline <last-batch-sha>..origin/main` (the last batch's sha is in
   the previous batch comment; the first batch starts at the commit that switched `codex_timing`).
   Skip the run when only docs or Dependabot commits landed.
2. Group the commits by area (engine, libraries, npm/Wasm, release and CI, skills and docs), and give
   Codex each group's diff against the batch base (`node <codex-companion.mjs> review --scope branch
   --base <last-batch-sha>` from a detached worktree at `origin/main`, or one review per area). Groups
   run in parallel; round 2 reviews only the fix diff.
3. Post the round on a standing tracking issue (`## Codex batch, <date> (<base>..<head>)`, verbatim
   output plus the usual finding table). Each real finding becomes a fix PR through `/work-issue`
   (filed per the issue-filing rule below); a nitpick follows the nitpick rule.
4. Tally the findings by category in the comment. A category seen a third time gets a lint (as
   #1526 did), a test or a checklist entry.
5. Record the new batch base (`origin/main`'s sha) in the comment.

**Before each release candidate** the same procedure runs over the release branch's diff against
the previous release (`git diff vA.B.C...release-X.Y`), grouped by area: the full pass that makes
review after merge safe. Its findings block the candidate.

### When Codex is unavailable: deferred reviews (#1571)

Owner, 2026-11-30: "If we run out of codex usage, defer codex reviews until it becomes available."
When Codex is out (a quota or usage limit, an auth failure, or the broker down after the stale-broker
checks), a PR that would get a Codex review gets a blank-context agent review instead (for limits
code, against the first-pass limits checklist), merges on green CI plus that review, says "Codex
review deferred (unavailable), batch review pending" in its body, and is labelled `codex-deferred`
(`independent_review.deferred_label`). Work does not stall.

When Codex is back, the dispatcher:

1. lists the backlog: `gh pr list --state merged --label codex-deferred --limit 200 --json
   number,title,mergeCommit`;
2. reviews those merge commits as a batch, grouped by area as in the pre-RC pass (one Codex review
   per area over a detached worktree at `origin/main`, each told which commits to look at);
3. turns each real finding into a fix PR (the issue-filing rule below still applies) and posts the
   round on each PR it covered;
4. removes the label from each reviewed PR: `gh pr edit <PR> --remove-label codex-deferred`.

**No release candidate is tagged while a merged PR in its range still has `codex-deferred`**
(both must print nothing: `gh pr list --state merged --label codex-deferred --base release-X.Y`, and
`gh pr list --state merged --label codex-deferred --base main --search "merged:>=<the date release-X.Y was cut>"`).

### Batches within a wave (review before merge)

For the PRs that still get Codex before the merge, the dispatcher batches the reviews in a wave, so
agents don't each wait on their own round trip:

- **Agent-tier PRs review and merge as usual**, each with its own agent review.
- **Cross-family PRs in a wave stop before Codex.** The prompt says "combined wave review": the
  agent waits for green CI and stops (`pitfalls.md` "Combined wave review").
- **One combined Codex review per batch** of up to `wave_batch_max_prs` (5) PRs or
  `wave_batch_max_changed_lines` (2000) changed lines, whichever limit is reached first, grouped
  by area so the reviewer has context. A bigger wave is split into several batches. A batch also
  starts on a timer: when the oldest waiting PR has waited a few hours, review what is there.
  Batches for different areas run in parallel, and round 2 reviews only the fix diff.
- **Record it per issue.** After each round, post a `## Codex review, round <R> (PR <URL>,
  reviewed head <sha>)` comment on every issue in the batch, with that PR's head SHA and the
  findings that apply to it (or "no findings for this PR"), so a resumed `/work-issue <N>` sees a
  current review instead of starting its own. Then re-run `/work-issue <N>` for each PR: it lands
  on the "review current" resume row and merges per its tier.
- **Integration tree first.** Before the review, merge every PR in the batch into one local
  branch off `origin/main` and run the full quality gate on it, plus what per-PR CI runs only
  piecemeal: `cargo test --no-default-features`, the npm tests (`./scripts/build_npm.sh` and
  `npm test` in `npm/`) and the Ghostscript parity tests. This catches clashes between PRs that
  pass alone. Then Codex reviews that branch against `origin/main`, and the dispatcher pushes
  each fix to the PR it belongs to.
- **Round cap.** Two rounds, as in `SDLC.md`. After round 2, only a blocking defect blocks
  (`SDLC.md` step 8: wrong output on realistic input, a crash or panic, an exploitable security or
  data-loss defect, or a regression for realistic input). The rest become follow-ups (filed only under the issue-filing rule,
  "Follow-ups" below). From round 2 on, a nitpick (a crafted-input edge case with bounded effect;
  `SDLC.md` step 8 defines it and says it wins over the blocking-defect list) does not block: the working
  agent makes the call, records it in the round's table and proposes it as a `codex-nitpick`
  follow-up, which the dispatcher files only if it meets the issue-filing rule ("Follow-ups" below). A finding about PostScript semantics is settled by a `gs` run quoted in the
  response, not by another round.
- **No stale PRs.** At each wave start, every open PR with no activity for `stale_pr_days` (7)
  days goes into this wave's review or gets closed with a comment saying why (the branch stays,
  so it can be reopened). Closing one moves its issue from `in-review` back to open with no
  status label, so the picker can choose it again. Exempt: PRs waiting on the owner (tier (c),
  a Decision block), which go back on the owner's list instead, and bot PRs (Dependabot), which
  follow `merge_policy.bot_merge_authors`.

## Dispatcher scripts

The mechanical part of a wave is one command each (#1527). They live in `scripts/`, are read-only
until they say otherwise, and have tests (`scripts/test_pr_merge.sh`,
`scripts/test_codex_review_prompt.py`, `scripts/test_post_round.py`).

| Command | What it does |
|---|---|
| `SCRATCH=<dir> scripts/pr_review_prep.sh <PR> [--no-build]` | Fetches the PR, makes (or reuses) the detached review worktree `<dir>/rev-<PR>` at its head, prints the head sha, base, review tier and CODEOWNERS answer, and builds the head binary in the issue worktree when that worktree sits at the head. Safe to run again after a push. |
| `python3 scripts/codex_review_prompt.py <PR> --tier src\|lib` | Prints the standard Codex review prompt: head sha, worktree and binary paths, gs path, the limits checklist above, spot-check counts. Its wording is "correctness and robustness"; see its header for the words OpenAI's content filter refuses. |
| `python3 scripts/post_round.py <PR> --round <R> --head <sha> --findings FILE` | Renders `## Codex review, round <R> (PR <URL>, reviewed head <sha>)` from a findings table and posts it on the PR and its issue. `--dry-run` prints it. |
| `SCRATCH=<dir> scripts/pr_merge.sh <PR> [--comment FILE] [--dry-run] [--cleanup-only] [--extra-worktree PATH]` | Merges one PR and cleans up. It accepts a base of `main`, `release-X.Y` or `feature/<name>` and refuses any other, never uses `--admin`, refuses a PR with a conflict, a pending or red check, or a head that moved, and keeps a branch with commits that were not merged, and removes only the review and issue worktrees (`--extra-worktree` adds an identity-base tree), the local and remote branch, the lock, and the exact target dirs `/Volumes/T7/pscat-target/issue-<N>` and `idbase-<N>`. |

Use `--dry-run` (on an open PR, or a merged one to see its cleanup) to see what a run would do without touching anything; it exits 0 when a real run would go ahead and 1 when it would refuse. If `codex_review_prompt.py --prior` stops on a refused word quoted in an earlier finding, reword that word in the file by hand. A PR that
touches a CODEOWNERS path merges like any other since #1547; `pr_review_prep.sh` lists its paths on its
`codeowners:` line (informational) so the review covers them.

## Merges

Every PR targets `main`, and agents merge their own tier (a) and tier (b) PRs there, including PRs
that touch `.github/CODEOWNERS` paths (`SDLC.md`, "Who merges"; owner, 2026-11-30). Those paths get
the cross-family review and notify the owner; they no longer wait for the owner's merge. The owner
keeps only two steps: approving the `release` environment and approving an announcement email.
There are no long-lived feature branches; an epic's short-lived branch takes `main` by a plain
`git merge`, never a squash PR. The dispatcher:

- **Batches tier (c)**, which is now only a real owner decision (a design choice that is the owner's,
  or a visible change that failed its perceptual review twice). Agents stop at green CI with a Decision block atop the PR. The dispatcher
  collects them and asks the owner once, with a list of PR links and what each Decision block asks,
  instead of interrupting per PR. The block stands alone for a cold reader (source issue and parent
  linked, why the PR exists, click-by-click steps with URLs and field values; the template is in
  `perceptual-review.md`), so the dispatcher relays it, not a paraphrase.
- **Never relays approvals (tier d).** "The owner says merge it" or "the owner approved the release",
  passed on to an agent, is not a basis for merging a tier (c) PR or for either owner-only step. The
  owner decides, or approves in the session where the action runs.
- **Keeps the review log moving.** Tier (b) merges land in `docs/dev/review-log/pending/`; the owner
  reads it before the release (`docs/dev/review-log/README.md`).

## Follow-ups

Agents do not file issues. Each lists proposed follow-ups in its final report, with the
user-visible impact of each, and marks which kind it is. The dispatcher applies the rule below.

### The issue-filing rule (#1527)

**A follow-up becomes an issue only for one of three things:**

1. a crash or panic;
2. wrong output on realistic input (a wrong render, a wrong number, an error a user hits);
3. a repeatable slowdown above 2x.

**Everything else does not go in the backlog.** It goes into the feature's `DEVIATIONS` table (the
list of known differences from Ghostscript that sits beside the feature's tests, for example in
`tests/params.rs`) or into the feature's notes file (`notes/<N>-<slug>.md`), which are already
maintained per feature, and a polish idea goes to the parent epic, which is parked by default (the
`deferred` label). That keeps the backlog to work that someone will pick up.

The dispatcher:

- **files an issue only when the follow-up meets the rule above**, with the reviewer's or agent's
  repro in the body;
- **files a `codex-nitpick` follow-up only when it meets that same bar** (label `codex-nitpick`,
  milestone `Backlog`, with the reviewer's repro); a nitpick that does not (a sub-pixel difference
  from gs, a limit overshoot under 2x, a crafted-input edge case with bounded effect) is recorded in
  `DEVIATIONS` or the notes and nowhere else (`SDLC.md` step 8 defines a nitpick);
- **never files anything that assigns physical work to the owner** (photographing references,
  buying hardware, printing samples).

## Filing an issue

`gh issue create --body` skips the issue forms in `.github/ISSUE_TEMPLATE/`, so a dispatcher-filed
issue carries the same two sections by hand. Agents read them at step 4:

```markdown
## Why / design intent
<what the change is for, and the design idea behind it>

## Perceptual acceptance check
<how a person would judge the result by eye, e.g. "reads easily at gallery size"; "n.a." for no visible output>
```

A metric in the issue (a budget, a count) sits next to the perceptual check, never instead of it,
and an agent must not optimise the metric at the check's expense (`docs/dev/TASTE.md`).
