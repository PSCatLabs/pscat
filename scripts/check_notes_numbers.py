#!/usr/bin/env python3
"""Check the case counts that notes quote against the data files they name (issue #1526).

    python3 scripts/check_notes_numbers.py --base origin/main    # paragraphs this branch changed (CI)
    python3 scripts/check_notes_numbers.py --all                 # audit every note
    python3 scripts/check_notes_numbers.py --text pr-body.md     # any other Markdown, all of it

A review keeps finding "the note says 120, there are 128". This catches the
narrow form of it: a paragraph that names exactly one `tests/data/*_cases.txt`
file and says "<N> cases" or "<N> programs" (up to two words between, such as
"597 gs-measured programs"). N is compared with the file's rows: the lines
that are neither blank nor `#` comments.

Why only the paragraphs a branch changed (--base): a note is dated. "The
second slice pinned 597" was true when it was written; a later slice that
adds rows makes it differ from the file, and rewriting it would falsify the
record. So CI looks only at text the branch itself wrote or touched, where
the number is meant to be current. --all is the audit that shows the older
ones too.

Skipped on purpose: a paragraph naming several data files (which number
belongs to which?), a count with `new`, `more`, `extra`, `added` ... in it (a
delta, not a total), and a paragraph carrying `<!-- notes-number-ok: why -->`.
Not checked: DEVIATIONS row counts (no note states one as digits next to a
path; see docs/dev/lint-checks.md), JSON fixture files, spelled-out numbers.
"""

import argparse
import os
import re
import subprocess
import sys

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))

PATH_RE = re.compile(r"tests/data/[A-Za-z0-9_.-]+_cases\.txt")
CLAIM_RE = re.compile(
    r"(?<![\w.,/#-])(\d{1,3}(?:,\d{3})+|\d+)((?:\s+[\w-]+){0,2}?)\s+(cases|programs)\b"
)
# Words between the number and "cases" that make it a delta or a subset, not the file's total.
DELTA = re.compile(r"^(?:new|more|extra|added|additional|other|failing|differing|remaining|fewer|old|of)$", re.I)
# Words just before the number that do the same ("adds 12 cases", "plus 3 programs").
LEAD_DELTA = re.compile(r"\b(?:add|adds|added|adding|plus|another|extra|first|last|only|of the|ran)\s+(?:\w+\s+)?$", re.I)
OK_RE = re.compile(r"notes-number-ok:\s*\S")
ITEM_RE = re.compile(r"^\s*(?:[-*+]|\d+[.)])\s+")


def paragraphs(text):
    """[(first_line, last_line, joined text)], 1-based. A blank line, a heading or a list item starts a new one."""
    out, cur, first = [], [], 0
    for i, line in enumerate(text.split("\n"), 1):
        starts = ITEM_RE.match(line) or line.lstrip().startswith("#")
        if not line.strip() or starts:
            if cur:
                out.append((first, i - 1, " ".join(cur)))
                cur = []
        if line.strip():
            if not cur:
                first = i
            cur.append(line.strip())
    if cur:
        out.append((first, i, " ".join(cur)))
    return out


def rows(path):
    with open(path, encoding="utf-8") as f:
        return sum(1 for line in f if line.strip() and not line.lstrip().startswith("#"))


def claims(par, root):
    """[(number as written, int, path)] for the checkable claims in one paragraph."""
    if OK_RE.search(par):
        return []
    paths = sorted({p for p in PATH_RE.findall(par) if os.path.isfile(os.path.join(root, p))})
    if len(paths) != 1:
        return []
    out = []
    for m in CLAIM_RE.finditer(par):
        words = m.group(2).split()
        if any(DELTA.match(w) for w in words):
            continue
        if LEAD_DELTA.search(par[max(0, m.start() - 24) : m.start()]):
            continue
        out.append((m.group(1), int(m.group(1).replace(",", "")), paths[0]))
    return out


def check_text(text, label, root, only_lines=None, stats=None):
    """Problems in one document; only_lines = set of 1-based lines to look at (None = all)."""
    probs = []
    stats = stats if stats is not None else {"raw": 0, "checked": 0}
    stats["raw"] += len(CLAIM_RE.findall(text))
    for first, last, par in paragraphs(text):
        if only_lines is not None and not any(k in only_lines for k in range(first, last + 1)):
            continue
        for written, n, path in claims(par, root):
            stats["checked"] += 1
            actual = rows(os.path.join(root, path))
            if n != actual:
                probs.append(f"{label}:{first}: says {written} cases/programs for {path}, which has {actual} rows")
    return probs


def added_lines(base, root):
    """{note path: set of added/changed 1-based lines} since `base` (committed) and in the working tree."""
    out = {}
    for rng in (f"{base}...HEAD", "HEAD"):
        r = subprocess.run(
            ["git", "-C", root, "diff", "--unified=0", "--no-color", rng, "--", "notes"],
            capture_output=True, text=True,
        )
        if r.returncode != 0:
            raise SystemExit(f"git diff {rng} failed: {r.stderr.strip()}")
        cur = None
        for line in r.stdout.split("\n"):
            if line.startswith("+++ "):
                cur = line[6:] if line.startswith("+++ b/") else None
            elif line.startswith("@@") and cur:
                m = re.match(r"@@ -\S+ \+(\d+)(?:,(\d+))? @@", line)
                if m:
                    start, n = int(m.group(1)), int(m.group(2) if m.group(2) is not None else 1)
                    out.setdefault(cur, set()).update(range(start, start + n))
    return out


FIX = """\
Fix the number in the note, or, when the older figure is the point (a dated record),
say so with `<!-- notes-number-ok: <why> -->` in that paragraph. (docs/dev/lint-checks.md)"""


def main(argv=None):
    ap = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    g = ap.add_mutually_exclusive_group(required=True)
    g.add_argument("--base", metavar="REF", help="check the note paragraphs changed since REF")
    g.add_argument("--all", action="store_true", help="check every note")
    g.add_argument("--text", nargs="+", metavar="FILE", help="check these Markdown files, all of each")
    ap.add_argument("--root", default=ROOT)
    a = ap.parse_args(argv)
    probs, checked = [], 0
    stats = {"raw": 0, "checked": 0}
    if a.text:
        for p in a.text:
            with open(p, encoding="utf-8") as f:
                probs += check_text(f.read(), p, a.root, None, stats)
            checked += 1
    else:
        only = None if a.all else added_lines(a.base, a.root)
        notes = os.path.join(a.root, "notes")
        for name in sorted(os.listdir(notes)):
            rel = f"notes/{name}"
            if not name.endswith(".md") or (only is not None and rel not in only):
                continue
            with open(os.path.join(notes, name), encoding="utf-8") as f:
                probs += check_text(f.read(), rel, a.root, None if only is None else only[rel], stats)
            checked += 1
    summary = (
        f"{checked} files looked at, {stats['raw']} 'N cases/programs' phrases, "
        f"{stats['checked']} compared with a data file"
    )
    if probs:
        print("\n".join(probs))
        print()
        print(FIX)
        print(f"check_notes_numbers: FAILED ({summary})")
        return 1
    print(f"check_notes_numbers: ok ({summary})")
    return 0


if __name__ == "__main__":
    sys.exit(main())
