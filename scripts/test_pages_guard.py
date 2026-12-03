#!/usr/bin/env python3
"""Tests for pages_guard.py: python3 scripts/test_pages_guard.py"""
import contextlib
import io
import os
import sys
import unittest

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import pages_guard as pg  # noqa: E402

LS_REMOTE = """\
c2261c76\trefs/tags/v0.7.0-rc.3
5a67343f\trefs/tags/v0.7.1
5a67343f\trefs/tags/v0.7.1^{}
aaaaaaaa\trefs/tags/v0.9.1
bbbbbbbb\trefs/tags/v0.10.0
"""


def run(event, ref, listing):
    out, err = io.StringIO(), io.StringIO()
    with contextlib.redirect_stdout(out), contextlib.redirect_stderr(err):
        code = pg.main(["--event", event, "--ref", ref], io.StringIO(listing))
    return code, out.getvalue().strip()


class Decide(unittest.TestCase):
    def test_numeric_not_lexical(self):
        self.assertTrue(pg.decide("push", "v0.10.0", ["v0.9.1"])[0])
        self.assertFalse(pg.decide("push", "v0.9.1", ["v0.10.0"])[0])

    def test_older_line_patch_does_not_deploy(self):
        self.assertFalse(pg.decide("push", "v0.9.1", ["v0.9.0", "v0.10.0"])[0])

    def test_new_release_deploys(self):
        # the pushed tag is in the listing too (ls-remote sees it)
        self.assertTrue(pg.decide("push", "v0.8.0", ["v0.7.1", "v0.8.0"])[0])

    def test_pushed_tag_counts_even_if_missing_from_listing(self):
        self.assertTrue(pg.decide("push", "v0.8.0", ["v0.7.1"])[0])

    def test_patch_on_the_newest_line_deploys(self):
        self.assertTrue(pg.decide("push", "v0.8.1", ["v0.8.0", "v0.8.1"])[0])

    def test_release_candidates_never_count(self):
        # an rc of a higher version must not block the stable release
        self.assertTrue(pg.decide("push", "v0.8.0", ["v0.7.1", "v0.9.0-rc.1"])[0])

    def test_other_tags_ignored(self):
        self.assertTrue(pg.decide("push", "v0.8.0", ["fonts-2026", "latest", "v1", "v0.7.1"])[0])

    def test_rc_or_garbage_push_is_an_error(self):
        for ref in ("v0.8.0-rc.1", "fonts-1", "v01.2.3", "", "main"):
            with self.assertRaises(ValueError, msg=ref):
                pg.decide("push", ref, ["v0.7.1"])

    def test_empty_listing_is_an_error(self):
        with self.assertRaises(ValueError):
            pg.decide("push", "v0.8.0", [])
        with self.assertRaises(ValueError):
            pg.decide("push", "v0.8.0", ["v0.8.0-rc.1"])

    def test_dispatch_always_deploys(self):
        self.assertTrue(pg.decide("workflow_dispatch", "main", [])[0])
        self.assertTrue(pg.decide("workflow_dispatch", "v0.1.0", ["v9.9.9"])[0])

    def test_unknown_event(self):
        with self.assertRaises(ValueError):
            pg.decide("pull_request", "v0.8.0", ["v0.8.0"])


class TagNames(unittest.TestCase):
    def test_ls_remote_and_bare_names(self):
        self.assertEqual(
            pg.tag_names(LS_REMOTE),
            ["v0.7.0-rc.3", "v0.7.1", "v0.7.1", "v0.9.1", "v0.10.0"],
        )
        self.assertEqual(pg.tag_names("v1.0.0\n\n  v1.0.1  \n"), ["v1.0.0", "v1.0.1"])

    def test_peeled_lines_do_not_change_the_answer(self):
        self.assertEqual(pg.tag_names("x\trefs/tags/v1.0.0^{}"), ["v1.0.0"])


class Cli(unittest.TestCase):
    def test_deploy_true_output_line(self):
        self.assertEqual(run("push", "v0.10.0", LS_REMOTE), (0, "deploy=true"))

    def test_deploy_false_output_line_exits_zero(self):
        self.assertEqual(run("push", "v0.9.1", LS_REMOTE), (0, "deploy=false"))

    def test_dispatch_needs_no_listing(self):
        self.assertEqual(run("workflow_dispatch", "", ""), (0, "deploy=true"))

    def test_bad_ref_exits_2_with_no_output(self):
        self.assertEqual(run("push", "v0.9.1-rc.1", LS_REMOTE), (2, ""))

    def test_empty_listing_exits_2(self):
        self.assertEqual(run("push", "v0.8.0", ""), (2, ""))


if __name__ == "__main__":
    unittest.main()
