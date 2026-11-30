# #1527: dispatcher scripts, limits checklist, dispatch template, issue-filing rule

What the dispatcher did by hand for every PR is now one command each, and the review defects that
kept coming back are in the agents' first pass. No `src/` change.

## What was built

| File | Job |
|---|---|
| `scripts/pr_review_prep.sh PR` | Fetch, review worktree `SCRATCH/rev-PR` at the head, tier and CODEOWNERS answers against the PR's own base, head binary built in the issue worktree when it is at the head. Idempotent. |
| `scripts/pr_merge.sh PR` | Guards, merge-readiness (the jq in SKILL.md 8.12, read from that file), `gh pr merge --squash --match-head-commit`, wait for MERGED, exact-path cleanup. `--dry-run`, `--cleanup-only`. |
| `scripts/codex_review_prompt.py PR --tier src\|lib` | The standard Codex prompt. Exits 2 on a word the content filter refuses. |
| `scripts/post_round.py PR --round R` | The `## Codex review, round R (PR url, reviewed head sha)` comment, from a findings table, on the PR and the issue. |
| `docs/dev/dispatch-prompt-template.md` | The agent prompt for the 0.8.0 branch model. |
| `scripts/test_pr_merge.sh`, `test_codex_review_prompt.py`, `test_post_round.py` | Tests; run in the `links` workflow (no Rust build). |

## Decisions worth knowing

- **`pr_merge.sh` safety.** It reads the PR's base from GitHub and refuses anything that is not
  `feature/<something>` before any other check, in a dry run too. `--admin` and `--delete-branch` do not
  appear in it (the test greps for them). `rm -rf` runs in one function and only on
  `$PR_MERGE_TARGET_ROOT/issue-N` or `idbase-N` (root default `/Volumes/T7/pscat-target`), never a
  symlink; worktrees are found by exact path from `git worktree list --porcelain`, the main checkout is
  never removed, and a dirty issue worktree is kept with its branch and target.
- **The comment is posted after the readiness checks, not before.** The issue lists "post the comment
  file, then run merge-tree"; a "merging" comment on a PR that is then refused is misleading, so the
  comment goes up once the PR is known to be ready, followed by a last re-check and the merge.
- **It does not close the issue or touch its labels.** On the 0.8.0 model a merge into `feature/0.8.0`
  does not close `Closes #N`; the issue closes when the feature branch merges.
- **`--match-head-commit`** makes GitHub refuse the merge if the head moved after the checks.
- **The merge-readiness expression is not copied.** `pr_merge.sh` extracts it from SKILL.md as
  `scripts/../.claude/skills/work-issue/scripts/test-merge-ready.sh` does, so there is one copy.
- **Dry run exit status:** 0 when a real run would go ahead, 1 when it would refuse; it still prints
  the cleanup it would do for an already merged PR.
- **The Codex prompt wording gotcha.** OpenAI's cybersecurity content filter refused a review prompt
  that said "adversarial", "hostile" or "bypass the limits". The script's header records it,
  `BLOCKED_WORDS` lists the vocabulary, and the prompt says "correctness and robustness" and calls
  limits budgets. A Codex review of a diff that contains that header may meet the filter: review it with
  an agent reviewer (this PR is tier agent).
- **Limits checklist:** nine items, canonical in `DISPATCH.md` between `limits-checklist` markers, copied
  into `pitfalls.md` and the prompt template; a test compares the three. The operator cost-conformance
  test and the gs grid pages do not exist yet: link them when they do.
- **Issue-filing rule:** also reworded in `SDLC.md` step 8, `finish.md` and `SKILL.md` 8.7, which used to say
  the dispatcher files every `codex-nitpick`; now only one that meets the bar.

## Known limits (from the review rounds; none meets the issue-filing rule, so none is an issue)

- `post_round.py` cuts `--verbatim` at 50000 characters; a cut inside an open code fence hides the table.
- `codex_review_prompt.py` judges a binary "fresh" by its mtime against the head commit's date, so a
  fast-forward to an old-dated commit or a dirty tree can still pass; `pr_review_prep.sh` rebuilds on every run.
- `git worktree prune` (run only when `rev-<PR>` is registered but missing) also drops registrations of other
  missing trees; no commit or branch is lost.
- `--extra-worktree PATH` force-removes the named registered tree, even one cleanup kept for unmerged work.
- A half-failed `post_round.py` run (PR comment posted, issue comment not) is repaired with `--issue-only`.
- The scripts were written on `feature/0.8.0` and cherry-picked onto `main` afterwards (owner-authorized, 2026-11-29); they run from either tree and still refuse any base that is not `feature/*`.

## Not done

- The downstream psanim notification in the issue's opening paragraph is not scripted (it is not in the
  numbered list and depends on that session's interface).
