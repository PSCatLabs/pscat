## The site deploys only for the newest stable tag (issue #1627, 2026-12-02)

`pages.yml` deployed the site for any `vX.Y.Z` tag. A patch tag on an older line (`v0.9.1` on
`release-0.9` after `v0.10.0`) would have rolled the public site back. Found by the Codex catch-up
review of 2026-12-02.

- `scripts/pages_guard.py` reads `git ls-remote --tags --refs origin 'v*'` on stdin and prints
  `deploy=true|false`. Only stable `vX.Y.Z` tags count (release candidates never do), versions
  compare as number tuples, and the pushed tag deploys when it is at least the highest. An
  unparsable ref or an empty tag list exits 2, so the deploy fails closed. `workflow_dispatch` always
  deploys: it is the manual override.
- A new `guard` job in `pages.yml` runs it and exposes `deploy`; `build` runs only when it is
  `true`, and `deploy` follows `build`, so a skipped guard skips the whole deploy.
- `scripts/test_pages_guard.py` runs in the `release-policy` CI job. Run against the live tag list it
  says `v0.8.0` deploys and `v0.7.2` (with `v0.8.0` present) does not.
- A tag runs the workflow file at the tagged commit. No `release-*` branch exists yet; one cut
  before this guard needs it cherry-picked. The RELEASING.md hotfix runbook says so.

Also in RELEASING.md: "One-time setup (owner)" no longer says agents must not run the settings
commands. Agents may apply them when the owner asks; approving the `release` environment and
sending announcements stay with the owner.
