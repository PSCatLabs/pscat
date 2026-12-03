#!/usr/bin/env bash
# capi_smoke.sh -- build pscat's C library (the `capi` feature, #1562) as a
# static library, compile tests/c/capi_smoke.c against include/pscat.h and
# run it.
#
#   ./scripts/capi_smoke.sh            # release build
#   PROFILE=ci ./scripts/capi_smoke.sh # any cargo profile
#
# It prints the link line, which is what a C host needs too: the static
# library plus the system libraries rustc lists (`native-static-libs`).
# The crate stays an rlib for everyone else (#565), so the staticlib is
# asked for here only, as scripts/build_wasm.sh asks for its cdylib.
set -euo pipefail
ROOT=$(cd "$(dirname "$0")/.." && pwd)
PROFILE=${PROFILE:-release}
CC=${CC:-cc}

TARGET_DIR=$(cargo metadata --format-version 1 --no-deps --manifest-path "$ROOT/Cargo.toml" \
  | python3 -c 'import json, sys; print(json.load(sys.stdin)["target_directory"])')

# `--print native-static-libs` writes the system libraries to stderr as a
# note; keep the whole log so a build failure is shown in full.
LOG=$(mktemp "${TMPDIR:-/tmp}/pscat-capi-build.XXXXXX")
OUT=$(mktemp -d "${TMPDIR:-/tmp}/pscat-capi-smoke.XXXXXX")
trap 'rm -rf "$LOG" "$OUT"' EXIT
# `--color never`: CI sets CARGO_TERM_COLOR=always, and the colour codes
# would end up glued to the last library name.
if ! cargo rustc --color never --lib --profile "$PROFILE" --no-default-features --features capi \
  --crate-type staticlib --manifest-path "$ROOT/Cargo.toml" \
  -- --print native-static-libs 2>"$LOG"; then
  cat "$LOG" >&2
  exit 1
fi
NATIVE=$(sed -n 's/.*native-static-libs: //p' "$LOG" | tail -1 | sed $'s/\x1b\\[[0-9;]*m//g')
# A no-op rebuild prints no note; the libraries do not change between builds
# of one target, so fall back to the usual set for this platform.
if [[ -z "$NATIVE" ]]; then
  case "$(uname -s)" in
    Darwin) NATIVE="-liconv -lSystem -lc -lm" ;;
    *) NATIVE="-lgcc_s -lutil -lrt -lpthread -lm -ldl -lc" ;;
  esac
fi
LIB="$TARGET_DIR/$PROFILE/libpscat.a"
[[ -f "$LIB" ]] || { echo "capi_smoke: no $LIB" >&2; exit 1; }
ls -lh "$LIB"

set -x
# shellcheck disable=SC2086 # NATIVE is a list of flags
"$CC" -std=c99 -Wall -Wextra -Werror -I"$ROOT/include" \
  "$ROOT/tests/c/capi_smoke.c" "$LIB" $NATIVE -o "$OUT/capi_smoke"
"$OUT/capi_smoke"
