#!/usr/bin/env python3
"""Test-vacuity lint (issue #1526).

    python3 scripts/check_test_vacuity.py             # check tests/*.rs and src/**/*.rs
    python3 scripts/check_test_vacuity.py FILE...     # check these files

Two ways a test of a limit passes without testing anything:

1. `Interp::steps_used()` counts only while some `Limits` are set, and is 0
   otherwise. A test that reads it (or `.steps_used`) and sets no limit
   asserts against 0: `assert!(used < 40)` passes whatever the code does.
   The test, or a same-file helper it calls (followed transitively), must
   set a limit: `with_max_steps`, `with_max_time`, `with_max_memory`,
   `with_max_interp_memory`, `Limits::untrusted()` or a `.max_steps =`
   style field write.
   `set_limits(Limits::none())` is not a limit.
2. `memtrack::live_bytes()` reads 0 unless the test binary installs a
   `#[global_allocator]` (`pscat::TrackingAllocator`, or a counting
   allocator that forwards to it). A test that reads it in a file without one
   measures a heap that never grows.

A test that is right to read 0 (it asserts that nothing is counted without a
limit) says so with `// vacuity-ok: <why>` inside the function or on the
attribute lines above it.

A "test" is a `#[test]` fn. Helpers are found by name in the same file and in
tests/common/; HELPERS_THAT_SET_LIMITS names helpers elsewhere that do it.
"""

import argparse
import glob
import os
import re
import sys

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import rustscan as rs  # noqa: E402

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))

# Helper fns known to set a limit that the name scan cannot find: one defined
# in another test file (or a macro) and called from here. A test (or helper it
# reaches) that calls a name on this list counts as having set one. Also
# `--limit-helper NAME` on the command line.
HELPERS_THAT_SET_LIMITS = ()

STEPS_RE = re.compile(r"\bsteps_used\b")
LIMIT_RE = re.compile(
    r"\bwith_max_(?:steps|time|memory|interp_memory)\b|\bLimits::untrusted\b"
    r"|\.max_(?:steps|time|memory|interp_memory)\s*=(?!=)"
)
LIVE_RE = re.compile(r"\blive_bytes\s*\(")
ALLOCATOR_RE = re.compile(r"#\s*\[\s*global_allocator\s*\]")
OK_RE = re.compile(r"vacuity-ok:\s*\S")
CALL_RE = re.compile(r"\b([A-Za-z_]\w*)\s*(?:::<[^>]*>)?\s*\(")


class Problem:
    def __init__(self, path, line, name, kind, via):
        self.path, self.line, self.name, self.kind, self.via = path, line, name, kind, via

    def __str__(self):
        extra = f" (through `{self.via}`)" if self.via else ""
        if self.kind == "steps":
            return (
                f"{self.path}:{self.line}: test `{self.name}` reads steps_used{extra} but sets no limit, "
                "so it is 0 and every assertion on it is vacuous"
            )
        return (
            f"{self.path}:{self.line}: test `{self.name}` reads live_bytes(){extra} but this file installs no "
            "#[global_allocator], so it always reads 0"
        )


def load(path):
    with open(path, encoding="utf-8") as f:
        lx = rs.lex(f.read())
    return lx, rs.functions(lx)


def closure(start, table):
    """Names of fns reachable from `start` by a call by name, as {name: first caller}."""
    seen = {start.name: None}
    stack = [start]
    while stack:
        f = stack.pop()
        for m in CALL_RE.finditer(f._code):
            n = m.group(1)
            if n in table and n not in seen:
                seen[n] = f.name
                stack.extend(table[n])
    return seen


def check_file(path, rel, shared, helpers=HELPERS_THAT_SET_LIMITS):
    """shared: {name: [Fn]} of helper fns from tests/common/ (already lexed, `_code` set)."""
    lx, fns = load(path)
    for f in fns:
        f._code = lx.code[f.body_start : f.body_end]
    table = {k: list(v) for k, v in shared.items()}
    # Only test-side fns are helpers: in src/ a `#[cfg(test)]` module's own fns, never the
    # shipping code beside it (a test calls `begin_source`, which reads steps_used itself).
    whole = rel.startswith("tests" + os.sep) or os.path.basename(rel) in ("tests.rs", "test.rs")
    spans = None if whole else rs.cfg_test_spans(lx)
    for f in fns:
        if spans is None or f.has_attr("test") or rs.in_spans(spans, f.start):
            table.setdefault(f.name, []).append(f)
    has_allocator = bool(ALLOCATOR_RE.search(lx.code))
    out = []
    for t in fns:
        if not t.has_attr("test"):
            continue
        sig_start_line = t.sig_line - t.attrs.count("#[")  # attribute lines sit above the fn line
        lo, hi = max(1, sig_start_line - 1), lx.line_of(t.body_end - 1)
        if any(OK_RE.search(lx.comments.get(k, "")) for k in range(lo, hi + 1)):
            continue
        reach = closure(t, table)
        members = [g for n in reach for g in table[n]]
        via_steps = next((n for n in reach if any(STEPS_RE.search(g._code) for g in table[n])), None)
        sets_limit = any(
            LIMIT_RE.search(g._code) or any(m.group(1) in helpers for m in CALL_RE.finditer(g._code))
            for g in members
        )
        if via_steps is not None and not sets_limit:
            out.append(Problem(rel, t.sig_line, t.name, "steps", None if via_steps == t.name else via_steps))
        via_live = next((n for n in reach if any(LIVE_RE.search(g._code) for g in table[n])), None)
        if via_live is not None and not has_allocator:
            out.append(Problem(rel, t.sig_line, t.name, "live", None if via_live == t.name else via_live))
    return out


def shared_helpers(root):
    table = {}
    for p in sorted(glob.glob(os.path.join(root, "tests", "common", "*.rs"))):
        lx, fns = load(p)
        for f in fns:
            f._code = lx.code[f.body_start : f.body_end]
            table.setdefault(f.name, []).append(f)
    return table


def default_files(root):
    files = sorted(glob.glob(os.path.join(root, "tests", "*.rs")))
    for dirpath, _, names in os.walk(os.path.join(root, "src")):
        files += sorted(os.path.join(dirpath, n) for n in names if n.endswith(".rs"))
    return files


FIX = """\
A test of a limit has to run under one. Set it in the test (or a helper it calls):
    it.set_limits(Limits::none().with_max_steps(1_000_000)).expect("limits");
before the run, so steps_used() is counted. For live_bytes() the test binary needs
    #[global_allocator] static ALLOC: pscat::TrackingAllocator = pscat::TrackingAllocator;
If reading 0 is the point of the test, say so inside it: `// vacuity-ok: <why>`.
(docs/dev/lint-checks.md)"""


def main(argv=None):
    ap = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    ap.add_argument("files", nargs="*")
    ap.add_argument("--root", default=ROOT)
    ap.add_argument("--stats", action="store_true", help="print counts only and exit 0")
    ap.add_argument(
        "--limit-helper", action="append", default=[], metavar="NAME",
        help="a helper fn (defined where the scan cannot see it) that sets a limit; repeatable",
    )
    a = ap.parse_args(argv)
    helpers = tuple(HELPERS_THAT_SET_LIMITS) + tuple(a.limit_helper)
    files = a.files or default_files(a.root)
    shared = shared_helpers(a.root)
    problems, tests = [], 0
    for p in files:
        rel = os.path.relpath(os.path.abspath(p), a.root)
        problems += check_file(p, rel, shared if rel.startswith("tests" + os.sep) else {}, helpers)
        with open(p, encoding="utf-8") as f:
            tests += len(re.findall(r"#\[test\]", f.read()))
    if a.stats:
        print(f"{tests} tests in {len(files)} files, {len(problems)} vacuous")
        for pr in problems:
            print(pr)
        return 0
    if problems:
        for pr in problems:
            print(pr)
        print()
        print(FIX)
        return 1
    print(f"check_test_vacuity: ok ({tests} tests in {len(files)} files)")
    return 0


if __name__ == "__main__":
    sys.exit(main())
