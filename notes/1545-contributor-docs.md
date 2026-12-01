## Contributor docs: outside PRs, the limits rule, a contributors page (issue #1545, 2026-11-30)

`CONTRIBUTING.md` now says what a first-time contributor needs without reading
anything else: every PR targets `main` (no long-lived feature branches), why
their CI waits (GitHub holds a first-time contributor's runs; a maintainer reads
the diff for build- and test-time code, then approves), where review appears
(on the PR, posted by a maintainer), when maintainers push to a contributor's
branch, what to say about a new dependency, the resource-limit rule, and where
credit goes.

The limits rule is in `SDLC.md` ("Resource limits (opt-in)"). It is
opt-in: the `pscat` default is 0, and when a user sets a limit every operator
honours it. Hard caps are separate, and the rule may be revisited for heavy
workloads such as ray tracing. The checklist stays in `docs/dev/DISPATCH.md`
and is linked, never copied, so `scripts/test_codex_review_prompt.py` has no
new copy to track.

`CONTRIBUTORS.md` is new (first entry: Evadne Wu). The release checklist in
`docs/dev/RELEASING.md` has a line to add the CHANGELOG "Thanks to" line and
update the page.

Two numbers are the author's choice and open to change: the 5 working days
target for a first response, and the 7 days of silence after which a
maintainer may push a small fix to a contributor's branch.

`CONTRIBUTING.md` states the owner's merge decision (agents and maintainers
merge reviewed, green PRs, manifests included). `SDLC.md`'s "Who merges" and
`.github/CODEOWNERS`'s header still describe the old owner-merge rule until
#1547 lands; that is #1547's lane, not this ticket's.

Not done here: `.github/ISSUE_TEMPLATE/release.yml` mirrors the release
checklist and does not have the new line (it is outside this ticket's lane); `sdlcify`'s `sdlc-doc-template.md` regenerates `SDLC.md`
and would drop the new section until the template carries it (#1547's lane).
