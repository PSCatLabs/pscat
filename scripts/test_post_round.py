#!/usr/bin/env python3
"""Tests for post_round.py: python3 scripts/test_post_round.py (no network: gh is a fake runner)."""
import io
import json
import os
import re
import subprocess
import sys
import tempfile
import unittest

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import post_round as pr  # noqa: E402

URL = "https://github.com/PSCatLabs/pscat/pull/1600"
SHA = "a" * 40
TABLE = """\
| # | Severity | Finding | Real defect? | Decision |
|---|---|---|---|---|
| 1 | P1 | `foo` leaks the operand when `bar` fails | yes | Fixed in 1a2b3c4: restores it |
| 2 | P3 | wording of an error | no | Not fixing: matches gs |
"""


class FakeGh:
    """Records every gh call; answers `pr view` with a canned document."""

    def __init__(self, body="Closes #1599", branch="feature/1599-x", head=SHA, fail=()):
        self.calls, self.posted, self.fail = [], [], set(fail)
        self.view = {"url": URL, "headRefOid": head, "headRefName": branch, "body": body}

    def __call__(self, cmd):
        self.calls.append(cmd)
        done = lambda rc=0, out="", err="": subprocess.CompletedProcess(cmd, rc, out, err)  # noqa: E731
        if cmd[:3] == ["gh", "pr", "view"]:
            return done(0, json.dumps(self.view))
        if cmd[2] == "comment":
            with open(cmd[cmd.index("--body-file") + 1], encoding="utf-8") as f:
                self.posted.append((cmd[1], int(cmd[3]), f.read()))
            return done(1, "", "boom") if cmd[1] in self.fail else done()
        raise AssertionError(cmd)


def write(text):
    f = tempfile.NamedTemporaryFile("w", suffix=".md", delete=False, encoding="utf-8")
    f.write(text)
    f.close()
    return f.name


def run_main(args, gh=None):
    gh = gh or FakeGh()
    out = io.StringIO()
    rc = pr.main(args, runner=gh, out=out)
    return rc, out.getvalue(), gh


class Parse(unittest.TestCase):
    def test_table(self):
        rows = pr.parse_findings(TABLE)
        self.assertEqual([r["number"] for r in rows], ["1", "2"])
        self.assertEqual(rows[0]["severity"], "P1")
        self.assertEqual(rows[1]["real"], "no")

    def test_escaped_bar_and_column_order_and_aliases(self):
        t = "| Our response | Finding | tag |\n|--|--|--|\n| ok | a \\| b | P2 |\n"
        rows = pr.parse_findings(t)
        self.assertEqual(rows[0]["finding"], "a | b")
        self.assertEqual(rows[0]["decision"], "ok")
        self.assertEqual(rows[0]["severity"], "P2")

    def test_a_row_with_the_wrong_cell_count_is_an_error(self):
        # an unescaped bar inside a code span shifts the columns: fail loudly, never misfile
        t = "| # | Finding | Decision |\n|--|--|--|\n| 1 | `a || b` is wrong | Fixed |\n"
        with self.assertRaises(ValueError):
            pr.parse_findings(t)

    def test_json_nulls_are_empty(self):
        rows = pr.parse_findings('[{"number":null,"real":null,"finding":"x","decision":"y"}]')
        self.assertEqual((rows[0]["number"], rows[0]["real"]), ("", ""))

    def test_header_only_is_a_clean_pass(self):
        self.assertEqual(pr.parse_findings("| Finding | Decision |\n|---|---|\n"), [])

    def test_json(self):
        rows = pr.parse_findings('[{"severity":"P2","finding":"f","decision":"d"}]')
        self.assertEqual(rows[0]["finding"], "f")

    def test_bad_input(self):
        for bad in ["no table here", "| a | b |\n|--|--|\n| 1 | 2 |\n",
                    "| Finding | Decision |\n|--|--|\n| only finding | |\n", '[{"finding":"x"}]']:
            with self.assertRaises(ValueError, msg=bad):
                pr.parse_findings(bad)


class Render(unittest.TestCase):
    def heading(self, **kw):
        a = dict(rows=[], reviewer="Codex", round_no=1, confirmation=False, url=URL, head=SHA)
        a.update(kw)
        return pr.render(a.pop("rows"), a.pop("reviewer"), a.pop("round_no"), a.pop("confirmation"),
                         a.pop("url"), a.pop("head"), **a).splitlines()[0]

    def test_heading_matches_what_the_skill_greps_for(self):
        for reviewer in pr.REVIEWERS:
            h = self.heading(reviewer=reviewer, round_no=2)
            self.assertRegex(h, r"^## (Codex|Agent|Fallback) review, round [0-9]+")
            self.assertEqual(h, f"## {reviewer} review, round 2 (PR {URL}, reviewed head {SHA})")
        self.assertEqual(self.heading(round_no=3, confirmation=True),
                         f"## Codex review, round 3 confirmation (PR {URL}, reviewed head {SHA})")

    def test_table_rows(self):
        body = pr.render(pr.parse_findings(TABLE), "Codex", 1, False, URL, SHA)
        self.assertIn("| 1 | [P1] `foo` leaks the operand when `bar` fails | yes | Fixed in 1a2b3c4: restores it |", body)
        self.assertIn("| 2 | [P3] wording of an error | no | Not fixing: matches gs |", body)

    def test_no_findings_and_missing_real_column(self):
        self.assertIn("| - | no findings | n/a | nothing to fix |", pr.render([], "Agent", 1, False, URL, SHA))
        rows = pr.parse_findings("| Finding | Decision |\n|--|--|\n| f | d |\n")
        self.assertIn("| 1 | f | see response | d |", pr.render(rows, "Codex", 1, False, URL, SHA))

    def test_a_tag_already_in_the_finding_is_not_doubled(self):
        rows = [{"number": "", "severity": "P2", "finding": "[P2] x", "real": "yes", "decision": "d"}]
        self.assertIn("| 1 | [P2] x |", pr.render(rows, "Codex", 1, False, URL, SHA))

    def test_cells_cannot_break_the_table(self):
        rows = [{"number": "1", "severity": "", "finding": "a | b\nc", "real": "yes", "decision": "d"}]
        line = [ln for ln in pr.render(rows, "Codex", 1, False, URL, SHA).splitlines() if ln.startswith("| 1 ")][0]
        self.assertEqual(len(re.findall(r"(?<!\\)\|", line)), 5)
        self.assertIn("a \\| b<br>c", line)

    def test_a_huge_verbatim_block_is_cut(self):
        body = pr.render([], "Codex", 1, False, URL, SHA, "x" * 200000)
        self.assertLess(len(body), 65536)
        self.assertIn("output cut here", body)

    def test_verbatim_block(self):
        body = pr.render([], "Codex", 1, False, URL, SHA, "raw reviewer text\n")
        self.assertIn("<details><summary>Codex output, verbatim</summary>", body)
        self.assertIn("raw reviewer text", body)


class Main(unittest.TestCase):
    def test_posts_on_pr_and_issue_with_the_same_body(self):
        path = write(TABLE)
        rc, out, gh = run_main(["1600", "--round", "1", "--head", SHA, "--findings", path])
        self.assertEqual(rc, 0, out)
        self.assertEqual([(k, n) for k, n, _ in gh.posted], [("pr", 1600), ("issue", 1599)])
        self.assertEqual(gh.posted[0][2], gh.posted[1][2])
        self.assertTrue(gh.posted[0][2].startswith(f"## Codex review, round 1 (PR {URL}, reviewed head {SHA})"))

    def test_dry_run_posts_nothing(self):
        path = write(TABLE)
        rc, out, gh = run_main(["1600", "--round", "1", "--head", SHA, "--findings", path, "--dry-run"])
        self.assertEqual(rc, 0)
        self.assertEqual(gh.posted, [])
        self.assertIn("DRY-RUN: gh issue comment 1599", out)
        self.assertIn("## Codex review, round 1", out)

    def test_a_short_head_is_expanded_when_it_is_the_pr_head(self):
        path = write(TABLE)
        rc, out, gh = run_main(["1600", "--round", "1", "--head", SHA[:7], "--findings", path, "--dry-run"])
        self.assertEqual(rc, 0)
        self.assertIn(f"reviewed head {SHA})", out)
        rc, out, gh = run_main(["1600", "--round", "1", "--head", "b" * 7, "--findings", path, "--dry-run"])
        self.assertEqual(rc, 2)

    def test_head_current_and_a_moved_head(self):
        path = write(TABLE)
        rc, out, gh = run_main(["1600", "--round", "2", "--head", "current", "--findings", path, "--dry-run"])
        self.assertIn(f"reviewed head {SHA})", out)
        rc, out, gh = run_main(["1600", "--round", "2", "--head", "b" * 40, "--findings", path, "--dry-run"],
                               FakeGh(head="c" * 40))
        self.assertIn("the PR head is now ccccccc, the reviewed head is bbbbbbb", out)

    def test_issue_from_the_branch_when_the_body_has_none(self):
        path = write(TABLE)
        rc, out, gh = run_main(["1600", "--round", "1", "--head", SHA, "--findings", path],
                               FakeGh(body="no keyword", branch="fix/42-thing"))
        self.assertEqual([(k, n) for k, n, _ in gh.posted], [("pr", 1600), ("issue", 42)])
        rc, out, gh = run_main(["1600", "--round", "1", "--head", SHA, "--findings", path, "--issue", "7"])
        self.assertEqual([(k, n) for k, n, _ in gh.posted], [("pr", 1600), ("issue", 7)])

    def test_no_issue_found_is_an_error_unless_pr_only(self):
        path = write(TABLE)
        gh = FakeGh(body="", branch="dependabot/x")
        rc, _, gh = run_main(["1600", "--round", "1", "--head", SHA, "--findings", path], gh)
        self.assertEqual((rc, gh.posted), (2, []))
        rc, _, gh = run_main(["1600", "--round", "1", "--head", SHA, "--findings", path, "--pr-only"], gh)
        self.assertEqual((rc, [k for k, _, _ in gh.posted]), (0, ["pr"]))

    def test_a_failed_post_is_reported(self):
        path = write(TABLE)
        rc, out, gh = run_main(["1600", "--round", "1", "--head", SHA, "--findings", path], FakeGh(fail=["issue"]))
        self.assertEqual(rc, 1)
        self.assertEqual([k for k, _, _ in gh.posted], ["pr", "issue"])

    def test_usage_errors(self):
        path = write(TABLE)
        for args in (["x"], ["1600", "--round", "0", "--head", SHA, "--findings", path],
                     ["1600", "--round", "1", "--head", "nothex", "--findings", path],
                     ["1600", "--round", "1", "--head", SHA, "--findings", "/no/such/file"],
                     ["1600", "--round", "1", "--head", SHA, "--findings", write("not a table")]):
            rc, _, gh = run_main(args)
            self.assertEqual((rc, gh.posted), (2, []), args)


if __name__ == "__main__":
    unittest.main()
