#!/usr/bin/env python3
"""Allocation-annotation ratchet for the operators and the rasteriser (issue #1526).

    python3 scripts/check_alloc_sites.py            # check (CI)
    python3 scripts/check_alloc_sites.py --update   # rewrite the baseline
    python3 scripts/check_alloc_sites.py --stats    # raw hit counts, no pass/fail

In `src/ops/**` and `src/gfx.rs`, a line that allocates a buffer the size of
which a program chooses (a `Vec::with_capacity`, a `vec![x; n]`, a `.to_vec()`
...) must either sit within WINDOW lines after a preflight call in the same
function, or carry `// alloc-checked: <where, or why exempt>` on its line or
the line above (up to ANNOTATION_REACH lines up, for a statement that wraps).
The sites that were already like that when the check was added are in
scripts/alloc_sites_baseline.txt, so only a NEW site fails.

The pattern set is deliberately short and each pattern is plain text on one
statement; `docs/dev/lint-checks.md` lists what it does not see. Its helper
list (what counts as a preflight) is PREFLIGHTS below and in that page.
"""

import argparse
import os
import re
import sys

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import rustscan as rs  # noqa: E402

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
BASELINE = os.path.join(ROOT, "scripts", "alloc_sites_baseline.txt")

# Files checked: everything under src/ops/ and src/gfx.rs.
TARGET_DIRS = ("src/ops",)
TARGET_FILES = ("src/gfx.rs",)

# Calls that ask the memory cap before an allocation (Interp::check_alloc and
# the probe's, the copy/charge helpers that call it, and the wrappers around it
# in ops/level2.rs, ops/control.rs and gfx.rs). `charge_probed_steps` and
# `poll_limits` are steps only: they are not on this list.
PREFLIGHTS = (
    "check_alloc",
    "charge_alloc",
    "charge_copy",
    "charge_made",
    "charge_snapshot",
    "preflight",
    "preflight_write",
)
# How far (in lines) above a site a preflight may sit, inside the same fn.
WINDOW = 20
# A comment this many lines above (or on) the site counts as its annotation.
ANNOTATION_REACH = 3

PREFLIGHT_RE = re.compile(r"\b(?:" + "|".join(PREFLIGHTS) + r")\s*\(")
ANNOTATION_RE = re.compile(r"alloc-checked:\s*\S")

# (name, regex on the string/comment-free text). Each match is one site; the
# regex must match at the start of the allocating expression.
PATTERNS = (
    ("with_capacity", re.compile(r"\b(?:Vec|String|VecDeque|HashMap|HashSet)::with_capacity\s*\(")),
    ("vec_repeat", re.compile(r"\bvec!\s*\[[^\];]*;\s*([^\]]*)\]")),
    ("to_vec", re.compile(r"\.to_vec\s*\(\s*\)")),
    ("lossy_owned", re.compile(r"\bfrom_utf8_lossy\s*\([^;{}]*?\)\s*\.into_owned\s*\(\s*\)")),
    ("collect", re.compile(r"\.collect::<\s*(?:Vec|String)\b")),
    # `Dict::new()` is empty and constant-size; the sized forms (`with_capacity`, `from`, a Vec) are not.
    ("rc_dict", re.compile(r"\bRc::new\s*\(\s*RefCell::new\s*\(\s*(?:(?:Dict|PsDict)::(?!new\s*\()|vec!|Vec\b)")),
)
# `vec![0; 16]` or `vec![x; N]` with a literal or CONSTANT length is a fixed size.
# One term, then any number of `<op> term`: each term and operator has one way to match, so no
# backtracking blow-up (CodeQL py/redos).
_LEN_TERM = r"(?:\d[\d_]*(?:usize|u32)?|[A-Z][A-Z0-9_]*)"
FIXED_LEN_RE = re.compile(r"^\s*" + _LEN_TERM + r"(?:\s*[*+-]\s*" + _LEN_TERM + r")*\s*$")
# A `.to_vec()` of text that is already constant: `b"..."`, `"...".as_bytes()`, `env!(...)`.
CONST_RECEIVER_RE = re.compile(r'(?:"|env!\s*\([^)]*\)(?:\s*\.as_bytes\s*\(\s*\))?|"\s*\.as_bytes\s*\(\s*\))\s*$')


def target_files(root):
    out = []
    for d in TARGET_DIRS:
        for dirpath, _, names in os.walk(os.path.join(root, d)):
            out += [os.path.join(dirpath, n) for n in names if n.endswith(".rs")]
    out += [os.path.join(root, f) for f in TARGET_FILES]
    return sorted(p for p in out if os.path.isfile(p))


def raw_sites(lx):
    """[(offset, pattern name)] for every allocation-looking expression outside #[cfg(test)]."""
    skip = rs.cfg_test_spans(lx)
    found = []
    for name, rx in PATTERNS:
        for m in rx.finditer(lx.code):
            if rs.in_spans(skip, m.start()):
                continue
            if name == "vec_repeat" and FIXED_LEN_RE.match(m.group(1)):
                continue
            if name == "to_vec" and CONST_RECEIVER_RE.search(lx.code[max(0, m.start() - 80) : m.start()]):
                continue
            found.append((m.start(), name))
    return sorted(found)


class Site:
    __slots__ = ("path", "line", "pattern", "text", "status", "distance")

    def __init__(self, path, line, pattern, text):
        self.path, self.line, self.pattern, self.text = path, line, pattern, text
        self.status = "unchecked"  # preflighted | annotated | unchecked
        self.distance = None  # lines from the nearest preflight above, when found


def scan(path, rel):
    with open(path, encoding="utf-8") as f:
        lx = rs.lex(f.read())
    fns = rs.functions(lx)
    lines = lx.code.split("\n")
    text_lines = lx.text.split("\n")
    out = []
    for off, name in raw_sites(lx):
        line = lx.line_of(off)
        s = Site(rel, line, name, rs.norm_ws(text_lines[line - 1]))
        if any(ANNOTATION_RE.search(lx.comments.get(k, "")) for k in range(max(1, line - ANNOTATION_REACH), line + 1)):
            s.status = "annotated"
        else:
            fn = rs.innermost_fn(fns, off)
            top = fn.sig_line if fn else 1
            body_line = lx.line_of(fn.body_start) if fn else 0
            for k in range(line, max(top, line - WINDOW) - 1, -1):
                seen = lines[k - 1]
                if k == body_line:  # the signature shares this line: `fn check_alloc(` is no preflight
                    seen = seen[fn.body_start - lx._starts[k - 1] :]
                if PREFLIGHT_RE.search(seen):
                    s.status, s.distance = "preflighted", line - k
                    break
        out.append(s)
    return out


def scan_tree(root):
    sites = []
    for p in target_files(root):
        sites += scan(p, os.path.relpath(p, root))
    return sites


def counts_of(sites):
    c = {}
    for s in sites:
        c[(s.path, s.text)] = c.get((s.path, s.text), 0) + 1
    return c


def compare(sites, baseline):
    """(new, stale): new = [(key, [Site])] over their baseline count; stale = [(key, baseline, actual)]."""
    unchecked = [s for s in sites if s.status == "unchecked"]
    actual = counts_of(unchecked)
    new, stale = [], []
    for key, n in sorted(actual.items()):
        if n > baseline.get(key, 0):
            new.append((key, [s for s in unchecked if (s.path, s.text) == key], baseline.get(key, 0)))
    for key, n in sorted(baseline.items()):
        if actual.get(key, 0) < n:
            stale.append((key, n, actual.get(key, 0)))
    return new, stale


FIX = """\
How to fix a new site (docs/dev/lint-checks.md has the details):
  1. Ask the memory cap first: call `it.check_alloc(bytes)?` (or `it.charge_copy(n)?`
     for a copy of a string) before the allocation, in the same function and within
     {window} lines above it. The size must be the one the program chose.
  2. Or, if it cannot be program-sized (a fixed table, a copy the caller already
     checked), say so on the line or the line above:
         // alloc-checked: <where it was checked, or why it is exempt>
  3. Only if neither is right, `python3 scripts/check_alloc_sites.py --update`, and
     say in the PR body why this site is allowed to stay unchecked.
"""


def report(new, stale):
    out = []
    for (path, text), found, base in new:
        for s in found:
            out.append(f"{path}:{s.line}: allocation without a preflight or an `// alloc-checked:` note [{s.pattern}]")
            out.append(f"    {text}")
        if base:
            out.append(f"    ({len(found)} such lines now, the baseline allows {base})")
    for (path, text), was, now in stale:
        out.append(f"{path}: the baseline lists {was} unchecked site(s) of `{text}`, now {now}")
        out.append("    (a site was fixed or its line was reworded: run --update, and check the new line above if there is one)")
    return "\n".join(out)


HEADER = (
    "Unchecked allocation sites in src/ops/** and src/gfx.rs that predate scripts/check_alloc_sites.py (#1526).",
    "A site on this list is grandfathered; a NEW one fails CI unless it has a preflight or an `// alloc-checked:` note.",
    "Format: file <TAB> count <TAB> the line, whitespace normalised. Regenerate with `python3 scripts/check_alloc_sites.py --update`;",
    "docs/dev/lint-checks.md says when that is allowed (the PR body must give the reason for every line it adds).",
    "",
)


def stats(sites):
    by = {}
    for s in sites:
        by.setdefault(s.pattern, []).append(s)
    print(f"{len(sites)} raw sites in {len({s.path for s in sites})} files (outside #[cfg(test)], fixed-size and constant forms already dropped)")
    for name, group in sorted(by.items()):
        print(f"  {name:14} {len(group):4}")
    for st in ("preflighted", "annotated", "unchecked"):
        print(f"  {st:14} {sum(1 for s in sites if s.status == st):4}")
    pre = [s for s in sites if s.status == "preflighted"]
    for n in (3, 5, 10, 20):
        print(f"  preflight within {n:2} lines above: {sum(1 for s in pre if s.distance <= n)}")


def main(argv=None):
    ap = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    ap.add_argument("--update", action="store_true", help="rewrite the baseline from the tree")
    ap.add_argument("--stats", action="store_true", help="print raw hit counts and exit 0")
    ap.add_argument("--root", default=ROOT)
    ap.add_argument("--baseline", default=BASELINE)
    ap.add_argument("--list", action="store_true", help="with --stats: list every unchecked site")
    a = ap.parse_args(argv)
    sites = scan_tree(a.root)
    if a.stats:
        stats(sites)
        if a.list:
            for s in sites:
                if s.status == "unchecked":
                    print(f"{s.path}:{s.line}: [{s.pattern}] {s.text}")
        return 0
    unchecked = [s for s in sites if s.status == "unchecked"]
    if a.update:
        rs.write_baseline(a.baseline, counts_of(unchecked), HEADER)
        print(f"{os.path.relpath(a.baseline, a.root)}: {len(unchecked)} unchecked sites in {len(counts_of(unchecked))} entries")
        return 0
    new, stale = compare(sites, rs.read_baseline(a.baseline))
    if new or stale:
        print(report(new, stale))
        print()
        print(FIX.format(window=WINDOW))
        return 1
    print(
        f"check_alloc_sites: ok ({len(sites)} sites: "
        f"{sum(1 for s in sites if s.status == 'preflighted')} preflighted, "
        f"{sum(1 for s in sites if s.status == 'annotated')} annotated, "
        f"{len(unchecked)} grandfathered in the baseline)"
    )
    return 0


if __name__ == "__main__":
    sys.exit(main())
