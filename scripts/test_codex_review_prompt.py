#!/usr/bin/env python3
"""Tests for codex_review_prompt.py: python3 scripts/test_codex_review_prompt.py

No network and no repo state: gh and git are a fake runner. Also checks that the three copies of the
first-pass limits checklist (docs/dev/DISPATCH.md, the work-issue pitfalls.md, the dispatch prompt
template) are identical, so they cannot drift apart.
"""
import io
import os
import subprocess
import sys
import tempfile
import unittest

HERE = os.path.dirname(os.path.abspath(__file__))
REPO = os.path.dirname(HERE)
sys.path.insert(0, HERE)
import codex_review_prompt as crp  # noqa: E402

COPIES = [
    "docs/dev/DISPATCH.md",
    ".claude/skills/work-issue/references/pitfalls.md",
    "docs/dev/dispatch-prompt-template.md",
]
SHA = "1be06b15676466c82c5edd7f9e4ae79e41b3fae9"
HEAD_AT = {"sha": SHA}   # what `git -C <worktree> rev-parse HEAD` answers
PORCELAIN = """worktree /repo
HEAD 1111111111111111111111111111111111111111
branch refs/heads/feature/0.8.0

worktree /repo-issue-9
HEAD 2222222222222222222222222222222222222222
branch refs/heads/feature/9-thing

"""
NUMSTAT = "10\t2\tsrc/a.rs\n3\t0\tsrc/b.rs\n-\t-\tgallery/x.png\n"
PATCH = """diff --git a/src/a.rs b/src/a.rs
+++ b/src/a.rs
@@ -1,0 +1,9 @@
+pub(crate) fn one(x: u8) {}
+    fn two() {}
+    #[test]
+    fn three() {}
+/foo { 1 } def
+/bar 12 def
+%%SelfTest
"""


def read(rel):
    with open(os.path.join(REPO, rel), encoding="utf-8") as f:
        return f.read()


def fake_runner(calls=None, binary_exists=False):
    def runner(cmd, cwd=None):
        if calls is not None:
            calls.append(cmd)
        if cmd[:3] == ["gh", "pr", "view"]:
            return "Title with tab-free text\x1fhttps://x/pull/9\x1ffeature/0.8.0\x1ffeature/9-thing\x1f" + SHA + "\n"
        if cmd[:3] == ["git", "worktree", "list"]:
            return PORCELAIN
        if cmd[:2] == ["git", "-C"] and cmd[3:] == ["rev-parse", "HEAD"]:
            return HEAD_AT["sha"] + "\n"
        if cmd[:2] == ["git", "-C"] and cmd[3:5] == ["log", "-1"]:
            return "1000\n"
        if cmd[:3] == ["git", "diff", "--numstat"]:
            return NUMSTAT
        if cmd[:3] == ["git", "diff", "-U0"]:
            return PATCH
        raise AssertionError(cmd)
    return runner


def prompt(tier="src", args=(), dispatch=None, which=lambda _: "/usr/bin/gs", runner=None):
    out = io.StringIO()
    rc = crp.main(["9", "--tier", tier, "--scratch", "/scratch", *args], runner=runner or fake_runner(),
                  which=which, out=out, **({"dispatch": dispatch} if dispatch else {}))
    return rc, out.getvalue()


class Prompt(unittest.TestCase):
    def test_has_every_required_fact(self):
        rc, p = prompt()
        self.assertEqual(rc, 0, p)
        for want in (SHA, "/scratch/rev-9", "/usr/bin/gs", "origin/feature/0.8.0", "#9",
                     "feature/9-thing", "3 files", "+13 -2"):
            self.assertIn(want, p)
        checklist = crp.extract_checklist(read(COPIES[0]))
        self.assertIn(checklist, p)

    def test_no_blocked_word_in_any_prompt(self):
        for tier in ("src", "lib"):
            for extra in ((), ("--round", "2")):
                rc, p = prompt(tier, extra)
                self.assertEqual(rc, 0, p)
                self.assertEqual(crp.blocked_in(p), [], (tier, extra))

    def test_the_repos_own_checklist_is_clean(self):
        for rel in COPIES:
            text = read(rel)
            self.assertEqual(crp.blocked_in(crp.extract_checklist(text)), [], rel)

    def test_a_blocked_word_from_any_source_stops_the_prompt(self):
        for word in ("adversarial", "hostile", "bypass the limits"):
            with tempfile.NamedTemporaryFile("w", suffix=".md", delete=False) as f:
                f.write(f"{crp.CHECKLIST_START}\n1. Do not be {word}.\n{crp.CHECKLIST_END}\n")
            rc, p = prompt(dispatch=f.name)
            self.assertEqual((rc, p), (2, ""), word)
            os.unlink(f.name)
        with tempfile.NamedTemporaryFile("w", suffix=".md", delete=False) as f:
            f.write("a hostile earlier finding")
        rc, p = prompt(args=("--round", "2", "--prior", f.name))
        self.assertEqual((rc, p), (2, ""))
        os.unlink(f.name)

    def test_the_header_records_the_gotcha(self):
        for w in ("adversarial", "hostile", "bypass the limits", "content filter"):
            self.assertIn(w, crp.__doc__)

    def test_tiers_differ(self):
        _, src = prompt("src")
        _, lib = prompt("lib")
        self.assertIn("changes the Rust interpreter", src)
        self.assertIn("changes PostScript libraries", lib)
        self.assertNotEqual(src, lib)

    def test_binary_only_when_it_exists(self):
        _, p = prompt()
        self.assertIn("none was built", p)
        _, p = prompt(args=("--binary", "/wt/target/release/pscat"))
        self.assertIn("/wt/target/release/pscat (built from the head sha", p)
        _, p = prompt(which=lambda _: None)
        self.assertIn("not installed", p)

    def test_round_two_carries_the_earlier_findings(self):
        with tempfile.NamedTemporaryFile("w", suffix=".md", delete=False) as f:
            f.write("1. [P2] foo leaks an operand")
        _, p = prompt(args=("--round", "2", "--prior", f.name))
        os.unlink(f.name)
        self.assertIn("## Round 2", p)
        self.assertIn("[P2] foo leaks an operand", p)
        self.assertNotIn("## Round", prompt()[1])

    def test_usage_errors(self):
        for args in (["x", "--tier", "src"], ["9"], ["9", "--tier", "other"], ["9", "--tier", "src", "--round", "0"]):
            with contextlib_redirect():
                self.assertEqual(crp.main(args, runner=fake_runner(), out=io.StringIO()), 2, args)
        out = io.StringIO()
        self.assertEqual(crp.main(["9", "--tier", "src"], runner=fake_runner(), out=out), 2)  # no worktree known

    def test_a_missing_checklist_block_is_an_error(self):
        with tempfile.NamedTemporaryFile("w", suffix=".md", delete=False) as f:
            f.write("no markers here")
        rc, p = prompt(dispatch=f.name)
        os.unlink(f.name)
        self.assertEqual((rc, p), (2, ""))


class contextlib_redirect:  # silence argparse's usage text on stderr
    def __enter__(self):
        self.old, sys.stderr = sys.stderr, io.StringIO()

    def __exit__(self, *a):
        sys.stderr = self.old


class Facts(unittest.TestCase):
    def test_diff_facts_and_spot_checks(self):
        f = crp.diff_facts(NUMSTAT, PATCH)
        self.assertEqual((f["files"], f["added"], f["deleted"]), (3, 13, 2))
        self.assertEqual((f["tests"], f["rust_fns"], f["ps_defs"]), (2, 3, 2))
        self.assertEqual(crp.spot_checks({"rust_fns": 0, "ps_defs": 0}, "src"), 3)
        self.assertEqual(crp.spot_checks({"rust_fns": 100, "ps_defs": 0}, "src"), 10)
        self.assertEqual(crp.spot_checks({"rust_fns": 10**6, "ps_defs": 0}, "src"), 12)

    def test_no_new_items_changes_the_instruction(self):
        f = {"files": 1, "added": 1, "deleted": 0, "tests": 0, "rust_fns": 0, "ps_defs": 0}
        facts = {"pr": 9, "title": "t", "url": "u", "base": "b", "head_ref": "h", "head_sha": SHA,
                 "worktree": "/w", "binary": "", "gs": "", "diff": f}
        p = crp.build_prompt(facts, "src", "1. x")
        self.assertIn("adds no new functions. Pick at least 3 of the changed ones", p)
        self.assertNotIn("adds 0", p)

    def test_worktree_parse(self):
        self.assertEqual(crp.parse_worktrees(PORCELAIN)["refs/heads/feature/9-thing"], "/repo-issue-9")

    def test_the_issue_worktree_binary_is_found_when_built(self):
        with tempfile.TemporaryDirectory() as d:
            os.makedirs(os.path.join(d, "target", "release"))
            b = os.path.join(d, "target", "release", "pscat")
            with open(b, "w") as f:
                f.write("#!/bin/sh\n")
            os.chmod(b, 0o755)
            porcelain = PORCELAIN.replace("/repo-issue-9", d)
            base = fake_runner()
            runner = lambda cmd, cwd=None: porcelain if cmd[:3] == ["git", "worktree", "list"] else base(cmd, cwd)  # noqa: E731
            _, p = prompt(runner=runner)
            self.assertIn(b + " (built from the head sha", p)
            # the worktree moved past the PR head (an unpushed fix): the old build is not offered
            HEAD_AT["sha"] = "f" * 40
            try:
                _, p = prompt(runner=runner)
                self.assertIn("none was built", p)
            finally:
                HEAD_AT["sha"] = SHA
            # a binary older than the head commit is not offered either
            os.utime(b, (500, 500))
            _, p = prompt(runner=runner)
            self.assertIn("none was built", p)


class Checklist(unittest.TestCase):
    def test_extract(self):
        self.assertEqual(crp.extract_checklist(f"a\n{crp.CHECKLIST_START}\n 1. x \n{crp.CHECKLIST_END}\nb"), "1. x")
        for bad in ("none", f"{crp.CHECKLIST_END}{crp.CHECKLIST_START}", f"{crp.CHECKLIST_START}\n\n{crp.CHECKLIST_END}"):
            with self.assertRaises(ValueError):
                crp.extract_checklist(bad)

    def test_the_copies_are_identical(self):
        blocks = {}
        for rel in COPIES:
            blocks[rel] = crp.extract_checklist(read(rel))
        self.assertGreaterEqual(blocks[COPIES[0]].count("\n"), 8)  # nine items, nine lines
        for rel in COPIES[1:]:
            self.assertEqual(blocks[rel], blocks[COPIES[0]], f"{rel} differs from {COPIES[0]} (the canonical copy)")

    def test_every_item_the_issue_names_is_there(self):
        text = crp.extract_checklist(read(COPIES[0]))
        for want in ("check_alloc", "in proportion", "poll", "EVERY return", "operand", "steps_used()",
                     "Mutation-check", "interned", "repro"):
            self.assertIn(want, text, want)


if __name__ == "__main__":
    unittest.main()
