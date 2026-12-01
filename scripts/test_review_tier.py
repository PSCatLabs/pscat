#!/usr/bin/env python3
"""Tests for scripts/review_tier.py."""
import contextlib
import io
import os
import subprocess
import sys
import tempfile
import unittest

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import review_tier  # noqa: E402

HERE = os.path.dirname(os.path.abspath(__file__))
LIST = '["/src/", "/npm/*.js", "/Cargo.lock"]'
FRONT = f"""---
repo: x
independent_review:
  cross_family_paths: {LIST}
  max_rounds: 2
light_gate:
  paths: ["docs/*"]
---
# body
cross_family_paths: ["/docs/"]
"""


class Patterns(unittest.TestCase):
    def test_reads_the_list_inside_the_block(self):
        self.assertEqual(review_tier.patterns(FRONT), ["/src/", "/npm/*.js", "/Cargo.lock"])

    def test_no_block_or_no_frontmatter_is_none(self):
        self.assertIsNone(review_tier.patterns(FRONT.replace("independent_review:", "other:")))
        self.assertIsNone(review_tier.patterns("# SDLC\n"))

    def test_blank_lines_comments_bom_and_trailing_comment_are_fine(self):
        text = "﻿" + FRONT.replace(
            "independent_review:\n",
            "independent_review:   # who reviews\n\n# a note\n",
        ).replace(LIST, LIST + "  # one line")
        self.assertEqual(review_tier.patterns(text), ["/src/", "/npm/*.js", "/Cargo.lock"])

    def test_a_deeper_key_does_not_count(self):
        text = FRONT.replace(f"  cross_family_paths: {LIST}", f"  other:\n    cross_family_paths: {LIST}")
        with self.assertRaises(ValueError):  # the block exists but has no list: fail closed
            review_tier.patterns(text)

    def test_bad_values_fail_closed(self):
        for bad in ['"/src/"', "[]", "[1]", '["/src/"] junk', "[unclosed"]:
            with self.subTest(bad=bad), self.assertRaises(ValueError):
                review_tier.patterns(FRONT.replace(LIST, bad))

    def test_the_repo_list_has_no_typos(self):
        with open(os.path.join(HERE, "..", "SDLC.md"), encoding="utf-8") as f:
            listed = review_tier.patterns(f.read())
        self.assertIn("/src/", listed)
        tracked = subprocess.run(["git", "-C", HERE, "ls-files", "--full-name", ".."], capture_output=True,
                                 text=True, check=True).stdout.split()
        self.assertEqual(review_tier.unmatched(listed, tracked), [])

    def test_the_tier_scripts_are_listed_and_owner_merged(self):
        with open(os.path.join(HERE, "..", "SDLC.md"), encoding="utf-8") as f:
            listed = review_tier.patterns(f.read())
        with open(os.path.join(HERE, "..", ".github", "CODEOWNERS"), encoding="utf-8") as f:
            owners = f.read()
        for script in ("/scripts/review_tier.py", "/scripts/codeowners_check.py"):
            self.assertIn(script, listed)
            self.assertIn(script, owners)


class Matches(unittest.TestCase):
    sets = [["/src/", "/npm/*.js", "/Cargo.lock"]]

    def test_engine_and_runtime_paths_need_cross_family(self):
        paths = ["src/interp.rs", "src/subcmd/handwrite.rs", "npm/index.js", "Cargo.lock"]
        self.assertEqual(review_tier.matches(self.sets, paths), paths)

    def test_docs_libraries_and_npm_tests_do_not(self):
        paths = ["docs/guides/library.md", "lib/functional.ps", "npm/test/api.test.mjs",
                 "npm/README.md", "tests/src/x.rs", "fuzz/Cargo.lock"]
        self.assertEqual(review_tier.matches(self.sets, paths), [])

    def test_either_copy_of_the_list_counts(self):
        sets = [["/src/"], ["/lib/"]]
        self.assertEqual(review_tier.matches(sets, ["lib/warp.ps", "src/a.rs", "docs/x.md"]),
                         ["lib/warp.ps", "src/a.rs"])


def run_main(args, cwd):
    out, err = io.StringIO(), io.StringIO()
    old = os.getcwd()
    os.chdir(cwd)
    try:
        with contextlib.redirect_stdout(out), contextlib.redirect_stderr(err):
            code = review_tier.main(["review_tier.py", *args])
    finally:
        os.chdir(old)
    return code, out.getvalue()


class Main(unittest.TestCase):
    """main() in a throwaway repository."""

    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.repo = self.tmp.name
        self.git("init", "-q", "-b", "main")
        self.git("config", "user.email", "t@example.com")
        self.git("config", "user.name", "t")
        self.write("SDLC.md", FRONT)
        self.write("src/a.rs", "a")
        self.write("docs/x.md", "x")
        self.git("add", "-A")
        self.git("commit", "-qm", "base")
        self.git("checkout", "-qb", "pr")

    def tearDown(self):
        self.tmp.cleanup()

    def git(self, *args):
        subprocess.run(["git", "-C", self.repo, *args], check=True, capture_output=True)

    def write(self, rel, text):
        path = os.path.join(self.repo, rel)
        os.makedirs(os.path.dirname(path), exist_ok=True)
        with open(path, "w", encoding="utf-8") as f:
            f.write(text)

    def commit(self, msg="change"):
        self.git("add", "-A")
        self.git("commit", "-qm", msg)

    def test_docs_only_pr_is_agent(self):
        self.write("docs/x.md", "y")
        self.commit()
        self.assertEqual(run_main(["--base", "main"], self.repo), (0, "agent\n"))

    def test_src_pr_is_cross_family_even_from_a_subdirectory(self):
        self.write("src/a.rs", "b")
        self.commit()
        self.assertEqual(run_main(["--base", "main"], os.path.join(self.repo, "docs")),
                         (0, "cross-family\n  src/a.rs\n"))
        self.assertEqual(run_main(["src/a.rs"], os.path.join(self.repo, "docs")),
                         (0, "cross-family\n  src/a.rs\n"))

    def test_emptying_the_list_in_the_pr_does_not_lower_the_tier(self):
        self.write("SDLC.md", FRONT.replace(LIST, '["/nothing/"]'))
        self.git("mv", "src/a.rs", "docs/a.rs")
        self.commit()
        code, out = run_main(["--base", "main"], self.repo)
        self.assertEqual(code, 0)
        self.assertTrue(out.startswith("cross-family\n"))
        self.assertIn("  src/a.rs\n", out)

    def test_no_list_anywhere_fails_closed(self):
        self.write("SDLC.md", "# no frontmatter\n")
        self.assertEqual(run_main(["src/a.rs"], self.repo), (2, ""))
        self.assertEqual(run_main(["docs/x.md"], self.repo), (2, ""))

    def test_usage_and_bad_base_are_errors(self):
        self.assertEqual(run_main([], self.repo)[0], 2)
        self.assertEqual(run_main(["--base", "no-such-ref"], self.repo)[0], 2)

    def test_check_paths(self):
        self.assertEqual(run_main(["--check-paths"], self.repo)[0], 1)  # /npm/*.js, /Cargo.lock
        self.write("SDLC.md", FRONT.replace(LIST, '["/src/"]'))
        self.assertEqual(run_main(["--check-paths"], self.repo), (0, ""))


AFTER = FRONT.replace(
    "  max_rounds: 2\n",
    '  codex_timing: after-merge\n  pre_merge_paths: ["/src/limits.rs", "/Cargo.lock"]\n'
    '  pre_merge_diff_regex: "\\\\b(check_alloc|charge_[a-z_]+|poll_limits)\\\\b"\n  max_rounds: 2\n')


class AllPaths(unittest.TestCase):
    """independent_review.all_paths: every PR is cross-family (#1590)."""

    ALL = FRONT.replace(f"  cross_family_paths: {LIST}\n", "  all_paths: true   # Codex on every PR\n")

    def test_absent_or_false_changes_nothing(self):
        self.assertFalse(review_tier.all_paths(FRONT))
        self.assertFalse(review_tier.all_paths("# none\n"))
        off = FRONT.replace("  max_rounds: 2", "  all_paths: false\n  max_rounds: 2")
        self.assertEqual(review_tier.patterns(off), ["/src/", "/npm/*.js", "/Cargo.lock"])
        self.assertEqual(review_tier.decide([off], ["docs/x.md"]), ("agent", []))

    def test_true_needs_no_list_and_matches_every_path(self):
        self.assertTrue(review_tier.all_paths(self.ALL))
        paths = ["README.md", "docs/a/b.md", "src/x.rs", ".github/workflows/ci.yml"]
        self.assertEqual(review_tier.decide([self.ALL], paths), ("cross-family", paths))

    def test_true_keeps_a_list_that_is_there(self):
        both = FRONT.replace("  max_rounds: 2", "  all_paths: true\n  max_rounds: 2")
        self.assertEqual(review_tier.patterns(both), ["/src/", "/npm/*.js", "/Cargo.lock", "**"])

    def test_either_copy_turns_it_on(self):
        self.assertEqual(review_tier.decide([FRONT, self.ALL], ["docs/x.md"]), ("cross-family", ["docs/x.md"]))
        self.assertEqual(review_tier.decide([self.ALL, FRONT], ["docs/x.md"]), ("cross-family", ["docs/x.md"]))

    def test_after_merge_still_honours_pre_merge_paths(self):
        text = AFTER.replace("  max_rounds: 2", "  all_paths: true\n  max_rounds: 2")
        self.assertEqual(review_tier.decide([text], ["docs/x.md"]), ("after-merge", ["docs/x.md"]))
        self.assertEqual(review_tier.decide([text], ["src/limits.rs"]), ("cross-family", ["src/limits.rs"]))

    def test_a_bare_star_is_unanchored_and_matches_every_path_too(self):
        # codex-review.md's by-hand rule says so: `*` stays inside one name, but a pattern also matches
        # everything under a directory it names, so `*` (and `/*`) cover every path
        paths = ["README.md", "docs/a/b.md", ".github/workflows/ci.yml"]
        self.assertEqual(review_tier.matches([["*"]], paths), paths)
        self.assertEqual(review_tier.matches([["/*"]], paths), paths)
        self.assertEqual(review_tier.matches([["/*.md"]], paths), ["README.md"])
        self.assertEqual(review_tier.matches([["*.md"]], paths), ["README.md", "docs/a/b.md"])

    def test_bad_values_fail_closed(self):
        for bad in ["yes", "1", '"true"', ""]:
            with self.subTest(bad=bad), self.assertRaises(ValueError):
                review_tier.patterns(self.ALL.replace("all_paths: true", f"all_paths: {bad}"))


class Timing(unittest.TestCase):
    """codex_timing, pre_merge_paths and pre_merge_diff_regex (#1547)."""

    def test_reads_the_settings(self):
        self.assertEqual(review_tier.timing(AFTER), "after-merge")
        self.assertEqual(review_tier.pre_merge_patterns(AFTER), ["/src/limits.rs", "/Cargo.lock"])
        self.assertTrue(review_tier.pre_merge_regex(AFTER).search("x.charge_copy(n)"))
        self.assertFalse(review_tier.pre_merge_regex(AFTER).search("discharge_x"))

    def test_absent_timing_is_before_merge(self):
        self.assertEqual(review_tier.timing(FRONT), "before-merge")
        self.assertEqual(review_tier.timing("# none\n"), "before-merge")
        self.assertIsNone(review_tier.pre_merge_patterns(FRONT))
        self.assertIsNone(review_tier.pre_merge_regex(FRONT))

    def test_bad_values_fail_closed(self):
        with self.assertRaises(ValueError):
            review_tier.timing(AFTER.replace("after-merge", "sometime"))
        with self.assertRaises(ValueError):
            review_tier.pre_merge_patterns(AFTER.replace('["/src/limits.rs", "/Cargo.lock"]', "[]"))
        with self.assertRaises(ValueError):
            review_tier.pre_merge_regex(AFTER.replace("\\\\b(check_alloc", "((unclosed"))

    def test_the_stricter_timing_wins(self):
        self.assertEqual(review_tier.strictest(["after-merge", "before-merge"]), "before-merge")
        self.assertEqual(review_tier.strictest(["after-merge", "wave-batch"]), "wave-batch")
        self.assertEqual(review_tier.strictest(["after-merge"]), "after-merge")

    def test_decide_by_path(self):
        d = review_tier.decide
        self.assertEqual(d([AFTER], ["src/interp.rs"]), ("after-merge", ["src/interp.rs"]))
        self.assertEqual(d([AFTER], ["src/limits.rs", "src/a.rs"]), ("cross-family", ["src/limits.rs"]))
        self.assertEqual(d([AFTER], ["docs/x.md"]), ("agent", []))
        # before-merge in either copy: every cross-family path is reviewed before the merge
        self.assertEqual(d([FRONT, AFTER], ["src/interp.rs"]), ("cross-family", ["src/interp.rs"]))
        # pre-merge paths from either copy count
        other = AFTER.replace('["/src/limits.rs", "/Cargo.lock"]', '["/src/mcp_server.rs"]')
        self.assertEqual(d([AFTER, other], ["src/mcp_server.rs"])[0], "cross-family")

    def test_after_merge_without_a_pre_merge_list_fails_closed(self):
        text = AFTER.replace('  pre_merge_paths: ["/src/limits.rs", "/Cargo.lock"]\n', "")
        with self.assertRaises(ValueError):
            review_tier.decide([text], ["src/a.rs"])

    def test_the_repo_pre_merge_list_has_no_typos_and_covers_the_policy(self):
        with open(os.path.join(HERE, "..", "SDLC.md"), encoding="utf-8") as f:
            text = f.read()
        pre = review_tier.pre_merge_patterns(text)
        if review_tier.timing(text) != "after-merge" and pre is None:
            self.skipTest("SDLC.md reviews before the merge")
        tracked = subprocess.run(["git", "-C", HERE, "ls-files", "--full-name", ".."], capture_output=True,
                                 text=True, check=True).stdout.split()
        self.assertEqual(review_tier.unmatched(pre, tracked), [])
        must = ["src/read_roots.rs", "src/limits.rs", "src/mcp_server.rs", "Cargo.lock", "Cargo.toml",
                ".github/workflows/release.yml", "scripts/release.sh", "scripts/review_tier.py",
                "SDLC.md", ".github/CODEOWNERS", ".claude/skills/work-issue/SKILL.md", "src/interp.rs",
                "plugin/.claude-plugin/plugin.json", ".claude-plugin/marketplace.json", "plugin/plugin.json"]
        self.assertEqual(review_tier.matches([pre], must), must)
        regex = review_tier.pre_merge_regex(text)
        for call in ("self.check_alloc(n)?", "interp.charge_scan(len)", "poll_limits(interp)?",
                     "interp.set_read_roots(roots)", "clear_read_roots()", "interp.set_write_roots(w)",
                     "let read_root_args = x;", "keep_operand_stack(n)", "if self.limits.max_time < t {",
                     "fn set_limits(&mut self)", "self.check_time_and_memory()?"):
            self.assertTrue(regex.search(call), call)
        # The root-call half matches inside any identifier on purpose (set_read_roots,
        # clear_read_roots): a false pre-merge costs one review, a miss costs a day unreviewed.
        self.assertFalse(regex.search("discharge_x(n)"))


class MainTiming(Main):
    """main() with codex_timing: after-merge on both sides."""

    def setUp(self):
        super().setUp()
        self.git("checkout", "-q", "main")
        self.write("SDLC.md", AFTER)
        self.write("src/limits.rs", "l")
        self.commit("after-merge policy")
        self.git("checkout", "-q", "pr")
        self.git("reset", "-q", "--hard", "main")

    def test_src_pr_is_after_merge(self):
        self.write("src/a.rs", "b")
        self.commit()
        self.assertEqual(run_main(["--base", "main"], self.repo), (0, "after-merge\n  src/a.rs\n"))

    def test_a_limits_call_anywhere_is_pre_merge(self):
        self.write("src/a.rs", "fn f() { interp.charge_copy(n); }\n")
        self.commit()
        self.assertEqual(run_main(["--base", "main"], self.repo), (0, "cross-family\n  src/a.rs\n"))

    def test_a_removed_limits_call_is_pre_merge_too(self):
        self.write("src/a.rs", "poll_limits(x);\n")
        self.commit()
        self.git("checkout", "-q", "main")
        self.git("merge", "-q", "--ff-only", "pr")
        self.git("checkout", "-q", "pr")
        self.write("src/a.rs", "nothing\n")
        self.commit()
        self.assertEqual(run_main(["--base", "main"], self.repo), (0, "cross-family\n  src/a.rs\n"))

    def test_a_pre_merge_path_is_pre_merge(self):
        self.write("src/limits.rs", "m")
        self.commit()
        self.assertEqual(run_main(["--base", "main"], self.repo), (0, "cross-family\n  src/limits.rs\n"))

    def test_switching_the_pr_to_after_merge_does_not_help_against_a_before_merge_base(self):
        self.git("checkout", "-q", "main")
        self.write("SDLC.md", FRONT)
        self.commit("back to before-merge")
        self.git("checkout", "-q", "pr")
        self.git("reset", "-q", "--hard", "main")
        self.write("SDLC.md", AFTER)
        self.write("src/a.rs", "c")
        self.commit()
        code, out = run_main(["--base", "main"], self.repo)
        self.assertEqual(code, 0)
        self.assertTrue(out.startswith("cross-family\n"), out)

    # The inherited Main tests assume before-merge; under after-merge their answers differ.
    test_src_pr_is_cross_family_even_from_a_subdirectory = None
    test_emptying_the_list_in_the_pr_does_not_lower_the_tier = None
    test_check_paths = None

    def test_check_paths_covers_the_pre_merge_list(self):
        self.assertEqual(run_main(["--check-paths"], self.repo)[0], 1)  # /npm/*.js, /Cargo.lock
        self.write("SDLC.md", AFTER.replace(LIST, '["/src/"]').replace('"/src/limits.rs", "/Cargo.lock"', '"/src/limits.rs"'))
        self.assertEqual(run_main(["--check-paths"], self.repo), (0, ""))
        self.write("SDLC.md", AFTER.replace(LIST, '["/src/"]'))
        code, out = run_main(["--check-paths"], self.repo)
        self.assertEqual(code, 1)
        self.assertIn("pre_merge_paths entry /Cargo.lock", out)


if __name__ == "__main__":
    unittest.main()
