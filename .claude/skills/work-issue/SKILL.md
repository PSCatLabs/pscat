---
name: work-issue
description: Run this repo's issue -> feature branch -> PR -> review -> merge -> cleanup SDLC (SDLC.md) end to end for one GitHub issue -- pick or accept an issue, label it in-progress, create a feature branch and worktree, implement it, open a PR, independently review it, and merge per SDLC.md's policy. Use whenever the user says "work on issue N", "implement the next ticket/issue", "pick up the next backlog item", "/work-issue", or similar -- this is the standard way backlog issues in this repo get turned into shipped code, not an ad hoc one-off.
---

# work-issue — one issue, start to finish

**Goals, in order (#674).** (1) Correctness and output quality, judged by the issue's acceptance check and the repo's
taste doc (`merge_policy.visible_change_review.taste_doc`, if set); never trade them for a metric. (2) Finish the ticket.
Performance is whatever the repo's rules doc (`<RULES>`, step 0) says it is; never block or retune on noisy local timings. A reference
implementation is a correctness reference only: never time it. Don't stop early: wait for CI to finish before handing back.

Follow the steps in order, exactly. Argument: optional issue number `<N>`.
When a step says **Read X now**, read that whole file (path from the repo root) before running the step's commands.

This skill is repo-agnostic (#1547): every repo-specific value comes from the YAML frontmatter of `SDLC.md` (written by
the `sdlcify` skill; its `references/sdlc-doc-template.md` documents each field and its default). Step 0 reads them.

**Rules for every step:**
- Replace `<N>`, `<PR#>`, `<PR URL>`, `<R>`, `<SCRATCH>` and the step-0 values (`<DEV>`, `<GATE>`, `<LIGHT>`, ...)
  with real values. Never type the angle brackets. In the references, `main` means `<DEV>`.
- Every Bash call is a fresh shell, so variables do not survive. Start each Bash call
  that needs them with `WORKTREE_DIR=<absolute path>; BRANCH=<branch>`.
- After step 3, work only inside `$WORKTREE_DIR`. Never edit the main checkout. Never `git stash`
  there (`refs/stash` is shared by all worktrees): use `git show origin/<DEV>:path` or `cp`.
- **Never `pkill`/`killall`/`kill $(pgrep ...)` by a pattern** (a pattern kill has killed other agents' processes).
  Record `$!` when you start a process and kill only that PID.
- **Heartbeat** (from step 3 on) — run this when a step says "heartbeat", and before any long command:
  `bash "$WORKTREE_DIR/.claude/skills/work-issue/scripts/heartbeat.sh" <N>`
  If it fails with "No such file or directory": stop, never `mkdir` the lock dir.
  Re-run the claim (step 1); continue only if it says `claimed`.
- **Hooks** (`work_issue.hooks.<name>` in step 0): a hook that is set runs where a step names it, with its
  placeholders filled; a hook that is absent is skipped, or the step says its fallback.
- **Scratch files** go in `<SCRATCH>`: the scratchpad directory your system prompt names, else `${TMPDIR:-/tmp}` (write
  the literal path). Name them `<kind>-<N>.*` (`gate-`, `ci-`, `codex-review-`, `pr-body-`, `issue-<N>-summary.md`); never
  a relative path escaping the worktree. They die with the session: decide a resume from GitHub state.
- macOS has no `timeout`, and foreground `sleep` may be blocked: pitfalls.md "Waiting and timeouts".
- Never end a run with CI pending unless step 8.12's "pending CI" rule applies.
- Read the top of `.claude/skills/work-issue/references/pitfalls.md` now (its contents list names the
  sections: find one with `grep -n '^#' .claude/skills/work-issue/references/pitfalls.md`, read it with Read `offset`/`limit`; one `cat`
  truncates). `references/rationale.md` says why each step is shaped so; read it before editing this skill.

## 0. Read the repo's policy

```sh
git fetch -q origin && DEFAULT=$(gh repo view --json defaultBranchRef --jq .defaultBranchRef.name 2>/dev/null \
  || git symbolic-ref --short refs/remotes/origin/HEAD 2>/dev/null | sed 's|^origin/||') && \
  git show "origin/${DEFAULT:?no default branch found}:SDLC.md" | awk 'NR==1 && /^---$/ {f=1; next} f && /^---$/ {exit} f'
```
(It prints the frontmatter of `SDLC.md` on the default branch. `SDLC.md` not committed there yet (a fresh
`sdlcify` run leaves it uncommitted): commit it to the default branch first, through a PR, since every later step
reads the policy from there. No `origin`, or an origin that is not GitHub (`gh repo view` fails): a local-only run;
read the checkout's own `SDLC.md`, and skip every `gh` command: labels, the open-PR scan, PR, CI watch and merge.) Note these values for the whole run, from the policy on the
development branch (re-read them from `git show origin/<DEV>:SDLC.md` at step 8, never from the PR's copy):

| Value | Frontmatter field | Default when absent |
|---|---|---|
| `<DEV>` | `development_branch` | `default_branch` |
| `<GATE>` | `quality_gate` | the language default in sdlcify's Phase 0 table |
| `<LIGHT>` | `light_gate` (`paths`, `exclude`, `command`) | none: every PR runs `<GATE>` |
| `<PREFIX_FEATURE>`, `<PREFIX_BUG>` | `work_issue.branch_prefixes.feature` / `.bug` | `feature`, `fix` |
| `<NOTES>` | `work_issue.notes_dir` (`null`: no notes file; the issue comments are the record) | `notes/` |
| `<RULES>` | `work_issue.references.rules_doc` (code quality bar, which docs a change updates) | `AGENTS.md` |
| `<TOOLCHAIN>` | `toolchain` (the version CI pins) | none: the installed toolchain |
| hooks | `work_issue.hooks.*` (`worktree_created`, `worktree_removing`, `pr_body_lint`, `review_tier`, `risk_paths`) | none |
| references | `work_issue.references.*` (`checklist`, `limits_checklist`, `visible_change`, `demo_surfaces`, `merge_checklist`) | none |
| `<MAXR>` | `independent_review.max_rounds` | 2 |
| `<CODEX_MODEL>` | `independent_review.codex_model` | `gpt-6.1-sol` |
| `<DEFERRED>` | `independent_review.deferred_label` | `codex-deferred` |

No `SDLC.md` at all: stop and say the repo needs `sdlcify` first.

## 1. Pick and claim the issue

Record the start time for the final report: `date '+%Y-%m-%d %H:%M:%S %Z'`.

The **open-PR list** (numbers already claimed by an open PR's `Closes #N`) is used below:
```sh
gh pr list --state open --json body --jq \
  '[.[].body | scan("(?:Closes|Fixes|Resolves) #([0-9]+)"; "gi") | .[0] | tonumber]'
```
**If `<N>` was given:** `gh issue view <N> --json state,title,labels`, then the open-PR list.
- Closed, or `in-progress` AND in the open-PR list → stop, tell the user.
- `in-review` AND in the open-PR list → a **resume**: claim below, skip step 2 (never re-add
  `in-progress`), follow pitfalls.md "Resume paths" (restores the PR worktree; step 3's
  new-branch route would lose the PR's work), then step 8 where it says.
- Otherwise claim `<N>` (below).

**If no `<N>` was given:** first look for an abandoned run to resume:
```sh
# in-progress issues with no open PR claiming them = crashed-or-still-live prior runs
gh issue list --state open --label in-progress --json number,title
```
For each `in-progress` issue not in the open-PR list, lowest number first, claim it.
Resume the first that says `claimed` (step 3 reuses its worktree). If none, pick a fresh one:
```sh
# candidates: open, not in-progress, lowest number first
gh issue list --state open --search "-label:in-progress" \
  --json number,title,labels --jq 'sort_by(.number)'
```
Claim the first candidate not in the open-PR list. None → report "backlog clear", stop.

**Claim:** run this ONE command with `<N>` filled in. Never paste, retype or abbreviate the
lock commands: the script is the race-tested protocol, and a partial copy has failed before.
```sh
bash "$(git rev-parse --show-toplevel)/.claude/skills/work-issue/scripts/claim.sh" <N>
```
Run it in the foreground; it returns at once (no waits or retries since #297).
(`references/claim-protocol.md` is the rationale; read it only to edit the script.) Then:
- `RESULT=claimed*` → you own `<N>`. Continue.
- `RESULT=live*` or `RESULT=lost*` on a resume candidate → claim the next one (then the fresh picker).
  On an explicit `<N>` or a fresh pick → stop, report `<N>` is being worked on, try nothing else.

## 2. Mark it in-progress

```sh
gh label create in-progress --color FBCA04 --description "Actively being worked on" 2>/dev/null || true
gh label create in-review --color 0E8A16 --description "Implementation done, PR open, awaiting human review" 2>/dev/null || true
gh issue edit <N> --add-label in-progress
```

## 3. Branch and worktree

**If a worktree for `<N>` already exists** (`git worktree list` shows a
path ending `-issue-<N>`): set `WORKTREE_DIR` to that absolute path and run:
```sh
BRANCH="$(git -C "$WORKTREE_DIR" branch --show-current)"
bash "$WORKTREE_DIR/.claude/skills/work-issue/scripts/heartbeat.sh" <N>
```
Do not recompute the branch name from the title. Skip to step 4 (resume: step 8).

**Otherwise** run this from the main checkout, filling in `SLUG` and `PREFIX`:
```sh
git fetch origin <DEV>
REPO_DIR=$(basename "$(git rev-parse --show-toplevel)")
SLUG=<kebab-case slug of the issue title, ~40 chars, no leading/trailing hyphens>
PREFIX=<PREFIX_FEATURE>   # or <PREFIX_BUG> if the issue carries the `bug` label
BRANCH="${PREFIX}/<N>-${SLUG}"
WORKTREE_DIR="../${REPO_DIR}-issue-<N>"
git worktree add --no-track -b "$BRANCH" "$WORKTREE_DIR" origin/<DEV>
(cd "$WORKTREE_DIR" && pwd)   # note this absolute path: it is WORKTREE_DIR from now on
bash "$WORKTREE_DIR/.claude/skills/work-issue/scripts/heartbeat.sh" <N>
```
Then run the `worktree_created` hook if set (`{worktree}` = `$WORKTREE_DIR`, `{name}` = `issue-<N>`; pscat's puts the
build folder on another disk). Re-read `$WORKTREE_DIR/.claude/skills/work-issue/SKILL.md` (it may have changed since
invocation) and follow that copy.

## 4. Plan, then get the plan reviewed

1. Read the issue: `gh issue view <N> --json title,body,comments`, noting its `Why / design intent` and acceptance check.
   Make design calls yourself; flag only what is hard to reverse.
2. Estimate size from the whole diff (code, tests, notes). **Small** = 20 lines or fewer AND no API change (no new/changed
   public item, command, flag, operator or library name). Otherwise **full**.
   The only definition of small, except that a won't-change PR (step 7) is always small.
3. Write the plan in your reply: files, approach, what you are not doing.
4. **Hard gate, no code before it.** Heartbeat, then call the `advisor` tool (small: one short
   call, or skip and say so). If it objects, revise the plan. Heartbeat. The report's `Plan review` line
   must say `done` or `skipped (small)`. After it a throwaway measurement prototype is allowed (pitfalls.md "Prototypes and timing").

## 5. Implement

1. Read every file before you Edit it. Follow `<RULES>`'s code quality bar; write notes in `<NOTES><N>-<slug>.md` (one file
   per issue; none when `<NOTES>` is null), and update the docs `<RULES>` says a change updates.
2. If a human could look at the result (art, template, chart, font, page), read `.claude/skills/work-issue/references/demo-surfaces.md` now.
3. Commit at checkpoints; heartbeat at each. Evidence sweeps, scratch dirs: pitfalls.md "Evidence runs and scratch hygiene".
4. **Never `gh issue create`.** Propose follow-ups in the final report (finish.md "Proposed follow-ups").
   If measurement disproves the premise: comment the data on the issue, say so atop the PR, propose the follow-up.
   Nothing worth committing (not even notes): no PR, finish.md "Close without a PR" instead of steps 6-9.
5. Quality gate. Rebase as late as possible, right before the gate (and any base-comparison step of the repo checklist),
   and before the first push: `git -C "$WORKTREE_DIR" fetch origin <DEV> && git -C "$WORKTREE_DIR" rebase
   origin/<DEV>` (a no-op when up to date; conflicts, or a PR that exists: pitfalls.md "Rebase and merge
   rules", which also says what to redo after a rebase that brought changes in). After a rebase that moved `HEAD`,
   re-read `$WORKTREE_DIR/.claude/skills/work-issue/SKILL.md` and follow that copy.
   Do pitfalls.md "Step 5 checklist" (cheap checks first; it sends you to the repo's `checklist` reference, and says
   when `<LIGHT>`'s command replaces the full gate). Heartbeat, then run with
   `run_in_background: true` (over 120s; run it in the foreground if the last gate took under ~60 s):
   ```sh
   rm -f <SCRATCH>/gate-<N>.log && cd "${WORKTREE_DIR:?}" && { <GATE>; } > <SCRATCH>/gate-<N>.log 2>&1; echo "GATE_EXIT=$?" >> <SCRATCH>/gate-<N>.log
   ```
   With `<TOOLCHAIN>` set, run the gate on that version: Rust, put `export RUSTUP_TOOLCHAIN=<TOOLCHAIN> &&` before `<GATE>`;
   another language, check the local version first and name any difference in the test plan.
   Wait for the completion notification or a Monitor (`ToolSearch select:Monitor`); never `sleep` or
   `ScheduleWakeup`. `tail -40 <SCRATCH>/gate-<N>.log` must end with `GATE_EXIT=0`; else fix, re-run. Heartbeat.

## 6. Review the implementation

1. `git -C "$WORKTREE_DIR" diff --numstat origin/<DEV>...HEAD` — measure the size.
2. Small (step 4): one short self-check or `advisor` call. Otherwise heartbeat, then `advisor`,
   asking it to check state mutated across branches (cleanup on every error path, state changed mid-loop),
   multi-byte/encoding edge cases, hidden side effects, and any review focus the repo checklist names.
3. Fix real findings, re-run the gate (5.5), heartbeat. Don't loop on subjective feedback.

## 7. Open the PR

```sh
cat > <SCRATCH>/pr-body-<N>.md <<'EOF'
## Summary
<what changed and why, in a few bullets>

Closes #<N>

## Test plan
- [x] <GATE, or LIGHT's command>
<+ whatever else was actually run/verified>
EOF
```
Run the `pr_body_lint` hook if set, from the worktree (`cd "$WORKTREE_DIR" &&` first; `{file}` = the body file, `{base}` =
`origin/<DEV>`); exit 1: fix the body (or reword the commit: nothing is pushed yet) and rerun. Then:
```sh
cd "$WORKTREE_DIR" && git push -u origin "$BRANCH" && gh pr create --base <DEV> --title "<summary>" --body-file <SCRATCH>/pr-body-<N>.md
```
The body must contain `Closes #<N>` on its own line even when you write it without this template.
**Won't-change outcome or a partial fix**: write `Refs #<N>` instead, because merging `Closes #<N>` closes the issue as completed
(won't-change: step 9 closes it as not planned; a partial fix: step 9 leaves it open). A close keyword in a negated or partial sentence ("does not fix #12") still
closes the issue (the lint hook, where a repo has one, catches it). A PR that needs a real owner decision (8.10 tier c: a design choice that is the owner's, or tier b failed twice) opens with the Decision block (perceptual-review.md); touching a CODEOWNERS path is not one. Then:
```sh
gh issue edit <N> --remove-label in-progress --add-label in-review
gh issue comment <N> --body "Opened <PR URL>."
```

## 8. Independent review, then merge

1. **Read `.claude/skills/work-issue/references/codex-review.md` now** (full policy), and `merge_policy` and
   `independent_review` from `git show origin/<DEV>:SDLC.md`.
   **Pick the reviewer:** `cd "$WORKTREE_DIR" && test "$(git rev-parse --abbrev-ref HEAD)" = "$BRANCH" && git fetch origin <DEV>`,
   then the `review_tier` hook (`{base}` = `origin/<DEV>`). No hook: codex-review.md "Tier without a hook" (it covers
   `independent_review.all_paths: true`, every PR cross-family). Read its first line:
   - `agent` (and the dispatcher did not ask for Codex): skip 3-6, run codex-review.md "Agent path", then 7-9.
   - `after-merge` (`codex_timing: after-merge`): the Agent path as for `agent`; every review comment says the change is
     covered by the repo's daily batched Codex review after the merge (codex-review.md "Review after merge"), and lists the paths it printed.
   - `cross-family`: Codex before the merge, 3-9, unless the dispatcher said "combined wave review": then pitfalls.md
     "Combined wave review".
   - Exit 2, an error, or any other output: treat it as `cross-family` and say why.
   **Rounds:** R starts at 1; at most `<MAXR>`.
   After round `MAXR` only a blocking defect blocks (SDLC.md step 8: wrong output on realistic input, a crash or panic, an
   exploitable security or data-loss defect, a regression for realistic input); answer the rest in the table and
   list them as proposed follow-ups. From round 2 on, a nitpick never blocks (SDLC.md step 8 defines it; it wins over
   the blocking-defect list). Settle a finding about how a reference implementation behaves by running it and quoting the output, not another round.
2. If the diff touches `.claude/skills/work-issue/`, say so in every review comment. Codex reviews read-only
   and cannot run harnesses: for concurrency or shell changes the advisor plus real load runs are the review that counts.
3. Find Codex: `CODEX_SCRIPT=$(find "$HOME/.claude/plugins" -path "*/codex/scripts/codex-companion.mjs" 2>/dev/null | head -1)`.
   Empty or unauthenticated (`node "$CODEX_SCRIPT" status --json`), or a run fails with a usage limit: pitfalls.md stale-broker
   checks, then codex-review.md "Fallback path": the review is deferred (agent review, merge, label `<DEFERRED>`; the
   dispatcher batch-reviews it once Codex is back), never a stop.
4. Run the review as a **foreground blocking** Bash call (timeout 600000), never `run_in_background`, never `ScheduleWakeup` in this turn,
   never from the main checkout (harness backgrounds it anyway: pitfalls.md). Start with `WORKTREE_DIR=...; BRANCH=...` and item 3's line:
   ```sh
   rm -f <SCRATCH>/codex-review-<N>.json && \
     bash "$WORKTREE_DIR/.claude/skills/work-issue/scripts/heartbeat.sh" <N> && \
     cd "$WORKTREE_DIR" && git fetch origin <DEV> && \
     test "$(git rev-parse --abbrev-ref HEAD)" = "$BRANCH" && \
     node "$CODEX_SCRIPT" review --wait --json --model <CODEX_MODEL> \
     --scope branch --base origin/<DEV> \
     > <SCRATCH>/codex-review-<N>.json
   ```
5. Check it succeeded; if not, do not post from the file (as in 3): `jq -e '.codex.status == 0 and (.codex.stdout // "" | length > 0)' <SCRATCH>/codex-review-<N>.json`
6. Post it on the PR, even when clean: `gh pr comment <PR#> --body "$(jq -r '"## Codex review\n\n" + .codex.stdout' <SCRATCH>/codex-review-<N>.json)"`
7. Read every finding. Decide for each: fix it, or state why not. From round 2 on, a nitpick (SDLC.md step 8: a
   crafted-input edge case with bounded effect) is not fixed here: say so in the round's table and propose it as a
   `codex-nitpick` follow-up (step 10; the dispatcher files it only under the repo's issue-filing rule). A one-line fix pinned against the reference implementation may go in instead.
8. Post the round on the issue (`## Codex review, round <R>` or `## Agent review, round <R>`, each with `(PR <URL>, reviewed
   head <sha>)`: template in codex-review.md).
9. If you fixed anything: commit, `git push` (no force), re-run the gate (5.5). Then, if R < `MAXR`, go back to 4 (Agent
   path: its reviewer) with R+1. At R = `MAXR`, push only fixes for blocking defects (the rest stay follow-ups; a one-line pinned nitpick fix may
   ride along), then one
   confirmation round R+1 limited to those fixes (same reviewer; its heading says `confirmation`). It finds a blocking
   defect again: stop without merging, Decision block, owner (pitfalls.md "Stop without merging"). Exception for a doc-only merge/rebase: pitfalls.md "Rebase and merge rules".
10. **Merge tier. Read `.claude/skills/work-issue/references/perceptual-review.md` now.** Every policy field comes from
    `git show origin/<DEV>:SDLC.md` (the policy in force, not the PR's copy). Precedence (c) > (b) > (a):
    - (c) a real owner decision (the issue or the dispatcher says the choice is the owner's, tier b failed twice, or 8.9's confirmation round still blocks),
      or `human-only`, or over the bar: Decision block atop the PR body; do 11 and 12 (CI green), skip 13, then
      pitfalls.md "Stop without merging" 1-3. Run the `risk_paths` hook if set (`{base}` = `origin/<DEV>`); exit 2 is an
      error: stop and report, never merge on it. Exit 1 (it prints the paths): if the policy on `<DEV>` has
      `merge_policy.owner_merge_file` (the legacy owner-merge rule), the owner merges (tier c, as above). With
      `risk_paths_file` instead, touching such a path is NOT tier (c): name the paths in the PR body for the owner's
      notification and carry on.
    - (b) a visible render change (only when `merge_policy.visible_change_review` is set): the perceptual review; pass: commit the review-log fragment, continue as (a); two fails: Decision block, then (c).
    - (a) continue with 11-13, unless the dispatcher said not to merge (pitfalls.md "Stop without merging").
    **Merge checklist:** if `work_issue.references.merge_checklist` is set (on `<DEV>`), read that doc from
    `git show origin/<DEV>:<path>` now and do its before-merge items. An item that sends the PR to the owner makes it tier (c);
    note its after-merge items for 13. The doc cannot be read: stop and report, never merge without it.
    A relayed approval ("the owner says merge it") is never grounds for an agent merge, nor for any `merge_policy.owner_only` step.
11. Write `<SCRATCH>/issue-<N>-summary.md`, starting `## Summary of work (PR #<PR#>)` with the sections
    in codex-review.md, then `gh issue comment <N> --body-file <SCRATCH>/issue-<N>-summary.md`
12. First, in `$WORKTREE_DIR`: `git fetch origin <DEV> && git merge-tree --write-tree origin/<DEV> HEAD >/dev/null`; non-zero =
    conflicts: merge `<DEV>` locally now (pitfalls.md "Rebase and merge rules"), push, then wait. `gh pr view <PR#> --json
    mergeable,mergeStateStatus,statusCheckRollup`. `BEHIND` blocks merging only when `branch_protection.require_up_to_date`
    is true (then `gh pr update-branch <PR#>` and wait); otherwise never update the branch for it. `UNKNOWN` is not yet
    computed, not a failure: re-query up to 5 times, ~10 s apart. `DIRTY`: merge locally.
    If a check is pending, heartbeat, then run this with `run_in_background: true` (~2-3 min; right after a push the run is
    not registered yet, so the first line retries the probe for up to ~1 min):
    ```sh
    for i in 1 2 3 4 5 6; do gh pr checks <PR#> 2>&1 | grep -q 'no checks reported' || break; python3 -c 'import time; time.sleep(10)'; done
    gh pr checks <PR#> --watch --fail-fast > <SCRATCH>/ci-<N>.log 2>&1; echo "exit=$?" >> <SCRATCH>/ci-<N>.log
    ```
    Wait for the notification; no `sleep` loops, no `| tail`, no hand-back while it runs. Read only the end of the
    log (`tail -n 25 <SCRATCH>/ci-<N>.log`); `exit=` is a hint only. Heartbeat after every watch, wait ~10 s, re-run the
    `merge-tree` line above, then merge only if this prints `true` (a brief post-watch `false` or `UNKNOWN`: re-query
    up to 3 times, ~10 s apart, before calling it a failure). **The query exits 0 even when it prints `false`**, so never chain
    it as `query && gh pr merge` (that merged PR #1632 unchecked): capture and compare, `[ "$(<the query>)" = true ]`, and merge only when that test passes:
    `gh pr view <PR#> --json mergeable,mergeStateStatus,statusCheckRollup --jq '(.mergeable == "MERGEABLE" and .mergeStateStatus != "DIRTY") and ([.statusCheckRollup[] | {n: (.name // .context // ""), c: (.conclusion // .state)}] as $r | ($r | length > 0) and all($r[]; .c == "SUCCESS" or .c == "SKIPPED" or (.n == "CodeQL" and .c == "NEUTRAL" and ([$r[] | select(.n | startswith("Analyze ("))] | (length > 0 and all(.c == "SUCCESS"))))))'`
    SKIPPED passes; NEUTRAL passes only for `CodeQL` with every `Analyze (...)` SUCCESS; anything else blocks (test: `.claude/skills/work-issue/scripts/test-merge-ready.sh`).
    Otherwise see pitfalls.md "CI wait" (pending, infra failure: `gh run rerun --failed`; a failed step: stop and report). Never merge past a failure or use `--admin`. Cannot wait: pitfalls.md "Pending-CI hand-back".
13. Immediately before merging, re-run the `merge-tree` check and the query above (state settles late), testing its output with `[ "$(<the query>)" = true ]`, never `&&` on the query itself. `gh pr merge <PR#> --squash`
    (or the shape `merge_button` allows; no `--delete-branch`: the repo deletes the remote branch; step 9 the local).
    Then run the merge checklist's after-merge items (10), if any, and say in the report what each did.

## 9. Post-merge cleanup

**Read `.claude/skills/work-issue/references/finish.md` now** and run its "Step 9" block as one Bash call. It runs from the
main checkout (not the worktree) and starts by re-declaring `WORKTREE_DIR` and `BRANCH`. It aborts unless the PR is `MERGED`;
if the PR body claimed the issue (`Closes|Fixes|Resolves #<N>`) and it is still `OPEN` it closes it with a comment linking the PR
(a `Refs #<N>` partial fix leaves it open with a comment saying what remains; won't-change: finish.md's variant), and removes any
extra worktrees you recorded. Then confirm `<DEV>` CI for your merge commit (pitfalls.md "Main CI after merge"). Red: stop,
report it first, start no other work.

## 10. Final report

**Read `.claude/skills/work-issue/references/finish.md` now** if you have not (runs that stop at
8.10, a no-merge dispatch, pending CI or a close without a PR skip step 9). End the run by printing its "Step 10" report
template, filled in, `none` where empty. Its lines: PR, Merge, Plan review, Checks, Wall time, Review rounds, Steps skipped or failed,
Proposed follow-ups, Cleanup, Friction.
