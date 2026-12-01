#!/usr/bin/env bash
# release.sh — cut a release branch, open a release PR, or forward-port a
# release to main (issues #602, #1547).
#
#   ./scripts/release.sh cut 0.9                  # make release-0.9 from origin/main and push it
#   ./scripts/release.sh 0.9.0-rc.1               # on release-0.9: a release candidate (#854), see below
#   ./scripts/release.sh 0.9.0                    # on release-0.9: branch, bump, changelog, push, open the PR
#   ./scripts/release.sh 0.9.0 --no-push          # stop after the local commit (a dry run)
#   ./scripts/release.sh 0.9.0 --no-push --allow-unpinned   # dry runs only, see below
#   ./scripts/release.sh forward-port 0.9.0       # on main, after the tag: bring the CHANGELOG section to main
#
# `main` is the development branch; releases live on `release-X.Y` branches
# (SDLC.md, "Release lifecycle"; docs/dev/RELEASING.md, "Release branches").
#
# `cut X.Y`, from a clean, up-to-date `main`, creates release-X.Y at main's
# head and pushes it. It refuses when release-X.Y exists here or on origin.
#
# `X.Y.Z` or `X.Y.Z-rc.N`, from a clean, up-to-date `release-X.Y` (the X.Y of
# the version), it:
#   1. refuses unless X.Y.Z is newer than Cargo.toml's version, the tag vX.Y.Z
#      does not exist yet, and src/fontpacks/pinned.rs pins a font index (the
#      first fonts-* release must be published and pinned first: #616,
#      docs/dev/RELEASING-FONTS.md);
#   2. creates the branch release/vX.Y.Z from release-X.Y;
#   3. sets the version in Cargo.toml, pscat's Cargo.lock entry, every
#      plugin/npm/MCP Registry manifest that exists, and the plugin
#      launcher's release pin plugin/pscat-release (v<version>, rc included)
#      (`python3 scripts/release_stages.py bump-manifests`);
#   4. prepends the release's section to CHANGELOG.md with git-cliff
#      (cliff.toml), over the commits since the previous final release: since
#      its tag when that tag is in this branch's history (a patch release),
#      else since the point where this branch's history left that tag's (an
#      X.Y.0 cut from main, whose predecessor was tagged on its own branch);
#   5. commits "release: X.Y.Z", pushes the branch and opens the release PR
#      against release-X.Y with the checklist from docs/dev/RELEASING.md.
#
# Merging that PR publishes nothing. Pushing the tag on its merge commit does:
#   git switch release-X.Y && git pull && git tag -a vX.Y.Z -m "pscat X.Y.Z" && git push origin vX.Y.Z
# starts .github/workflows/release.yml (docs/dev/RELEASING.md). Publishing
# then waits for the owner's approval of the `release` environment.
#
# A release candidate X.Y.Z-rc.N works the same way, except that it writes no
# CHANGELOG.md section (cliff.toml ignores rc tags, so X.Y.Z's section later
# covers everything since the last release). Its tag vX.Y.Z-rc.N publishes
# only a GitHub pre-release: never crates.io, npm or the MCP Registry, and
# never the latest release (docs/dev/RELEASING.md, "Release candidates").
#
# `forward-port X.Y.Z`, from a clean, up-to-date `main` once the tag vX.Y.Z
# exists, opens a PR against main that copies the tag's CHANGELOG.md section
# into main's CHANGELOG.md (in version order). When X.Y.Z is newer than main's
# Cargo.toml version it sets the manifests to X.Y.Z too, so main never claims
# a version older than the last release; it never lowers main's version. The
# review-log entries the release shipped that are still in main's
# docs/dev/review-log/pending/ move to review-log/vX.Y.Z/ in the same PR.
#
# --allow-unpinned skips the pin check so the script can be exercised before
# the first font release (scripts/test_release_stages.py does). The release
# workflow refuses an unpinned tag regardless.
set -euo pipefail

die() { echo "release.sh: $*" >&2; exit 1; }

USAGE="usage: scripts/release.sh cut X.Y [--no-push] | X.Y.Z|X.Y.Z-rc.N [--no-push] [--allow-unpinned] | forward-port X.Y.Z [--no-push]"
MODE=release
case "${1:-}" in
  cut|forward-port) MODE=$1; shift ;;
esac
VERSION="${1:-}"
[[ -n "$VERSION" && "$VERSION" != -* ]] || die "$USAGE"
shift
PUSH=1
CHECK_PIN=1
for arg in "$@"; do
  case "$arg" in
    --no-push) PUSH=0 ;;
    --allow-unpinned) [[ "$MODE" == release ]] || die "--allow-unpinned is for a release PR only"; CHECK_PIN=0 ;;
    *) die "unknown option $arg" ;;
  esac
done

ROOT=$(git rev-parse --show-toplevel)
cd "$ROOT"
[[ -z "$(git status --porcelain --untracked-files=no)" ]] || die "the working tree has uncommitted changes"

# on_branch_up_to_date BRANCH: BRANCH is checked out and equals origin/BRANCH
# (the origin check is skipped under RELEASE_SKIP_FETCH, for the tests).
on_branch_up_to_date() {
  [[ "$(git branch --show-current)" == "$1" ]] || die "run this from $1 (on $(git branch --show-current))"
  if [[ -z "${RELEASE_SKIP_FETCH:-}" ]]; then
    git fetch --quiet --tags origin "$1"
    [[ "$(git rev-parse HEAD)" == "$(git rev-parse "origin/$1")" ]] || die "$1 is not up to date with origin/$1"
  fi
}

# newer A B: true when version A is newer than B (semver precedence: 0.7.0-rc.1
# > 0.6.3, 0.7.0-rc.2 > 0.7.0-rc.1, 0.7.0 > 0.7.0-rc.2).
newer() {
  python3 - "$1" "$2" <<'PY'
import sys
sys.path.insert(0, "scripts")
import release_stages as r
a, b = (r.parse_version(v) for v in sys.argv[1:3])
sys.exit(0 if a is not None and b is not None and a > b else 1)
PY
}

cargo_version() {
  python3 -c 'import sys; sys.path.insert(0, "scripts"); import release_stages as r; print(r.cargo_version())'
}

# ---- cut X.Y ---------------------------------------------------------------------------------
if [[ "$MODE" == cut ]]; then
  [[ "$VERSION" =~ ^(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)$ ]] || die "cut takes X.Y (got $VERSION)"
  SERIES_BRANCH="release-$VERSION"
  on_branch_up_to_date main
  ! git rev-parse -q --verify "refs/heads/$SERIES_BRANCH" >/dev/null || die "the branch $SERIES_BRANCH already exists"
  if [[ -z "${RELEASE_SKIP_FETCH:-}" ]]; then
    [[ -z "$(git ls-remote --heads origin "refs/heads/$SERIES_BRANCH")" ]] || die "the branch $SERIES_BRANCH already exists on origin"
  fi
  git branch --no-track "$SERIES_BRANCH" HEAD
  echo "==> Cut $SERIES_BRANCH at $(git rev-parse --short HEAD) (main)"
  if [[ "$PUSH" == 0 ]]; then
    echo "Not pushed (--no-push)."
    exit 0
  fi
  git push -u origin "$SERIES_BRANCH"
  echo "Next: git switch $SERIES_BRANCH && scripts/release.sh $VERSION.0-rc.1 (docs/dev/RELEASING.md)"
  exit 0
fi

[[ "$VERSION" =~ ^(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)(-rc\.[1-9][0-9]*)?$ ]] ||
  die "$VERSION is not X.Y.Z or X.Y.Z-rc.N"
SERIES_BRANCH="release-${BASH_REMATCH[1]}.${BASH_REMATCH[2]}"
PRERELEASE=0
[[ "$VERSION" == *-rc.* ]] && PRERELEASE=1
TAG="v$VERSION"

# ---- forward-port X.Y.Z ----------------------------------------------------------------------
if [[ "$MODE" == forward-port ]]; then
  [[ "$PRERELEASE" == 0 ]] || die "forward-port takes a final X.Y.Z, not a release candidate"
  on_branch_up_to_date main
  git rev-parse -q --verify "refs/tags/$TAG" >/dev/null || die "the tag $TAG does not exist here (git fetch --tags, or tag the release first)"
  BRANCH="release/forward-port-$TAG"
  ! git rev-parse -q --verify "refs/heads/$BRANCH" >/dev/null || die "the branch $BRANCH already exists"
  [[ -f CHANGELOG.md ]] || die "main has no CHANGELOG.md"
  ! grep -q "^## \[$VERSION\]" CHANGELOG.md || die "main's CHANGELOG.md already has a $VERSION section"
  TAGGED=$(mktemp "${TMPDIR:-/tmp}/release-changelog.XXXXXX")
  trap 'rm -f "$TAGGED"' EXIT
  git show "$TAG:CHANGELOG.md" > "$TAGGED" || die "the tag $TAG has no CHANGELOG.md"
  git switch --quiet -c "$BRANCH"
  python3 - "$VERSION" "$TAGGED" CHANGELOG.md <<'PY' || die "could not copy the $VERSION section"
import re
import sys
sys.path.insert(0, "scripts")
import release_stages as r
version, tagged_path, main_path = sys.argv[1:4]
head = re.compile(r"^## \[([^\]]+)\]", re.M)
with open(tagged_path, encoding="utf-8") as f:
    tagged = f.read()
starts = [(m.start(), m.group(1)) for m in head.finditer(tagged)]
mine = [i for i, (_, v) in enumerate(starts) if v == version]
if not mine:
    sys.exit(f"the tag's CHANGELOG.md has no {version} section")
i = mine[0]
end = starts[i + 1][0] if i + 1 < len(starts) else len(tagged)
section = tagged[starts[i][0]:end].rstrip("\n") + "\n\n"
with open(main_path, encoding="utf-8") as f:
    text = f.read()
new = r.parse_version(version)
at = None
for m in head.finditer(text):
    old = r.parse_version(m.group(1))
    if old is not None and old < new:  # the first older release: the section goes above it
        at = m.start()
        break
if at is None:
    text = text.rstrip("\n") + "\n\n"
    at = len(text)
with open(main_path, "w", encoding="utf-8") as f:
    f.write(text[:at] + section + text[at:])
PY
  CHANGED=(CHANGELOG.md)
  # The review-log entries this release shipped (#674): those still pending on main move to
  # review-log/vX.Y.Z/, as the release PR did on the release branch. The tag has them under
  # vX.Y.Z/ (the checklist's move) or, if that move was skipped, still under pending/.
  LOG=docs/dev/review-log
  while IFS= read -r f; do
    f="$LOG/pending/${f#"$LOG/v$VERSION/"}"
    [[ "$f" != "$LOG/pending/.gitkeep" && -e "$f" ]] || continue
    DEST="$LOG/v$VERSION/${f#"$LOG/pending/"}"
    mkdir -p "$(dirname "$DEST")"
    git mv "$f" "$DEST"   # staged by git mv itself
  done < <(git ls-tree -r --name-only "$TAG" -- "$LOG/v$VERSION/" "$LOG/pending/" | sed "s|^$LOG/pending/|$LOG/v$VERSION/|" | sort -u)
  MAIN_VERSION=$(cargo_version)
  if newer "$VERSION" "$MAIN_VERSION"; then
    echo "==> Setting main's version to $VERSION (was $MAIN_VERSION)"
    while IFS= read -r f; do CHANGED+=("$f"); done < <(python3 scripts/release_stages.py bump-manifests "$VERSION")
  else
    echo "==> main's version $MAIN_VERSION is not older than $VERSION: left alone"
  fi
  git add -- "${CHANGED[@]}"
  git commit --quiet -m "release: $VERSION (forward-port to main)"
  echo "==> Committed the forward-port of $VERSION on $BRANCH"
  if [[ "$PUSH" == 0 ]]; then
    echo "Not pushed (--no-push). Review with: git show --stat HEAD"
    exit 0
  fi
  git push -u origin "$BRANCH"
  read -r -d '' BODY <<EOF || true
Brings the \`$VERSION\` section of CHANGELOG.md from the tag \`$TAG\` (on
\`$SERIES_BRANCH\`) to \`main\`, and the manifest versions when \`$VERSION\` is
newer than main's. Opened by \`scripts/release.sh forward-port $VERSION\`
(docs/dev/RELEASING.md, "Release branches"). Merging publishes nothing.
EOF
  gh pr create --base main --head "$BRANCH" --title "release: $VERSION (forward-port to main)" --body "$BODY"
  exit 0
fi

# ---- release PR X.Y.Z[-rc.N] -----------------------------------------------------------------
BRANCH="release/$TAG"
CURRENT=$(cargo_version)
newer "$VERSION" "$CURRENT" || die "$VERSION is not newer than the current version $CURRENT"

on_branch_up_to_date "$SERIES_BRANCH"
if [[ -z "${RELEASE_SKIP_FETCH:-}" ]]; then
  [[ -z "$(git ls-remote --tags origin "refs/tags/$TAG")" ]] || die "the tag $TAG already exists on origin"
fi
! git rev-parse -q --verify "refs/tags/$TAG" >/dev/null || die "the tag $TAG already exists"
! git rev-parse -q --verify "refs/heads/$BRANCH" >/dev/null || die "the branch $BRANCH already exists"

if [[ "$CHECK_PIN" == 1 ]]; then
  python3 scripts/release_stages.py check-pin || die "refusing to release with no pinned font index"
fi
[[ "$PRERELEASE" == 1 ]] || command -v git-cliff >/dev/null || die "git-cliff is not installed (cargo install git-cliff, or brew install git-cliff)"

git switch --quiet -c "$BRANCH"
echo "==> Setting the version to $VERSION"
CHANGED=()
while IFS= read -r f; do CHANGED+=("$f"); done < <(python3 scripts/release_stages.py bump-manifests "$VERSION")
printf '    %s\n' "${CHANGED[@]}"

if [[ "$PRERELEASE" == 1 ]]; then
  echo "==> CHANGELOG.md: unchanged for a release candidate"
else
  # The previous final release: the newest vA.B.C tag older than this version.
  PREV=$(git tag -l 'v*' | python3 -c '
import re
import sys
sys.path.insert(0, "scripts")
import release_stages as r
new = r.parse_version(sys.argv[1])
older = []
for t in sys.stdin.read().split():
    if re.fullmatch(r"v[0-9]+\.[0-9]+\.[0-9]+", t):
        v = r.parse_version(t[1:])
        if v is not None and v < new:
            older.append((v, t))
print(max(older)[1] if older else "")' "$VERSION")
  RANGE=()
  if [[ -n "$PREV" ]]; then
    if git merge-base --is-ancestor "$PREV" HEAD; then FROM="$PREV"; else FROM=$(git merge-base "$PREV" HEAD); fi
    RANGE=("$FROM..HEAD")
    echo "==> CHANGELOG.md (commits since $PREV: ${FROM:0:12}..HEAD)"
  else
    echo "==> CHANGELOG.md (no earlier release tag: every commit)"
  fi
  if [[ -f CHANGELOG.md ]]; then
    git cliff ${RANGE[@]+"${RANGE[@]}"} --tag "$TAG" --prepend CHANGELOG.md
  else
    git cliff ${RANGE[@]+"${RANGE[@]}"} --tag "$TAG" --output CHANGELOG.md
  fi
  grep -q "^## \[$VERSION\]" CHANGELOG.md || die "git-cliff wrote no section for $VERSION"
  CHANGED+=(CHANGELOG.md)
fi

git add -- "${CHANGED[@]}"
git commit --quiet -m "release: $VERSION"
echo "==> Committed release: $VERSION on $BRANCH (PR base: $SERIES_BRANCH)"

if [[ "$PUSH" == 0 ]]; then
  echo "Not pushed (--no-push). Review with: git show --stat HEAD"
  exit 0
fi

git push -u origin "$BRANCH"
if [[ "$PRERELEASE" == 1 ]]; then
  read -r -d '' BODY <<EOF || true
Release candidate pscat $VERSION. Opened by \`scripts/release.sh $VERSION\`.
The procedure is [docs/dev/RELEASING.md](docs/dev/RELEASING.md), "Release
candidates".

This PR only sets the version (Cargo.toml, Cargo.lock, the plugin/npm/MCP
Registry manifests, and the plugin's release pin plugin/pscat-release); a release candidate adds no CHANGELOG.md section.
**Merging publishes nothing.** After the merge, an agent or the owner pushes
the tag \`$TAG\` on \`$SERIES_BRANCH\`. That builds the five archives and,
after the owner's \`release\` environment approval, publishes them as a GitHub
**pre-release** only: never crates.io, npm or the MCP Registry, and never the
latest release.

## Release candidate checklist

- [ ] \`src/fontpacks/pinned.rs\` pins the font index this release ships with
- [ ] CI is green
- [ ] After merging: tag on \`$SERIES_BRANCH\` and review the draft (marked pre-release); the owner approves the \`release\` environment
- [ ] The post-publish archive checks are green, and the Releases page still shows the last stable release as Latest
- [ ] pscat-mcp's bump PR for this candidate is green (the gate before the final tag)
EOF
  gh pr create --base "$SERIES_BRANCH" --head "$BRANCH" --title "release: $VERSION (release candidate)" --body "$BODY"
  exit 0
fi
# read, not $(cat <<EOF): macOS /bin/bash 3.2 misparses an apostrophe in a
# heredoc inside $(...).
read -r -d '' BODY <<EOF || true
Release pscat $VERSION. Opened by \`scripts/release.sh $VERSION\`. The release
procedure is [docs/dev/RELEASING.md](docs/dev/RELEASING.md).

This PR only sets the version (Cargo.toml, Cargo.lock, any plugin/npm
manifests, the plugin's release pin plugin/pscat-release) and adds the CHANGELOG.md section. Edit the changelog wording here
if needed. **Merging publishes nothing.** After the merge, an agent or the
owner pushes the tag \`$TAG\` on \`$SERIES_BRANCH\`, and that starts
\`release.yml\`; publishing waits for the owner's \`release\` environment approval.

## Release checklist

- [ ] \`src/fontpacks/pinned.rs\` pins the font index this release ships with
- [ ] X.Y.0 only: at least one release candidate shipped from \`$SERIES_BRANCH\`, and pscat-mcp's bump PR for the last one is green
- [ ] CI is green, including \`semver\` (the summary says whether this version number fits the API change)
- [ ] The MCP safety tests (\`tests/mcp.rs\`) and the \`mcp\` Inspector check pass
- [ ] README's install section lists only the channels this release ships
- [ ] SECURITY.md, THIRD_PARTY_NOTICES.md and docs/STABILITY.md are accurate
- [ ] CHANGELOG.md reads well
- [ ] The owner read the visible changes in docs/dev/review-log/pending/ (each rejected entry has a revert or fix ticket), and a commit on this PR moves them to docs/dev/review-log/v$VERSION/ with \`git mv\`
- [ ] After merging: tag on \`$SERIES_BRANCH\`; the owner approves the \`release\` environment; then run the outsider install smoke test (RELEASING.md)
- [ ] After publishing: \`scripts/release.sh forward-port $VERSION\` on main brings the CHANGELOG section (and the version) to main
EOF
gh pr create --base "$SERIES_BRANCH" --head "$BRANCH" --title "release: $VERSION" --body "$BODY"
