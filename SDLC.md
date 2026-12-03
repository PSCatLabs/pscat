---
sdlcify_version: 1
repo: PSCatLabs/pscat
default_branch: main
generated: 2026-10-21
quality_gate: "PSCAT_PROFILE=ci ./scripts/selftest.sh && cargo test --profile ci && cargo clippy --all-targets -- -D warnings && cargo fmt --all -- --check"
development_branch: main
release_branches:
  pattern: "release-X.Y"
  glob: "release-*"
  cut_from: main
  backport: cherry-pick-x
merge_policy:
  mode: agent-full
  risk_paths_file: .github/CODEOWNERS
  bot_merge_authors: [app/dependabot]
  owner_only:
    - "approve the release environment (publishes to crates.io, npm, the MCP Registry and GitHub Releases, pre-releases included)"
    - "approve sending any announcement email"
  visible_change_review:
    taste_doc: docs/dev/TASTE.md
    review_log: docs/dev/review-log/
required_status_checks:
  - ci-ok
branch_protection:
  required_approving_review_count: 0
  require_up_to_date: false
  enforce_admins: false
  allow_force_pushes: false
  allow_deletions: false
merge_button:
  squash_merge: true
  merge_commit: false
  rebase_merge: false
  delete_branch_on_merge: true
light_gate:
  paths: ["docs/*", "notes/*"]
  exclude: ["docs/guides/*", "docs/dev/work-issue/*"]
  command: "python3 scripts/check_md_links.py && python3 scripts/gallery.py check && python3 scripts/check_licences.py all"
independent_review:
  cross_family_paths: ["/src/", "/build.rs", "/Cargo.toml", "/Cargo.lock", "/npm/*.js", "/npm/*.d.ts", "/npm/package.json", "/scripts/build_npm.sh", "/scripts/build_npm_global.mjs", "/scripts/build_wasm.sh", "/web/pscat.js", "/plugin/scripts/", "/plugin/hooks/", "/plugin/pscat-release", "/plugin/mcp.json", "/server.json", "/scripts/release.sh", "/scripts/release_stages.py", "/scripts/package_release.sh", "/.github/workflows/release.yml", "/.github/workflows/release-fonts.yml", "/.github/workflows/pages.yml", "/scripts/review_tier.py", "/scripts/codeowners_check.py", "/.github/CODEOWNERS", "/.github/workflows/", "/.github/dependabot.yml", "/scripts/check_workflows.py", "/cliff.toml", "/about.toml", "/about.hbs", "/deny.toml", ".claude-plugin/", "/.agents/plugins/", "/plugin/plugin.json", "/plugin-chatgpt/", "/scripts/build_chatgpt_plugin.py", "/LICENSE*", "/THIRD_PARTY_NOTICES.md", "/SDLC.md", "/.claude/skills/work-issue/", "/.claude/skills/sdlcify/", "/.claude/settings.json", "/docs/dev/TASTE.md", "/docs/dev/work-issue/"]
  codex_timing: after-merge
  pre_merge_paths: ["/src/read_roots.rs", "/src/write_roots.rs", "/src/file.rs", "/src/ops/file.rs", "/src/virtual_files.rs", "/src/filenames.rs", "/src/host.rs", "/src/limits.rs", "/src/memtrack.rs", "/src/clock.rs", "/src/mcp_server.rs", "/src/bin/pscat_mcp.rs", "/plugin/mcp.json", "/server.json", "/plugin/scripts/", "/plugin/hooks/", "/plugin/pscat-release", "/plugin-chatgpt/", "/scripts/build_chatgpt_plugin.py", "/.github/workflows/", "/scripts/release.sh", "/scripts/release_stages.py", "/scripts/package_release.sh", "/scripts/build_npm.sh", "/scripts/build_npm_global.mjs", "/cliff.toml", "/build.rs", "/Cargo.toml", "/Cargo.lock", "/npm/package.json", "/deny.toml", "/SDLC.md", "/.github/CODEOWNERS", "/scripts/review_tier.py", "/scripts/codeowners_check.py", "/.claude/skills/work-issue/", "/.claude/skills/sdlcify/", "/.claude/settings.json", "/src/interp.rs", ".claude-plugin/", "/.agents/plugins/", "/plugin/plugin.json", "/docs/dev/work-issue/"]
  pre_merge_diff_regex: "\\b(check_alloc|charge_[a-z_]+|poll_limits|keep_operand_stack|set_limits|check_time_and_memory|steps_used)\\b|max_(time|memory|steps)|(read|write)_root"
  deferred_label: codex-deferred
  max_rounds: 2
  wave_batch_max_prs: 5
  wave_batch_max_changed_lines: 2000
  stale_pr_days: 7
dispatch_doc: docs/dev/DISPATCH.md
release:
  process_doc: docs/dev/RELEASING.md
  environment: release
  tag_pattern: "v*"
  rc_policy: major-only
  rc_gate: "pscat-mcp's bump PR for the candidate is green"
  tag_ruleset: true
  registries: ["crates.io", "npm", "the MCP Registry"]
  site:
    workflow: .github/workflows/pages.yml
    deploys_on: release-tag
work_issue:
  branch_prefixes: {feature: feature, bug: fix}
  notes_dir: notes/
  hooks:
    worktree_created: "bash {worktree}/scripts/worktree_target.sh link {worktree} {name}"
    worktree_removing: "test -f {worktree}/scripts/worktree_target.sh && bash {worktree}/scripts/worktree_target.sh unlink {worktree}"
    pr_body_lint: "python3 scripts/pr_body_lint.py {file} --git-range {base}..HEAD"
    review_tier: "python3 scripts/review_tier.py --base {base}"
    risk_paths: "python3 scripts/codeowners_check.py --base {base}"
  references:
    checklist: docs/dev/work-issue/checklist.md
    limits_checklist: docs/dev/work-issue/checklist.md
    visible_change: docs/dev/work-issue/visible-change.md
    demo_surfaces: docs/dev/work-issue/demo-surfaces.md
---

# SDLC — postscript_interpreter

This file is generated and owned by the `sdlcify` skill. It's both the
human-readable description of how this repo's software development
lifecycle works *and* the config `sdlcify` and the `work-issue` skill read
on every run — edit the frontmatter above to change policy, then re-run
`sdlcify` to apply it to GitHub. Prose between `sdlc:repo-local` markers is
this repo's own and survives regeneration.

## Lifecycle

1. **Issue first.** Nontrivial work gets a `gh issue create` before any
   code — what and why, even a few sentences.
2. **Feature branch from `main`, not `main`
   directly.** `main` is the development branch: every PR
   targets it, including outside contributors' and bots'. `git checkout -b
   feature/<slug> origin/main` (`fix/<slug>`
   for bugs). There are no long-lived feature branches. A large epic may use
   a short-lived branch: bring `main` into it with a plain
   `git merge` pushed directly (never a squash PR, which loses the shared
   history), and land it on `main` once. The `work-issue`
   skill names the branch `feature/<N>-<slug>` and its worktree
   `../<repo folder>-issue-<N>`, and resumes a run by that suffix.
   A fix for a shipped release lands on `main` first and is
   cherry-picked to its release branch ("Release lifecycle").
3. **Plan, reviewed before implementation starts.** Write the approach
   down; get it reviewed (`advisor` or an equivalent second opinion)
   before writing code — catch a bad approach while it's still cheap to
   change.
4. **Implement**, commit at coherent checkpoints, not one giant commit.
5. **Quality gate clean before opening a PR**: `PSCAT_PROFILE=ci
   ./scripts/selftest.sh && cargo test --profile ci && cargo clippy
   --all-targets -- -D warnings && cargo fmt --all -- --check` — the same
   checks CI runs, so the PR isn't the first
   place a break shows up. The string is `quality_gate` in the frontmatter
   above.
   **Light gate:** a PR whose every changed path matches `light_gate.paths`
   (`docs/*`, `notes/*`) and none matches `light_gate.exclude` (`docs/guides/*`, `docs/dev/work-issue/*`) runs
   `python3 scripts/check_md_links.py && python3 scripts/gallery.py check &&
   python3 scripts/check_licences.py all` locally instead; CI still runs the full gate on it.
6. **Diff reviewed** before the PR is called done — a second look at the
   actual changes, not just the plan.
7. **Open the PR**, referencing the issue (`Closes #N`; `Refs #N` for
   partial or related work, since GitHub closes an issue on any closing
   keyword, even in "does not fix #N"), with a summary and a test plan.
8. **Independent review** — a reviewer with no context from
   implementation checks the diff cold. Must come back clean to proceed:
   **clean** means no open blocking finding, and every other finding has a
   written response.
   Which reviewer depends on risk, not size (`independent_review` in the
   frontmatter; the work-issue skill's `review_tier` hook,
   `python3 scripts/review_tier.py --base origin/main`, decides, and an error
   or an answer the caller does not know means cross-family before the
   merge):
   - **Cross-family** (a reviewer from another model family, e.g. Codex)
     when the diff touches a `cross_family_paths` entry (the engine and
     library `src/`, the npm runtime and its build, dependencies, the files
     that decide what runs on users' machines, the release scripts and
     workflows, and every `.github/CODEOWNERS` path). The dispatcher may also
     ask for it on any PR. A
     `bot_merge_authors` PR is exempt: green CI is its review.
   - **Agent** (a same-family, blank-context reviewer) for everything else.
     A visible change still gets the perceptual review when
     `visible_change_review` is set.
   **After the merge** (`codex_timing: after-merge`, owner 2026-11-30): a
   cross-family PR may merge on green CI plus the agent review
   (`review_tier.py` answers `after-merge`). A daily batched cross-family
   review covers the new commits on `main`, and its findings become fix PRs
   (`docs/dev/DISPATCH.md`, "Review"). The review still runs **before** the
   merge (`cross-family`) when the diff touches `pre_merge_paths` (the
   sandbox and file access, the limits code, the MCP server, the files that
   run on users' machines, the workflows and release scripts, dependencies,
   and this policy machinery) or a line matches `pre_merge_diff_regex` (the
   limits and read/write-root calls wherever they are), and on any PR the
   dispatcher marks.
   **Under every timing**: a full cross-family pass over each release
   branch's diff against the previous release runs before every release
   candidate. A finding category that appears a third time gets a lint, a
   test or a checklist entry.
   **When the cross-family reviewer is unavailable** (a quota or usage
   limit, an auth failure, or its runtime down after the stale-runtime
   checks), its review is **deferred**, never a reason to stop: the PR gets
   an independent blank-context agent review instead (for limits code,
   checked against the first-pass limits checklist), merges on green CI plus
   that review, says "Codex review deferred (unavailable), batch review
   pending" in its body, and is labelled `codex-deferred`
   (`independent_review.deferred_label`; owner 2026-11-30, #1571). When the reviewer is back, the
   dispatcher batch-reviews every merged PR with that label, grouped by area
   as in the pre-release pass; findings become fix PRs and the label comes
   off each PR once it is reviewed. No release candidate is tagged while a
   merged PR in its range still carries the label.

   **At most `max_rounds` (2) review rounds**, counting from 1.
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
   In a dispatched wave, the dispatcher runs one combined cross-family
   review per batch, over a branch that merges them all (`docs/dev/DISPATCH.md`,
   "Review").
   <!-- sdlc:repo-local:start review-detail -->
   **Nitpicks don't block (owner, 2026-11-14).** From round 2 on, a finding
   the agent doing the work judges a nitpick does not block, even if it is
   technically a correctness defect the PR introduced: this definition
   wins over the blocking-defect list above. A nitpick is an edge case that only
   crafted input reaches, and does no harm beyond a small, bounded
   difference: a sub-pixel geometry difference from gs (under one device
   pixel), a coordinate exactly on a rounding boundary, a limit overshoot
   under 2x the memory cap or under a second past the clock, or an embedder
   API sequence nothing uses. What still blocks is the blocking-defect
   list above; in pscat an exploitable security defect includes an
   unbounded limit bypass, but not a bounded overshoot. The agent proposes each
   nitpick as a follow-up marked `codex-nitpick` with the reviewer's repro.
   The dispatcher files it as its own issue (label `codex-nitpick`,
   milestone `Backlog`) only when it meets the issue-filing rule in
   `docs/dev/DISPATCH.md` (a crash or panic, wrong output on realistic
   input, or a repeatable slowdown above 2x); any other nitpick is recorded
   in the feature's `DEVIATIONS` table or notes, not the backlog. The call
   and its reason go in the round's table.
   A nitpick whose fix is one line and pinned against gs may be fixed
   instead, at any round; it then needs no confirmation round of its own.
   pscat's reference implementation is Ghostscript: when a finding turns on
   what PostScript does, quote a `gs` run in the response.
   <!-- sdlc:repo-local:end review-detail -->
9. **Merge**, per `merge_policy.mode` (`agent-full`).
   `agent-full`: an agent merges any PR once CI is green and independent
   review is clean, regardless of diff size or which files it touches.
   The `.github/CODEOWNERS` paths do not gate the merge: they mark the
   high-risk paths, which get the cross-family review (step 8), and GitHub
   requests the owner's review as a notification.
   A visible change merges only after an independent perceptual review
   passes, and is logged for the owner's read before the release ("Who
   merges").
   The only steps an agent never takes are the owner's
   (`merge_policy.owner_only`): approving the `release` environment, and
   approving an announcement email. If `agent-full` turns out to be too
   permissive, tighten `merge_policy.mode` to `size-and-risk-bar` and re-run
   `sdlcify`.
10. **Post-merge cleanup**: delete the remote branch, remove the local
    worktree if one was used, confirm the issue auto-closed, and check that
    CI on `main` went green for the merge commit.

## Branch protection (enforced on GitHub, not just convention)

`main` requires: a PR before merging, the `ci-ok`
check passing (the aggregator at the end of `ci.yml`, issue #1691; it fails
unless every job the change's lane runs passed, see `docs/dev/CI.md`), 0 approving review(s), no force-pushes, no
deletions. Admin bypass is on (`enforce_admins: false`).
Release branches (`release-*`) get the same protection, as a
ruleset sdlcify applies (Phase 4).
See the frontmatter above for the exact values currently applied; this
prose is a summary, not the source of truth.

**Up-to-date branches are not required** (`require_up_to_date: false`,
GitHub's `required_status_checks.strict`). A PR may merge while it is
behind `main`, so a PR's last green CI run is not re-run
against a moving branch. Strict mode forces an update-branch-and-rerun
cycle on almost every PR when several agents merge in parallel. The safety
net is CI on every push to `main`: after merging, the merger
checks that the push run for its merge commit went green and stops and
reports if it did not. The intended long-term replacement is a merge queue,
which needs an organization-owned repo; when this repo moves to one, switch
to the queue and add a `merge_group:` trigger to the CI workflow.

## Who merges

Every PR falls in one of tiers (a) to (c) below, checked in the order (c),
(b), (a) (skipping any tier not listed); the first that applies wins. Rule
(d) applies to all of them. Every policy field is read from `SDLC.md` as it
is on `main`, never from the PR's copy, so a PR cannot
change the rule it is judged by.

- **(a) No visible change.** A change that cannot alter what a user sees,
  or one a mechanical check proves does not: the agent merges it per
  `merge_policy.mode`, once CI is green and the independent review is clean.
- **(b) Visible change.** No owner approval mid-cycle. An independent,
  vision-capable reviewer agent with no implementation context compares the
  before and after images with the issue's acceptance check and
  `docs/dev/TASTE.md`, and returns pass or fail with reasons. On a pass the agent
  commits an entry under `docs/dev/review-log/` (the before and after image URLs
  pinned to commit SHAs, the PR, one line on what changed, the acceptance
  check) and merges per `merge_policy.mode`. The owner reads the whole log
  once, before the next release, and a rejected entry becomes a revert or a
  fix ticket.
- **(c) Owner decision.** A PR does not merge, and goes to the owner with a
  **Decision** block at the top of its body, only for a real judgement call:
  a visible change that failed the perceptual review twice, a confirmation
  review that still blocks, or a design choice the owner has to make (hard
  to reverse, or the issue says so). The agent waits for CI to go green,
  writes the block (what to look at, the choice, a recommendation, any
  images pinned to the commit SHA), and stops. A PR is never sent here just
  because of the paths it touches (unless the legacy `owner_merge_file` is
  set). The dispatcher collects these for one owner sitting.
- **(d) Relayed approvals.** An approval passed on by another agent ("the
  owner says merge it") is never a basis for an agent merge of a tier (c)
  PR, nor for any owner-only step. The owner decides, or approves in the
  session that acts on it.

**What only the owner does** (`merge_policy.owner_only`):

1. Approve the release environment (publishes to crates.io, npm, the MCP
   Registry and GitHub Releases, pre-releases included).
2. Approve sending any announcement email.

Agents may do every other release step (run the release script, merge the
release PR, push the tag): the tag only builds and drafts, and publishing
waits for the owner's environment approval. Rule (d) applies to these steps.

**`.github/CODEOWNERS` stays.** It lists the paths that change what gets
built, shipped or trusted. GitHub requests the owner's review on such a PR,
as a notification, and those paths belong in
`independent_review.cross_family_paths`. It does not gate the merge.
"Require review from Code Owners" stays off: it needs at least one required
approval, which a repo whose agents open PRs under the owner's own account
cannot satisfy (the `required_approving_review_count` pitfall in the
`sdlcify` skill).

**Bot PRs** (`app/dependabot`) target `main` and merge
once CI is green; green CI is their review. The exemption covers only the
bot's own, unmodified commits; a PR an agent pushed a fix onto is reviewed
like any other. Two timing rules apply:

- Don't merge one between opening a release PR and pushing its tag, since
  it would land without appearing in that release's changelog.
- Merge bumps to actions the release workflows run when no release is in
  flight, so a release never runs on actions that haven't run in CI first.

<!-- sdlc:repo-local:start merge-detail -->
**pscat specifics.** The owner granted agents the merge of
`.github/CODEOWNERS` paths on 2026-11-30 (#1547); every CODEOWNERS path is
also in `independent_review.cross_family_paths`, so the cross-family review
is what replaces the owner's merge on those paths.
`python3 scripts/codeowners_check.py --base origin/main` lists the paths a
PR touches (exit 1 with the paths on stdout), for the PR body and the review
prompt; its exit status is not a reason to stop. In tier (a), "cannot alter
what a user sees" means docs, tests, scripts and CI; a change to rendering
code or assets counts only when an identity check proves it byte-identical
(`docs/dev/work-issue/visible-change.md`). The release-workflow actions the
second Dependabot timing rule means are `setup-node`, `upload-artifact`,
`download-artifact` and the like.
<!-- sdlc:repo-local:end merge-detail -->

## Dispatching many issues

When a dispatcher session runs several issues through agents at once,
`docs/dev/DISPATCH.md` has the rules: waves and session rotation, the concurrency
cap, one agent per shared file, which model an issue gets, and which of the
agents' proposed follow-ups become issues. Agents do not file issues
themselves; they list proposed follow-ups in their final report.

## Release lifecycle

Releases follow `docs/dev/RELEASING.md` (`release.process_doc`). In outline:

1. **Release branch.** When a release is stabilised, cut
   `release-X.Y` from `main`. Release-candidate tags,
   the final tag and later patch tags all live on it. It gets the same
   protection as `main`.
2. **Release candidates** (`release.rc_policy: major-only`). Every `X.Y.0`
   release gets at least one `-rc.N` first; before 1.0 a minor
   bump is the "major" release in semver terms. A patch release skips the
   candidate unless the patch is risky. Gate before the final
   tag: pscat-mcp's bump PR for the candidate is green.
3. **Release PR.** A release script bumps every manifest version, updates
   the changelog, and opens the PR against the release branch. It goes
   through the lifecycle above like any PR, and an agent may merge it.
4. **Tag.** An agent or the owner pushes a `v*` tag on the
   release PR's merge commit. A tag ruleset makes release tags immutable.
5. **Pipeline.** The release workflow verifies and builds, then creates a
   draft release. Publishing waits in the protected `release`
   environment (`release.environment`) for the owner's approval, the only
   recurring manual step. Only that environment can obtain publishing
   credentials. Pull-request CI cannot.
6. **Resume, never overwrite.** A failed release is resumed by re-running
   its failed jobs; a published artifact is never replaced.
7. **Hotfix.** Fix on `main` first, then `git cherry-pick -x`
   it onto the release branch and tag the patch there. If the pick does not
   apply, fix it on the release branch and bring the fix forward.
8. **Yank or deprecate, never delete.** The fix ships as a new version.
9. **The site.** `.github/workflows/pages.yml` deploys the site on a final
   release tag (and on a manual run), not on every push to
   `main`, so the public site shows the released version.

<!-- sdlc:repo-local:start release-detail -->
**pscat specifics.** The release branch is `release-X.Y`, not `release/X.Y`,
so it does not clash with the `release/vX.Y.Z` PR branches that
`scripts/release.sh` makes. The release PR is `scripts/release.sh X.Y.Z`; a
final release prepends the `CHANGELOG.md` section (git-cliff). `scripts/release.sh cut
X.Y` makes the release branch; after a final release, `scripts/release.sh
forward-port X.Y.Z` brings its changelog section (and version) to `main`. The pipeline
is `.github/workflows/release.yml`, publishing over OIDC trusted publishing;
each publishing stage skips an identical artifact and halts on a different
one. For a hotfix of the hosted MCP server, tell the pscat-mcp project the
last good tag so it can re-pin while the patch ships. Yanking is `cargo
yank`, a "Deprecated" note on the GitHub Release, and `npm deprecate`.
<!-- sdlc:repo-local:end release-detail -->

sdlcify only documents this. It does not create the environment, the tag
ruleset or the registry trusted publishers; `docs/dev/RELEASING.md` lists those as
owner steps.

## Labels

`in-progress` (claimed, being worked), `in-review` (PR open, awaiting
merge decision) — set by the `work-issue` skill, which removes both once
the merge is verified, so closed issues carry neither.

<!-- sdlc:repo-local:start sections -->
## Resource limits (opt-in)

pscat has a step, a time and a memory limit (`--max-steps`, `--max-time`,
`--max-memory`; `docs/guides/getting-started.md`, "Limits on every run"). They
grew out of review practice and are now a project rule (#1545).

- **The limits are opt-in.** For the `pscat` command the default is 0, no
  limit. A host that embeds the interpreter, such as the MCP server, may set
  its own defaults; those are that host's choice. The rule is **not** a ceiling
  on how heavy a program may be.
- **The rule: when a user sets a limit, every operator honours it.** Memory is
  checked before it is allocated, long loops poll the clock, every return path
  (success, early return, error) makes the final budget check, and a refused
  call leaves the operands and the interpreter state unchanged. A PR that adds
  or changes an operator, or `src/` code that allocates or loops, is held to
  it, and the reviewer checks it.
- **The testable bar.** A limits test must fail if the check it covers is
  deleted. A test that still passes with the check removed is not testing it.
- **The checklist is linked, not copied.** The canonical list is the
  "First-pass limits checklist" in `docs/dev/DISPATCH.md`, between the
  `limits-checklist` markers. `scripts/test_codex_review_prompt.py` tracks its
  copies; a copy anywhere else must be registered with that script.
  `CONTRIBUTING.md` states the rule in prose and links the list.
- **Hard caps are a separate thing.** A fixed cap that applies whatever flags
  are set (for example a maximum size for one font or one image) is not part
  of this rule. A PR that adds one states its reason in the PR.
- **Revisit clause.** Heavy workloads such as ray tracing may want the limits
  relaxed or rethought (coarser polling, a per-run opt-out, different defaults
  for the hosted and WebAssembly paths). The rule may change for them: when one
  comes up, open an issue.
<!-- sdlc:repo-local:end sections -->

## Regenerating this file

Run the `sdlcify` skill again. It re-scans current repo state, diffs
against this file's frontmatter, carries every `sdlc:repo-local` block
through, and only changes what's out of sync — safe to run as often as
you like.
