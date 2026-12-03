#!/usr/bin/env python3
"""Check tests/test_classes.txt, the interpreter/PostScript split of tests/*.rs (issue #1691).

    python3 scripts/check_test_classes.py                    # check the manifest
    python3 scripts/check_test_classes.py --cargo-args postscript
        # print `--test NAME` for every test of that class, one per line

CI runs the first form in the `source-lints` job, and the second in the
`postscript-tests` job to pick what a PostScript-only pull request runs.

The check fails when:
  - a tests/*.rs file has no line (a new test file must be classified);
  - a line names a file that does not exist, or names one twice;
  - a class is neither `interpreter` nor `postscript`;
  - an `interpreter` file names a PostScript path (PS_PATH_RE below): a change
    to that path would skip a test that reads it.

The last rule sees only paths written out in the test. A test that reaches
lib/ another way (a subcommand built on the embedded lib/, a library name in a
string) is up to the author; when unsure, `postscript` is the safe pick.
"""

import argparse
import os
import re
import sys

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
MANIFEST = os.path.join("tests", "test_classes.txt")
CLASSES = ("interpreter", "postscript")

# The paths scripts/ci_changes.py puts in the PostScript lane that a test can
# read. An `interpreter` test naming one of these is misclassified.
PS_PATH_RE = re.compile(
    r"lib/[A-Za-z0-9_/]+\.ps|\"lib/|\(lib/|gallery/|examples/|selftest/"
    r"|skills/|docs/guides/|docs/functional-postscript/|site/"
)


def parse(text):
    """[(lineno, class, name)] from the manifest text; comments and blanks skipped."""
    rows = []
    for n, line in enumerate(text.splitlines(), 1):
        bare = line.split("#", 1)[0].strip()
        if not bare:
            continue
        parts = bare.split()
        if len(parts) != 2:
            rows.append((n, None, bare))
            continue
        rows.append((n, parts[0], parts[1]))
    return rows


def check(root, manifest_text):
    """A list of error strings; empty when the manifest is good."""
    errors = []
    tests_dir = os.path.join(root, "tests")
    on_disk = sorted(f for f in os.listdir(tests_dir) if f.endswith(".rs"))
    seen = {}
    for n, cls, name in parse(manifest_text):
        where = f"{MANIFEST}:{n}"
        if cls is None:
            errors.append(f"{where}: expected `CLASS FILE`, got {name!r}")
            continue
        if cls not in CLASSES:
            errors.append(f"{where}: unknown class {cls!r} (use {' or '.join(CLASSES)})")
        if name in seen:
            errors.append(f"{where}: {name} is already listed on line {seen[name]}")
            continue
        seen[name] = n
        path = os.path.join(tests_dir, name)
        if not os.path.isfile(path):
            errors.append(f"{where}: tests/{name} does not exist; drop the line")
            continue
        if cls == "interpreter":
            with open(path, encoding="utf-8", errors="replace") as f:
                m = PS_PATH_RE.search(f.read())
            if m:
                errors.append(
                    f"{where}: tests/{name} names {m.group(0)!r}, a PostScript-lane path; "
                    "class it `postscript`"
                )
    for name in on_disk:
        if name not in seen:
            errors.append(
                f"tests/{name} is not in {MANIFEST}: add `postscript {name}` or "
                f"`interpreter {name}` (see the file's header)"
            )
    return errors


def cargo_args(manifest_text, cls):
    return [
        f"--test {name[:-3]}"
        for _, c, name in parse(manifest_text)
        if c == cls and name.endswith(".rs")
    ]


def main(argv=None):
    ap = argparse.ArgumentParser(description=__doc__.split("\n", 1)[0])
    ap.add_argument("--root", default=ROOT)
    ap.add_argument("--cargo-args", choices=CLASSES, metavar="CLASS")
    args = ap.parse_args(argv)
    with open(os.path.join(args.root, MANIFEST), encoding="utf-8") as f:
        text = f.read()
    errors = check(args.root, text)
    if errors:
        for e in errors:
            print(e, file=sys.stderr)
        return 1
    if args.cargo_args:
        print("\n".join(cargo_args(text, args.cargo_args)))
        return 0
    print(f"{MANIFEST}: ok")
    return 0


if __name__ == "__main__":
    sys.exit(main())
