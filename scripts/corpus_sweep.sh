#!/usr/bin/env bash
# The real-world corpus sweep and its pass rate (issue #1280).
#
# Usage: scripts/corpus_sweep.sh [--table]
#
# Runs tests/corpus.rs's `corpus_sweep_matches_ghostscript` in report mode
# (PSCAT_CORPUS_REPORT: it writes what each file did and asserts nothing) over
# tests/data/corpus_sweep.tsv, fetching the files that are not checked in from
# their pinned URLs into the gitignored tests/corpus/sweep/ (a file whose
# sha256 is not the pinned one stops the run). Then prints the pass rate, the
# count of each class and every file whose class is not the manifest's, so a
# changed interpreter or a new gs shows what moved. `--table` adds a Markdown
# row per file, for notes/1280-corpus-sweep.md.
#
# Needs gs on PATH and curl for the fetched files; offline, those files are
# skipped and the rate is over what ran. The engine is the Rust test: this
# script only runs it and reads its report.
set -eu
cd "$(dirname "$0")/.."
table=0
[ "${1:-}" = "--table" ] && table=1
report="$(mktemp "${TMPDIR:-/tmp}/corpus-sweep.XXXXXX")"
trap 'rm -f "$report"' EXIT
PSCAT_REQUIRE_GS=1 PSCAT_CORPUS_REPORT="$report" \
  cargo test --profile ci --test corpus corpus_sweep_matches_ghostscript -- --nocapture >&2
awk -F'\t' -v table="$table" '
  { n++; c[$2]++; if ($2 != "noref") { counted++; if ($2 == "pass") passed++ }
    if ($2 != $3) moved = moved sprintf("  %s: %s (manifest says %s) %s\n", $1, $2, $3, $4)
    if (table) rows = rows sprintf("| %s | %s | %s |\n", $1, $2, $4) }
  END {
    printf "sweep: %d/%d pass (%.0f%%); %d files, %d with no gs reference\n",
      passed, counted, counted ? 100 * passed / counted : 0, n, c["noref"]
    printf "classes: pass %d, differs %d, error %d, timeout %d, noref %d\n",
      c["pass"], c["differs"], c["error"], c["timeout"], c["noref"]
    if (moved != "") printf "moved from the manifest:\n%s", moved; else print "nothing moved from the manifest"
    if (table) printf "\n| file | class | detail |\n|---|---|---|\n%s", rows
  }' "$report"
