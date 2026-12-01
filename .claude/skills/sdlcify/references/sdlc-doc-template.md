# `SDLC.md` template

sdlcify owns this file completely: regenerate it in full on every apply
that touches policy, filling in the frontmatter from Phase 1's answers
(or the existing frontmatter, if this is a re-run and nothing changed).
Policy fields that change the prose have their paragraph in the template
below; regenerate from the template, never re-derive the prose from memory,
or the paragraph is lost on the next run.

**Repo-local blocks survive regeneration.** Prose a repo needs that no
template field covers goes between a pair of markers:

```markdown
<!-- sdlc:repo-local:start NAME -->
...anything, kept byte for byte...
<!-- sdlc:repo-local:end NAME -->
```

`NAME` is one of the slots the template marks with
`<!-- sdlc:repo-local:slot NAME -->`: `review-detail` (end of step 8),
`merge-detail` (end of "Who merges"), `release-detail` (end of "Release
lifecycle") and `sections` (whole sections of the repo's own, before
"Regenerating this file"). On regeneration, sdlcify copies each block from
the old `SDLC.md` to its slot, markers included, and drops the slot comment
itself. A block whose NAME has no slot goes into `sections` with a note in
the Phase 5 report. Never edit prose outside a block expecting it to survive.

The skills that read `SDLC.md` (sdlcify itself and the `work-issue`
execution skill) read only the frontmatter, never the prose, so the same
two skill folders work unchanged in every repo (#1547).

## Frontmatter reference

Every field, what it does and its default. sdlcify never asks for a field
in Phase 1 unless Phase 1 lists it; it takes the value from the file, or the
default. A field marked "GitHub" is applied by Phase 4; every other field is
read by the skills and written into the prose only.

| Field | Meaning | Default when absent |
|---|---|---|
| `sdlcify_version` | template version | `1` |
| `repo` | `owner/name` on GitHub | from `gh repo view`; a local-only repo writes `local/<folder name>` until it has a remote |
| `default_branch` | GitHub's default branch | from `gh repo view` |
| `generated` | date of the last apply | today |
| `skills_source.repo` / `.commit` | adoption lineage: the repo and commit the `sdlcify` and `work-issue` skill folders were copied from, so a later sync knows its base | none: the skills are maintained here (or the lineage is not recorded) |
| `development_branch` | the branch every PR targets | `default_branch` |
| `release_branches.pattern` | release branch name, `release-X.Y` (not `release/X.Y`, which clashes with `release/vX.Y.Z` PR branches) | no release branches: releases are tagged on `development_branch` |
| `release_branches.glob` | the branch-name pattern protection covers (GitHub) | `release-*` when `pattern` is set |
| `release_branches.cut_from` | where a release branch starts | `development_branch` |
| `release_branches.backport` | how a fix reaches a release branch: `cherry-pick-x` (fix on `development_branch` first, then `git cherry-pick -x`) | `cherry-pick-x` |
| `release_branches.ruleset` | who applies the release-branch ruleset: `sdlcify` (Phase 4 item 8) or `owner` (sdlcify only reports it; `release.process_doc` lists it as an owner step) | `sdlcify` |
| `quality_gate` | the local gate, exactly as CI runs it | the language default (SKILL.md Phase 0) |
| `toolchain` | the toolchain version CI pins (e.g. `"1.96.1"` for Rust); the work-issue skill runs the gate with it (Rust: `RUSTUP_TOOLCHAIN`; another language: it checks the local version and says so when it differs) | none: the gate runs with whatever toolchain is installed |
| `light_gate.paths` / `.exclude` / `.command` | globs (`*` matches `/` too) whose PRs run `command` locally instead of the gate; CI still runs everything | none: every PR runs `quality_gate` |
| `required_status_checks` | CI job names protection requires (GitHub) | the gate workflow's job |
| `branch_protection.*` | `required_approving_review_count`, `require_up_to_date`, `enforce_admins`, `allow_force_pushes`, `allow_deletions` (GitHub) | `0`, `true`, `true`, `false`, `false` |
| `merge_button.*` | `squash_merge`, `merge_commit`, `rebase_merge`, `delete_branch_on_merge` (GitHub) | `true`, `false`, `false`, `true` |
| `merge_policy.mode` | `agent-full` (agents merge any reviewed green PR), `size-and-risk-bar`, `human-only` | asked in Phase 1; recommended `agent-full` |
| `merge_policy.max_changed_lines`, `.sensitive_paths` | the bar, for `size-and-risk-bar` only | `150`, none |
| `merge_policy.risk_paths_file` | a CODEOWNERS-syntax file marking high-risk paths: GitHub requests the owner's review (a notification) and those paths belong in `cross_family_paths`; it does **not** gate the merge | none |
| `merge_policy.owner_merge_file` | legacy (before #1547): PRs touching its paths are owner-merged. Honoured when present; prefer `risk_paths_file` | none |
| `merge_policy.bot_merge_authors` | bot PR authors (as `gh` reports them, e.g. `app/dependabot`) whose own unmodified PRs merge on green CI, CI being their review | none |
| `merge_policy.owner_only` | the steps only the owner takes, as plain sentences | `["approve the release environment (publishing)", "approve sending any announcement email"]` |
| `merge_policy.visible_change_review.taste_doc` / `.review_log` | turns on tier (b): a visible change merges after an independent perceptual review against `taste_doc`, logged under `review_log` for the owner's read before a release | none: visible changes merge like any other |
| `independent_review.cross_family_paths` | one-line JSON list, CODEOWNERS syntax: PRs touching these get a cross-family (another model family) review | none: every PR gets the agent review (also when the `independent_review` block exists without this key and without `all_paths`) |
| `independent_review.all_paths` | `true`: every PR gets the cross-family review, whatever it touches; `cross_family_paths` may then be left out. No `review_tier` hook is needed for it | `false` |
| `independent_review.codex_model` | the model the cross-family review pins (`--model`) | `gpt-6.1-sol` (the work-issue skill's pin) |
| `independent_review.deferred_label` | the label on a PR merged with an agent review because the cross-family reviewer was unavailable; the dispatcher batch-reviews those later | `codex-deferred` |
| `independent_review.codex_timing` | when that review happens: `before-merge`, `wave-batch` (PRs that are ready together share one combined review over an integration branch, before any of them merges; step 8's wave-batch paragraph) or `after-merge` (a daily batch over the development branch) | `before-merge` |
| `independent_review.pre_merge_paths` | one-line JSON list: under `after-merge`, these still get the cross-family review before the merge (required with `after-merge`) | none |
| `independent_review.pre_merge_diff_regex` | one JSON string: a diff line (added or removed) matching it makes the PR pre-merge too | none |
| `independent_review.max_rounds` | review rounds before only blocking defects block | `2` |
| `independent_review.wave_batch_max_prs`, `.wave_batch_max_changed_lines`, `.stale_pr_days` | dispatcher batching | `5`, `2000`, `7` |
| `dispatch_doc` | how a dispatcher runs many issues with agents (its "Review" section names the daily batch for `after-merge`) | none |
| `release.process_doc` / `.environment` / `.tag_pattern` | the release procedure, the protected environment that publishes, the release tag pattern | none: no release section. A repo that wants the release model but has no release procedure or environment yet sets `release_branches` and `release.rc_policy` only; the Release lifecycle section then says the procedure doc and the publishing environment are still to be written, instead of naming them |
| `release.rc_policy` | `major-only` (every `X.Y.0` gets at least one `-rc.N`; before 1.0 a minor bump is "major"; patches skip unless risky), `always`, `never` | `major-only` |
| `release.rc_gate` | what must be green before the final tag after a candidate | none |
| `release.tag_ruleset` | `true` when a tag ruleset makes release tags immutable (an owner step; sdlcify never creates it) | `false`: the Release lifecycle says nothing about tag protection |
| `release.registries` | one-line JSON list of the package registries a release publishes to (e.g. `["crates.io", "npm"]`), whose trusted publishers are owner steps | `[]`: no registry; GitHub Releases only |
| `release.site.workflow` / `.deploys_on` | the workflow that deploys the project site, and when: `release-tag` (a final release tag and manual runs, so the site shows the released version) or `push` (every push to `development_branch`) | none: no site sentence |
| `work_issue.branch_prefixes.feature` / `.bug` | feature branch prefixes | `feature`, `fix` |
| `work_issue.notes_dir` | one notes file per issue goes here; `null` means no notes file (the issue comments are the record) | `notes/` |
| `work_issue.hooks.worktree_created` | shell command run after a worktree is made; `{worktree}`, `{name}` | none |
| `work_issue.hooks.worktree_removing` | shell command run before a worktree is removed; `{worktree}` | none |
| `work_issue.hooks.pr_body_lint` | checks a PR body file; `{file}`, `{base}`; exit 1 = fix the body | none |
| `work_issue.hooks.review_tier` | prints `cross-family`, `after-merge` or `agent` (first line) for the branch vs `{base}`; exit 2 = error, treated as `cross-family` | none: decided by hand from `independent_review` (work-issue codex-review.md, "Tier without a hook") |
| `work_issue.hooks.risk_paths` | lists the `risk_paths_file` paths the branch touches vs `{base}`; exit 1 = some, 2 = error | none |
| `work_issue.references.checklist` | repo-local step-5 checklist the skill reads (build quirks, extra checks) | none |
| `work_issue.references.limits_checklist` | repo-local list of defects reviews keep finding, read before opening a PR that touches the code it covers | none |
| `work_issue.references.visible_change` | repo-local: which changes are visible and how to render before/after images | none |
| `work_issue.references.demo_surfaces` | repo-local: where demos of a visible feature go | none |
| `work_issue.references.merge_checklist` | repo-local merge rules the skill reads at step 8.10 (before every merge: items it must do first, any that send the PR to the owner as tier (c)) and runs right after the merge (its after-merge items) | none |
| `work_issue.references.rules_doc` | the repo's rules doc: code quality bar, which docs a change updates, the performance stance | `AGENTS.md` |

**Fixed names, not fields.** The work-issue skill names a branch
`<branch_prefixes.feature or .bug>/<N>-<slug>` and its worktree
`../<repo folder>-issue-<N>`, beside the checkout. It finds a run to resume
by that `-issue-<N>` suffix, so a repo's docs use the same names.

A new repo's defaults (Phase 1's recommendations): `development_branch` =
the default branch, `release_branches.pattern: "release-X.Y"`,
`release.rc_policy: major-only`, `merge_policy.mode: agent-full`,
`merge_policy.owner_only` = publishing approval and announcement emails,
`independent_review.codex_timing: before-merge`.

## The file

```markdown
---
sdlcify_version: 1
repo: <owner>/<name>
default_branch: <branch>
generated: <ISO date of last apply>
skills_source:                        # optional: where the skill folders were copied from
  repo: <owner>/<name>
  commit: <sha>
quality_gate: <optional; the gate command, exactly as CI runs it>
toolchain: <optional; the version CI pins>
development_branch: <branch>          # every PR targets it
release_branches:                     # optional
  pattern: "release-X.Y"
  glob: "release-*"
  cut_from: <development_branch>
  backport: cherry-pick-x
  ruleset: sdlcify                    # or: owner
merge_policy:
  mode: agent-full                    # or: size-and-risk-bar | human-only
  risk_paths_file: .github/CODEOWNERS # optional, informational: marks high-risk paths
  bot_merge_authors: [app/dependabot] # optional
  owner_only:
    - "approve the release environment (publishing)"
    - "approve sending any announcement email"
  visible_change_review:              # optional: tier (b)
    taste_doc: <path>
    review_log: <dir>/
required_status_checks:
  - <ci job name>
branch_protection:
  required_approving_review_count: 0
  require_up_to_date: true
  enforce_admins: true
  allow_force_pushes: false
  allow_deletions: false
merge_button:
  squash_merge: true
  merge_commit: false
  rebase_merge: false
  delete_branch_on_merge: true
light_gate:                           # optional
  paths: ["docs/*"]
  exclude: []
  command: <a fast check>
independent_review:                   # optional
  cross_family_paths: ["/src/"]
  all_paths: false                    # true: every PR gets the cross-family review
  codex_timing: before-merge          # or: wave-batch | after-merge
  max_rounds: 2
  wave_batch_max_prs: 5
  wave_batch_max_changed_lines: 2000
  stale_pr_days: 7
dispatch_doc: <path>                  # optional
release:                              # optional
  process_doc: <path>
  environment: <protected environment that publishes>
  tag_pattern: "v*"
  rc_policy: major-only
  tag_ruleset: false
  registries: []
  site:                               # optional
    workflow: <path>
    deploys_on: release-tag           # or: push
work_issue:                           # optional: the work-issue skill's repo specifics
  branch_prefixes: {feature: feature, bug: fix}
  notes_dir: notes/                   # or: null (no notes file)
  references:                         # optional
    rules_doc: AGENTS.md
    merge_checklist: <path>
---

# SDLC — <repo name>

This file is generated and owned by the `sdlcify` skill. It's both the
human-readable description of how this repo's software development
lifecycle works *and* the config `sdlcify` and the `work-issue` skill read
on every run — edit the frontmatter above to change policy, then re-run
`sdlcify` to apply it to GitHub. Prose between `sdlc:repo-local` markers is
this repo's own and survives regeneration.
<!-- Include this sentence only when skills_source is set. -->
The `sdlcify` and `work-issue` skills here are copies of
`<skills_source.repo>` at `<skills_source.commit>` (`skills_source`); a later
sync starts from that commit.

## Lifecycle

1. **Issue first.** Nontrivial work gets a `gh issue create` before any
   code — what and why, even a few sentences.
2. **Feature branch from `<development_branch>`, not `<development_branch>`
   directly.** `<development_branch>` is the development branch: every PR
   targets it, including outside contributors' and bots'. `git checkout -b
   <feature prefix>/<slug> origin/<development_branch>` (`<bug prefix>/<slug>`
   for bugs). There are no long-lived feature branches. A large epic may use
   a short-lived branch: bring `<development_branch>` into it with a plain
   `git merge` pushed directly (never a squash PR, which loses the shared
   history), and land it on `<development_branch>` once. The `work-issue`
   skill names the branch `<feature prefix>/<N>-<slug>` (`<bug prefix>/...` for a
   bug) and its worktree
   `../<repo folder>-issue-<N>`, and resumes a run by that suffix.
   <!-- Keep `<repo folder>` literal: it is the checkout's folder name on
   each machine. -->
   <!-- Include this sentence only when release_branches is set. -->
   A fix for a shipped release lands on `<development_branch>` first and is
   cherry-picked to its release branch ("Release lifecycle").
3. **Plan, reviewed before implementation starts.** Write the approach
   down; get it reviewed (`advisor` or an equivalent second opinion)
   before writing code — catch a bad approach while it's still cheap to
   change.
4. **Implement**, commit at coherent checkpoints, not one giant commit.
5. **Quality gate clean before opening a PR**: `<quality_gate, or the
   language default>` — the same checks CI runs, so the PR isn't the first
   place a break shows up. The string is `quality_gate` in the frontmatter
   above.
   <!-- Include this sentence only when toolchain is set. -->
   CI pins the toolchain to `<toolchain>` (`toolchain`); the gate runs with
   the same version.
   <!-- Include this sentence only when light_gate is set; drop the "and none
   matches" clause when exclude is absent. -->
   **Light gate:** a PR whose every changed path matches `light_gate.paths`
   (`<paths>`) and none matches `light_gate.exclude` (`<exclude>`) runs
   `<light_gate.command>` locally instead; CI still runs the full gate on it.
6. **Diff reviewed** before the PR is called done — a second look at the
   actual changes, not just the plan.
7. **Open the PR**, referencing the issue (`Closes #N`; `Refs #N` for
   partial or related work, since GitHub closes an issue on any closing
   keyword, even in "does not fix #N"), with a summary and a test plan.
8. **Independent review** — a reviewer with no context from
   implementation checks the diff cold. Must come back clean to proceed:
   **clean** means no open blocking finding, and every other finding has a
   written response.
   <!-- Include the rest of this step only when independent_review is set.
   all_paths false or absent: this lead-in and the two bullets after it. -->
   Which reviewer depends on risk, not size (`independent_review` in the
   frontmatter; the work-issue skill's `review_tier` hook, or its by-hand
   rule, decides, and an error means cross-family):
   - **Cross-family** (a reviewer from another model family, e.g. Codex)
     when the diff touches a `cross_family_paths` entry (<summarise the
     list>). The dispatcher may also ask for it on any PR. A
     `bot_merge_authors` PR is exempt: green CI is its review.
   - **Agent** (a same-family, blank-context reviewer) for everything else.
     A visible change still gets the perceptual review when
     `visible_change_review` is set.
   <!-- all_paths: true: this lead-in and bullet instead. -->
   Every PR gets the same reviewer, whatever it touches
   (`independent_review.all_paths: true`):
   - **Cross-family** (a reviewer from another model family, e.g. Codex)
     on every PR. <bot_merge_authors set: A `bot_merge_authors` PR is
     exempt: green CI is its review.> A visible change still gets the perceptual review when
     `visible_change_review` is set.
   <!-- Write the one paragraph for codex_timing (before-merge when absent). -->
   **Before the merge** (`codex_timing: before-merge`): the cross-family
   review runs on the PR and must be clean before it merges.
   **Batched per wave** (`codex_timing: wave-batch`): when several PRs are
   ready together, the session that dispatched them merges them into one
   local integration branch off `<development_branch>`, runs the full gate
   on it, and runs **one** combined cross-family review over it, before any
   of them merges. A batch holds up to `wave_batch_max_prs`
   (<wave_batch_max_prs>) PRs or `wave_batch_max_changed_lines`
   (<wave_batch_max_changed_lines>) changed lines, whichever comes first,
   grouped by area so the reviewer has context. Each round is recorded on
   every PR in the batch (the findings that concern it and what was done),
   fixes go on the PRs' own branches, and then the PRs merge one by one. A
   PR that is ready alone is reviewed on its own, as under `before-merge`.
   **After the merge** (`codex_timing: after-merge`): a cross-family PR may
   merge on green CI plus the agent review. A daily batched cross-family
   review covers the new commits on `<development_branch>`, and its findings
   become fix PRs. The review still runs **before** the merge when the diff
   touches `pre_merge_paths` (<summarise>) or a line matches
   `pre_merge_diff_regex`, and on any PR the dispatcher marks.
   <!-- Always, whatever the timing; the first sentence only when release is set. -->
   **Under every timing**: a full cross-family pass over each release
   branch's diff against the previous release runs before every release
   candidate. A finding category that appears a third time gets a lint, a
   test or a checklist entry.
   **When the cross-family reviewer is unavailable** (a quota or usage
   limit, an auth failure, or its runtime down after the stale-runtime
   checks), its review is **deferred**, never a reason to stop: the PR gets
   an independent blank-context agent review instead (for limits code,
   <limits_checklist set: checked against the repo's limits checklist>), merges on green CI plus
   that review, says "Codex review deferred (unavailable), batch review
   pending" in its body, and is labelled `<deferred_label>`
   (`independent_review.deferred_label`). When the reviewer is back, the
   dispatcher batch-reviews every merged PR with that label, grouped by area
   as in the pre-release pass; findings become fix PRs and the label comes
   off each PR once it is reviewed. No release candidate is tagged while a
   merged PR in its range still carries the label.

   **At most `max_rounds` (<max_rounds>) review rounds**, counting from 1.
   After the last round, only a **blocking defect** blocks the merge: wrong
   output on realistic input, a crash or panic, an exploitable security or
   data-loss defect, or a regression of behaviour that worked before for
   realistic input. Every other open finding
   is answered in the round's table and listed as a proposed follow-up. A
   fix for a blocking finding made after the last round is pushed, and gets
   one confirmation review limited to that fix; if that one still finds a
   blocking defect, the PR stops without merging and goes to the owner.
   When a finding turns on how a reference implementation behaves, run it
   and quote the output in the response instead of arguing it over another
   round.
   **Nitpicks don't block.** From round 2 on, a finding the agent doing the
   work judges a nitpick does not block, even if it is technically a
   correctness defect the PR introduced. A nitpick is an edge case that only
   crafted input reaches and does no harm beyond a small, bounded
   difference. What still blocks is a blocking defect, the list above. The
   agent proposes each
   nitpick as a follow-up marked `codex-nitpick` with the reviewer's repro,
   and may instead fix one whose fix is one line and pinned by a test.
   <!-- Include this sentence only when dispatch_doc is also set. -->
   In a dispatched wave, the dispatcher runs one combined cross-family
   review per batch, over a branch that merges them all (`<dispatch_doc>`,
   "Review").
   <!-- sdlc:repo-local:slot review-detail -->
9. **Merge**, per `merge_policy.mode` (`<mode>`). <Write only the sentence
   for the mode in force:>
   `agent-full`: an agent merges any PR once CI is green and independent
   review is clean, regardless of diff size or which files it touches.
   `size-and-risk-bar`: an agent may merge if CI is green, review is clean,
   the diff is under `max_changed_lines` (excluding doc-only files), and
   touches none of `sensitive_paths`; otherwise a human merges, and the
   agent says which condition it missed.
   `human-only`: a human merges every PR.
   <!-- Then the sentences that apply. risk_paths_file set: -->
   The `<risk_paths_file>` paths do not gate the merge: they mark the
   high-risk paths, which get the cross-family review (step 8), and GitHub
   requests the owner's review as a notification.
   <!-- owner_merge_file set (legacy): -->
   A PR that touches a `<owner_merge_file>` path is merged by the owner, in
   every mode.
   <!-- visible_change_review set: -->
   A visible change merges only after an independent perceptual review
   passes, and is logged for the owner's read before the release ("Who
   merges").
   <!-- work_issue.references.merge_checklist set: -->
   Every merge also follows `<merge_checklist>`
   (`work_issue.references.merge_checklist`): its items are done before the
   merge, an item it says goes to the owner makes the PR tier (c), and its
   after-merge items run right after the merge.
   <!-- Always: -->
   The only steps an agent never takes are the owner's
   (`merge_policy.owner_only`): <list them>. <!-- agent-full only: --> If
   `agent-full` turns out to be too permissive, tighten `merge_policy.mode`
   to `size-and-risk-bar` and re-run `sdlcify`.
10. **Post-merge cleanup**: delete the remote branch, remove the local
    worktree if one was used, confirm the issue auto-closed, and check that
    CI on `<development_branch>` went green for the merge commit.

## Branch protection (enforced on GitHub, not just convention)

`<default_branch>` requires: a PR before merging, the `<ci job names>`
check(s) passing, `<N>` approving review(s), no force-pushes, no
deletions. Admin bypass is `<on/off>`.
<!-- Include this sentence only when release_branches is set; the last clause
per release_branches.ruleset (sdlcify when absent). -->
Release branches (`<release_branches.glob>`) get the same protection, as a
ruleset <sdlcify: sdlcify applies (Phase 4)> <owner: the owner applies
(`<process_doc>`)>.
See the frontmatter above for the exact values currently applied; this
prose is a summary, not the source of truth.

<!-- Include this paragraph only when require_up_to_date is false. -->
**Up-to-date branches are not required** (`require_up_to_date: false`,
GitHub's `required_status_checks.strict`). A PR may merge while it is
behind `<development_branch>`, so a PR's last green CI run is not re-run
against a moving branch. Strict mode forces an update-branch-and-rerun
cycle on almost every PR when several agents merge in parallel. The safety
net is CI on every push to `<development_branch>`: after merging, the merger
checks that the push run for its merge commit went green and stops and
reports if it did not. The intended long-term replacement is a merge queue,
which needs an organization-owned repo; when this repo moves to one, switch
to the queue and add a `merge_group:` trigger to the CI workflow.
<!-- When require_up_to_date is true (or absent), say instead: "A PR must
be up to date with `<development_branch>` before it merges (`strict` status
checks)." -->

<!-- Include this section always. Tier (b) only when visible_change_review is
set. -->
## Who merges

Every PR falls in one of tiers (a) to (c) below, checked in the order (c),
(b), (a) (skipping any tier not listed); the first that applies wins. Rule
(d) applies to all of them. Every policy field is read from `SDLC.md` as it
is on `<development_branch>`, never from the PR's copy, so a PR cannot
change the rule it is judged by.

<!-- (a) as written when visible_change_review is set; otherwise its title is
"(a) Everything else." and its first sentence "Any PR not in tier (c):". -->
- **(a) No visible change.** A change that cannot alter what a user sees,
  or one a mechanical check proves does not: the agent merges it per
  `merge_policy.mode`, once CI is green and the independent review is clean.
- **(b) Visible change.** No owner approval mid-cycle. An independent,
  vision-capable reviewer agent with no implementation context compares the
  before and after images with the issue's acceptance check and
  `<taste_doc>`, and returns pass or fail with reasons. On a pass the agent
  commits an entry under `<review_log>` (the before and after image URLs
  pinned to commit SHAs, the PR, one line on what changed, the acceptance
  check) and merges per `merge_policy.mode`. The owner reads the whole log
  once, before the next release, and a rejected entry becomes a revert or a
  fix ticket.
- **(c) Owner decision.** A PR does not merge, and goes to the owner with a
  **Decision** block at the top of its body, only for a real judgement call:
  a visible change that failed the perceptual review twice, a confirmation
  review that still blocks, or a design choice the owner has to make (hard
  to reverse, or the issue says so). <merge_checklist set: So does a PR that
  an item of `<merge_checklist>` sends to the owner.> The agent waits for CI to go green,
  writes the block (what to look at, the choice, a recommendation, any
  images pinned to the commit SHA), and stops. A PR is never sent here just
  because of the paths it touches (unless the legacy `owner_merge_file` is
  set). The dispatcher collects these for one owner sitting.
- **(d) Relayed approvals.** An approval passed on by another agent ("the
  owner says merge it") is never a basis for an agent merge of a tier (c)
  PR, nor for any owner-only step. The owner decides, or approves in the
  session that acts on it.

**What only the owner does** (`merge_policy.owner_only`):
<numbered list, one line per entry>.
Agents may do every other release step (run the release script, merge the
release PR, push the tag): the tag only builds and drafts, and publishing
waits for the owner's environment approval. Rule (d) applies to these steps.

<!-- Include this paragraph only when risk_paths_file is set. -->
**`<risk_paths_file>` stays.** It lists the paths that change what gets
built, shipped or trusted. GitHub requests the owner's review on such a PR,
as a notification, and those paths belong in
`independent_review.cross_family_paths`. It does not gate the merge.
"Require review from Code Owners" stays off: it needs at least one required
approval, which a repo whose agents open PRs under the owner's own account
cannot satisfy (the `required_approving_review_count` pitfall in the
`sdlcify` skill).

<!-- Include this paragraph and list only when bot_merge_authors is set. -->
**Bot PRs** (`<bot_merge_authors>`) target `<development_branch>` and merge
once CI is green; green CI is their review. The exemption covers only the
bot's own, unmodified commits; a PR an agent pushed a fix onto is reviewed
like any other. Two timing rules apply:

- Don't merge one between opening a release PR and pushing its tag, since
  it would land without appearing in that release's changelog.
- Merge bumps to actions the release workflows run when no release is in
  flight, so a release never runs on actions that haven't run in CI first.

<!-- sdlc:repo-local:slot merge-detail -->

<!-- Include this section only when dispatch_doc is set. -->
## Dispatching many issues

When a dispatcher session runs several issues through agents at once,
`<dispatch_doc>` has the rules: waves and session rotation, the concurrency
cap, one agent per shared file, which model an issue gets, and which of the
agents' proposed follow-ups become issues. Agents do not file issues
themselves; they list proposed follow-ups in their final report.

<!-- Include this section only when the `release` frontmatter key is set. -->
## Release lifecycle

Releases follow `<process_doc>` (`release.process_doc`). In outline:

<!-- Items 1, 2 and 7 as written only when release_branches is set; without
it, drop 1, and say in 7 that the patch is tagged on the development branch. -->
1. **Release branch.** When a release is stabilised, cut
   `<release_branches.pattern>` from `<cut_from>`. Release-candidate tags,
   the final tag and later patch tags all live on it. It gets the same
   protection as `<default_branch>`.
2. **Release candidates** (`release.rc_policy: <rc_policy>`). <major-only:
   Every `X.Y.0` release gets at least one `-rc.N` first; before 1.0 a minor
   bump is the "major" release in semver terms. A patch release skips the
   candidate unless the patch is risky.> <rc_gate set: Gate before the final
   tag: <rc_gate>.>
3. **Release PR.** A release script bumps every manifest version, updates
   the changelog, and opens the PR against the release branch. It goes
   through the lifecycle above like any PR, and an agent may merge it.
4. **Tag.** An agent or the owner pushes a `<tag_pattern>` tag on the
   release PR's merge commit. <tag_ruleset true: A tag ruleset makes release
   tags immutable.>
5. **Pipeline.** The release workflow verifies and builds, then creates a
   draft release. Publishing waits in the protected `<environment>`
   environment (`release.environment`) for the owner's approval, the only
   recurring manual step. Only that environment can obtain publishing
   credentials. Pull-request CI cannot.
6. **Resume, never overwrite.** A failed release is resumed by re-running
   its failed jobs; a published artifact is never replaced.
7. **Hotfix.** Fix on `<development_branch>` first, then `git cherry-pick -x`
   it onto the release branch and tag the patch there. If the pick does not
   apply, fix it on the release branch and bring the fix forward.
8. **Yank or deprecate, never delete.** The fix ships as a new version.
<!-- Include this item only when release.site is set; the sentence for its
deploys_on. -->
9. **The site.** <release-tag: `<site.workflow>` deploys the site on a final
   release tag (and on a manual run), not on every push to
   `<development_branch>`, so the public site shows the released version.>
   <push: `<site.workflow>` deploys the site on every push to
   `<development_branch>`, so it runs ahead of the last release.>

<!-- sdlc:repo-local:slot release-detail -->

<!-- Name only what applies: "the tag ruleset" when release.tag_ruleset is
true, "the registry trusted publishers" when release.registries is not empty,
"the release-branch ruleset" when release_branches.ruleset is owner. With
nothing but the environment, say "It does not create the environment;
`<process_doc>` lists it as an owner step." -->
sdlcify only documents this. It does not create the environment, the tag
ruleset or the registry trusted publishers; `<process_doc>` lists those as
owner steps.

## Labels

`in-progress` (claimed, being worked), `in-review` (PR open, awaiting
merge decision) — set by the `work-issue` skill, which removes both once
the merge is verified, so closed issues carry neither.

<!-- sdlc:repo-local:slot sections -->

## Regenerating this file

Run the `sdlcify` skill again. It re-scans current repo state, diffs
against this file's frontmatter, carries every `sdlc:repo-local` block
through, and only changes what's out of sync — safe to run as often as
you like.
```
