## Generic SDLC skills: the fixes from psanim's adoption (issue #1590, 2026-12-01)

psanim was the second repo to copy `sdlcify` and `work-issue` unchanged
(PSCatLabs/psanim#169). Its ten "did not fit" points became frontmatter
fields and template changes. Each field defaults to what pscat already does,
so pscat's behaviour is unchanged.

**New fields** (full table: `.claude/skills/sdlcify/references/sdlc-doc-template.md`,
"Frontmatter reference"):

- `independent_review.all_paths` (default `false`): every PR gets the
  cross-family review. `scripts/review_tier.py` honours it, in either copy of
  `SDLC.md`, and `cross_family_paths` may then be absent.
- `work_issue.references.merge_checklist` (none): repo merge rules read at
  step 8.10, with after-merge items run after the merge; an item can make
  the PR tier (c).
- `work_issue.references.rules_doc` (`AGENTS.md`): the code quality bar and
  docs rules.
- `work_issue.notes_dir: null`: no notes file (the default stays `notes/`).
- `toolchain` (none): the version CI pins; the gate runs with it.
- `skills_source.repo` / `.commit` (none): which commit the skills were
  copied from.
- `release_branches.ruleset` (`sdlcify`), `release.tag_ruleset` (`false`),
  `release.registries` (`[]`), `release.site.workflow` / `.deploys_on`
  (none): the release sentences are now conditional on them. pscat sets
  `tag_ruleset: true`, its three registries and its Pages site.

**Template.** The wave-batch timing has its own paragraph (integration
branch, one combined review, the batch limits). The RC full pass and the
third-repeat rule hold under every timing. Step 2 names the branch and
worktree. One blocker list: after the last round only wrong output on
realistic input, a crash or panic, an exploitable security or data-loss
defect, or a regression blocks.

**Tests.** `scripts/test_review_tier.py` gained an `AllPaths` class.
`test-claim.sh` defaults `OLD_REF` to empty (pscat:
`OLD_REF=6a4cd71`, in `docs/dev/work-issue/checklist.md`), and the new
`.claude/skills/work-issue/scripts/test-old-ref.sh` checks both skip paths.
