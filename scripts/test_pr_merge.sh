#!/bin/bash
# Tests for scripts/pr_merge.sh and scripts/pr_review_prep.sh (#1527).
# Run: /bin/bash scripts/test_pr_merge.sh
#
# No network and no real repo: a throw-away origin + clone under a temp dir, and a fake `gh` first
# on PATH that answers `pr view` from a JSON file and logs every call. The real target root is never
# used (PR_MERGE_TARGET_ROOT points into the temp dir). Needs git >= 2.38 and jq.
# shellcheck disable=SC2015 # `A && B || bad` is the test idiom here: bad only runs when the check fails
HERE="$(cd "$(dirname "$0")" && pwd)"
M="$HERE/pr_merge.sh"
P="$HERE/pr_review_prep.sh"
fail=0
bad() { echo "FAIL: $*"; fail=$((fail + 1)); }
command -v jq >/dev/null || { echo "SKIPPED: jq is not installed"; exit 0; }

TMP="$(mktemp -d "${TMPDIR:-/tmp}/pr-merge-test.XXXXXX")" || exit 1
TMP="$(cd "$TMP" && pwd -P)"
trap 'rm -rf "$TMP"' EXIT
export GIT_CONFIG_GLOBAL=/dev/null GIT_CONFIG_SYSTEM=/dev/null
export GIT_AUTHOR_NAME=t GIT_AUTHOR_EMAIL=t@t GIT_COMMITTER_NAME=t GIT_COMMITTER_EMAIL=t@t
export PR_MERGE_WAIT=0
mkdir -p "$TMP/ptr"; export PSCAT_TARGET_ROOT="$TMP/ptr"   # never the real drive, even if prep reaches its build step
ROOT="$TMP/targets"; export PR_MERGE_TARGET_ROOT="$ROOT"
FAKE="$TMP/fake"; mkdir -p "$FAKE/bin"; export FAKE_GH_DIR="$FAKE"
export PATH="$FAKE/bin:$PATH"

# --- the fake gh -------------------------------------------------------------------------------
cat > "$FAKE/bin/gh" <<'EOS'
#!/bin/bash
# fake gh: `pr view N --json F --jq EXPR` reads $FAKE_GH_DIR/pr.json; comment and merge are logged.
D=$FAKE_GH_DIR
echo "$*" >> "$D/calls.log"
[ "$1" = pr ] || { echo "fake gh: unexpected $*" >&2; exit 99; }
case "$2" in
  view)
    expr=.
    while [ $# -gt 0 ]; do [ "$1" = --jq ] && expr=$2; shift; done
    jq -r "$expr" "$D/pr.json" ;;
  comment) ;;
  merge)
    jq '.state="MERGED" | .mergeCommit={oid:"0123456789abcdef0123456789abcdef01234567"}' "$D/pr.json" > "$D/pr.tmp" && mv "$D/pr.tmp" "$D/pr.json" ;;
  *) echo "fake gh: unexpected $*" >&2; exit 99 ;;
esac
EOS
chmod +x "$FAKE/bin/gh"

# --- a repo: origin, a clone, feature/0.8.0, issue branches --------------------------------------
git init -q --bare "$TMP/origin.git"
git clone -q "$TMP/origin.git" "$TMP/clone" 2>/dev/null
cd "$TMP/clone" || exit 1
git checkout -q -b main
mkdir -p .github docs src
printf -- '---\nindependent_review:\n  cross_family_paths: ["/src/"]\n---\n' > SDLC.md
printf '/SDLC.md @owner\n' > .github/CODEOWNERS
printf '/target\n' > .gitignore
printf 'line\n' > x.txt
git add -A && git commit -q -m base && git push -q origin main
git checkout -q -b feature/0.8.0
printf 'base side\n' > x.txt && git commit -q -am "base moves x" && git push -q origin feature/0.8.0
git push -q origin feature/0.8.0:refs/heads/release-0.9   # a release branch (#1547)
# a branch from before "base moves x" that edits x differently: conflicts
git checkout -q -b feature/88-conflict main
printf 'other side\n' > x.txt; printf 'x\n' > src/z.rs; git add -A; git commit -q -m conflict
CONFLICT_SHA=$(git rev-parse HEAD); git push -q origin feature/88-conflict
git checkout -q feature/0.8.0
git branch -q -D feature/88-conflict
git --git-dir="$TMP/origin.git" update-ref refs/pull/6/head "$CONFLICT_SHA"
# an owner-path PR
git checkout -q -b feature/90-owner feature/0.8.0
printf '\n' >> SDLC.md; git commit -q -am owner; OWNER_SHA=$(git rev-parse HEAD); git push -q origin feature/90-owner
git checkout -q feature/0.8.0; git branch -q -D feature/90-owner
git --git-dir="$TMP/origin.git" update-ref refs/pull/7/head "$OWNER_SHA"

ISSUE_WT="$TMP/clone-issue-77"
ISSUE_SHA=""
# mkissue: (re)create the issue worktree, its branch (pushed), its target dir and the PR ref
mkissue() {
  cd "$TMP/clone" || exit 1
  git worktree remove --force "$ISSUE_WT" 2>/dev/null; git branch -q -D feature/77-demo 2>/dev/null
  git push -q origin --delete feature/77-demo 2>/dev/null
  rm -rf "$ROOT"; mkdir -p "$ROOT/issue-77" "$ROOT/issue-78" "$ROOT/idbase-77" "$ROOT/other"
  : > "$ROOT/issue-77/f"; : > "$ROOT/issue-78/f"; : > "$ROOT/idbase-77/f"; : > "$ROOT/other/f"
  git worktree add -q --no-track -b feature/77-demo "$ISSUE_WT" origin/feature/0.8.0
  ln -s "$ROOT/issue-77" "$ISSUE_WT/target"
  mkdir -p "$ISSUE_WT/docs"; printf 'doc\n' > "$ISSUE_WT/docs/a.md"
  git -C "$ISSUE_WT" add docs/a.md && git -C "$ISSUE_WT" commit -q -m "issue 77" && git -C "$ISSUE_WT" push -q origin feature/77-demo
  ISSUE_SHA=$(git -C "$ISSUE_WT" rev-parse HEAD)
  git --git-dir="$TMP/origin.git" update-ref refs/pull/5/head "$ISSUE_SHA"
  mkdir -p "$TMP/scratch"; git worktree remove --force "$TMP/scratch/rev-5" 2>/dev/null
  git worktree add -q --detach "$TMP/scratch/rev-5" "$ISSUE_SHA"
  mkdir -p "$TMP/clone/.git/work-issue-lock-77"
  cd "$TMP/clone" || exit 1
}
OKCHECKS='[{"__typename":"CheckRun","name":"test","status":"COMPLETED","conclusion":"SUCCESS"},{"__typename":"CheckRun","name":"draft","status":"COMPLETED","conclusion":"SKIPPED"}]'
# mkpr STATE BASE HEADREF SHA BODY MERGEABLE MERGESTATE CHECKS [DRAFT]
mkpr() {
  jq -n --arg st "$1" --arg b "$2" --arg h "$3" --arg sha "$4" --arg body "$5" --arg m "$6" --arg ms "$7" \
     --argjson checks "$8" --argjson draft "${9:-false}" \
     '{state:$st,baseRefName:$b,headRefName:$h,headRefOid:$sha,body:$body,mergeable:$m,mergeStateStatus:$ms,
       statusCheckRollup:$checks,isDraft:$draft,isCrossRepository:false,url:"https://example.test/pull/5",mergeCommit:null}' > "$FAKE/pr.json"
  : > "$FAKE/calls.log"
}
ready() { mkpr OPEN feature/0.8.0 feature/77-demo "$ISSUE_SHA" "Closes #77" MERGEABLE CLEAN "$OKCHECKS"; }
# runm ARGS...: run pr_merge.sh from the clone; output in $OUT, status in $RC
runm() { OUT=$(cd "$TMP/clone" && SCRATCH="$TMP/scratch" bash "$M" "$@" 2>&1); RC=$?; }
merged_called() { grep -q '^pr merge' "$FAKE/calls.log"; }
commented() { grep -q '^pr comment' "$FAKE/calls.log"; }

# --- refusals: nothing is merged, nothing is removed ---------------------------------------------
mkissue
# #1547: main (the development branch) and release-X.Y are accepted bases.
for b in main release-0.9; do
  mkpr OPEN "$b" feature/77-demo "$ISSUE_SHA" "Closes #77" MERGEABLE CLEAN "$OKCHECKS"
  runm 5 --dry-run
  [ "$RC" -eq 0 ] && ! merged_called && echo "$OUT" | grep -q "DRY RUN VERDICT: would merge" \
    && echo "$OUT" | grep -q "DRY-RUN: gh pr merge 5 --squash --match-head-commit $ISSUE_SHA" || bad "base '$b' must be accepted (rc=$RC): $OUT"
done
echo "$OUT" | grep -q "stays open until the change reaches main" || bad "a release-X.Y merge must say the issue stays open: $OUT"
mkpr OPEN main feature/77-demo "$ISSUE_SHA" "Closes #77" MERGEABLE CLEAN "$OKCHECKS"
runm 5 --dry-run; echo "$OUT" | grep -q "Closes #N closes it on main" || bad "a main merge must say Closes closes the issue: $OUT"
for b in release/1.0 develop feature/ "" release-1 release-1.2.3 release-x.y release-01.2 mainline release-1.2/x feature/a/../b; do
  mkpr OPEN "$b" feature/77-demo "$ISSUE_SHA" "Closes #77" MERGEABLE CLEAN "$OKCHECKS"
  runm 5 --comment "$TMP/clone/x.txt"
  [ "$RC" -eq 1 ] && ! merged_called && ! commented && echo "$OUT" | grep -q "merges only into main, release-X.Y or feature/<name>" || bad "base '$b' must be refused before anything (rc=$RC): $OUT"
  runm 5 --dry-run; [ "$RC" -eq 1 ] || bad "base '$b' must be refused in a dry run too"
done
ready; jq '.state="CLOSED"' "$FAKE/pr.json" > "$FAKE/t" && mv "$FAKE/t" "$FAKE/pr.json"
runm 5; [ "$RC" -eq 1 ] && ! merged_called && echo "$OUT" | grep -q "not OPEN" || bad "a CLOSED PR must be refused: $OUT"
mkpr OPEN feature/0.8.0 feature/77-demo "$ISSUE_SHA" "Closes #77" MERGEABLE CLEAN "$OKCHECKS" true
runm 5; [ "$RC" -eq 1 ] && ! merged_called && echo "$OUT" | grep -q "draft" || bad "a draft must be refused"
mkpr OPEN feature/0.8.0 feature/77-demo "$ISSUE_SHA" "Closes #77" MERGEABLE CLEAN '[{"__typename":"CheckRun","name":"test","status":"IN_PROGRESS","conclusion":null}]'
runm 5; [ "$RC" -eq 1 ] && ! merged_called && echo "$OUT" | grep -q "not ready" || bad "a pending check must be refused: $OUT"
n=$(grep -c 'statusCheckRollup' "$FAKE/calls.log"); [ "$n" -ge 4 ] || bad "a pending check should be re-queried (saw $n queries)"
mkpr OPEN feature/0.8.0 feature/77-demo "$ISSUE_SHA" "Closes #77" MERGEABLE CLEAN '[{"__typename":"CheckRun","name":"test","status":"COMPLETED","conclusion":"FAILURE"}]'
runm 5; [ "$RC" -eq 1 ] && ! merged_called && echo "$OUT" | grep -q "conclusion=FAILURE" || bad "a red check must be refused and named: $OUT"
mkpr OPEN feature/0.8.0 feature/77-demo "$ISSUE_SHA" "Closes #77" MERGEABLE CLEAN '[{"__typename":"CheckRun","name":"CodeQL","status":"COMPLETED","conclusion":"NEUTRAL"}]'
runm 5; [ "$RC" -eq 1 ] && ! merged_called || bad "CodeQL NEUTRAL with no Analyze check must be refused"
mkpr OPEN feature/0.8.0 feature/77-demo "$ISSUE_SHA" "Closes #77" UNKNOWN UNKNOWN "$OKCHECKS"
runm 5; [ "$RC" -eq 1 ] && ! merged_called && echo "$OUT" | grep -q "UNKNOWN after 5" || bad "UNKNOWN must be refused after 5 re-queries: $OUT"
mkpr OPEN feature/0.8.0 feature/77-demo "$ISSUE_SHA" "Closes #77" MERGEABLE DIRTY "$OKCHECKS"
runm 5; [ "$RC" -eq 1 ] && ! merged_called || bad "DIRTY must be refused"
mkpr OPEN feature/0.8.0 feature/77-demo "$ISSUE_SHA" "Closes #99" MERGEABLE CLEAN "$OKCHECKS"
runm 5; [ "$RC" -eq 1 ] && ! merged_called && echo "$OUT" | grep -q "says issue #77" || bad "a branch/body issue mismatch must be refused: $OUT"
mkpr OPEN feature/0.8.0 feature/88-conflict "$CONFLICT_SHA" "Closes #88" MERGEABLE CLEAN "$OKCHECKS"
runm 6; [ "$RC" -eq 1 ] && ! merged_called && echo "$OUT" | grep -q "conflicts" || bad "a conflicting merge must be refused: $OUT"
[ -d "$ISSUE_WT" ] && [ -d "$ROOT/issue-77" ] && [ -d "$TMP/scratch/rev-5" ] || bad "a refusal removed something"
mkpr OPEN feature/0.8.0 feature/77-demo "$ISSUE_SHA" "Closes #77" MERGEABLE CLEAN "$OKCHECKS"
runm abc; [ "$RC" -ne 0 ] || bad "a non-numeric PR must be refused"
runm 5 --comment /nonexistent/file; [ "$RC" -ne 0 ] && ! merged_called || bad "a missing comment file must be refused"
PR_MERGE_TARGET_ROOT=/ runm 5; [ "$RC" -ne 0 ] || bad "a target root of / must be refused"
PR_MERGE_TARGET_ROOT=relative/dir runm 5; [ "$RC" -ne 0 ] || bad "a relative target root must be refused"
for r in // /Volumes /Volumes/ "//x" "/a//b" "/a/../b" "/a/./b"; do
  PR_MERGE_TARGET_ROOT="$r" runm 5; [ "$RC" -ne 0 ] || bad "target root '$r' must be refused"
done
runm 5 --issue 78; [ "$RC" -eq 1 ] && ! merged_called && echo "$OUT" | grep -q "disagrees with the branch" || bad "--issue that disagrees with the branch must be refused: $OUT"

# --- a dry run on a ready PR: reports, changes nothing -------------------------------------------
ready
runm 5 --dry-run --comment "$TMP/clone/x.txt"
[ "$RC" -eq 0 ] && echo "$OUT" | grep -q "DRY RUN VERDICT: would merge" || bad "dry run on a ready PR must say would merge (rc=$RC): $OUT"
echo "$OUT" | grep -q "DRY-RUN: gh pr merge 5 --squash --match-head-commit $ISSUE_SHA" || bad "dry run must show the merge command: $OUT"
! merged_called && ! commented || bad "a dry run called gh pr merge or comment"
[ -d "$ISSUE_WT" ] && [ -d "$ROOT/issue-77" ] && [ -d "$ROOT/idbase-77" ] && [ -d "$TMP/scratch/rev-5" ] && [ -d "$TMP/clone/.git/work-issue-lock-77" ] \
  || bad "a dry run removed something"
git -C "$TMP/clone" show-ref --verify -q refs/heads/feature/77-demo || bad "a dry run deleted the branch"

# --- a dry run on an already merged PR works and says what cleanup it would do -------------------
jq '.state="MERGED"' "$FAKE/pr.json" > "$FAKE/t" && mv "$FAKE/t" "$FAKE/pr.json"
runm 5 --dry-run
[ "$RC" -eq 1 ] && echo "$OUT" | grep -q "would remove worktree: $ISSUE_WT" && echo "$OUT" | grep -q "would refuse" || bad "dry run on a MERGED PR: refusal plus cleanup plan expected (rc=$RC): $OUT"
[ -d "$ISSUE_WT" ] || bad "dry run on a MERGED PR removed the worktree"

# --- a real run ----------------------------------------------------------------------------------
ready
printf 'round summary\n' > "$TMP/comment.md"
runm 5 --comment "$TMP/comment.md"
[ "$RC" -eq 0 ] || bad "real run failed (rc=$RC): $OUT"
grep -q "^pr comment 5 --body-file $TMP/comment.md" "$FAKE/calls.log" || bad "comment not posted"
grep -q "^pr merge 5 --squash --match-head-commit $ISSUE_SHA\$" "$FAKE/calls.log" || bad "merge command wrong: $(grep '^pr merge' "$FAKE/calls.log")"
grep -q -- '--admin' "$FAKE/calls.log" && bad "--admin was passed"
grep -q -- '--delete-branch' "$FAKE/calls.log" && bad "--delete-branch was passed"
[ "$(grep -n '^pr comment' "$FAKE/calls.log" | cut -d: -f1)" -lt "$(grep -n '^pr merge' "$FAKE/calls.log" | cut -d: -f1)" ] || bad "comment must precede the merge"
[ ! -e "$ISSUE_WT" ] || bad "issue worktree still there"
[ ! -e "$TMP/scratch/rev-5" ] || bad "review worktree still there"
git -C "$TMP/clone" show-ref --verify -q refs/heads/feature/77-demo && bad "local branch still there"
git --git-dir="$TMP/origin.git" show-ref --verify -q refs/heads/feature/77-demo && bad "remote branch still there"
[ ! -e "$ROOT/issue-77" ] && [ ! -e "$ROOT/idbase-77" ] || bad "target dirs still there"
[ -f "$ROOT/issue-78/f" ] && [ -f "$ROOT/other/f" ] || bad "removed a target dir that is not this issue's"
[ ! -e "$TMP/clone/.git/work-issue-lock-77" ] || bad "lock dir still there"
echo "$OUT" | grep -q "MERGED PR #5 as 0123456789abcdef" || bad "merge commit not printed: $OUT"
git worktree list | grep -q "$TMP/clone " || bad "the main checkout is gone"

# --- run from inside the issue worktree (the likely place): cleanup still finishes ---------------
mkissue; ready
OUT=$(cd "$ISSUE_WT" && SCRATCH="$TMP/scratch" bash "$M" 5 2>&1); RC=$?
[ "$RC" -eq 0 ] && [ ! -e "$ISSUE_WT" ] && [ ! -e "$ROOT/issue-77" ] && [ ! -e "$TMP/clone/.git/work-issue-lock-77" ] \
  || bad "a run from inside the issue worktree must finish its cleanup (rc=$RC): $OUT"
git -C "$TMP/clone" show-ref --verify -q refs/heads/feature/77-demo && bad "from inside the worktree: local branch still there"
git --git-dir="$TMP/origin.git" show-ref --verify -q refs/heads/feature/77-demo && bad "from inside the worktree: remote branch still there"

# --- commits that were never pushed are never thrown away ---------------------------------------
mkissue; ready
git -C "$ISSUE_WT" commit -q --allow-empty -m "after the push"
runm 5
[ "$RC" -eq 0 ] && [ -d "$ISSUE_WT" ] && git -C "$TMP/clone" show-ref --verify -q refs/heads/feature/77-demo && [ -d "$ROOT/issue-77" ] \
  || bad "a branch with an unpushed commit must be kept with its worktree and target (rc=$RC): $OUT"
echo "$OUT" | grep -q "not in the merged head" || bad "the kept branch must be explained: $OUT"
[ -d "$TMP/clone/.git/work-issue-lock-77" ] || bad "the lock must be kept while unmerged work is kept"
git --git-dir="$TMP/origin.git" show-ref --verify -q refs/heads/feature/77-demo || bad "the remote branch must be kept too"

# --- remote work beyond the merged head is kept, even with a sibling ref that sorts first --------
mkissue; ready
EXTRA=$(git -C "$ISSUE_WT" commit-tree -p "$ISSUE_SHA" -m extra "$ISSUE_SHA^{tree}")
git -C "$ISSUE_WT" push -q origin "$EXTRA:refs/heads/feature/77-demo" "$ISSUE_SHA:refs/heads/a/feature/77-demo"
runm 5
git --git-dir="$TMP/origin.git" show-ref --verify -q refs/heads/feature/77-demo && [ -d "$ISSUE_WT" ] && [ -d "$ROOT/issue-77" ] \
  || bad "a remote branch with unmerged commits must be kept, sibling ref or not (rc=$RC): $OUT"
git --git-dir="$TMP/origin.git" update-ref -d refs/heads/a/feature/77-demo

# --- a long-lived feature/ branch with no issue number is never deleted --------------------------
mkissue
git -C "$ISSUE_WT" branch -q -m feature/77-demo feature/3d-engine 2>/dev/null
git -C "$ISSUE_WT" push -q origin feature/3d-engine
mkpr OPEN feature/0.8.0 feature/3d-engine "$ISSUE_SHA" "" MERGEABLE CLEAN "$OKCHECKS"
runm 5
[ "$RC" -eq 0 ] && [ -d "$ISSUE_WT" ] && git -C "$TMP/clone" show-ref --verify -q refs/heads/feature/3d-engine \
  && git --git-dir="$TMP/origin.git" show-ref --verify -q refs/heads/feature/3d-engine || bad "feature/3d-engine must survive (rc=$RC): $OUT"
git -C "$TMP/clone" worktree remove --force "$ISSUE_WT" 2>/dev/null; git -C "$TMP/clone" branch -q -D feature/3d-engine 2>/dev/null
git --git-dir="$TMP/origin.git" update-ref -d refs/heads/feature/3d-engine

# --- cleanup keeps a dirty worktree, its branch and its target ----------------------------------
mkissue; ready
printf 'dirty\n' > "$ISSUE_WT/untracked.txt"
runm 5
[ "$RC" -eq 0 ] && [ -d "$ISSUE_WT" ] && [ -d "$ROOT/issue-77" ] && git -C "$TMP/clone" show-ref --verify -q refs/heads/feature/77-demo \
  || bad "a dirty issue worktree must be kept with its branch and target (rc=$RC): $OUT"
echo "$OUT" | grep -q "KEPT worktree" || bad "the kept worktree must be reported"

# --- a symlink where the target dir should be is never followed or removed -----------------------
mkissue; ready
rm -rf "$ROOT/idbase-77"; mkdir -p "$TMP/precious"; : > "$TMP/precious/f"; ln -s "$TMP/precious" "$ROOT/idbase-77"
runm 5
[ -f "$TMP/precious/f" ] && [ -L "$ROOT/idbase-77" ] && echo "$OUT" | grep -q "it is a symlink" || bad "a symlinked idbase-N must be left alone: $OUT"

# --- --cleanup-only and --extra-worktree ---------------------------------------------------------
mkissue
git -C "$TMP/clone" worktree add -q --detach "$TMP/idbase77" origin/feature/0.8.0
git -C "$TMP/clone" worktree add -q --detach "$TMP/clone-issue-78" origin/feature/0.8.0
mkpr MERGED feature/0.8.0 feature/77-demo "$ISSUE_SHA" "Closes #77" MERGEABLE CLEAN "$OKCHECKS"
runm 5 --cleanup-only --extra-worktree "$TMP/idbase77" --extra-worktree "$TMP/clone-issue-78" --extra-worktree "$TMP/clone"
[ "$RC" -eq 0 ] || bad "--cleanup-only failed: $OUT"
[ ! -e "$TMP/idbase77" ] && [ ! -e "$ISSUE_WT" ] || bad "--cleanup-only must remove the named extra and the issue worktree"
[ -d "$TMP/clone-issue-78" ] && echo "$OUT" | grep -q "another issue's worktree" || bad "another issue's worktree must be kept: $OUT"
[ -d "$TMP/clone/.git" ] || bad "the main checkout was removed"
! merged_called || bad "--cleanup-only merged"
mkpr OPEN feature/0.8.0 feature/77-demo "$ISSUE_SHA" "Closes #77" MERGEABLE CLEAN "$OKCHECKS"
runm 5 --cleanup-only; [ "$RC" -ne 0 ] || bad "--cleanup-only on an OPEN PR must be refused"
git -C "$TMP/clone" worktree remove --force "$TMP/clone-issue-78" 2>/dev/null

# --- the script's own text: no --admin, one rm -rf family --------------------------------------
if grep -v '^[[:space:]]*#' "$M" | grep -q -- '--admin'; then bad "pr_merge.sh uses --admin"; fi
n=$(grep -v '^[[:space:]]*#' "$M" | grep -c 'rm -rf'); [ "$n" -le 3 ] || bad "pr_merge.sh has $n rm -rf lines: review each for the exact-path rule"
if grep -v '^[[:space:]]*#' "$M" | grep -Eq 'git (push|merge|checkout|reset)[^|]*\bmain\b'; then bad "pr_merge.sh names main in a git command"; fi

# --- pr_review_prep.sh ---------------------------------------------------------------------------
mkissue; mkdir -p "$TMP/scratch2"
ready
OUT=$(cd "$TMP/clone" && SCRATCH="$TMP/scratch2" bash "$P" 5 --no-build 2>&1); RC=$?
[ "$RC" -eq 0 ] || bad "prep failed: $OUT"
echo "$OUT" | grep -q "head sha:          $ISSUE_SHA" || bad "prep must print the head sha: $OUT"
echo "$OUT" | grep -q "review tier:       agent" || bad "a docs-only PR is tier agent: $OUT"
echo "$OUT" | grep -q "codeowners:        none" || bad "no owner paths expected: $OUT"
echo "$OUT" | grep -q "rev-5 (created)" && [ "$(git -C "$TMP/scratch2/rev-5" rev-parse HEAD)" = "$ISSUE_SHA" ] || bad "rev-5 must be created at the head"
echo "$OUT" | grep -q "issue worktree:    $ISSUE_WT" || bad "prep must find the issue worktree: $OUT"
echo "$OUT" | grep -q "head binary:       none (--no-build" || bad "--no-build must not build: $OUT"
OUT=$(cd "$TMP/clone" && SCRATCH="$TMP/scratch2" bash "$P" 5 --no-build 2>&1); echo "$OUT" | grep -q "rev-5 (reused)" || bad "a second run must reuse rev-5: $OUT"
# the head moves (a fix was pushed): rev-5 follows
git -C "$ISSUE_WT" commit -q --allow-empty -m "fix" && git -C "$ISSUE_WT" push -q origin feature/77-demo
NEW=$(git -C "$ISSUE_WT" rev-parse HEAD); git --git-dir="$TMP/origin.git" update-ref refs/pull/5/head "$NEW"
jq --arg s "$NEW" '.headRefOid=$s' "$FAKE/pr.json" > "$FAKE/t" && mv "$FAKE/t" "$FAKE/pr.json"
OUT=$(cd "$TMP/clone" && SCRATCH="$TMP/scratch2" bash "$P" 5 --no-build 2>&1)
[ "$(git -C "$TMP/scratch2/rev-5" rev-parse HEAD)" = "$NEW" ] && echo "$OUT" | grep -q "moved from" || bad "rev-5 must move to the new head: $OUT"
# an issue worktree that is not at the PR head is not built
OUT=$(cd "$TMP/clone" && git -C "$ISSUE_WT" reset -q --hard HEAD~1 && SCRATCH="$TMP/scratch2" bash "$P" 5 2>&1)
echo "$OUT" | grep -q "not the PR head: not built" || bad "a stale issue worktree must not be built: $OUT"
# owner and cross-family paths
mkpr OPEN feature/0.8.0 feature/90-owner "$OWNER_SHA" "Closes #90" MERGEABLE CLEAN "$OKCHECKS"
OUT=$(cd "$TMP/clone" && SCRATCH="$TMP/scratch2" bash "$P" 7 --no-build 2>&1)
echo "$OUT" | grep -q "codeowners:        CODEOWNERS paths below (informational" && echo "$OUT" | grep -q "SDLC.md" || bad "an owner path must be reported, as information: $OUT"
mkpr OPEN feature/0.8.0 feature/88-conflict "$CONFLICT_SHA" "Closes #88" MERGEABLE CLEAN "$OKCHECKS"
OUT=$(cd "$TMP/clone" && SCRATCH="$TMP/scratch2" bash "$P" 6 --no-build 2>&1)
echo "$OUT" | grep -q "review tier:       cross-family" || bad "a src/ PR is cross-family: $OUT"
OUT=$(cd "$TMP/clone" && env -u SCRATCH bash "$P" 6 --no-build 2>&1) && bad "prep without a scratch dir must refuse"
echo "$OUT" | grep -q "no scratch dir" || bad "prep without a scratch dir must say so: $OUT"
[ -n "$(command -v git)" ] && git -C "$TMP/clone" worktree prune

[ "$fail" -eq 0 ] && echo "test_pr_merge.sh: all passed" || echo "test_pr_merge.sh: $fail failed"
exit $((fail > 0))
