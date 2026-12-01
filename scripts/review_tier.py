#!/usr/bin/env python3
"""Which independent review does this PR need, and when?

SDLC.md's `independent_review` block says it:

- `cross_family_paths`: the paths where a bug costs the most (engine and
  library code, the npm runtime and its build, dependencies, the files that
  decide what runs on users' machines, the release scripts and workflows, and
  every `.github/CODEOWNERS` path). A PR that touches one gets a cross-family
  review (Codex).
- `all_paths` (#1590): `true` sends every PR to the cross-family review, as if
  every path were listed; `cross_family_paths` may then be left out.
- `codex_timing` (#1547): when that review happens. `before-merge` (the
  default when absent) and `wave-batch` review before the merge.
  `after-merge` lets most cross-family PRs merge on green CI and the agent
  review; a daily batched Codex review covers the new commits on main.
- `pre_merge_paths`: the paths that still get Codex BEFORE the merge under
  `after-merge`, because a bug there is costly even for a day (the sandbox and
  file access, the limits code, the MCP server, the release workflows and
  scripts, dependencies, and this policy machinery itself).
- `pre_merge_diff_regex` (optional, a JSON string): a regular expression
  matched against the diff's added and removed lines. A hit is pre-merge too,
  wherever the file is (the limits calls `check_alloc`, `charge_*` and
  `poll_limits` are spread across many files).

The work-issue skill runs this script instead of eyeballing globs:

    python3 scripts/review_tier.py --base origin/main   # PR vs main
    python3 scripts/review_tier.py path/a path/b        # explicit paths (no diff regex)
    python3 scripts/review_tier.py --check-paths        # entries exist

The first line it prints is the answer; each matching path follows, indented:

    cross-family   Codex reviews BEFORE the merge.
    after-merge    The agent review before the merge; the daily Codex batch
                   reviews it after the merge (codex_timing: after-merge only).
    agent          The agent review only.

Exit status 0 for any answer, 1 when `--check-paths` finds an entry that
matches no tracked file, 2 on a usage, git or parse error. It fails closed:
when no copy of SDLC.md yields a list, that is exit 2, never `agent`, and a
caller that does not know an answer treats it as `cross-family`.

The settings are read from BOTH the base's SDLC.md and the working tree's copy
(found from the repository root, whatever the current directory). Paths match
if either copy lists them, and the stricter timing wins (`before-merge` beats
`wave-batch` beats `after-merge`), so a PR cannot lower its own tier by
editing SDLC.md. This script and codeowners_check.py are themselves listed, so
a PR cannot lower its tier by editing them either. Patterns use CODEOWNERS
syntax (`scripts/codeowners_check.py`).
"""
import json
import os
import re
import subprocess
import sys

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from codeowners_check import changed_files, git, to_regex  # noqa: E402

SDLC = "SDLC.md"
BLOCK = "independent_review:"
KEY = "cross_family_paths:"
ALL_KEY = "all_paths:"
EVERY_PATH = "**"  # the pattern all_paths stands for: it matches every path
PRE_KEY = "pre_merge_paths:"
REGEX_KEY = "pre_merge_diff_regex:"
TIMING_KEY = "codex_timing:"
TIMINGS = ("before-merge", "wave-batch", "after-merge")  # strictest first


def _block_lines(text):
    """The `independent_review` block's direct `key: value` lines as (key, rest),
    and whether the block exists."""
    lines = text.lstrip("﻿").splitlines()
    if not lines or lines[0].strip() != "---":
        return [], False
    in_block = seen_block = False
    found = []
    for line in lines[1:]:
        if line.strip() == "---":
            break
        if not line.strip() or line.lstrip().startswith("#"):
            continue  # blank lines and comments never end a block
        if not line.startswith(" "):
            in_block = line.split("#", 1)[0].replace(" ", "") == BLOCK
            seen_block |= in_block
            continue
        if in_block and line.startswith("  ") and not line.startswith("   "):
            key, sep, rest = line.strip().partition(":")
            if sep:
                found.append((key + ":", rest.strip()))
    return found, seen_block


def _json_value(key, rest):
    try:
        value, end = json.JSONDecoder().raw_decode(rest)
    except json.JSONDecodeError as e:
        raise ValueError(f"{SDLC}: {key} is not JSON ({e})") from e
    tail = rest[end:].strip()
    if tail and not tail.startswith("#"):
        raise ValueError(f"{SDLC}: unexpected text after {key} value: {tail}")
    return value


def _list(text, key, required):
    """The one-line JSON list `key` inside `independent_review`. None when the
    block (or, unless required, the key) is absent; ValueError when it is
    there but unusable, so a typo fails closed."""
    found, seen = _block_lines(text)
    if not seen:
        return None
    for k, rest in found:
        if k == key:
            value = _json_value(key, rest)
            if not isinstance(value, list) or not value \
                    or not all(isinstance(p, str) and p for p in value):
                raise ValueError(f"{SDLC}: {key} must be a non-empty list of strings")
            return value
    if required:
        raise ValueError(f"{SDLC}: independent_review has no {key} line")
    return None


def all_paths(text):
    """`independent_review.all_paths`: True, or False when absent. Anything but
    `true`/`false` is a ValueError, so a typo fails closed."""
    found, _ = _block_lines(text)
    for k, rest in found:
        if k == ALL_KEY:
            value = rest.split("#", 1)[0].strip().lower()
            if value not in ("true", "false"):
                raise ValueError(f"{SDLC}: {ALL_KEY} must be true or false (got {value!r})")
            return value == "true"
    return False


def patterns(text):
    """The `independent_review.cross_family_paths` list from SDLC.md's text.

    Returns None when the frontmatter has no `independent_review` block. Raises
    ValueError when the block is there but has no usable list. The list is one
    line, a JSON array of strings (a trailing `# comment` is allowed), so no
    YAML parser is needed. With `all_paths: true` the list may be absent, and
    the result ends with EVERY_PATH."""
    if all_paths(text):
        return (_list(text, KEY, required=False) or []) + [EVERY_PATH]
    return _list(text, KEY, required=True)


def pre_merge_patterns(text):
    """`independent_review.pre_merge_paths`, or None when absent."""
    return _list(text, PRE_KEY, required=False)


def pre_merge_regex(text):
    """`independent_review.pre_merge_diff_regex` compiled, or None when absent."""
    found, _ = _block_lines(text)
    for k, rest in found:
        if k == REGEX_KEY:
            value = _json_value(REGEX_KEY, rest)
            if not isinstance(value, str) or not value:
                raise ValueError(f"{SDLC}: {REGEX_KEY} must be a non-empty JSON string")
            try:
                return re.compile(value)
            except re.error as e:
                raise ValueError(f"{SDLC}: {REGEX_KEY} is not a regular expression ({e})") from e
    return None


def timing(text):
    """`independent_review.codex_timing`; `before-merge` when absent."""
    found, _ = _block_lines(text)
    for k, rest in found:
        if k == TIMING_KEY:
            value = rest.split("#", 1)[0].strip().strip('"').strip("'")
            if value not in TIMINGS:
                raise ValueError(f"{SDLC}: {TIMING_KEY} must be one of {', '.join(TIMINGS)} (got {value!r})")
            return value
    return "before-merge"


def strictest(timings):
    """The strictest of the timings; `before-merge` for none."""
    return min(timings, key=TIMINGS.index) if timings else "before-merge"


def matches(pattern_sets, paths):
    """The paths that match any pattern in any set, in input order."""
    regexes = [to_regex(p) for ps in pattern_sets for p in ps]
    return [p for p in paths if any(r.match(p) for r in regexes)]


def unmatched(pattern_list, tracked):
    """The patterns that match no tracked file (a typo matches nothing)."""
    return [p for p in pattern_list if not any(to_regex(p).match(t) for t in tracked)]


def diff_hits(regexes, base):
    """The files whose added or removed lines (base...HEAD) match any regex, in diff order."""
    if not regexes:
        return []
    out = git("diff", "--no-renames", "--no-color", "--no-ext-diff", "-U0", f"{base}...HEAD")
    hits, current = [], None
    for line in out.splitlines():
        if line.startswith("diff --git "):
            current = None
            continue
        if line.startswith("+++ ") or line.startswith("--- "):
            name = line[4:]
            if name != "/dev/null":
                current = name[2:] if name[:2] in ("a/", "b/") else name
            continue
        if line[:1] in ("+", "-") and current and current not in hits \
                and any(r.search(line[1:]) for r in regexes):
            hits.append(current)
    return hits


def working_copy():
    """The working tree's SDLC.md text, found from the repository root, or
    None when the file is missing."""
    root = git("rev-parse", "--show-toplevel").strip()
    path = os.path.join(root, SDLC)
    if not os.path.exists(path):
        return None
    with open(path, encoding="utf-8") as f:
        return f.read()


def decide(sources, paths, base=None):
    """(answer, hit paths) for the SDLC.md texts in `sources` and the changed paths."""
    sets = [s for s in (patterns(t) for t in sources) if s]
    if not sets:
        raise ValueError(f"no {SDLC} copy has independent_review.{KEY} or {ALL_KEY} true; "
                         "refusing to pick a tier")
    when = strictest([timing(t) for t in sources])
    hits = matches(sets, paths)
    if when != "after-merge":
        return ("cross-family", hits) if hits else ("agent", [])
    pre_sets = [s for s in (pre_merge_patterns(t) for t in sources) if s]
    if not pre_sets:
        raise ValueError(f"codex_timing is after-merge but no {SDLC} copy has "
                         f"independent_review.{PRE_KEY}; refusing to pick a tier")
    regexes = [r for r in (pre_merge_regex(t) for t in sources) if r]
    pre = matches(pre_sets, paths)
    if base is not None:
        pre += [p for p in diff_hits(regexes, base) if p not in pre]
    if pre:
        return "cross-family", pre
    return ("after-merge", hits) if hits else ("agent", [])


def check_paths():
    text = working_copy()
    listed = patterns(text) if text is not None else None
    if not listed:
        raise ValueError(f"{SDLC}: no independent_review.{KEY} list")
    pre = pre_merge_patterns(text) or []
    pre_merge_regex(text)  # a bad value is an error here too
    if timing(text) == "after-merge" and not pre:
        raise ValueError(f"{SDLC}: codex_timing is after-merge but there is no {PRE_KEY} list")
    root = git("rev-parse", "--show-toplevel").strip()
    tracked = [p for p in git("-C", root, "ls-files", "-z").split("\0") if p]
    missing = [(KEY, p) for p in unmatched(listed, tracked)]
    missing += [(PRE_KEY, p) for p in unmatched(pre, tracked)]
    for key, p in missing:
        print(f"{SDLC}: {key[:-1]} entry {p} matches no tracked file")
    return 1 if missing else 0


def main(argv):
    args = argv[1:]
    try:
        if args == ["--check-paths"]:
            return check_paths()
        sources = []
        base = None
        if args[:1] == ["--base"] and len(args) == 2:
            base = args[1]
            root = git("rev-parse", "--show-toplevel").strip()
            try:
                sources.append(git("show", f"{base}:{SDLC}"))
            except subprocess.CalledProcessError:
                pass  # the base has no SDLC.md: only the working copy counts
            os.chdir(root)  # changed_files lists paths from the root
            paths = changed_files(base)
            if not paths:
                print(f"review_tier: no files differ from {base}", file=sys.stderr)
        elif args and not args[0].startswith("-"):
            paths = args
        else:
            print(__doc__.split("\n\n")[4], file=sys.stderr)
            return 2
        text = working_copy()
        if text is not None:
            sources.append(text)
        answer, hits = decide(sources, paths, base)
    except (subprocess.CalledProcessError, ValueError, OSError) as e:
        print(f"review_tier: {e}", file=sys.stderr)
        return 2
    print(answer)
    for p in hits:
        print(f"  {p}")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv))
