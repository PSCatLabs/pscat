#!/usr/bin/env bash
# pr_merge.sh -- the dispatcher's merge-and-clean-up step for one PR, as one command (#1527).
#
#   scripts/pr_merge.sh PR [--comment FILE] [--dry-run] [--cleanup-only]
#                          [--issue N] [--extra-worktree PATH]... [--scratch DIR]
#
# What it does, in this order, stopping at the first refusal:
#   1. Refuses unless the PR's BASE is `main` (the development branch, #1547), a release branch
#      `release-X.Y` (X and Y numbers), or a short-lived epic branch `feature/<name>`. Any other
#      base (`release/X.Y`, `develop`, ...) is refused, whatever the arguments say. It never passes
#      --admin to gh.
#   2. Refuses unless the PR is OPEN, not a draft, not from a fork, and its branch number agrees
#      with its `Closes #N` line.
#   3. `git merge-tree --write-tree` against the base (conflicts refuse), then the merge-readiness
#      query of work-issue SKILL.md 8.12 (the jq expression is read FROM that file, so there is one
#      copy): UNKNOWN is re-queried up to 5 times, a false answer up to 3 times, ~10 s apart
#      (PR_MERGE_WAIT seconds). SKIPPED passes; CodeQL NEUTRAL passes only per the skill's rule.
#      Anything pending or red refuses; this script never waits for CI to finish.
#   4. Re-checks the head and base once more, posts --comment FILE (when given) as a PR comment, then
#      `gh pr merge --squash --match-head-commit <sha>`, so a push after the checks cannot slip in.
#   5. Waits for state MERGED, fetches the base, prints the merge commit and the new base head.
#   6. Cleans up, each step exact-path and reported: the review worktree $SCRATCH/rev-PR, the issue
#      worktree (the one that has the PR's branch checked out; never the main checkout; a dirty one
#      is kept), any --extra-worktree PATH given, the target dirs
#      $PR_MERGE_TARGET_ROOT/issue-N and idbase-N (default root /Volumes/T7/pscat-target; nothing
#      else is ever rm -rf'd), the local branch, the remote branch if still there, and the
#      work-issue lock dir. It does not touch the issue or its labels: a PR into `main` closes its
#      issue through `Closes #N`, and the caller clears the labels (work-issue finish.md step 9).
#      Into a release or epic branch, the issue stays open until the fix reaches `main`.
#
# --dry-run runs every read-only check and prints each mutating command instead of running it.
# It exits 0 when a real run would go ahead, 1 when it would refuse (the reason is printed).
# --cleanup-only skips 1-5 for a PR that is already MERGED (e.g. merged by hand).
# SCRATCH (or --scratch) names the scratch dir that holds rev-PR; without it only the issue and
# --extra-worktree trees are looked at.
#
# Needs: gh, git >= 2.38 (merge-tree --write-tree), jq-compatible gh --jq. Bash 3.2 compatible.
# Tested by scripts/test_pr_merge.sh (a fake `gh`, a throw-away repo).
set -euo pipefail

die() { echo "pr_merge.sh: $*" >&2; exit 64; }
HERE="$(cd "$(dirname "$0")" && pwd)"
SKILL="$HERE/../.claude/skills/work-issue/SKILL.md"
WAIT="${PR_MERGE_WAIT:-10}"
TARGET_ROOT="${PR_MERGE_TARGET_ROOT:-/Volumes/T7/pscat-target}"

PR=""; COMMENT=""; DRY=0; CLEANUP_ONLY=0; ISSUE=""; SCRATCH_DIR="${SCRATCH:-}"
EXTRA=()
while [ $# -gt 0 ]; do
  case "$1" in
    --comment) [ $# -ge 2 ] || die "--comment needs a FILE"; COMMENT=$2; shift 2 ;;
    --dry-run) DRY=1; shift ;;
    --cleanup-only) CLEANUP_ONLY=1; shift ;;
    --issue) [ $# -ge 2 ] || die "--issue needs a number"; ISSUE=$2; shift 2 ;;
    --extra-worktree) [ $# -ge 2 ] || die "--extra-worktree needs a PATH"; EXTRA+=("$2"); shift 2 ;;
    --scratch) [ $# -ge 2 ] || die "--scratch needs a DIR"; SCRATCH_DIR=$2; shift 2 ;;
    -h|--help) sed -n '2,/^set /p' "$0" | sed '$d'; exit 0 ;;
    -*) die "unknown option $1" ;;
    *) [ -z "$PR" ] || die "one PR number only"; PR=$1; shift ;;
  esac
done
case "$PR" in ''|*[!0-9]*) die "usage: pr_merge.sh PR [--comment FILE] [--dry-run] ..." ;; esac
case "$ISSUE" in *[!0-9]*) die "--issue must be a number" ;; esac
case "$WAIT" in ''|*[!0-9]*) die "PR_MERGE_WAIT must be whole seconds" ;; esac
[ -z "$COMMENT" ] || [ -f "$COMMENT" ] || die "--comment file '$COMMENT' not found"
while [ "${#TARGET_ROOT}" -gt 1 ] && [ "${TARGET_ROOT%/}" != "$TARGET_ROOT" ]; do TARGET_ROOT=${TARGET_ROOT%/}; done
# An absolute path at least two folders deep (so never / or /Volumes), with no //, ./ or ../ parts.
case "$TARGET_ROOT" in
  /[!/]*/[!/]*) ;;
  *) die "PR_MERGE_TARGET_ROOT must be an absolute path at least two folders deep (got '$TARGET_ROOT')" ;;
esac
case "$TARGET_ROOT/" in *//*|*/./*|*/../*) die "PR_MERGE_TARGET_ROOT must not contain //, ./ or ../ (got '$TARGET_ROOT')" ;; esac
if [ -n "${PSCAT_TARGET_ROOT:-}" ] && [ "${PSCAT_TARGET_ROOT%/}" != "$TARGET_ROOT" ]; then
  echo "pr_merge.sh: note: PSCAT_TARGET_ROOT is '$PSCAT_TARGET_ROOT' but target dirs are looked for under '$TARGET_ROOT' (set PR_MERGE_TARGET_ROOT to change)" >&2
fi

TOP=$(git rev-parse --show-toplevel 2>/dev/null) || die "run this inside the pscat repo"
cd "$TOP"
MAIN=$(git worktree list --porcelain | sed -n '1s/^worktree //p')
# Work from the main checkout: cleanup removes the issue worktree, and a run started inside it
# (the likely place, since the scripts land there first) must not leave git standing in a deleted folder.
cd "$MAIN" || die "cannot enter the main checkout $MAIN"

REFUSED=0
# refuse MESSAGE: a real run stops; a dry run notes it, keeps reporting, and exits 1 at the end.
refuse() {
  if [ "$DRY" = 1 ]; then echo "WOULD REFUSE: $1"; REFUSED=1; return 0; fi
  echo "pr_merge.sh: REFUSED: $1" >&2; exit 1
}
# hard_refuse MESSAGE: stops in both modes (nothing sensible to report past it).
hard_refuse() { echo "pr_merge.sh: REFUSED: $1" >&2; exit 1; }
# run CMD...: the one place a mutating command runs; --dry-run only prints it.
run() {
  if [ "$DRY" = 1 ]; then printf 'DRY-RUN:'; printf ' %q' "$@"; printf '\n'; return 0; fi
  "$@"
}
pause() { [ "$WAIT" -eq 0 ] || sleep "$WAIT"; }

# --- the PR ---------------------------------------------------------------------------------
FIELDS=$(gh pr view "$PR" --json state,baseRefName,headRefName,headRefOid,isDraft,isCrossRepository,url \
  --jq '[.state,.baseRefName,.headRefName,.headRefOid,(.isDraft|tostring),(.isCrossRepository|tostring),.url]|join("|")') \
  || die "gh could not read PR $PR"
IFS='|' read -r STATE BASE HEAD_REF HEAD_SHA IS_DRAFT IS_FORK URL <<EOF
$FIELDS
EOF
BODY=$(gh pr view "$PR" --json body --jq .body)
case "$HEAD_SHA" in ''|*[!0-9a-f]*) die "no head sha for PR $PR" ;; esac
echo "PR #$PR $URL"
echo "  state=$STATE base=$BASE head=$HEAD_REF sha=$HEAD_SHA"

# 1. the base guard, in a real run and a dry run alike: main, release-X.Y, or feature/<name>.
BASE_OK=0
case "$BASE" in
  main|feature/?*) BASE_OK=1 ;;
esac
if printf '%s\n' "$BASE" | grep -Eqx 'release-(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)'; then BASE_OK=1; fi
case "$BASE" in *..*|*//*|*/) BASE_OK=0 ;; esac
[ "$BASE_OK" = 1 ] || hard_refuse "PR #$PR targets '$BASE'. This script merges only into main, release-X.Y or feature/<name>."

# The issue number: --issue, else the branch (feature|fix/<N>-slug), cross-checked with Closes #N.
BRANCH_N=""
case "$HEAD_REF" in
  feature/[0-9]*-*|fix/[0-9]*-*) BRANCH_N=${HEAD_REF#*/}; BRANCH_N=${BRANCH_N%%-*} ;;
esac
case "$BRANCH_N" in *[!0-9]*) BRANCH_N="" ;; esac
BODY_NS=$(printf '%s\n' "$BODY" | grep -Eio '(closes|fixes|resolves) #[0-9]+' | grep -Eo '[0-9]+' | sort -u | tr '\n' ' ' || true)
N="$ISSUE"
if [ -n "$N" ] && [ -n "$BRANCH_N" ] && [ "$N" != "$BRANCH_N" ]; then
  refuse "--issue $N disagrees with the branch $HEAD_REF (issue #$BRANCH_N)"
fi
if [ -z "$N" ] && [ -n "$BRANCH_N" ]; then
  N=$BRANCH_N
  if [ -n "${BODY_NS// /}" ]; then
    case " $BODY_NS" in
      *" $N "*) ;;
      *) refuse "branch $HEAD_REF says issue #$N but the PR body closes: $BODY_NS (pass --issue N to decide)" ;;
    esac
  fi
fi
[ -n "$N" ] && echo "  issue #$N" || echo "  issue: unknown (no feature|fix/<N>- branch, no --issue): target dirs and the lock are left alone"

if [ "$CLEANUP_ONLY" = 1 ]; then
  [ "$STATE" = MERGED ] || refuse "--cleanup-only needs a MERGED PR (this one is $STATE)"
else
  [ "$STATE" = OPEN ] || refuse "PR #$PR is $STATE, not OPEN"
  [ "$IS_DRAFT" = false ] || refuse "PR #$PR is a draft"
fi
[ "$IS_FORK" = false ] || refuse "PR #$PR comes from a fork: merge it by hand"

# --- readiness ------------------------------------------------------------------------------
# The expression is the one in SKILL.md 8.12 (the same extraction test-merge-ready.sh uses).
READY_EXPR=""
if [ -f "$SKILL" ]; then
  LINE=$(grep -F 'statusCheckRollup --jq ' "$SKILL" | head -1 || true)
  READY_EXPR=${LINE#*statusCheckRollup --jq \'}
  READY_EXPR=${READY_EXPR%\'*}
fi
[ -n "$READY_EXPR" ] || die "cannot read the merge-readiness expression from $SKILL (refusing to guess)"

fetch_refs() {
  git fetch --quiet origin "$BASE" >/dev/null 2>&1 || die "git fetch origin $BASE failed"
  git cat-file -e "$HEAD_SHA^{commit}" 2>/dev/null \
    || git fetch --quiet origin "refs/pull/$PR/head" >/dev/null 2>&1 \
    || die "cannot fetch the head of PR $PR"
}
conflict_check() {
  fetch_refs
  if ! git merge-tree --write-tree "origin/$BASE" "$HEAD_SHA" >/dev/null 2>&1; then
    refuse "merging PR #$PR into origin/$BASE has conflicts (git merge-tree): merge the base into the branch first"
    return 1
  fi
}
mergeable_state() { gh pr view "$PR" --json mergeable --jq .mergeable; }
is_ready() { gh pr view "$PR" --json mergeable,mergeStateStatus,statusCheckRollup --jq "$READY_EXPR"; }
describe_checks() {
  gh pr view "$PR" --json mergeable,mergeStateStatus,statusCheckRollup --jq '
    "  mergeable=\(.mergeable) mergeStateStatus=\(.mergeStateStatus)",
    (.statusCheckRollup[]? | {n: (.name // .context // ""), s: (.status // "STATUS"), c: (.conclusion // .state // "none")}
      | select(.c != "SUCCESS" and .c != "SKIPPED") | "  not passing: \(.n) status=\(.s) conclusion=\(.c)")'
}
has_red() { # true when a check has already failed (retrying will not help)
  [ "$(gh pr view "$PR" --json statusCheckRollup --jq \
    '[.statusCheckRollup[]? | (.conclusion // .state // "")] | any(. == "FAILURE" or . == "CANCELLED" or . == "TIMED_OUT" or . == "ERROR" or . == "STARTUP_FAILURE" or . == "ACTION_REQUIRED")')" = true ]
}

ready_or_refuse() { # $1 = label for messages
  local i m ok
  i=0
  while :; do
    m=$(mergeable_state)
    [ "$m" = UNKNOWN ] || break
    i=$((i + 1))
    [ "$i" -le 5 ] || { refuse "$1: mergeable is still UNKNOWN after 5 queries"; return 1; }
    echo "  mergeable UNKNOWN, re-query $i of 5"; pause
  done
  i=0
  while :; do
    ok=$(is_ready)
    [ "$ok" = true ] && { echo "  checks ready ($1)"; return 0; }
    i=$((i + 1))
    if [ "$i" -gt 3 ] || has_red; then
      describe_checks >&2 || true
      refuse "$1: PR #$PR is not ready (a check is pending or red, or the PR is DIRTY). Nothing is merged; re-run when CI is green."
      return 1
    fi
    echo "  not ready yet, re-query $i of 3"; pause
  done
}

MERGE_COMMIT=""
if [ "$CLEANUP_ONLY" = 0 ] && [ "$REFUSED" = 1 ]; then
  : # a dry run that already found a refusal does not go on to query checks
elif [ "$CLEANUP_ONLY" = 0 ]; then
  conflict_check || true
  [ "$REFUSED" = 1 ] || ready_or_refuse "pre-merge" || true
  if [ "$REFUSED" = 0 ]; then
    # State settles late: the skill's immediate pre-merge re-check.
    conflict_check || true
    [ "$REFUSED" = 1 ] || ready_or_refuse "immediately before merging" || true
  fi
  if [ "$REFUSED" = 0 ]; then
    NOW=$(gh pr view "$PR" --json headRefOid,baseRefName --jq '.headRefOid + " " + .baseRefName')
    [ "$NOW" = "$HEAD_SHA $BASE" ] || refuse "the head or base moved while checking ($HEAD_SHA $BASE -> $NOW): re-run"
  fi
  if [ "$REFUSED" = 0 ]; then
    # Informational (#1547): CODEOWNERS paths no longer gate the merge; they get the cross-family
    # review and GitHub notifies the owner. Listed so the log shows what was merged.
    OWNED=$(git diff --no-renames --name-only "origin/$BASE...$HEAD_SHA" | xargs python3 "$HERE/codeowners_check.py" 2>/dev/null || true)
    if [ -n "$OWNED" ]; then
      echo "  note: this PR touches CODEOWNERS paths (informational; the owner is notified, the merge is not gated):"
      printf '%s\n' "$OWNED" | sed 's/^/    /'
    fi
    # The comment goes up only now that the PR is known to be ready (a refused PR carries no "merging" note).
    if [ -n "$COMMENT" ]; then
      run gh pr comment "$PR" --body-file "$COMMENT"
    fi
    # Never --admin, never --delete-branch (the repo deletes the remote branch; cleanup does the local).
    run gh pr merge "$PR" --squash --match-head-commit "$HEAD_SHA"
    if [ "$DRY" = 0 ]; then
      i=0
      while [ "$(gh pr view "$PR" --json state --jq .state)" != MERGED ]; do
        i=$((i + 1))
        [ "$i" -le 12 ] || die "PR #$PR is not MERGED after the merge call: nothing cleaned up; look at it by hand"
        pause
      done
      MERGE_COMMIT=$(gh pr view "$PR" --json mergeCommit --jq '.mergeCommit.oid // empty')
      git fetch --quiet origin "$BASE" || echo "pr_merge.sh: warning: fetch of $BASE failed" >&2
      echo "MERGED PR #$PR as ${MERGE_COMMIT:-unknown}; origin/$BASE is now $(git rev-parse "origin/$BASE")"
    else
      echo "DRY-RUN: would wait for MERGED, fetch origin $BASE and print the new head"
    fi
  fi
else
  git fetch --quiet origin "$BASE" || true
  MERGE_COMMIT=$(gh pr view "$PR" --json mergeCommit --jq '.mergeCommit.oid // empty')
  echo "cleanup only: PR #$PR is MERGED as ${MERGE_COMMIT:-unknown}"
fi

# In a dry run that would refuse, stop here: the cleanup is only reported for a PR that would merge
# (or one already MERGED, so a dry run against a closed PR still shows its cleanup plan).
if [ "$DRY" = 1 ] && [ "$REFUSED" = 1 ] && [ "$STATE" != MERGED ]; then
  echo "DRY RUN VERDICT: would refuse"
  exit 1
fi

# --- cleanup --------------------------------------------------------------------------------
# From here on the PR is merged (or this is a dry run that says what it would do).
resolve_dir() { (cd "$1" 2>/dev/null && pwd -P); }
registered() { # PATH is a registered worktree other than the main checkout
  local p=$1
  [ "$p" != "$MAIN" ] || return 1
  git worktree list --porcelain | grep -Fxq "worktree $p"
}
branch_worktree() { # the path of the worktree that has refs/heads/$1 checked out
  git worktree list --porcelain | awk -v b="refs/heads/$1" '
    /^worktree /{p=substr($0,10)} /^branch /{if (substr($0,8)==b) {print p; exit}}'
}
remove_worktree() { # PATH FORCE?  ->  sets WT_REMOVED=1 when gone
  local p=$1 force=$2
  WT_REMOVED=0
  if [ ! -d "$p" ]; then echo "  absent: $p"; WT_REMOVED=1; return 0; fi
  if [ "$force" = force ]; then
    if run git worktree remove --force "$p"; then echo "  $DONE worktree: $p"; WT_REMOVED=1; else echo "  KEPT worktree (remove failed): $p"; fi
  else
    if run git worktree remove "$p"; then echo "  $DONE worktree: $p"; WT_REMOVED=1; else echo "  KEPT worktree (dirty or locked; look at it): $p"; fi
  fi
}
# The only recursive delete in this script: exactly $TARGET_ROOT/issue-N or $TARGET_ROOT/idbase-N.
rm_target_dir() { # NAME, one of issue-$N, idbase-$N
  local path="$TARGET_ROOT/$1"
  case "$path" in
    "$TARGET_ROOT/issue-$N"|"$TARGET_ROOT/idbase-$N") ;;
    *) echo "  REFUSED to delete $path (not issue-$N or idbase-$N under $TARGET_ROOT)" >&2; return 0 ;;
  esac
  if [ -L "$path" ]; then echo "  REFUSED to delete $path: it is a symlink" >&2; return 0; fi
  if [ ! -d "$path" ]; then echo "  absent: $path"; return 0; fi
  if [ "$DRY" = 1 ]; then echo "DRY-RUN: rm -rf -- $path"; return 0; fi
  rm -rf -- "$path" && echo "  $DONE target dir: $path"
}

DONE="removed"; DEL="deleted"
if [ "$DRY" = 1 ]; then DONE="would remove"; DEL="would delete"; fi
echo "Cleanup for PR #$PR:"
ISSUE_WT_KEPT=0
# the review worktree
if [ -n "$SCRATCH_DIR" ] && [ -d "$SCRATCH_DIR" ]; then
  REV="$(resolve_dir "$SCRATCH_DIR")/rev-$PR"
  if [ -d "$REV" ]; then
    if registered "$REV"; then remove_worktree "$REV" force
    else echo "  KEPT $REV: not a registered worktree"; fi
  else
    echo "  absent: $REV"
  fi
else
  echo "  no scratch dir (set SCRATCH or --scratch): review worktree not looked for"
fi
# the issue worktree: whoever has the PR's branch checked out, never the main checkout
case "$HEAD_REF" in
  main|master|"$BASE"|feature/0.*|release-*) PROTECTED=1 ;;
  *) PROTECTED=0 ;;
esac
BRANCH_OK=0
case "$HEAD_REF" in feature/[0-9]*-*|fix/[0-9]*-*) [ "$PROTECTED" = 0 ] && [ -n "$BRANCH_N" ] && BRANCH_OK=1 ;; esac
# Never delete work that was not merged: the local branch and the remote branch must each be
# the merged head or an ancestor of it.
tip_merged() { # SHA: true when empty, the merged head, or contained in it
  [ -z "$1" ] || [ "$1" = "$HEAD_SHA" ] || git merge-base --is-ancestor "$1" "$HEAD_SHA" 2>/dev/null
}
LOCAL_TIP=$(git rev-parse -q --verify "refs/heads/$HEAD_REF" || true)
# The exact ref only: ls-remote matches by name suffix, so a sibling such as a/$HEAD_REF must not stand in for it.
remote_tip() { git ls-remote --heads origin "refs/heads/$HEAD_REF" 2>/dev/null | awk -v r="refs/heads/$HEAD_REF" '$2 == r {print $1; exit}' || true; }
REMOTE_TIP=$(remote_tip)
TIPS_OK=1
if ! tip_merged "$LOCAL_TIP"; then TIPS_OK=0; echo "  KEPT: local $HEAD_REF is at ${LOCAL_TIP:0:7}, which is not in the merged head ${HEAD_SHA:0:7} (commits after the push?)"; fi
if ! tip_merged "$REMOTE_TIP"; then TIPS_OK=0; echo "  KEPT: remote $HEAD_REF is at ${REMOTE_TIP:0:7}, which is not in the merged head ${HEAD_SHA:0:7}"; fi
[ "$TIPS_OK" = 1 ] || { BRANCH_OK=0; ISSUE_WT_KEPT=1; }   # unmerged work: keep the tree, branches, target dirs and lock
WT=$(branch_worktree "$HEAD_REF" || true)
if [ -n "$WT" ] && [ "$TIPS_OK" = 0 ]; then
  echo "  KEPT $WT: its branch has commits that were not merged"; ISSUE_WT_KEPT=1
elif [ -n "$WT" ] && [ "$BRANCH_OK" = 1 ]; then
  if [ "$WT" = "$MAIN" ]; then echo "  KEPT: $HEAD_REF is checked out in the main checkout"; ISSUE_WT_KEPT=1
  else remove_worktree "$WT" nofault; [ "$WT_REMOVED" = 1 ] || ISSUE_WT_KEPT=1; fi
elif [ -n "$WT" ]; then
  echo "  KEPT $WT: branch '$HEAD_REF' is not a feature|fix/<N>- branch this script deletes"; ISSUE_WT_KEPT=1
else
  echo "  no worktree has $HEAD_REF checked out"
fi
# extra worktrees named on the command line
for X in ${EXTRA[@]+"${EXTRA[@]}"}; do
  XD=$(resolve_dir "$X" || true)
  if [ -z "$XD" ]; then echo "  absent: $X"; continue; fi
  case "$XD" in
    *-issue-[0-9]*) if [ -z "$N" ] || [ "${XD##*-issue-}" != "$N" ]; then echo "  KEPT $XD: another issue's worktree"; continue; fi ;;
  esac
  registered "$XD" || { echo "  KEPT $XD: not a registered worktree, or the main checkout"; continue; }
  remove_worktree "$XD" force
done
# target dirs, only when the issue is known and its worktree is gone
if [ -n "$N" ] && [ "$ISSUE_WT_KEPT" = 0 ]; then
  rm_target_dir "issue-$N"
  rm_target_dir "idbase-$N"
elif [ -n "$N" ]; then
  echo "  target dirs kept: the issue worktree is still there"
fi
# branches (only feature|fix/<N>- branches, never the base)
if [ "$BRANCH_OK" = 1 ] && [ "$ISSUE_WT_KEPT" = 0 ]; then
  if git show-ref --verify --quiet "refs/heads/$HEAD_REF"; then
    if run git branch -q -D "$HEAD_REF"; then echo "  $DEL local branch: $HEAD_REF"; else echo "  KEPT local branch $HEAD_REF"; fi
  else
    echo "  absent: local branch $HEAD_REF"
  fi
  [ "$DRY" = 1 ] || git fetch --quiet origin --prune || true
  if [ -n "$(remote_tip)" ]; then
    if run git push origin --delete "$HEAD_REF"; then echo "  $DEL remote branch: $HEAD_REF"; else echo "  KEPT remote branch $HEAD_REF"; fi
  else
    echo "  absent: remote branch $HEAD_REF"
  fi
else
  echo "  branches kept"
fi
# the work-issue lock dir
if [ -n "$N" ] && [ "$ISSUE_WT_KEPT" = 1 ]; then
  echo "  lock kept: the issue worktree or its unmerged work is still there"
elif [ -n "$N" ]; then
  LOCK="$(git rev-parse --path-format=absolute --git-common-dir)/work-issue-lock-$N"
  if [ -d "$LOCK" ] && [ ! -L "$LOCK" ]; then
    if [ "$DRY" = 1 ]; then echo "DRY-RUN: rm -rf -- $LOCK"; else rm -rf -- "$LOCK" && echo "  $DONE lock: $LOCK"; fi
  else
    echo "  absent: lock $LOCK"
  fi
fi
if [ "$BASE" = main ]; then
  echo "Not touched: issue #${N:-?} and its labels (Closes #N closes it on main; the caller clears the labels)."
else
  echo "Not touched: issue #${N:-?} and its labels (it stays open until the change reaches main)."
fi
if [ "$DRY" = 1 ]; then
  [ "$REFUSED" = 0 ] && { echo "DRY RUN VERDICT: would merge"; exit 0; }
  echo "DRY RUN VERDICT: would refuse"; exit 1
fi
