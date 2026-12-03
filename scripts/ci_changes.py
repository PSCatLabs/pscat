#!/usr/bin/env python3
"""Which CI jobs a change needs (issue #1691): the `changes` job of ci.yml.

    python3 scripts/ci_changes.py --event pull_request --base SHA [--head REF]
    python3 scripts/ci_changes.py --event push
    python3 scripts/ci_changes.py --files LIST          # LIST: one path per line, `-` = stdin
    ... [--github-output PATH] [--summary PATH] [--json]

Every changed path falls in one or more areas (AREA_RULES, first match wins;
MACOS_PATHS adds `macos` on top of `rust`). The areas pick a lane:

    full        a CI or tooling change, or a path no rule names: every PR job
    rust        Rust (src/, tests/, Cargo.*, ...): the Rust tests on Linux and
                Windows, the lints, no macOS unless a macOS path changed
    postscript  only PostScript the repo ships (lib/, gallery/, examples/, ...):
                build, then the PostScript-class tests (tests/test_classes.txt)
                and the self-checks on Linux; no Rust unit tests, no macOS
    docs        only docs/ and notes/ (as SDLC.md's light gate): the lints

A push (to main or release-*) and any event other than pull_request runs
everything on every platform. So does a diff that fails or lists no file:
the classifier fails closed, never open.

Outputs (key=value, for $GITHUB_OUTPUT): lane, rust, postscript_only, macos,
macos_clean_install, and the JSON OS lists clean_install_os, cross_platform_os,
crate_os, capi_os that the matrix jobs read with fromJSON.
"""

import argparse
import fnmatch
import json
import subprocess
import sys

UBUNTU, MACOS, WINDOWS = "ubuntu-latest", "macos-latest", "windows-latest"

# (pattern, area). `dir/**` is a prefix; a pattern with `*` matches within
# one path level (`*.md` is a root file); anything else is an exact path.
AREA_RULES = [
    # CI and release tooling: everything. The scripts are the ones ci.yml's
    # lane-gated jobs run, the classifier and its manifest checker, and the
    # release and review tooling; other scripts are Rust-lane tools.
    (".github/**", "full"),
    ("scripts/ci_*", "full"),
    ("scripts/check_test_classes.py", "full"),
    ("scripts/gh_comment_upsert.sh", "full"),
    ("scripts/gs_parity_summary.sh", "full"),
    ("scripts/clean_install_test.sh", "full"),
    ("scripts/check_package.sh", "full"),
    ("scripts/capi_smoke.sh", "full"),
    ("scripts/selftest.sh", "full"),
    ("scripts/release*", "full"),
    ("scripts/package_release.sh", "full"),
    ("scripts/build_*", "full"),
    ("scripts/check_workflows.py", "full"),
    ("scripts/review_tier.py", "full"),
    ("scripts/codeowners_check.py", "full"),
    ("scripts/pages_guard.py", "full"),
    ("scripts/**", "rust"),
    (".cargo/**", "full"),
    ("rust-toolchain", "full"),
    ("rust-toolchain.toml", "full"),
    # PostScript the repo ships, and the text the PostScript-class tests read.
    ("lib/**", "postscript"),
    ("gallery/**", "postscript"),
    ("examples/**", "postscript"),
    ("selftest/**", "postscript"),
    ("art/**", "postscript"),
    ("site/**", "postscript"),
    ("skills", "postscript"),
    ("skills/**", "postscript"),
    ("plugin/skills/**", "postscript"),
    ("docs/guides/**", "postscript"),
    ("docs/functional-postscript/**", "postscript"),
    ("docs/brand/**", "postscript"),
    (".claude/**", "postscript"),
    ("THIRD_PARTY_NOTICES.md", "rust"),  # packaging, not prose
    ("*.md", "postscript"),  # README.md is read by tests/skill_blocks.rs
    # Documentation no test reads (SDLC.md light_gate: docs/*, notes/*,
    # minus docs/guides/* and docs/dev/work-issue/*; the light gate leaves the
    # work-issue references out, so they keep the full run here too).
    ("docs/dev/work-issue/**", "full"),
    ("docs/**", "docs"),
    ("notes/**", "docs"),
    (".gitignore", "docs"),
    (".serena/**", "docs"),
    # Rust, and what the Rust build embeds or packages.
    ("src/**", "rust"),
    ("tests/**", "rust"),
    ("benches/**", "rust"),
    ("build.rs", "rust"),
    ("Cargo.toml", "rust"),
    ("Cargo.lock", "rust"),
    ("fonts/**", "rust"),
    ("include/**", "rust"),
    ("fuzz/**", "rust"),
    ("npm/**", "rust"),
    ("web/**", "rust"),
    ("plugin/**", "rust"),
    ("plugin-chatgpt/**", "rust"),
    (".claude-plugin/**", "rust"),
    (".agents/**", "rust"),
    ("server.json", "rust"),
    ("deny.toml", "rust"),
    ("clippy.toml", "rust"),
    ("cliff.toml", "rust"),
    ("about.toml", "rust"),
    ("about.hbs", "rust"),
    ("LICENSE*", "rust"),
    ("licenses/**", "rust"),
    (".gitattributes", "rust"),
]

# Code that behaves differently on macOS (issue #1691's search, 2026-12-03):
# a change here also runs the small macOS job. The ~100 `cfg(unix)` sites are
# shared with Linux, which covers them.
MACOS_PATHS = [
    "src/timed_write.rs",  # FIFO handling (#1646)
    "src/paths.rs",  # the macOS data directory
    "src/window.rs",  # the `window` feature (winit/softbuffer)
    "src/window_stub.rs",
    "src/kernel/gpu.rs",  # the `gpu` feature (wgpu -> Metal)
    "src/kernel/mod.rs",  # cfg(feature = "gpu")
    "src/kernel/ir.rs",
    "src/mcp_server.rs",
    "src/subcmd/lib_pkg.rs",
    "tests/lib_pkg.rs",
    "tests/stdout_deadline.rs",  # pipe capacity (#1646)
    "tests/stdout_owner.rs",
    "tests/gs_helper.rs",
    "tests/gpu_preview.rs",
    "tests/common/**",  # the pipe helpers
    "build.rs",
    "Cargo.toml",  # dependency and feature changes
    "Cargo.lock",
]


def matches(pattern, path):
    if pattern.endswith("/**"):
        return path.startswith(pattern[:-2])
    if "*" in pattern:
        return path.count("/") == pattern.count("/") and fnmatch.fnmatchcase(path, pattern)
    return path == pattern


def areas_of(path):
    """The set of areas one path touches. An unnamed path is `full`."""
    area = next((a for p, a in AREA_RULES if matches(p, path)), "full")
    out = {area}
    if any(matches(p, path) for p in MACOS_PATHS):
        out.add("macos")
    return out


def decide(paths, event):
    """The outputs for these changed paths on this event."""
    reasons = {}
    if event != "pull_request":
        lane, macos = "full", False
        reasons["(event)"] = f"{event}: every job on every platform"
    elif not paths:
        lane, macos = "full", True
        reasons["(diff)"] = "no changed file listed: run everything"
    else:
        areas = set()
        for p in paths:
            a = areas_of(p)
            reasons[p] = ",".join(sorted(a))
            areas |= a
        if "full" in areas:
            lane = "full"
        elif areas & {"rust", "macos"}:
            lane = "rust"
        elif "postscript" in areas:
            lane = "postscript"
        else:
            lane = "docs"
        macos = lane == "full" or "macos" in areas

    push = event != "pull_request"
    if push:
        clean_install = [UBUNTU, MACOS, WINDOWS]
        cross_platform = [MACOS, WINDOWS]  # Linux: the `test` job
        crate = [UBUNTU, MACOS, WINDOWS]
        capi = [UBUNTU, MACOS]
    else:
        # A `full` PR keeps clean-install's macOS leg, so the PR that changes
        # CI still reports every context the old branch protection requires.
        clean_install = {
            "full": [UBUNTU, MACOS, WINDOWS],
            "rust": [UBUNTU, WINDOWS],
            "postscript": [UBUNTU],
            "docs": [],
        }[lane]
        rusty = lane in ("full", "rust")
        cross_platform = [WINDOWS] if rusty else []
        crate = [UBUNTU, WINDOWS] if rusty else []
        capi = [UBUNTU] if rusty else []
    out = {
        "lane": lane,
        "rust": lane in ("full", "rust"),
        "postscript_only": lane == "postscript",
        "macos": macos and not push,
        "macos_clean_install": macos and not push and MACOS not in clean_install,
        "clean_install_os": clean_install,
        "cross_platform_os": cross_platform,
        "crate_os": crate,
        "capi_os": capi,
    }
    return out, reasons


def changed_files(base, head):
    """Paths changed between the merge base of BASE and HEAD, both sides of a rename."""
    r = subprocess.run(
        ["git", "diff", "--name-only", "--no-renames", f"{base}...{head}"],
        capture_output=True,
        text=True,
    )
    if r.returncode != 0:
        print(f"ci_changes: git diff failed ({r.stderr.strip()}); running everything", file=sys.stderr)
        return None
    return [l for l in r.stdout.splitlines() if l]


def as_output(value):
    if isinstance(value, bool):
        return "true" if value else "false"
    if isinstance(value, list):
        return json.dumps(value, separators=(",", ":"))
    return str(value)


def summary(out, reasons):
    lines = [f"### Changed areas: lane `{out['lane']}`", ""]
    lines.append("| output | value |")
    lines.append("|---|---|")
    for k, v in out.items():
        lines.append(f"| {k} | `{as_output(v)}` |")
    lines += ["", "<details><summary>Paths and their areas</summary>", ""]
    for p, a in sorted(reasons.items()):
        lines.append(f"- `{p}`: {a}")
    lines += ["", "</details>", ""]
    return "\n".join(lines)


def main(argv=None):
    ap = argparse.ArgumentParser(description=__doc__.split("\n", 1)[0])
    ap.add_argument("--event", default="pull_request")
    ap.add_argument("--base")
    ap.add_argument("--head", default="HEAD")
    ap.add_argument("--files", help="file with one changed path per line; - for stdin")
    ap.add_argument("--github-output")
    ap.add_argument("--summary")
    ap.add_argument("--json", action="store_true")
    args = ap.parse_args(argv)

    paths = []
    if args.event == "pull_request":
        if args.files:
            fh = sys.stdin if args.files == "-" else open(args.files, encoding="utf-8")
            paths = [l.strip() for l in fh if l.strip()]
        elif args.base:
            paths = changed_files(args.base, args.head) or []
        else:
            print("ci_changes: a pull_request needs --base or --files; running everything", file=sys.stderr)

    out, reasons = decide(paths, args.event)
    if args.github_output:
        with open(args.github_output, "a", encoding="utf-8") as f:
            for k, v in out.items():
                f.write(f"{k}={as_output(v)}\n")
    if args.summary:
        with open(args.summary, "a", encoding="utf-8") as f:
            f.write(summary(out, reasons))
    if args.json:
        print(json.dumps(out))
    elif not args.github_output:
        for k, v in out.items():
            print(f"{k}={as_output(v)}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
