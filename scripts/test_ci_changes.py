#!/usr/bin/env python3
"""Tests for ci_changes.py: python3 scripts/test_ci_changes.py"""
import contextlib
import io
import json
import os
import subprocess
import sys
import tempfile
import unittest

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import ci_changes as c  # noqa: E402

U, M, W = c.UBUNTU, c.MACOS, c.WINDOWS


def pr(*paths):
    return c.decide(list(paths), "pull_request")[0]


class Lanes(unittest.TestCase):
    def test_docs_and_notes_only_run_the_lints(self):
        out = pr("docs/dev/HANDOFF.md", "notes/1691-ci.md")
        self.assertEqual(out["lane"], "docs")
        self.assertFalse(out["rust"])
        self.assertFalse(out["macos"])
        self.assertEqual(out["clean_install_os"], [])
        self.assertEqual(out["crate_os"], [])

    def test_docs_a_test_reads_is_postscript_not_docs(self):
        for p in (
            "docs/guides/lettering.md",
            "docs/functional-postscript/assets/x.png",
            "README.md",
            "plugin/skills/pscat/SKILL.md",
            "site/learn/x.ps",
        ):
            with self.subTest(p=p):
                self.assertEqual(pr(p)["lane"], "postscript")

    def test_a_library_change_runs_the_postscript_lane_without_macos(self):
        out = pr("lib/drykit.ps", "gallery/fern.ps", "examples/x.ps", "selftest/drivers/d.ps")
        self.assertEqual(out["lane"], "postscript")
        self.assertTrue(out["postscript_only"])
        self.assertFalse(out["rust"])
        self.assertFalse(out["macos"])
        self.assertEqual(out["clean_install_os"], [U])
        self.assertEqual(out["cross_platform_os"], [])

    def test_postscript_plus_docs_is_still_the_postscript_lane(self):
        self.assertEqual(pr("lib/qr.ps", "notes/1-x.md")["lane"], "postscript")

    def test_rust_runs_linux_and_windows_and_no_macos(self):
        out = pr("src/ops/graphics.rs", "lib/artkit.ps")
        self.assertEqual(out["lane"], "rust")
        self.assertTrue(out["rust"])
        self.assertFalse(out["postscript_only"])
        self.assertFalse(out["macos"])
        self.assertEqual(out["clean_install_os"], [U, W])
        self.assertEqual(out["cross_platform_os"], [W])
        self.assertEqual(out["crate_os"], [U, W])
        self.assertEqual(out["capi_os"], [U])

    def test_any_test_file_or_fixture_is_rust(self):
        for p in ("tests/artkit.rs", "tests/data/devicen_cases.txt", "tests/corpus_sweep/x.eps", "tests/test_classes.txt"):
            with self.subTest(p=p):
                self.assertEqual(pr(p)["lane"], "rust")

    def test_a_macos_path_adds_the_one_macos_job(self):
        for p in ("src/timed_write.rs", "src/paths.rs", "src/kernel/gpu.rs", "tests/lib_pkg.rs", "Cargo.lock"):
            with self.subTest(p=p):
                out = pr(p)
                self.assertEqual(out["lane"], "rust")
                self.assertTrue(out["macos"])
                self.assertTrue(out["macos_clean_install"])
                self.assertNotIn(M, out["clean_install_os"])
                self.assertNotIn(M, out["cross_platform_os"] + out["crate_os"] + out["capi_os"])

    def test_ci_tooling_runs_everything_and_keeps_the_old_required_contexts(self):
        for p in (".github/workflows/ci.yml", "scripts/release.sh", "scripts/ci_changes.py", "docs/dev/work-issue/checklist.md"):
            with self.subTest(p=p):
                out = pr(p)
                self.assertEqual(out["lane"], "full")
                self.assertTrue(out["rust"])
                self.assertTrue(out["macos"])
                # clean-install's macOS leg runs as its own context ...
                self.assertEqual(out["clean_install_os"], [U, M, W])
                # ... so the macOS job does not run the clean install again.
                self.assertFalse(out["macos_clean_install"])

    def test_a_script_ci_does_not_run_is_the_rust_lane(self):
        for p in ("scripts/gen_encode_cases.py", "scripts/alloc_sites_baseline.txt", "scripts/check_test_vacuity.py"):
            with self.subTest(p=p):
                self.assertEqual(pr(p)["lane"], "rust")
                self.assertFalse(pr(p)["macos"])

    def test_an_unnamed_path_fails_closed_to_full(self):
        self.assertEqual(pr("somewhere/new.thing")["lane"], "full")
        self.assertEqual(pr("docs/x.md", "Makefile")["lane"], "full")

    def test_an_empty_file_list_runs_everything(self):
        self.assertEqual(pr()["lane"], "full")

    def test_a_root_markdown_glob_does_not_reach_into_directories(self):
        self.assertEqual(c.areas_of("README.md"), {"postscript"})
        self.assertEqual(c.areas_of("THIRD_PARTY_NOTICES.md"), {"rust"})
        self.assertEqual(c.areas_of("npm/README.md"), {"rust"})
        self.assertEqual(c.areas_of("LICENSE-MIT"), {"rust"})


class Push(unittest.TestCase):
    def test_a_push_runs_every_platform(self):
        out, _ = c.decide(["docs/x.md"], "push")
        self.assertEqual(out["lane"], "full")
        self.assertTrue(out["rust"])
        self.assertEqual(out["clean_install_os"], [U, M, W])
        self.assertEqual(out["cross_platform_os"], [M, W])
        self.assertEqual(out["crate_os"], [U, M, W])
        self.assertEqual(out["capi_os"], [U, M])
        # The macOS PR job is replaced by the full macOS legs above.
        self.assertFalse(out["macos"])

    def test_any_other_event_is_a_full_run(self):
        self.assertEqual(c.decide([], "workflow_dispatch")[0]["lane"], "full")


class Cli(unittest.TestCase):
    def run_main(self, *args, stdin=""):
        out = io.StringIO()
        old = sys.stdin
        sys.stdin = io.StringIO(stdin)
        try:
            with contextlib.redirect_stdout(out), contextlib.redirect_stderr(io.StringIO()):
                code = c.main(list(args))
        finally:
            sys.stdin = old
        return code, out.getvalue()

    def test_github_output_lines_are_key_value_with_json_lists(self):
        with tempfile.NamedTemporaryFile("r", suffix=".out") as f:
            code, _ = self.run_main("--files", "-", "--github-output", f.name, stdin="lib/qr.ps\n")
            self.assertEqual(code, 0)
            kv = dict(line.split("=", 1) for line in f.read().splitlines())
        self.assertEqual(kv["lane"], "postscript")
        self.assertEqual(kv["postscript_only"], "true")
        self.assertEqual(json.loads(kv["clean_install_os"]), [U])
        self.assertEqual(kv["crate_os"], "[]")

    def test_a_failing_diff_runs_everything(self):
        with tempfile.TemporaryDirectory() as d:
            subprocess.run(["git", "init", "-q", d], check=True)
            cwd = os.getcwd()
            os.chdir(d)
            try:
                code, out = self.run_main("--base", "0" * 40, "--json")
            finally:
                os.chdir(cwd)
        self.assertEqual(code, 0)
        self.assertEqual(json.loads(out)["lane"], "full")

    def test_a_pull_request_without_base_or_files_runs_everything(self):
        code, out = self.run_main("--json")
        self.assertEqual(json.loads(out)["lane"], "full")

    def test_a_real_diff_counts_both_sides_of_a_rename(self):
        with tempfile.TemporaryDirectory() as d:
            git = ["git", "-C", d, "-c", "user.name=t", "-c", "user.email=t@t"]
            subprocess.run(["git", "init", "-q", d], check=True)
            os.makedirs(os.path.join(d, "src"))
            with open(os.path.join(d, "src", "a.rs"), "w") as f:
                f.write("fn a() {}\n" * 20)
            subprocess.run(git + ["add", "."], check=True)
            subprocess.run(git + ["commit", "-qm", "base"], check=True)
            base = subprocess.run(git + ["rev-parse", "HEAD"], capture_output=True, text=True).stdout.strip()
            os.makedirs(os.path.join(d, "docs"))
            subprocess.run(git + ["mv", "src/a.rs", "docs/a.rs"], check=True)
            subprocess.run(git + ["commit", "-qm", "move"], check=True)
            cwd = os.getcwd()
            os.chdir(d)
            try:
                files = c.changed_files(base, "HEAD")
            finally:
                os.chdir(cwd)
        self.assertEqual(sorted(files), ["docs/a.rs", "src/a.rs"])
        self.assertEqual(pr(*files)["lane"], "rust")


if __name__ == "__main__":
    unittest.main()
