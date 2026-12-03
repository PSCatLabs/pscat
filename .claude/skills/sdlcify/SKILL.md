---
name: sdlcify
description: Idempotently bring a repo up to Crackpot Industries' standard SDLC -- branch protection, merge-button rules, repo description, GitHub Actions CI, linters, a sane .gitignore, and CLAUDE.md/AGENTS.md/README.md links into a generated SDLC.md that records the policy. Use whenever the user says "/sdlcify", "sdlcify this repo", "set up the SDLC here", "configure this repo's development process", or "fix/audit this repo's SDLC setup" -- for a brand-new empty folder (bootstrap) or a legacy repo that predates the process (retrofit). Safe to re-run: only changes what's out of compliance with the policy recorded in SDLC.md.
---

# sdlcify — make a repo's SDLC real, not just written down

This skill configures a repo's *infrastructure* for the issue → branch →
PR → review → merge → cleanup lifecycle: GitHub-side settings, CI,
linters, ignore rules, and the docs that describe the process. It does
**not** implement the day-to-day "pick up an issue and ship a PR" loop —
that's the separate `work-issue` execution skill
(`.claude/skills/work-issue/`), which reads the same `SDLC.md` frontmatter.
Both skills are repo-agnostic (#1547): a repo copies the two folders
unchanged and records everything repo-specific in `SDLC.md`'s frontmatter
(every field, with its default, is in `references/sdlc-doc-template.md`,
"Frontmatter reference"). If that skill is missing when sdlcify
runs, say so in the final report as a follow-up item; don't try to
author it as part of this skill. sdlcify's job ends at "the rails are in
place and documented in `SDLC.md`."

**Idempotency is the whole point.** Every phase below is
detect-current-state → compute-target-state → diff → apply-only-the-delta.
A second run against a fully-compliant repo should report "already
compliant" everywhere and touch nothing. Never regenerate or overwrite
something just because you're re-running — only act on an actual diff.

## Phase 0 — orient

```sh
git rev-parse --is-inside-work-tree 2>&1   # in a repo at all?
git remote get-url origin 2>&1              # has a GitHub remote?
gh repo view --json nameWithOwner,defaultBranchRef,description,\
squashMergeAllowed,mergeCommitAllowed,rebaseMergeAllowed,deleteBranchOnMerge 2>&1
```

- No `.git` yet → this is a bootstrap (empty new folder). Ask the user
  once ("what's this project?") if there's nothing to infer from, then
  `git init`, and skip anything below that needs an existing commit
  history.
- `.git` exists but no `origin` / `gh repo view` fails → local-only repo.
  Run every *file-level* phase (gitignore, CI workflow, linters, docs,
  `SDLC.md`) but skip every *GitHub-API* phase (branch protection, merge
  button, repo description, labels) — note in the final report that
  those are pending on `gh repo create` and a re-run.
- Both exist → full run, all phases apply.

Detect the language/toolchain by the first marker file found (repo root,
non-recursive is enough for the common case):

| Marker | Language | Quality-gate command | CI setup step |
|---|---|---|---|
| `Cargo.toml` | Rust | `cargo build && cargo test && cargo clippy --all-targets -- -D warnings && cargo fmt --all -- --check` | `dtolnay/rust-toolchain@stable` + `Swatinem/rust-cache@v2` |
| `package.json` | Node/TS | `npm ci && npm run build --if-present && npm test --if-present && npm run lint --if-present` | `actions/setup-node@v4` |
| `pyproject.toml` / `requirements.txt` (or top-level `*.py` files with no other marker) | Python | `<install step> && pytest && ruff check . && ruff format --check .` (install step: see below) | `actions/setup-python@v5` |
| `go.mod` | Go | `go build ./... && go test ./... && go vet ./... && test -z "$(gofmt -l .)"` | `actions/setup-go@v5` |

**Python's install step comes from the files present**, not from a fixed
command (a script-only repo has no package to install, so
`pip install -e .[dev]` would fail its first CI run):

| Files present | Install step |
|---|---|
| `pyproject.toml` or `setup.py` | `pip install -e .[dev]` (`pip install -e .` if the project declares no `dev` extra) |
| `requirements.txt`, no `pyproject.toml`/`setup.py` | `pip install -r requirements.txt ruff pytest` (add `-r requirements-dev.txt` when that file exists) |
| neither (bare top-level `*.py`) | `pip install ruff pytest` (nothing of the repo's own to install) |

Leave `pytest` out of the gate when the repo has no tests (no `tests/`
directory and no `test_*.py` or `*_test.py` file): with none collected it
exits 5 and turns CI red.

The quality-gate column is only the *default starting* command. If
`SDLC.md`'s frontmatter has a `quality_gate:` field, that command wins
(Phase 1, the `quality_gate` rule). The repo's own
`.github/workflows/ci.yml` is the ground truth for what the gate is; a
repo's CI can run a different sequence (a PS self-check script,
`--profile ci`, no separate build).

More than one marker present (rare) → ask which is primary rather than
guessing. No marker at all → docs-only repo; skip the CI/linter phases
entirely (nothing to build or test), everything else still applies — unless
the user gives a `quality_gate`, in which case a CI job running it is still
generated (the generated CI always runs `quality_gate` when it is set, not
the table's default).

Full profile details (gitignore lines, CI job skeletons per language)
are in `references/language-profiles.md` — read it once you know which
language you're targeting, rather than loading all four up front.

## Phase 1 — load or establish policy

Policy lives in `SDLC.md` at the repo root, as a YAML frontmatter block
the skill both reads and writes — it's the source of truth, not just
documentation. **If `SDLC.md` already exists, parse its frontmatter and
skip straight to Phase 2 with that as target state** — don't re-ask.
This is what makes re-runs (e.g. "we changed our merge policy, apply
it") idempotent and driven by editing one file rather than re-answering
questions.

**The `quality_gate` rule** (read, not asked): if the frontmatter has
`quality_gate:`, use that string verbatim as the gate command in
`SDLC.md` step 5 and in the PR test plan. If it is absent, use the
Phase 0 table default for the language. Never rewrite a set
`quality_gate` on a re-run. Only a human edits it.

If `SDLC.md` doesn't exist yet, this is a first run — ask the policy
questions below, then write it (template: `references/sdlc-doc-template.md`).
Recommended defaults are the owner's standard SDLC (#1547, from the
pscat dogfooding sessions) — offer them as the first/recommended option,
not as unilateral choices:

1. **Merge authority** — who/what can merge a compliant PR (CI green,
   independent review clean)?
   - *Recommended*: `agent-full` — an agent merges any PR once CI is green
     and the independent review is clean; high-risk paths get a
     cross-family review (`independent_review.cross_family_paths`) instead
     of an owner merge, and the owner keeps only `merge_policy.owner_only`
     (publishing approval, announcement emails).
   - Alternatives: `size-and-risk-bar` (agent merges below 150 changed
     lines excluding doc files and outside named sensitive paths; a human
     above it); `human-only`.
2. **Required status check name(s)** — identify the single workflow that
   runs the quality-gate command (there may be others — a Pages deploy,
   a release build — that aren't gates; don't require those). If more
   than one workflow looks like a candidate gate, list them and ask
   rather than guessing. Within that workflow, the check name is the
   job's `name:` field if it has one, **otherwise the job key itself**
   (e.g. a job written as `jobs: test:` with no `name:` registers its
   check as `test`).
3. **Admin bypass on branch protection** — on (recommended for a
   solo/small-team repo; lets you self-rescue) or off (protection binds
   everyone, no exceptions).
4. **Merge button shape** — squash-only + delete-branch-on-merge
   (recommended: linear history, no stale branches) vs. leave all three
   merge types open.

5. **Release model** — recommended for every repo (the standard SDLC,
   #1547): `development_branch` = the default branch (every PR targets it,
   no long-lived feature branches); releases on `release-X.Y` branches cut
   from it, fixes cherry-picked with `-x`; at least one release candidate
   for every `X.Y.0` (`release.rc_policy: major-only`); the owner alone
   approves publishing and announcement emails (`merge_policy.owner_only`).
   Alternative: no release branches (tag the development branch). Only ask
   when the repo publishes releases at all.
6. **Cross-family review timing** (only when `independent_review` is
   wanted): `before-merge` (recommended for a new repo), `wave-batch`, or
   `after-merge` (a daily batched review plus a pre-merge path list; needs a
   scheduled job, so only for a repo with a dispatcher).

Use `AskUserQuestion` for these — they're genuine policy calls, not
things to infer. Batch them into one call. Every other field (the
`work_issue` block's hooks and references, `light_gate`, the release
fields) is written with its default from the template's frontmatter
reference, and the user edits the frontmatter to change it.

**Repo-local prose.** Text between `<!-- sdlc:repo-local:start NAME -->` and
`<!-- sdlc:repo-local:end NAME -->` in an existing `SDLC.md` is the repo's own
(rules no field covers). Phase 4 carries each block through byte for byte
into the template's slot of the same NAME (the template says where each
slot is). Never drop or rewrite one.

**`branch_protection.require_up_to_date`** (GitHub's
`required_status_checks.strict`, "Require branches to be up to date
before merging") is a frontmatter field, not a Phase 1 question. Read it
from `SDLC.md`; **if it is absent, it is `true`**, so repos that never
set it keep today's behaviour. Don't ask about it on a first run either:
write `true` and let the user flip it in the frontmatter. This repo sets
`false` (several agents merging in parallel made strict mode force an
update-and-rerun cycle on nearly every PR; #257). The merge queue is the
real fix and needs an org-owned repo.

**`merge_policy.risk_paths_file`** (optional, a path such as
`.github/CODEOWNERS`) is read, not asked. It marks the high-risk paths: GitHub
requests the owner's review on them (a notification), and they belong in
`independent_review.cross_family_paths`. It does not gate the merge (#1547).
**`merge_policy.owner_merge_file`** is the legacy form (#603): when present, an
agent never merges a PR touching its paths, in every mode. Keep it on a re-run
if the user set it; recommend `risk_paths_file` instead. Either way it is a rule
for agents, not a GitHub setting: sdlcify never turns on
`require_code_owner_reviews`, because that needs a required approval, and the
next paragraph says why that bricks a single-identity repo.

**`merge_policy.bot_merge_authors`** (optional list of PR authors as `gh`
reports them, such as `app/dependabot`; absent means no exception) is read,
not asked. Those bots' own, unmodified PRs merge once CI is green, CI being their review.
When set, the "Who merges" section carries the bot paragraph from the
template.

**`merge_policy.visible_change_review`** (optional mapping: `taste_doc`,
`review_log`; absent means a visible render change merges like any other PR)
is read, not asked. When set, the "Who merges" section carries tier (b) from
the template: a PR that changes how something renders is merged by the agent
only after an independent, vision-capable reviewer agent with no
implementation context passes its before/after images against the issue's
perceptual acceptance check and `taste_doc`, and the agent adds an entry
under `review_log`, which the owner reads once before each release. The
template's "Who merges" section is always included, and always states tier
(d): an approval relayed by another agent never authorizes an agent merge of a
tier (c) PR or an owner-only step. (Added in #674.)

**`light_gate`** (optional mapping: `paths`, a list of globs where `*` also
matches `/`; `exclude`, optional globs for files tests read or run, such as
guides whose code samples a test executes; and `command`; absent means every
PR runs the full gate locally)
is read, not asked. When set, step 5 of `SDLC.md` gets the template's
light-gate sentence: a PR whose every changed path matches `paths`, and none
`exclude`, runs
`command` locally instead of the quality gate, and CI still runs everything.
(Added in #674.)

**`independent_review`** (optional mapping: `cross_family_paths`, a one-line
JSON list in CODEOWNERS syntax; `codex_timing`; `pre_merge_paths`;
`pre_merge_diff_regex`; `codex_model`; `deferred_label`; `max_rounds`; `wave_batch_max_prs`;
`wave_batch_max_changed_lines`; `stale_pr_days`) applies nothing on GitHub.
When set, step 8 of `SDLC.md` gets the template's risk-tiered review text and
the paragraph for its `codex_timing`; the work-issue skill reads the fields
(through its `review_tier` hook, or by hand). Keep it on every re-run.
`all_paths: true` sends every PR to the cross-family review with no list and
no hook; step 8 then carries the template's every-PR bullet. Under
`wave-batch`, step 8 carries the batch paragraph (integration branch, one
combined review, the batch limits), with or without a `dispatch_doc`.
(Added 2026-11-12; timing #1547; `all_paths` #1590.)

**`dispatch_doc`** (optional path; absent means no section) is read, not
asked. When set, `SDLC.md` carries the template's short "Dispatching many
issues" section pointing at it. sdlcify does not write that doc. (Added in
#674.)

**`release`** (optional frontmatter mapping: `process_doc`, `environment`,
`tag_pattern`; absent means no release section) is read, not asked. When set,
`SDLC.md` carries the "Release lifecycle" section from the template, which
points at `process_doc` for the procedure. sdlcify only writes that prose: it
never creates the deployment environment, tag rulesets or registry trusted
publishers. Those are owner steps listed in `process_doc`. (Added in #602.)
Three more `release` fields only choose sentences, so the section never says
something the repo cannot make true (#1590): `tag_ruleset` (`true` when a tag
ruleset protects release tags; default `false`), `registries` (the package
registries a release publishes to; default none) and `site` (`workflow` and
`deploys_on: release-tag | push`; default no site sentence).
`release_branches.ruleset` (`sdlcify`, the default, or `owner`) says who applies
the release-branch ruleset of Phase 4 item 8.

**The rest of the "read, not asked" fields** (#1590) are in the template's
frontmatter reference: `toolchain` (the version CI pins; step 5 says so),
`skills_source` (adoption lineage: the repo and commit these skill folders were
copied from; write it when copying the skills into a repo, and keep it on a
re-run), and the `work_issue` block (`notes_dir`, which may be `null`, and the
`references`, among them `rules_doc` and `merge_checklist`).

**Never set `required_approving_review_count` to anything but `0`
without asking first.** A solo-maintainer repo where the agent opens
PRs under the owner's own credentials cannot satisfy a ≥1-approval
requirement — GitHub refuses self-approval — and that misconfiguration
silently bricks merging with no obvious error at protection-setup time.
If the user wants real required-approval review (multi-contributor
repo), confirm they have a second reviewing identity before setting it
above 0.

## Phase 2 — scan current state

Read-only. For each item below, capture current vs. target and hold the
diff — don't print anything yet, don't mutate anything yet.

- **`.gitignore`**: which target lines (language profile + universal OS/
  editor cruft — `.DS_Store`, `*.swp`, `*.swo`) are already present vs.
  missing. Never mind ordering or lines already there for other reasons.
- **CI workflow** (`.github/workflows/ci.yml` or equivalent): present at
  all? If present, does it trigger on `push: [main]` and `pull_request`,
  and does it run the full quality-gate command? **If it exists, treat
  it as authored, not generated — don't overwrite it.** Only flag gaps
  (e.g. missing a trigger) in the report; let the user decide whether to
  hand-edit. Only *generate from scratch* when the file is absent.
  If it exists and its run steps differ from the gate in use (the
  `quality_gate` field, else the Phase 0 table default), report the
  drift and tell the user to set `quality_gate` to the sequence CI
  actually runs. Likewise, when `toolchain` is set and the workflow's
  toolchain setup names another version (or none), report it. Do not parse the workflow into a command: CI steps
  carry env blocks, `| tee` pipes and `continue-on-error`.
- **Linters**: for Rust this is satisfied by the CI quality-gate command
  already including `clippy --all-targets -- -D warnings` and
  `fmt --all -- --check` — no extra file needed. Other languages: check
  for the profile's expected config file (`.eslintrc*`/`ruff.toml`/etc.);
  note as missing if absent, but don't invent a config with opinions the
  user hasn't confirmed — flag it, offer to scaffold a minimal default,
  don't silently create one with `apply_all` below.
- **Docs** (`CLAUDE.md`, `AGENTS.md`, `README.md`): does each contain the
  managed block (delimited by `<!-- sdlcify:managed:start -->` /
  `<!-- sdlcify:managed:end -->`)? If the file doesn't exist, target is
  "create it containing just the managed block" (README additionally
  gets a minimal skeleton — title + one-line description — if it's
  totally absent, since a README with *only* an SDLC block would be a
  strange first thing to ship). If the file exists without the block,
  target is "append the block," leaving all existing content untouched.
  If the block exists, target is "block content matches the current
  template" — diff just the block's contents, never anything outside
  the markers. The block's text, for each file:

  ```markdown
  <!-- sdlcify:managed:start -->
  ## Development process

  This repo's lifecycle (issue → branch from `<development_branch>` → PR →
  review → merge → cleanup), who may merge, and the release process are in
  `SDLC.md` (the authoritative source). Day-to-day issue work uses
  the `work-issue` skill.
  <!-- sdlcify:managed:end -->
  ```

  **If the file already has hand-authored SDLC content
  outside where the block would go** (e.g. an `AGENTS.md` with
  its own "Software development lifecycle" section) — don't let the
  managed block create a second, competing description. The block
  should say `SDLC.md` is the authoritative source, and Phase 5's
  report must flag the pre-existing section by name so the user can
  fold or trim it by hand. Silently ending up with two descriptions of
  "how PRs work" in one file is the failure the managed-block design
  exists to prevent — don't let it happen anyway by only handling the
  empty-file case carefully.
- **Labels**: `gh label list` — do `in-progress` / `in-review` exist?
- **Branch protection**: `gh api repos/{o}/{r}/branches/{default}/protection`
  (404 means unprotected — that's a normal "current state," not an
  error). Diff against the Phase 1 policy, including
  `required_status_checks.strict` against `require_up_to_date` (absent
  means `true`).
- **Merge button + description**: from the Phase 0 `gh repo view` call
  already made — diff `squashMergeAllowed`/`mergeCommitAllowed`/
  `rebaseMergeAllowed`/`deleteBranchOnMerge` and `description` (only
  flag description as a gap if it's empty; never overwrite a
  human-written one without asking).
- **Risk-paths file**: if `merge_policy.risk_paths_file` (or the legacy
  `owner_merge_file`) is set, does that file exist, and does every pattern in
  it match a tracked file (`git ls-files`; a line marked `# forward:` names a
  path still to come)? Is each pattern also covered by
  `independent_review.cross_family_paths`? Report a gap; do not write the
  file, which is hand-authored, nor change any GitHub setting for it.
- **Release-branch protection**: if `release_branches.glob` is set, does a
  repository ruleset cover it (`gh api repos/{o}/{r}/rulesets`), and do its rules, checks and bypass actors match the target (Phase 4 item 8)? Missing is a
  normal current state before the first release branch.
- **Repo-local blocks**: list every `sdlc:repo-local` block in the existing
  `SDLC.md` by NAME; Phase 4 must carry each one through.
- **Docs the policy names**: if `merge_policy.visible_change_review` is set,
  do `taste_doc` and the `review_log` directory exist? Does each set
  `dispatch_doc`, `release.process_doc`, `release.site.workflow`,
  `work_issue.references.*` (`rules_doc` defaults to `AGENTS.md`) and
  `work_issue.notes_dir` path exist? Report a gap; do not write them (they are
  hand-authored). A missing `merge_checklist` matters most: work-issue stops
  rather than merge without it.
- **Execution skill**: does a `.claude/skills/<something>/SKILL.md`
  exist that looks like the issue→branch→PR loop (grep skill
  descriptions for "issue" + "branch" + "PR")? Record present/absent
  only — sdlcify doesn't create this (see the top-of-file boundary
  note).

## Phase 3 — report the diff, get confirmation

Print a compact table: item → current → target → action (none / create
/ update / API call). Two confirmation tiers, not one:

- **File-level changes** (gitignore, CI generation, docs, `SDLC.md`,
  linter scaffolds): one combined go-ahead covers all of them — these
  land as uncommitted working-tree changes the user reviews via `git
  diff` before committing anything themselves. Never auto-commit.
- **GitHub API changes** (branch protection, merge button, repo
  description, labels): confirm explicitly and separately, every run
  that has a nonempty diff here — even on a repo sdlcify has configured
  before. These are exactly the "shared system, hard to reverse"
  actions that warrant asking each time, not just on first setup.

If every item's diff is empty, skip both confirmations and report
"already compliant" — don't ask the user to approve doing nothing.

## Phase 4 — apply

Only the items with a nonempty diff, in this order:

1. **`.gitignore`** — append missing lines under a `# sdlcify: common
   ignores` heading if that heading isn't already there; otherwise
   append missing lines under the existing one. Don't touch anything
   else in the file.
2. **CI workflow** — generate only if absent, from the language profile
   skeleton. Never regenerate an existing one.
3. **Linter scaffold** — only if the user confirmed a minimal default is
   wanted (Phase 2 flags this as a judgment call, not an auto-apply).
4. **Docs managed blocks** — write/update the block in each of
   `CLAUDE.md`, `AGENTS.md`, `README.md` per the Phase 2 target,
   preserving everything outside the markers byte-for-byte.
5. **`SDLC.md`** — regenerate in full from `references/sdlc-doc-template.md`
   with the Phase 1 policy filled in, then put each `sdlc:repo-local` block
   from the old file into its slot, byte for byte. This file is otherwise
   fully sdlcify-owned; safe to overwrite every run (that's what makes
   editing its frontmatter and re-running the mechanism for policy
   changes). Check afterwards that every block NAME from Phase 2 is present.
6. **Labels** — `gh label create in-progress --color FBCA04 --description
   "Actively being worked on" 2>/dev/null || true` (and same for
   `in-review`) — idempotent by construction, `||true` absorbs
   "already exists."
7. **Branch protection** — use a JSON body via heredoc, not `gh api -f`/
   `-F` flags: the `required_status_checks.checks[]` array can't be
   expressed through the flag syntax, so the flag form isn't a viable
   primary path here.
   ```sh
   gh api --method PUT "repos/{owner}/{repo}/branches/{default}/protection" \
     -H "Accept: application/vnd.github+json" \
     --input - <<EOF
   {
     "required_status_checks": {
       "strict": <require_up_to_date from SDLC.md; true when absent>,
       "checks": [{"context": "<ci job name>"}]
     },
     "enforce_admins": <true|false per policy>,
     "required_pull_request_reviews": {
       "required_approving_review_count": <policy value>,
       "dismiss_stale_reviews": false,
       "require_code_owner_reviews": false
     },
     "restrictions": null,
     "allow_force_pushes": false,
     "allow_deletions": false
   }
   EOF
   ```
   This PUT replaces the whole protection object, so every policy field
   must come from `SDLC.md`: a hardcoded `strict` silently reverts a
   repo that turned it off (#257). Substitute the field as a JSON
   boolean (`true`/`false`), never a quoted string.
   **Confirmed working** (on the repo this skill was first written for,
   2026-07-31): this exact payload shape applies cleanly —
   `required_approving_review_count: 0` survives without coercion or
   rejection, `enforce_admins: false` round-trips correctly for
   admin-bypass-on, and the GET-back matches the PUT byte-for-byte on
   every field. No longer treat this as a guess. **Still always follow
   with a GET on the same endpoint** and diff the result against what
   was requested (including `required_status_checks.strict` against
   `require_up_to_date`) before reporting success — a payload confirmed once
   doesn't guarantee every GitHub API version/plan combination accepts
   it identically. A live push-rejection test (attempting a real direct
   push to confirm GitHub actually blocks it) was *not* performed during
   verification — the GET match was treated as sufficient evidence, since
   a real test requires an actual ref-updating push attempt, which is a
   separate risk of its own. If you want stronger proof on a future run,
   that's an explicit call to make with the user, not a default action.
8. **Release-branch ruleset** (only when `release_branches.glob` is set, and
   `release_branches.ruleset` is `sdlcify` or absent; with `owner`, report the
   Phase 2 state and apply nothing): one
   repository ruleset named `release branches` on `refs/heads/<glob>` with the
   same rules as the default branch's protection: `deletion`,
   `non_fast_forward`, `pull_request` (`required_approving_review_count` from
   the frontmatter, `require_code_owner_review: false`), and
   `required_status_checks` with `parameters.required_status_checks` =
   `[{"context": "<check>"}, ...]` and
   `parameters.strict_required_status_checks_policy` = `require_up_to_date`
   (the ruleset field; `strict` is the classic branch-protection name and the
   rulesets API rejects it). Add the repository admin role (`actor_id` 5,
   `actor_type` `RepositoryRole`, `bypass_mode` `always`) as a bypass actor
   when `enforce_admins` is false. Create it with `gh api -X POST
   repos/{o}/{r}/rulesets --input -` when Phase 2 found none; when one exists,
   compare its rules, target and bypass actors with this target and, on any
   difference, replace it with `gh api -X PUT repos/{o}/{r}/rulesets/<id>
   --input -` (existence is not compliance: a frontmatter change must reach the
   release branches too). GET it back and diff, as for branch protection. A
   GitHub-API change: confirm it like branch protection. A worked payload: the "Release branches get the same protection" step of
   the release process doc of the repo this skill came from (pscat's `docs/dev/RELEASING.md`).
9. **Merge button + description** —
   ```sh
   gh repo edit --enable-squash-merge=<policy> --enable-merge-commit=<policy> \
     --enable-rebase-merge=<policy> --delete-branch-on-merge=<policy>
   gh repo edit --description "<only if currently empty and user supplied one>"
   ```

## Phase 5 — final report

One table: item, before, after (or "unchanged"). Explicitly call out:
- Any GitHub-API field that didn't apply as requested (from the Phase 4
  step 7 verify-GET).
- Whether an execution skill (work-issue-equivalent) is present; if not,
  say that's the next thing to add, not something this run did.
- Any file-level diff left uncommitted, and that committing it is the
  user's call.
- Any doc where a hand-authored SDLC section now sits alongside the
  managed block pointing at `SDLC.md` (Phase 2's duplication check) —
  name the file and section so the user can reconcile it, don't bury
  this in the table.

## Pitfalls

- **`required_approving_review_count` ≥ 1 on a single-identity repo
  deadlocks merging.** Covered in Phase 1 — don't let a "recommended
  defaults" skim past this; it's the one setting that bricks the whole
  workflow silently.
- **Don't overwrite hand-authored CI, docs outside the managed block, or
  a non-empty repo description.** The whole reason for the managed-block
  markers and the "only generate if absent" rule is that this skill will
  run against repos with real, valuable existing content (pscat's
  `AGENTS.md`, handoff doc and `ci.yml` predated sdlcify and were good) — never
  treat "sdlcify doesn't recognize this content" as license to replace
  it.
- **`SDLC.md` is the one file that's fully owned and safe to
  regenerate.** Don't apply the same caution there — if you find
  yourself diffing its prose instead of just rewriting it from the
  template + policy, that's unnecessary care in the wrong place.
- **A 404 on the branch-protection GET is normal**, not a failed call —
  it means "currently unprotected." Don't treat it as an error to work
  around.
- **Bootstrap (empty folder) runs skip more than retrofit runs do** —
  no commit history, possibly no remote yet. Don't force those phases;
  report what's pending and why.
