#!/usr/bin/env python3
"""Tests for check_notes_numbers.py: python3 scripts/test_check_notes_numbers.py"""
import contextlib
import io
import os
import subprocess
import sys
import atexit
import shutil
import tempfile
import unittest

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import check_notes_numbers as c  # noqa: E402

CASES = "# header comment\n\nA\t[1]\nB\t[2]\nC\t[3]\n"  # 3 rows


def run(root, *args):
    out = io.StringIO()
    with contextlib.redirect_stdout(out):
        code = c.main(["--root", root, *args])
    return code, out.getvalue()


def tree(note, data=CASES, name="x_cases.txt"):
    d = tempfile.mkdtemp()
    atexit.register(shutil.rmtree, d, ignore_errors=True)
    os.makedirs(os.path.join(d, "tests/data"))
    os.makedirs(os.path.join(d, "notes"))
    with open(os.path.join(d, "tests/data", name), "w") as f:
        f.write(data)
    with open(os.path.join(d, "notes/1-x.md"), "w") as f:
        f.write(note)
    return d


class Claims(unittest.TestCase):
    def test_a_wrong_count_next_to_the_path_fails(self):
        code, out = run(tree("The test pins 4 cases from `tests/data/x_cases.txt`.\n"), "--all")
        self.assertEqual(code, 1)
        self.assertIn("notes/1-x.md:1: says 4 cases/programs for tests/data/x_cases.txt, which has 3 rows", out)

    def test_the_right_count_passes_and_comments_and_blanks_are_not_rows(self):
        self.assertEqual(run(tree("It pins 3 cases from `tests/data/x_cases.txt`.\n"), "--all")[0], 0)

    def test_the_path_on_the_next_wrapped_line_is_the_same_paragraph(self):
        note = "The test pins 3 gs-measured programs\nunder gs (`tests/data/x_cases.txt`, one line each).\n"
        self.assertEqual(run(tree(note), "--all")[0], 0)
        self.assertEqual(run(tree(note.replace(" 3 ", " 5 ")), "--all")[0], 1)

    def test_a_blank_line_or_heading_separates_the_claim_from_the_path(self):
        note = "It pins 99 cases.\n\nThe file is `tests/data/x_cases.txt`.\n"
        self.assertEqual(run(tree(note), "--all")[0], 0)
        self.assertEqual(run(tree("It pins 99 cases.\n## Data\n`tests/data/x_cases.txt`\n"), "--all")[0], 0)

    def test_a_list_item_is_its_own_paragraph(self):
        note = "- 99 cases elsewhere\n- the file `tests/data/x_cases.txt` has 3 rows\n"
        self.assertEqual(run(tree(note), "--all")[0], 0)

    def test_a_thousands_separator_is_read(self):
        data = "".join(f"c{i}\t[1]\n" for i in range(1234))
        self.assertEqual(run(tree("`tests/data/x_cases.txt` holds 1,234 cases.\n", data), "--all")[0], 0)
        self.assertEqual(run(tree("`tests/data/x_cases.txt` holds 1,235 cases.\n", data), "--all")[0], 1)

    def test_deltas_are_not_totals(self):
        for phrase in ("covers the first 4 cases", "ran 4 programs", "of the 4 cases", "adds 12 cases", "12 new cases", "12 more programs", "plus 12 cases", "12 added cases"):
            self.assertEqual(run(tree(f"The slice {phrase} to `tests/data/x_cases.txt`.\n"), "--all")[0], 0, phrase)

    def test_two_data_files_in_one_paragraph_are_skipped(self):
        d = tree("It pins 99 cases from `tests/data/x_cases.txt` and `tests/data/y_cases.txt`.\n")
        with open(os.path.join(d, "tests/data/y_cases.txt"), "w") as f:
            f.write("a\tb\n")
        self.assertEqual(run(d, "--all")[0], 0)

    def test_a_missing_data_file_is_skipped(self):
        self.assertEqual(run(tree("It pins 99 cases from `tests/data/gone_cases.txt`.\n"), "--all")[0], 0)

    def test_the_ok_marker_exempts_a_paragraph(self):
        note = "At the time it pinned 99 cases from `tests/data/x_cases.txt`. <!-- notes-number-ok: dated -->\n"
        self.assertEqual(run(tree(note), "--all")[0], 0)

    def test_an_issue_number_is_not_a_count(self):
        note = "The #99 cases are pinned in `tests/data/x_cases.txt` (see #12 programs).\n"
        self.assertEqual(run(tree(note), "--all")[0], 0)

    def test_a_number_without_a_path_is_ignored(self):
        self.assertEqual(run(tree("It runs 99 cases and 7 programs.\n"), "--all")[0], 0)

    def test_text_mode_checks_any_file(self):
        d = tree("fine\n")
        body = os.path.join(d, "body.md")
        with open(body, "w") as f:
            f.write("Pins 9 cases from tests/data/x_cases.txt.\n")
        self.assertEqual(run(d, "--text", body)[0], 1)


class Base(unittest.TestCase):
    def git(self, d, *a):
        subprocess.run(["git", "-C", d, "-c", "user.email=t@t", "-c", "user.name=t", *a], check=True, capture_output=True)

    def test_only_paragraphs_a_branch_changed_are_checked(self):
        d = tree("An old note pinned 99 cases from `tests/data/x_cases.txt`.\n\nAnother paragraph.\n")
        self.git(d, "init", "-q", "-b", "main")
        self.git(d, "add", "-A")
        self.git(d, "commit", "-q", "-m", "base")
        self.assertEqual(run(d, "--base", "HEAD")[0], 0)  # nothing changed: the stale old claim is history
        self.assertEqual(run(d, "--all")[0], 1)
        with open(os.path.join(d, "notes/1-x.md"), "a") as f:
            f.write("\nA new one: 5 cases in `tests/data/x_cases.txt`.\n")
        code, out = run(d, "--base", "HEAD")  # working-tree edit counts
        self.assertEqual(code, 1)
        self.assertIn("says 5", out)
        self.assertNotIn("says 99", out)
        self.git(d, "add", "-A")
        self.git(d, "commit", "-q", "-m", "change")
        self.assertEqual(run(d, "--base", "HEAD~1")[0], 1)  # committed edit counts
        self.assertEqual(run(d, "--base", "HEAD")[0], 0)

    def test_touching_an_old_paragraph_checks_it(self):
        d = tree("An old note pinned 99 cases from `tests/data/x_cases.txt`.\n")
        self.git(d, "init", "-q", "-b", "main")
        self.git(d, "add", "-A")
        self.git(d, "commit", "-q", "-m", "base")
        with open(os.path.join(d, "notes/1-x.md"), "a") as f:
            f.write("more words in the same paragraph\n")
        self.assertEqual(run(d, "--base", "HEAD")[0], 1)


if __name__ == "__main__":
    unittest.main()
