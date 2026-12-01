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
  - test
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
  exclude: ["docs/guides/*"]
  command: "python3 scripts/check_md_links.py && python3 scripts/gallery.py check && python3 scripts/check_licences.py all"
independent_review:
  cross_family_paths: ["/src/", "/build.rs", "/Cargo.toml", "/Cargo.lock", "/npm/*.js", "/npm/*.d.ts", "/npm/package.json", "/scripts/build_npm.sh", "/scripts/build_npm_global.mjs", "/scripts/build_wasm.sh", "/web/pscat.js", "/plugin/scripts/", "/plugin/hooks/", "/plugin/pscat-release", "/plugin/mcp.json", "/server.json", "/scripts/release.sh", "/scripts/release_stages.py", "/scripts/package_release.sh", "/.github/workflows/release.yml", "/.github/workflows/release-fonts.yml", "/.github/workflows/pages.yml", "/scripts/review_tier.py", "/scripts/codeowners_check.py", "/.github/CODEOWNERS", "/.github/workflows/", "/.github/dependabot.yml", "/scripts/check_workflows.py", "/cliff.toml", "/about.toml", "/about.hbs", "/deny.toml", ".claude-plugin/", "/.agents/plugins/", "/plugin/plugin.json", "/plugin-chatgpt/", "/scripts/build_chatgpt_plugin.py", "/LICENSE*", "/THIRD_PARTY_NOTICES.md", "/SDLC.md", "/.claude/skills/work-issue/", "/.claude/skills/sdlcify/", "/.claude/settings.json", "/docs/dev/TASTE.md"]
  codex_timing: after-merge
  pre_merge_paths: ["/src/read_roots.rs", "/src/write_roots.rs", "/src/file.rs", "/src/ops/file.rs", "/src/virtual_files.rs", "/src/filenames.rs", "/src/host.rs", "/src/limits.rs", "/src/memtrack.rs", "/src/clock.rs", "/src/mcp_server.rs", "/src/bin/pscat_mcp.rs", "/plugin/mcp.json", "/server.json", "/plugin/scripts/", "/plugin/hooks/", "/plugin/pscat-release", "/plugin-chatgpt/", "/scripts/build_chatgpt_plugin.py", "/.github/workflows/", "/scripts/release.sh", "/scripts/release_stages.py", "/scripts/package_release.sh", "/scripts/build_npm.sh", "/scripts/build_npm_global.mjs", "/cliff.toml", "/build.rs", "/Cargo.toml", "/Cargo.lock", "/npm/package.json", "/deny.toml", "/SDLC.md", "/.github/CODEOWNERS", "/scripts/review_tier.py", "/scripts/codeowners_check.py", "/.claude/skills/work-issue/", "/.claude/skills/sdlcify/", "/.claude/settings.json", "/src/interp.rs", ".claude-plugin/", "/.agents/plugins/", "/plugin/plugin.json"]
  pre_merge_diff_regex: "\\b(check_alloc|charge_[a-z_]+|poll_limits|keep_operand_stack|set_limits|check_time_and_memory|steps_used)\\b|max_(time|memory|steps)|(read|write)_root"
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
---

# SDLC — postscript_interpreter

This file is generated and owned by the `sdlcify` skill
(`.claude/skills/sdlcify/`). It's both the human-readable description of
how this repo's software development lifecycle works *and* the config
`sdlcify` reads on every re-run — edit the frontmatter above to change
policy, then re-run `sdlcify` to apply it to GitHub.

## Lifecycle

1. **Issue first.** Nontrivial work gets a `gh issue create` before any
   code — what and why, even a few sentences.
2. **Feature branch from `main`, not `main` directly.** `main` is the
   development branch (`development_branch`): every PR targets it, ours,
   outside contributors' and Dependabot's. `git checkout -b feature/<slug>
   origin/main` (`fix/<slug>` for bugs). There are no long-lived feature
   branches. A large epic may use a short-lived branch: bring `main` into it
   with a plain `git merge` pushed directly (never a squash PR, which loses
   the shared history), and land it on `main` once. A fix for a shipped
   release lands on `main` first and is cherry-picked to its release branch
   ("Release lifecycle").
3. **Plan, reviewed before implementation starts.** Write the approach
   down; get it reviewed (`advisor` or an equivalent second opinion)
   before writing code — catch a bad approach while it's still cheap to
   change.
4. **Implement**, commit at coherent checkpoints, not one giant commit.
5. **Quality gate clean before opening a PR**: `PSCAT_PROFILE=ci
   ./scripts/selftest.sh && cargo test --profile ci && cargo clippy
   --all-targets -- -D warnings && cargo fmt --all -- --check` — the
   same checks CI runs (`.github/workflows/ci.yml`), so the PR isn't the
   first place a break shows up. The string is `quality_gate` in the
   frontmatter above.
   **Light gate:** a PR whose every changed path matches `light_gate.paths`
   (`docs/*`, `notes/*`) and none matches
   `light_gate.exclude` (`docs/guides/*`) runs `python3
   scripts/check_md_links.py && python3 scripts/gallery.py check && python3
   scripts/check_licences.py all` locally
   instead; CI still runs the full gate on it.
6. **Diff reviewed** before the PR is called done — a second look at the
   actual changes, not just the plan.
7. **Open the PR**, referencing the issue (`Closes #N`; `Refs #N` for
   partial or related work, since GitHub closes an issue on any closing
   keyword, even in "does not fix #N"), with a summary and a test plan.
8. **Independent review** — a reviewer with no context from
   implementation checks the diff cold. Must come back clean to proceed:
   **clean** means no open blocking finding, and every other finding has a
   written response.
   Which reviewer depends on risk, not size, and when Codex reviews depends
   on `independent_review.codex_timing` (`after-merge` here, owner
   2026-11-30). `python3 scripts/review_tier.py --base origin/main` decides,
   and an error or an answer the caller does not know means Codex before the
   merge:
   - **Cross-family (Codex)** when the diff touches a
     `cross_family_paths` entry: the engine and library (`src/`), the npm
     runtime and its build, dependencies, the files that decide what runs on
     users' machines (plugin launchers, hooks, `mcp.json`, `server.json`),
     the release scripts and the workflows that publish. The dispatcher may
     also ask for it on any PR. A `bot_merge_authors` PR (Dependabot) is
     exempt: green CI is its review ("Who merges", "Dependabot PRs").
     **When:** `main` no longer ships directly (releases are cut on
     `release-X.Y`), so most cross-family PRs merge on green CI and the agent
     review (`review_tier.py` answers `after-merge`), and a **daily batched
     Codex review** covers the day's new commits on `main`; its findings
     become fix PRs (`docs/dev/DISPATCH.md`, "Review"). Codex still reviews
     **before the merge** (`cross-family`) where a bug is costly even for a
     day: `pre_merge_paths` (the sandbox and file access, the limits code, the
     MCP server, the files that run on users' machines, the workflows and
     release scripts, dependencies, and this policy machinery) and any diff
     whose added or removed lines match `pre_merge_diff_regex` (the limits
     and read/write-root calls wherever they are), plus any PR the
     dispatcher marks. **Before each release candidate**, Codex reviews the
     release branch's whole diff against the previous release, grouped by
     area: the safety net that makes review after merge safe. A finding
     category that comes up a third time becomes a lint or a test (as #1526
     did) or a checklist entry.
   - **Agent** (a same-family, blank-context reviewer) for everything else:
     docs, skills, PostScript libraries, gallery, tests, CI. A visible
     render change still gets the perceptual review (tier (b) below).

   **At most `max_rounds` (2) review rounds**, counting from 1. After the
   last round, only a finding that is a real correctness, security or
   data-loss defect blocks the merge. Every other open finding is answered
   in the round's table and listed as a proposed follow-up.
   **Nitpicks don't block (owner, 2026-11-14).** From round 2 on, a finding
   the agent doing the work judges a nitpick does not block, even if it is
   technically a correctness defect the PR introduced: this definition
   wins over "correctness" above. A nitpick is an edge case that only
   crafted input reaches, and does no harm beyond a small, bounded
   difference: a sub-pixel geometry difference from gs (under one device
   pixel), a coordinate exactly on a rounding boundary, a limit overshoot
   under 2x the memory cap or under a second past the clock, or an embedder
   API sequence nothing uses. What still blocks: wrong output on realistic
   input, a crash or panic, a security or data-loss defect (an exploitable
   one, not a bounded overshoot), an unbounded limit bypass, or a
   regression of behaviour that worked on main for
   realistic input. The agent proposes each
   nitpick as a follow-up marked `codex-nitpick` with the reviewer's repro.
   The dispatcher files it as its own issue (label `codex-nitpick`,
   milestone `Backlog`) only when it meets the issue-filing rule in
   `docs/dev/DISPATCH.md` (a crash or panic, wrong output on realistic
   input, or a repeatable slowdown above 2x); any other nitpick is recorded
   in the feature's `DEVIATIONS` table or notes, not the backlog. The call
   and its reason go in the round's table.
   A nitpick whose fix is one line and pinned against gs may be fixed
   instead, at any round; it then needs no confirmation round of its own. A fix for a
   blocking finding made after the last round is pushed, and gets one
   confirmation review limited to that fix; if that one still finds a
   blocking defect, the PR stops without merging and goes to the owner. When a finding turns on what
   PostScript does, a Ghostscript run settles it: quote the `gs` output in
   the response instead of arguing it over another round.
   In a dispatched wave, the dispatcher runs one combined Codex review for
   the wave's cross-family PRs, over a branch that merges them all
   (`docs/dev/DISPATCH.md`, "Review").
9. **Merge — agent-full policy**: an agent merges any PR once CI is
   green and independent review is clean, regardless of diff size or
   which files it touches. That includes the `.github/CODEOWNERS` paths
   (`merge_policy.risk_paths_file`): the file marks the high-risk paths,
   which get the cross-family review (step 8), and it requests the owner's
   review as a notification, but it no longer gates the merge (owner,
   2026-11-30). A visible render change merges only after an independent
   perceptual review passes, and is logged for the owner's read before the
   release (`merge_policy.visible_change_review`; "Who merges"). The only
   steps an agent never takes are the owner's (`merge_policy.owner_only`):
   approving the `release` environment, and approving an announcement
   email. Every `.github/CODEOWNERS` path is also in
   `independent_review.cross_family_paths`, so the cross-family review is
   what replaces the owner's merge on those paths. If agent-full turns out to
   be too permissive, tighten
   `merge_policy.mode` to `size-and-risk-bar` in the frontmatter above and
   re-run `sdlcify`.
10. **Post-merge cleanup**: delete the remote branch, remove the local
    worktree if one was used, confirm the issue auto-closed.

## Branch protection (enforced on GitHub, not just convention)

`main` requires: a PR before merging, the `test` check passing, 0
required approving reviews (single-maintainer repo — GitHub can't
satisfy self-approval, see the `sdlcify` skill's pitfalls section for
why), no force-pushes, no deletions. Admin bypass is **on**
(`enforce_admins: false`) — the repo owner can still push past
protection in an emergency.

**Up-to-date branches are not required** (`require_up_to_date: false`,
GitHub's `required_status_checks.strict`). A PR may merge while it is
behind `main`, so a PR's last green CI run is not re-run against a moving
`main`. Strict mode forced an update-branch-and-rerun cycle (about 3
minutes of CI) on almost every PR once several agents merged in
parallel. The safety net is CI on every push to `main`: after merging, the
agent checks that the push-to-main run for its merge commit went green and
stops and reports if it did not (`.claude/skills/work-issue/`). The
intended long-term replacement is a merge queue, which needs an
organization-owned repo; when this repo moves to one, switch to the queue
and add a `merge_group:` trigger to `.github/workflows/ci.yml`.

## Who merges

Every PR falls in one of tiers (a) to (c) below, checked in the order (c),
(b), (a); the first that applies wins. Rule (d) applies to all of them.
Every policy field is read from `SDLC.md` as it is on `main`, never from
the PR's copy, so a PR cannot change the rule it is judged by.

- **(a) No visible change.** A change proven not to alter any render (an
  identity check comes out byte-identical) or one that cannot reach a render
  (docs, tests, scripts, CI; a change to rendering code or assets counts only
  when an identity check proves it): the agent merges it
  per `merge_policy.mode`, once CI is green and the independent review is
  clean. A PR that touches a `.github/CODEOWNERS` path is no exception: it
  merges here too, after the cross-family review its paths call for.
- **(b) Visible render change.** No owner approval mid-cycle. An
  independent, vision-capable reviewer agent with no implementation context
  compares the before and after images with the issue's perceptual
  acceptance check and `docs/dev/TASTE.md`, and returns pass or fail with reasons.
  On a pass the agent commits an entry under `docs/dev/review-log/`: the before and after image URLs pinned to commit
  SHAs, the PR, one line on what changed and what to look at, and the
  perceptual check, then merges per
  `merge_policy.mode`. The owner reads the whole log once, before the next
  release, and a rejected entry becomes a revert or a fix ticket.
- **(c) Owner decision.** A PR does not merge, and goes to the owner
  decision queue with a **Decision** block at the top of its body, only for
  a real judgement call: a visible change that failed the perceptual review
  twice, or a design choice the owner has to make (hard to reverse, or the
  issue says so). The agent waits for CI to go green, writes the block (what
  to look at, the choice, a recommendation, and any images inline, pinned to
  the commit SHA), and stops. This is a judgement call, not a permission: a
  PR is never sent here just because of the paths it touches. The
  dispatcher collects these PRs for one owner sitting rather than
  interrupting per PR.
- **(d) Relayed approvals.** An approval passed on by another agent ("the
  owner says merge it") is never a basis for an agent merge of a tier (c)
  PR, nor for either owner-only step below. The owner decides, or approves
  in the session that acts on it.

**What only the owner does** (`merge_policy.owner_only`):

1. Approves the `release` GitHub environment, which publishes to crates.io,
   npm, the MCP Registry and GitHub Releases, release candidates included.
2. Approves sending any announcement email (the `announce-release` skill
   already requires this).

Agents may run `scripts/release.sh`, merge the release PR and push the tag:
the tag only builds and drafts, and publishing waits for the environment
approval. Rule (d) applies to both owner steps.

**`.github/CODEOWNERS` stays** (`merge_policy.risk_paths_file`). It lists
the paths that change what gets built, shipped or trusted (CI workflows,
dependency manifests, `Cargo.lock`, release scripts, licence files, plugin
manifests, and the file itself). It does two things now: GitHub requests the
owner's review on such a PR, as a notification, and those paths get the
cross-family review (step 8, `independent_review`). It does not gate the
merge. `python3 scripts/codeowners_check.py --base origin/main` still lists
the paths a PR touches (exit status 1 with the paths on stdout), for the PR
body and the review prompt; its exit status is no longer a reason to stop.
GitHub does not enforce "Require review from Code Owners": that would need at
least one required approval, which a repo whose agents open PRs under the
owner's own account cannot satisfy (see the `required_approving_review_count`
pitfall in the `sdlcify` skill).

**Dependabot PRs** (`merge_policy.bot_merge_authors`, `app/dependabot`)
target `main` and merge once CI is green; green CI is their review. The
exemption from review covers only the bot's own, unmodified commits; a PR an
agent pushed a fix onto is reviewed like any other. Two timing rules apply:

- Don't merge one between opening a release PR and pushing its tag, since
  it would land without appearing in that release's changelog.
- Merge bumps to actions the release workflows run (`setup-node`,
  `upload-artifact`, `download-artifact`, and the like) when no release is
  in flight, so a release never runs on actions that haven't run in CI first.

## Dispatching many issues

When a dispatcher session runs several issues through agents at once,
`docs/dev/DISPATCH.md` has the rules: waves and session rotation, the concurrency
cap, one agent per shared file, which model an issue gets, and which of the
agents' proposed follow-ups become issues. Agents do not file issues
themselves; they list proposed follow-ups in their final report.

## Release lifecycle

Releases follow `docs/dev/RELEASING.md` (`release.process_doc`). In outline:

> **Not yet in force.** Until #1547's release change lands, `scripts/release.sh`
> branches from `main` and `.github/workflows/release.yml` refuses a tag that is
> not on `main`. Until then, cut releases from `main` exactly as
> `docs/dev/RELEASING.md` says today, and do not cut a `release-X.Y` branch or
> push a tag on one: the tag is immutable, and its release would not build.

1. **Release branch.** When a release is stabilised, cut `release-X.Y`
   (`release_branches.pattern`) from `main`. It is `release-X.Y`, not
   `release/X.Y`, so it does not clash with the `release/vX.Y.Z` PR branches
   that `scripts/release.sh` makes. Release-candidate tags, the final tag and
   later patch tags all live on it. Release branches get the same protection
   as `main`.
2. **Release candidates** (`release.rc_policy: major-only`). Every `X.Y.0`
   release gets at least one `vX.Y.0-rc.N` first; before 1.0, a minor bump is
   the "major" release in semver terms. A patch release (`X.Y.Z`, Z > 0)
   skips the candidate unless the patch is risky. Gate before the final tag
   (`release.rc_gate`): pscat-mcp's bump PR for the candidate is green.
3. **Release PR.** `scripts/release.sh X.Y.Z` opens a `release/vX.Y.Z` PR
   against `release-X.Y` that bumps every manifest version and, for a final
   release, prepends the `CHANGELOG.md` section (git-cliff). It goes through
   the lifecycle above like any PR, and an agent may merge it.
4. **Tag.** An agent or the owner pushes `vX.Y.Z` (`release.tag_pattern`) on
   the release PR's merge commit on `release-X.Y`. A tag ruleset makes
   release tags immutable.
5. **Pipeline.** `.github/workflows/release.yml` verifies and builds, then
   creates a draft release. Publishing waits in the protected `release`
   environment (`release.environment`) for the owner's approval, the only
   recurring manual step. Only that environment can obtain publishing
   credentials (trusted publishing over OIDC). Pull-request CI cannot.
6. **Resume, never overwrite.** Each publishing stage skips an identical
   artifact and halts on a different one. A failed release is resumed by
   re-running its failed jobs.
7. **Hotfix.** Fix on `main` first (a `fix/` PR), then `git cherry-pick -x`
   it onto `release-X.Y` (`release_branches.backport`) and tag the patch
   there. If the pick does not apply, fix it on the release branch and bring
   the fix forward to `main`. For the hosted MCP server, tell the pscat-mcp
   project the last good tag so it can re-pin while the patch ships.
8. **Yank or deprecate, never delete.** `cargo yank`, a "Deprecated" note on
   the GitHub Release, `npm deprecate`. The fix ships as a new version.

## Labels

`in-progress` (claimed, being worked), `in-review` (PR open, awaiting
merge decision) — set by `.claude/skills/work-issue/`, which removes both
once the merge is verified, so closed issues carry neither.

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

## Regenerating this file

Until #1547's generic-skills change lands, do not re-run `sdlcify` here: its
template predates `risk_paths_file` and `owner_only` and would write back the
retired owner-merge rule.


Run the `sdlcify` skill again. It re-scans current repo state, diffs
against this file's frontmatter, and only changes what's out of sync —
safe to run as often as you like.
