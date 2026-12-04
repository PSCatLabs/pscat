#!/usr/bin/env bash
# build_npm.sh — assemble the npm package in npm/ (#566) and, with --pack,
# `npm pack` it and check the tarball.
#
#   ./scripts/build_npm.sh                         # build npm/ in place (tests run against it)
#   ./scripts/build_npm.sh --pack DIR              # also write DIR/pscat-X.Y.Z.tgz and check it
#   ./scripts/build_npm.sh --notices FILE --pack DIR   # reuse a THIRD_PARTY_LICENSES.html
#   ./scripts/build_npm.sh --no-notices            # skip cargo-about (not with --pack)
#
# The wasm comes from scripts/build_wasm.sh, the same build as the site's
# playground, and the low-level wrapper is web/pscat.js (copied in as
# core.js; scripts/build_npm_global.mjs turns both into pscat.global.js, the
# classic-script build for a plain <script> tag, #1025). Licence files are
# copied from the repository root, and the dependency notices are
# cargo-about's (the same command as the release workflow's), so the package carries the same terms as the crate and the
# binaries. The release workflow's `verify` job runs this with --pack into
# release-inputs/, and the npm stage of scripts/release_stages.py publishes
# that exact tarball.
#
# Checks with --pack: package.json's version is Cargo.toml's (lockstep), the
# tarball holds exactly the expected files, and it fits the size budget.
set -euo pipefail
ROOT=$(cd "$(dirname "$0")/.." && pwd)
NPM="$ROOT/npm"

# Size budget (bytes). Measured for 0.6.0: tarball ~3.4 MB, unpacked ~7.9 MB,
# almost all of it the embedded Liberation fonts (4.2 MB) and lib/ (2.6 MB).
# #757 compiled in the rest of the standard 35 (TeX Gyre and URW, 3.4 MB of
# CFF fonts): tarball ~5.3 MB, unpacked ~11.4 MB.
# #1325 (mesh shadings, all four types) grew the wasm by code alone, not by
# anything embedded, and took the unpacked size about 21 KB past 13 MiB.
# The unpacked cap is now 13.5 MiB.
# #1425 compiled in the Twemoji colour emoji face (1.47 MB): measured
# tarball 5,952,081 -> 6,716,026 bytes, unpacked 13,667,989 -> 15,218,105.
# The caps are now 7 MiB and 15.5 MiB (an owner decision on that PR).
# 0.8.0 and early 0.9.0 grew the wasm by code alone (composite fonts, DeviceN,
# encodings, the encode filters, host files, about 25,000 lines of Rust):
# #1711 took the unpacked size to 16,260,198 bytes with nothing new embedded.
# The unpacked cap went to 20 MiB (an owner decision, 2026-12-03) until a
# pruned build landed.
# #1715 made the package the `slim` build (docs/dev/SLIM_BUILD.md: library
# comments, three filters and the wasm name section left out): measured
# tarball 7,078,802 -> 6,584,467 bytes, unpacked 16,348,456 -> 14,787,335.
# The unpacked cap is now 16 MiB, about 2 MB of headroom.
# A breach means something new got embedded or the code grew a lot; decide on
# purpose, then raise it.
MAX_TARBALL=$((7 * 1024 * 1024))
MAX_UNPACKED=$((16 * 1024 * 1024))

NOTICES=""
NO_NOTICES=0
PACK_DIR=""
while [[ $# -gt 0 ]]; do
  case "$1" in
    --notices) NOTICES="$2"; shift 2 ;;
    --no-notices) NO_NOTICES=1; shift ;;
    --pack) PACK_DIR="$2"; shift 2 ;;
    -h|--help) sed -n '2,22p' "$0"; exit 0 ;;
    *) echo "build_npm.sh: unknown argument $1" >&2; exit 2 ;;
  esac
done
if [[ -n "$PACK_DIR" && $NO_NOTICES -eq 1 ]]; then
  echo "build_npm.sh: --pack needs the dependency notices; drop --no-notices" >&2
  exit 2
fi

CARGO_VERSION=$(python3 -c 'import sys; sys.path.insert(0, sys.argv[1]); import release_stages as r; print(r.cargo_version())' "$ROOT/scripts")
NPM_VERSION=$(python3 -c 'import json, sys; print(json.load(open(sys.argv[1]))["version"])' "$NPM/package.json")
if [[ "$CARGO_VERSION" != "$NPM_VERSION" ]]; then
  echo "build_npm.sh: npm/package.json is $NPM_VERSION, Cargo.toml is $CARGO_VERSION (they move in lockstep: scripts/release_stages.py bump-manifests)" >&2
  exit 1
fi

"$ROOT/scripts/build_wasm.sh"
# Atomic, like build_wasm.sh: the temp file sits in npm/ (dotted, no `.wasm`
# suffix) and is renamed into place; the trap removes it if the copy fails.
NPM_WASM_TMP=""
trap 'if [[ -n "$NPM_WASM_TMP" ]]; then rm -f "$NPM_WASM_TMP"; fi' EXIT
NPM_WASM_TMP=$(mktemp "$NPM/.pscat.wasm.XXXXXX")
cp "$ROOT/web/pscat.wasm" "$NPM_WASM_TMP"
chmod a+r "$NPM_WASM_TMP"
mv -f "$NPM_WASM_TMP" "$NPM/pscat.wasm"
NPM_WASM_TMP=""
cp "$ROOT/web/pscat.js" "$NPM/core.js"
# The classic-script build (#1025): the same sources as one script, no modules.
node "$ROOT/scripts/build_npm_global.mjs" "$NPM/pscat.global.js"
mkdir -p "$NPM/fonts" "$NPM/licenses"
cp "$ROOT/LICENSE-MIT" "$ROOT/LICENSE-APACHE" "$ROOT/LICENSE-OFL" "$ROOT/THIRD_PARTY_NOTICES.md" "$NPM/"
cp "$ROOT/fonts/LICENSE" "$NPM/fonts/LICENSE"
# The compiled-in TeX Gyre and URW faces' licence files (#757) and the
# Twemoji colour emoji's (#1425), the same set scripts/package_release.sh
# bundles.
rm -rf "$NPM/fonts/base35" "$NPM/fonts/emoji"
for f in "$ROOT"/fonts/base35/*/GUST-FONT-LICENSE.txt "$ROOT"/fonts/base35/URW-symbols/{LICENSE.md,LICENSE.OFL,PROVENANCE.md} "$ROOT"/fonts/emoji/{LICENSE.md,PROVENANCE.md}; do
  rel=${f#"$ROOT/"}
  mkdir -p "$NPM/$(dirname "$rel")"
  cp "$f" "$NPM/$rel"
done
cp "$ROOT/licenses/assets.json" "$NPM/licenses/assets.json"

if [[ -n "$NOTICES" ]]; then
  cp "$NOTICES" "$NPM/THIRD_PARTY_LICENSES.html"
elif [[ $NO_NOTICES -eq 0 ]]; then
  command -v cargo-about >/dev/null || {
    echo "build_npm.sh: cargo-about is not installed (cargo install cargo-about), or pass --notices FILE / --no-notices" >&2
    exit 1
  }
  (cd "$ROOT" && cargo about generate --locked --all-features --fail about.hbs -o "$NPM/THIRD_PARTY_LICENSES.html")
fi

[[ -n "$PACK_DIR" ]] || exit 0

mkdir -p "$PACK_DIR"
PACK_DIR=$(cd "$PACK_DIR" && pwd)
PACK_JSON=$(cd "$NPM" && npm pack --json --pack-destination "$PACK_DIR")
python3 - "$PACK_JSON" "$PACK_DIR" "$MAX_TARBALL" "$MAX_UNPACKED" "$ROOT" <<'EOF'
import glob, json, os, sys
info = json.loads(sys.argv[1])[0]
pack_dir, max_tar, max_unpacked = sys.argv[2], int(sys.argv[3]), int(sys.argv[4])
root = sys.argv[5]
base35 = {
    os.path.relpath(p, root)
    for p in glob.glob(os.path.join(root, "fonts/base35/*/GUST-FONT-LICENSE.txt"))
} | {f"fonts/base35/URW-symbols/{n}" for n in ("LICENSE.md", "LICENSE.OFL", "PROVENANCE.md")} \
  | {f"fonts/emoji/{n}" for n in ("LICENSE.md", "PROVENANCE.md")}
expected = {
    "package.json", "README.md", "index.js", "node.js", "renderer.js", "core.js", "index.d.ts",
    "global.d.ts", "pscat.global.js", "pscat.wasm", "LICENSE-MIT", "LICENSE-APACHE", "LICENSE-OFL", "fonts/LICENSE",
    "THIRD_PARTY_NOTICES.md", "THIRD_PARTY_LICENSES.html", "licenses/assets.json",
} | base35
got = {f["path"] for f in info["files"]}
problems = []
if got - expected:
    problems.append(f"unexpected files in the tarball: {sorted(got - expected)}")
if expected - got:
    problems.append(f"missing from the tarball: {sorted(expected - got)}")
tarball = os.path.join(pack_dir, info["filename"])
size = os.path.getsize(tarball)
if size > max_tar:
    problems.append(f"tarball is {size} bytes, over the {max_tar} budget")
if info["unpackedSize"] > max_unpacked:
    problems.append(f"unpacked size is {info['unpackedSize']} bytes, over the {max_unpacked} budget")
print(f"{tarball}: {size} bytes packed, {info['unpackedSize']} unpacked, {len(got)} files")
print(f"integrity {info['integrity']}")
if problems:
    for p in problems:
        print(f"build_npm.sh: {p}", file=sys.stderr)
    sys.exit(1)
EOF
