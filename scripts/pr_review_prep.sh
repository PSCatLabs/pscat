#!/usr/bin/env bash
# pr_review_prep.sh -- get one PR ready for the dispatcher's review, as one command (#1527).
#
#   SCRATCH=<dir> scripts/pr_review_prep.sh PR [--scratch DIR] [--no-build]
#
# For PR it:
#   1. fetches the PR's base branch and its head (refs/pull/PR/head, so a closed PR works too);
#   2. makes (or reuses) the review worktree DIR/rev-PR, detached at the PR head. Run again after
#      the agent pushes a fix and it moves to the new head, if the tree is clean;
#   3. runs scripts/review_tier.py and scripts/codeowners_check.py against origin/<base> in that
#      tree and prints their answers (codeowners exit 1 is an answer, not a failure; since #1547 it
#      is informational: CODEOWNERS paths get the cross-family review, not an owner merge);
#   4. when a worktree has the PR's branch checked out AND sits at the PR head, builds
#      `cargo build --release --bin pscat` there (its target/ should link into
#      PSCAT_TARGET_ROOT on the external drive; a missing link is made with worktree_target.sh)
#      and prints the binary path. Otherwise it says why it did not build. --no-build skips this;
#   5. prints head sha, base, tier, owner paths, diff size, the worktree and binary paths, gs.
# Read-only for the repo's branches: the only things it creates are rev-PR and a cargo build.
# Idempotent: a second run reuses everything and only moves rev-PR if the head moved.
#
# DIR must be given (--scratch, or SCRATCH in the environment): the script cannot know where the
# session's scratch folder is. Bash 3.2 compatible. Tested by scripts/test_pr_merge.sh.
set -euo pipefail

die() { echo "pr_review_prep.sh: $*" >&2; exit 64; }
HERE="$(cd "$(dirname "$0")" && pwd)"

PR=""; BUILD=1; SCRATCH_DIR="${SCRATCH:-}"
while [ $# -gt 0 ]; do
  case "$1" in
    --scratch) [ $# -ge 2 ] || die "--scratch needs a DIR"; SCRATCH_DIR=$2; shift 2 ;;
    --no-build) BUILD=0; shift ;;
    -h|--help) sed -n '2,/^set /p' "$0" | sed '$d'; exit 0 ;;
    -*) die "unknown option $1" ;;
    *) [ -z "$PR" ] || die "one PR number only"; PR=$1; shift ;;
  esac
done
case "$PR" in ''|*[!0-9]*) die "usage: SCRATCH=<dir> pr_review_prep.sh PR [--no-build]" ;; esac
[ -n "$SCRATCH_DIR" ] || die "no scratch dir: set SCRATCH or pass --scratch DIR"
[ -d "$SCRATCH_DIR" ] || die "scratch dir '$SCRATCH_DIR' is not a folder"
SCRATCH_DIR=$(cd "$SCRATCH_DIR" && pwd -P)

TOP=$(git rev-parse --show-toplevel 2>/dev/null) || die "run this inside the pscat repo"
cd "$TOP"
MAIN=$(git worktree list --porcelain | sed -n '1s/^worktree //p')

FIELDS=$(gh pr view "$PR" --json state,baseRefName,headRefName,headRefOid,url \
  --jq '[.state,.baseRefName,.headRefName,.headRefOid,.url]|join("|")') || die "gh could not read PR $PR"
IFS='|' read -r STATE BASE HEAD_REF HEAD_SHA URL <<EOF
$FIELDS
EOF
case "$HEAD_SHA" in ''|*[!0-9a-f]*) die "no head sha for PR $PR" ;; esac
case "$BASE" in ''|-*) die "bad base '$BASE'" ;; esac

# 1. fetch
git fetch --quiet origin "$BASE" || die "git fetch origin $BASE failed"
if ! git cat-file -e "$HEAD_SHA^{commit}" 2>/dev/null; then
  git fetch --quiet origin "refs/pull/$PR/head" || die "cannot fetch the head of PR $PR"
fi
git cat-file -e "$HEAD_SHA^{commit}" 2>/dev/null || die "head $HEAD_SHA is not in the repo after fetching"

# 2. the review worktree
REV="$SCRATCH_DIR/rev-$PR"
registered() { git worktree list --porcelain | grep -Fxq "worktree $1"; }
# forget a rev-PR folder that was deleted by hand (only this one: other missing trees may be on an unmounted drive)
if registered "$REV" && [ ! -d "$REV" ]; then git worktree prune; fi
if registered "$REV"; then
  CUR=$(git -C "$REV" rev-parse HEAD)
  if [ "$CUR" != "$HEAD_SHA" ]; then
    [ -z "$(git -C "$REV" status --porcelain)" ] || die "$REV is at $CUR with local changes: remove it by hand, then re-run"
    git -C "$REV" checkout --quiet --detach "$HEAD_SHA"
    REV_NOTE="moved from ${CUR:0:7}"
  else
    REV_NOTE="reused"
  fi
elif [ -e "$REV" ]; then
  die "$REV exists but is not a registered worktree: move it away, then re-run"
else
  git worktree add --quiet --detach "$REV" "$HEAD_SHA"
  REV_NOTE="created"
fi

# 3. tier and owner paths, judged from the review tree (the scripts are this checkout's)
TIER=$(cd "$REV" && python3 "$HERE/review_tier.py" --base "origin/$BASE" 2>&1) || TIER="error (exit $?): $TIER; treat as cross-family"
set +e
OWNERS=$(cd "$REV" && python3 "$HERE/codeowners_check.py" --base "origin/$BASE" 2>&1)
OWNERS_RC=$?
set -e
case "$OWNERS_RC" in
  0) OWNER_LINE="none" ;;
  1) OWNER_LINE="CODEOWNERS paths below (informational since #1547: the owner is notified, the merge is not gated)" ;;
  *) OWNER_LINE="ERROR (exit $OWNERS_RC): look before merging" ;;
esac
STAT=$(git diff --shortstat "origin/$BASE...$HEAD_SHA" 2>/dev/null || true)

# 4. the issue worktree and the binary
branch_worktree() {
  git worktree list --porcelain | awk -v b="refs/heads/$1" '
    /^worktree /{p=substr($0,10)} /^branch /{if (substr($0,8)==b) {print p; exit}}'
}
ISSUE_WT=$(branch_worktree "$HEAD_REF" || true)
BIN="none"; BUILD_NOTE="no worktree has $HEAD_REF checked out: nothing built"
if [ -n "$ISSUE_WT" ] && [ "$ISSUE_WT" != "$MAIN" ]; then
  IWT_SHA=$(git -C "$ISSUE_WT" rev-parse HEAD)
  if [ "$BUILD" = 0 ]; then
    BUILD_NOTE="--no-build: nothing built"
  elif [ "$IWT_SHA" != "$HEAD_SHA" ]; then
    BUILD_NOTE="issue worktree is at ${IWT_SHA:0:7}, not the PR head: not built (push or reset it first)"
  else
    case "$HEAD_REF" in
      feature/[0-9]*-*|fix/[0-9]*-*) NAME=${HEAD_REF#*/}; NAME="issue-${NAME%%-*}" ;;
      *) NAME="" ;;
    esac
    if [ -n "$NAME" ]; then "$HERE/worktree_target.sh" link "$ISSUE_WT" "$NAME" >&2 || true; fi
    echo "building the head binary in $ISSUE_WT (release) ..." >&2
    (cd "$ISSUE_WT" && cargo build --release --bin pscat) >&2 || die "cargo build failed in $ISSUE_WT"
    TDIR=$(cd "$ISSUE_WT" && cargo metadata --format-version 1 --no-deps 2>/dev/null \
      | sed -n 's/.*"target_directory":"\([^"]*\)".*/\1/p' || true)
    [ -n "$TDIR" ] || TDIR="$ISSUE_WT/target"
    BIN="$TDIR/release/pscat"
    [ -x "$BIN" ] || die "built, but $BIN is missing"
    BUILD_NOTE="built from $HEAD_SHA"
  fi
elif [ -n "$ISSUE_WT" ]; then
  BUILD_NOTE="$HEAD_REF is checked out in the main checkout: not built"
  ISSUE_WT=""
fi

GS=$(command -v gs || true)
GS_VERSION=""
[ -z "$GS" ] || GS_VERSION=$(gs --version 2>/dev/null || true)

# 5. the report
echo "PR:                #$PR $URL (state $STATE)"
echo "base:              $BASE (origin/$BASE at $(git rev-parse "origin/$BASE"))"
echo "head branch:       $HEAD_REF"
echo "head sha:          $HEAD_SHA"
echo "diff:              ${STAT:-none}"
echo "review tier:       $(printf '%s\n' "$TIER" | head -1)"
printf '%s\n' "$TIER" | sed -n '2,$p' | sed 's/^/                   /'
echo "codeowners:        $OWNER_LINE"
if [ -n "$OWNERS" ]; then printf '%s\n' "$OWNERS" | sed 's/^/                   /'; fi
echo "review worktree:   $REV ($REV_NOTE)"
echo "issue worktree:    ${ISSUE_WT:-none}"
echo "head binary:       $BIN ($BUILD_NOTE)"
echo "gs:                ${GS:-none}${GS_VERSION:+ (version $GS_VERSION)}"
