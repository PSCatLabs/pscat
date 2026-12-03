## Two generic skill fixes: sdlcify's Python install step, work-issue's partial-fix close (#1628, #1622, 2026-12-02)

Both found by Codex reviews of other repos' copies of the skills (psanim's), so both stay generic.

**sdlcify (#1628).** The detection table sent every Python repo to `pip install -e .[dev]`. A
script-only repo (no `pyproject.toml`/`setup.py`) fails that on its first CI run. The install step is
now chosen from the files present: `pyproject.toml`/`setup.py` keep `pip install -e .[dev]`,
`requirements.txt` alone gets `pip install -r requirements.txt ruff pytest`, bare scripts get
`pip install ruff pytest`, and `pytest` is left out when the repo has no tests (it exits 5).
`references/language-profiles.md` points at the same rule.

**work-issue (#1622).** `finish.md` Step 9 closed the issue after every merge, so a partial-work PR
(`Refs #N`, SKILL.md step 7) lost its issue. It now closes only when the PR body has
`Closes|Fixes|Resolves #N` (the same words as step 1's open-PR scan); a `Refs` PR gets a comment
linking it and saying what remains, the issue stays open, and the existing label line puts it back in
the backlog. The body is read directly: `closingIssuesReferences` is empty for a PR into a
non-default branch (checked on merged PRs #1541 and #1633), which is exactly where the fallback close
is needed. The won't-change variant is unchanged.
