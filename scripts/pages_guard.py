#!/usr/bin/env python3
"""Decide whether the pages workflow may deploy the site (#1627).

    git ls-remote --tags --refs origin 'v*' \
      | python3 scripts/pages_guard.py --event push --ref v0.8.0

The site must match the newest stable release. A patch tag on an older line
(`v0.9.1` on `release-0.9` after `v0.10.0` shipped) would otherwise deploy
the older site over the newer one. The pushed tag deploys only when it is
greater than or equal to every stable `vX.Y.Z` tag in the list on stdin
(blank lines, `<sha><TAB>refs/tags/<tag>` lines and bare tag names are all
read). Release candidates and other tags never count and never deploy.
Versions compare as numbers, so v0.10.0 beats v0.9.1.

`--event workflow_dispatch` always deploys: it is the manual override, for a
site-only fix between releases or a deliberate redeploy of an older tag.

Prints `deploy=true` or `deploy=false` (the lines GitHub Actions reads from
$GITHUB_OUTPUT) plus a reason on stderr. Exit 2 on a `push` whose ref is not
a stable release tag or whose tag list is empty: failing closed beats a
silent rollback.
"""

import argparse
import re
import sys

STABLE_RE = re.compile(r"^v(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)$")


def parse_stable(tag):
    """(major, minor, patch) for a stable release tag, else None."""
    m = STABLE_RE.match(tag)
    return tuple(int(x) for x in m.groups()) if m else None


def tag_names(text):
    """Tag names from `git ls-remote --tags` output or one name per line."""
    names = []
    for line in text.splitlines():
        line = line.strip()
        if not line:
            continue
        ref = line.split()[-1]
        if ref.startswith("refs/tags/"):
            ref = ref[len("refs/tags/"):]
        if ref.endswith("^{}"):  # a peeled annotated tag: same name again
            ref = ref[:-3]
        names.append(ref)
    return names


def decide(event, ref, tags):
    """(deploy, reason). Raises ValueError on a push that cannot be judged."""
    if event == "workflow_dispatch":
        return True, "workflow_dispatch is the manual override"
    if event != "push":
        raise ValueError(f"unsupported event {event!r}")
    this = parse_stable(ref)
    if this is None:
        raise ValueError(f"{ref!r} is not a stable vX.Y.Z tag")
    versions = [v for v in map(parse_stable, tags) if v is not None]
    if not versions:
        raise ValueError("no stable release tags listed: cannot compare")
    newest = max(max(versions), this)
    if this >= newest:
        return True, f"{ref} is the highest stable tag"
    top = "v%d.%d.%d" % newest
    return False, f"{ref} is older than {top}: not deploying, the site stays on {top}"


def main(argv=None, stdin=None):
    ap = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    ap.add_argument("--event", required=True, help="push or workflow_dispatch")
    ap.add_argument("--ref", default="", help="the pushed tag (GITHUB_REF_NAME)")
    args = ap.parse_args(argv)
    tags = []
    if args.event == "push":
        tags = tag_names((stdin or sys.stdin).read())
    try:
        deploy, reason = decide(args.event, args.ref, tags)
    except ValueError as e:
        print(f"pages_guard: {e}", file=sys.stderr)
        return 2
    print(f"pages_guard: {reason}", file=sys.stderr)
    print("deploy=" + ("true" if deploy else "false"))
    return 0


if __name__ == "__main__":
    sys.exit(main())
