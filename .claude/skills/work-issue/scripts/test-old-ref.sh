#!/bin/bash
# test-old-ref.sh -- check how test-claim.sh picks its compatibility baseline, OLD_REF (#1590).
#   bash .claude/skills/work-issue/scripts/test-old-ref.sh
#
# OLD_REF defaults to empty, so a repo that copied the skill skips the compatibility tests with a
# message instead of looking for another repo's commit. A ref this repo lacks also skips. Each case
# runs test-claim.sh with one trial per race (about 20 s); only the compatibility line is checked.
# PROBE_REF=<sha> (pscat: 6a4cd71) also checks that a ref this repo has runs the compatibility tests.

HERE="$(cd "$(dirname "$0")" && pwd)"
fail=0
run() { env "$@" FRESH_TRIALS=1 STALE_TRIALS=1 MIXED_TRIALS=1 bash "$HERE/test-claim.sh" 2>&1; }
check() { # <label> <expected substring> <output>
  if printf '%s' "$3" | grep -qF -- "$2"; then echo "ok:   $1"; else echo "FAIL: $1 (no \"$2\")"; fail=1; fi
}

out=$(run -u OLD_REF)
check "OLD_REF unset skips" "compatibility tests:   skipped (OLD_REF unset" "$out"
out=$(run OLD_REF=0000000000000000000000000000000000000000)
check "OLD_REF missing skips" "compatibility tests:   skipped (no 0000000000000000000000000000000000000000 in this repo)" "$out"
if [ -n "$PROBE_REF" ]; then
  out=$(run OLD_REF="$PROBE_REF")
  check "OLD_REF=$PROBE_REF runs them" "old-format stale lock:" "$out"
fi
[ "$fail" -eq 0 ] && echo "test-old-ref.sh: all passed"
exit "$fail"
