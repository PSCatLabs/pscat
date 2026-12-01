# Contributing to pscat

Thank you for wanting to help. pscat is a PostScript interpreter written in
Rust, plus a library of PostScript art tools. Bug reports, fixes, new art
libraries, fonts, docs and gallery pieces are all welcome.

By taking part you agree to follow the [Code of Conduct](CODE_OF_CONDUCT.md).
To report a security problem, read [`SECURITY.md`](SECURITY.md) first and do not
use a public issue.

## Licensing of contributions

**Inbound = outbound.** What you contribute is licensed the way the project
licenses the same kind of thing:

| You contribute | Licence |
|---|---|
| Code: Rust, scripts, the PostScript libraries (`lib/*.ps`), tests, build and CI files, and documentation | **MIT OR Apache-2.0**, at the user's choice |
| Original creative resources: gallery pieces (the images **and** the original `.ps` art programs that draw them), example and site assets | **CC0-1.0** (public-domain dedication) |
| Fonts, and anything derived from a font | They **keep their upstream licence** (for example OFL-1.1); the licence file travels with them |

By opening a pull request you state that you wrote the contribution (or have the
right to submit it) and that you license it as in the table. There is no
separate contributor agreement and no copyright assignment: you keep your
copyright.

CC0 covers only rights **you** hold. It does not relicense the `lib/*.ps`
libraries that a gallery program calls (calling them is fine), and it does not
cover copied library code, third-party reference images or photos, or fonts.
If a piece uses any of those, say so in the PR so it can be listed as an
exception with its own terms. No rights in the project's name or logo are
granted.

Please do not submit:

- anything copied from a project whose licence does not allow that (including
  Ghostscript, which is AGPL, and its fonts and code);
- a font without a licence that allows redistribution, with its source and
  licence stated in the PR;
- creative work you are not willing to put in the public domain under CC0-1.0
  (keep it out of the repository, or open an issue to talk it over first).

The licence files at the repository root and the notices file for third-party
material are the authority on exact terms. The licensing work
([#563](https://github.com/PSCatLabs/pscat/issues/563)) is
what puts them there.

## Getting started

```sh
cargo build --release          # the interpreter and the MCP server
cargo run --release -- examples/<some>.ps   # watch a program draw in a window
cargo run --release -- --png out.png examples/<some>.ps   # no window
```

[`docs/guides/getting-started.md`](docs/guides/getting-started.md) covers the
flags. Before changing code, read
[`docs/dev/HANDOFF.md`](docs/dev/HANDOFF.md) (where things live and the
gotchas that have cost time before) and
[`docs/dev/ARCHITECTURE.md`](docs/dev/ARCHITECTURE.md). The rest of the
contributor notes are indexed in [`docs/dev/README.md`](docs/dev/README.md).
[`AGENTS.md`](AGENTS.md) is the full list of working conventions; it is written
for coding agents, and everything in it applies to people too.

## The workflow

The full lifecycle is [`SDLC.md`](SDLC.md). In short:

1. **Open an issue first** for anything bigger than a typo: what you want to
   change and why, even in a few sentences. The templates in
   `.github/ISSUE_TEMPLATE/` cover a bug, a feature and a font request. For a
   large change, say what you plan before you build it.
2. **Branch** from `main`: `feature/<issue>-<slug>`, or `fix/<issue>-<slug>`
   for a bug. `main` is the development branch and **every pull request
   targets it**, yours included, from a fork or not. There are no long-lived
   feature branches to base work on, so a PR against `main` should not meet
   conflicts someone else's branch caused. (`release-X.Y` branches exist only
   for the maintainers' release work; ignore them.) No write access? Fork the
   repository, branch in your fork, and open the PR against `PSCatLabs/pscat`
   `main`.
3. **Write the change** and its tests, in small commits.
4. **Run the quality gate** before opening the PR. It is exactly what CI runs:

   ```sh
   PSCAT_PROFILE=ci ./scripts/selftest.sh \
     && cargo test --profile ci \
     && cargo clippy --all-targets -- -D warnings \
     && cargo fmt --all -- --check
   ```

   The test suite runs a lot of PostScript through the interpreter, so use the
   `ci` profile (optimized, with the checks a debug build has); a plain
   `cargo test` works but is many times slower.
5. **Open a pull request** that says what changed and why, ends with
   `Closes #<issue>` on its own line, and has a test plan. The PR template
   asks for these.
6. **Review.** Every change gets an independent review before it merges. Fix
   what the reviewer finds, or say why you will not. For where that review
   shows up and what happens next, read the next section.
7. **Merge.** A maintainer, or an agent working for them, squash-merges once CI
   is green and the review is clean. That includes a PR that changes
   `Cargo.toml`, `Cargo.lock` or another manifest. You do not need to ask for
   the merge; you will see it happen on the PR.

### What a good change looks like

- **No `unwrap()` or `expect()` on anything derived from program input.** A
  bad PostScript file is an error the interpreter reports, not a panic.
- **Tests live with the code.** PostScript library changes get a `%%SelfTest`
  block next to the code ([`docs/dev/SELFTEST.md`](docs/dev/SELFTEST.md));
  rendering changes get a pixel test in `tests/`.
- **Comments say why**, not what.
- **Keep the docs true to the code as it is now.** User-facing how-to goes in
  the matching page of [`docs/guides/`](docs/guides/README.md); the README is a
  short front door. Add a short note about your change in
  `notes/<issue>-<slug>.md` (format in [`notes/README.md`](notes/README.md)).
- **Art needs eyes.** If your change alters how something looks, put the
  before and after images in the PR (drag them into the description), not only
  the code.
- **Check your links**: `python3 scripts/check_md_links.py`.

### Adding a font

Open a **font request** issue first (the template asks for the licence and
where the font comes from). Only fonts with a licence that allows redistribution
can go in. See [`docs/dev/FONTS.md`](docs/dev/FONTS.md) and
[`docs/guides/fonts.md`](docs/guides/fonts.md) for how the catalog works.

## What happens to your pull request

This is what to expect after you open a PR (usually from a fork).

- **Why your CI is waiting.** GitHub holds the workflow runs of a
  first-time contributor until a maintainer approves them (the repository's
  setting is "first-time contributors"). CI runs your code, so a maintainer
  reads the diff first, looking for anything that executes at build or test
  time: `build.rs`, scripts, workflow files under `.github/`, and new
  dependencies. If none of that is a concern they click **Approve and run**,
  and the checks start. This is routine and says nothing about the quality of
  your work; once a PR of yours has merged, GitHub stops holding your later
  runs.
- **Where the review shows up.** On your PR, as comments. Some of our review
  runs outside GitHub (an independent agent, and for engine and release code
  a second model family), but the findings that need action from you are
  posted on the PR by a maintainer, so you do not need to look anywhere else.
  The aim is a first response within 5 working days. If you hear nothing for
  longer, a comment on the PR is welcome.
- **Maintainer edits.** Leave **Allow edits by maintainers** ticked when you
  open the PR (it is the default for a fork owned by your user account;
  GitHub does not offer it for a fork owned by an organisation). A maintainer may then push a
  small fix to your branch, so the work merges as your PR with your name on it.
  We do this with your agreement (a maintainer asks on the PR first), or, for a small fix that
  is holding up an otherwise good PR, after 7 days without a reply. If a PR has
  to be carried in one of our own branches instead, your commits stay
  unchanged, so your authorship is kept, and a `Co-authored-by:` line is added
  where commits are mixed.
- **New dependencies.** Put these in the PR description when you add one: its
  licence, who maintains it, whether it uses `unsafe`, and whether it reaches
  the WebAssembly build. A reviewer needs those four facts to judge it. Manifest and lockfile
  changes are reviewed and merged like any other change.
- **Where you are credited.** In [`CONTRIBUTORS.md`](CONTRIBUTORS.md): your
  name, a link to your GitHub profile, and what you contributed, with links to
  your merged PRs. A maintainer adds you when your first PR merges, and no
  later than the next release, where the `CHANGELOG.md` entry also carries a
  "Thanks to" line naming you. AI-assisted work counts the same: whoever
  spent the tokens and stands behind the change is the contributor.

## The resource-limit rule

pscat can stop a runaway program: `--max-steps`, `--max-time` and
`--max-memory` ([`docs/guides/getting-started.md`](docs/guides/getting-started.md),
"Limits on every run"). The limits are **opt-in**: the default is 0, no limit,
so they are not a ceiling on how heavy a program may be. (That is the default
for the `pscat` command; a host such as the MCP server may set its own.) The
rule they come with is:

> **When a user sets a limit, every operator honours it.**

If you add or change an operator, or code in `src/` that allocates or loops,
that means:

- memory is checked before it is allocated, not after;
- a long loop (including one inside a single operator) polls the clock and the
  step limit;
- every way out of the operation (success, early return, error) makes the final
  budget check;
- a call that is refused or stopped leaves its operands and the interpreter's
  state unchanged.

**A limits test must fail if the check it covers is deleted.** A test that
still passes with the check removed is not testing it: delete the check, watch
the test fail, put the check back.

The canonical list of what to do is the "First-pass limits checklist" in
[`docs/dev/DISPATCH.md`](docs/dev/DISPATCH.md#first-pass-limits-checklist-1527)
(between its `limits-checklist` markers); this page links it and does not copy it, so
there is one list to keep right. [`docs/dev/lint-checks.md`](docs/dev/lint-checks.md)
describes the CI scripts that catch the commonest slips.

**Hard caps are a separate thing.** A fixed cap that applies whatever flags are
set (for example a maximum size for one font or one image) is not covered by this
rule. If your change adds one, give its reason in the PR.

**This rule may change.** A heavy workload such as ray tracing may want the
limits relaxed or rethought (coarser polling, a per-run opt-out, different
defaults for the hosted and WebAssembly paths). If you hit that, open an issue
and say what you ran; the rule is meant to follow real use.

## Using AI tools

Contributions written with AI assistance are fine and are held to the same bar:
you are responsible for what you submit, including its licence and that you
could explain it. You are credited for it like any other contributor (see
[`CONTRIBUTORS.md`](CONTRIBUTORS.md)). This repository is itself largely
developed with coding agents ([`AGENTS.md`](AGENTS.md),
[`CLAUDE.md`](CLAUDE.md)).

## Questions

Open an issue. There is no chat channel.
