#!/usr/bin/env python3
"""Tests for check_test_classes.py: python3 scripts/test_check_test_classes.py"""
import atexit
import contextlib
import io
import os
import shutil
import sys
import tempfile
import unittest

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import check_test_classes as c  # noqa: E402


def tree(manifest, files):
    """A scratch root with tests/test_classes.txt and the given tests/*.rs files."""
    d = tempfile.mkdtemp()
    atexit.register(shutil.rmtree, d, ignore_errors=True)
    os.makedirs(os.path.join(d, "tests"))
    for name, body in files.items():
        with open(os.path.join(d, "tests", name), "w") as f:
            f.write(body)
    with open(os.path.join(d, "tests", "test_classes.txt"), "w") as f:
        f.write(manifest)
    return d


def run(root, *args):
    out, err = io.StringIO(), io.StringIO()
    with contextlib.redirect_stdout(out), contextlib.redirect_stderr(err):
        code = c.main(["--root", root, *args])
    return code, out.getvalue(), err.getvalue()


class Manifest(unittest.TestCase):
    def test_a_complete_manifest_passes(self):
        root = tree(
            "# header\n\ninterpreter a.rs\npostscript b.rs  # note\n",
            {"a.rs": "fn t() {}\n", "b.rs": 'run("lib/artkit.ps")\n'},
        )
        code, out, err = run(root)
        self.assertEqual(code, 0, err)
        self.assertIn("ok", out)

    def test_a_new_test_file_without_a_line_fails(self):
        root = tree("interpreter a.rs\n", {"a.rs": "", "new.rs": ""})
        code, _, err = run(root)
        self.assertEqual(code, 1)
        self.assertIn("tests/new.rs is not in", err)

    def test_a_line_for_a_missing_file_fails(self):
        root = tree("interpreter a.rs\ninterpreter gone.rs\n", {"a.rs": ""})
        code, _, err = run(root)
        self.assertEqual(code, 1)
        self.assertIn("gone.rs does not exist", err)

    def test_a_duplicate_line_fails(self):
        root = tree("interpreter a.rs\npostscript a.rs\n", {"a.rs": ""})
        code, _, err = run(root)
        self.assertEqual(code, 1)
        self.assertIn("already listed on line 1", err)

    def test_an_unknown_class_fails(self):
        root = tree("rust a.rs\n", {"a.rs": ""})
        code, _, err = run(root)
        self.assertEqual(code, 1)
        self.assertIn("unknown class 'rust'", err)

    def test_a_malformed_line_fails(self):
        root = tree("interpreter\n", {})
        code, _, err = run(root)
        self.assertEqual(code, 1)
        self.assertIn("expected `CLASS FILE`", err)

    def test_an_interpreter_test_that_names_a_postscript_path_fails(self):
        for body in (
            'Path::new("lib/paintkit.ps")',
            "(lib/artkit.ps) run",
            '"gallery/fern.ps"',
            '"examples/sierpinski.ps"',
            '"docs/guides/lettering.md"',
            '"plugin/skills/pscat/SKILL.md"',
        ):
            with self.subTest(body=body):
                root = tree("interpreter a.rs\n", {"a.rs": body})
                code, _, err = run(root)
                self.assertEqual(code, 1)
                self.assertIn("class it `postscript`", err)

    def test_other_rs_files_in_subdirectories_are_not_test_targets(self):
        root = tree("interpreter a.rs\n", {"a.rs": ""})
        os.makedirs(os.path.join(root, "tests", "common"))
        with open(os.path.join(root, "tests", "common", "mod.rs"), "w") as f:
            f.write("")
        code, _, err = run(root)
        self.assertEqual(code, 0, err)


class Filters(unittest.TestCase):
    def tree_with_src(self, manifest):
        root = tree(manifest, {"a.rs": ""})
        os.makedirs(os.path.join(root, "src", "ops"))
        for p in ("src/chalk.rs", "src/ops/ovals.rs"):
            open(os.path.join(root, p), "w").close()
        return root

    def test_unit_and_doc_filters_name_existing_modules(self):
        root = self.tree_with_src("interpreter a.rs\nunit chalk::\nunit ops::ovals::\ndoc chalk\n")
        self.assertEqual(run(root)[0], 0)
        code, out, _ = run(root, "--filters", "unit")
        self.assertEqual(out.split(), ["chalk::", "ops::ovals::"])
        code, out, _ = run(root, "--filters", "doc")
        self.assertEqual(out.split(), ["chalk"])

    def test_a_filter_for_a_missing_module_fails(self):
        root = self.tree_with_src("interpreter a.rs\nunit gone::\n")
        code, _, err = run(root)
        self.assertEqual(code, 1)
        self.assertIn("names no module src/gone.rs", err)


class CargoArgs(unittest.TestCase):
    def test_lists_one_test_target_per_file_of_the_class(self):
        root = tree(
            "interpreter a.rs\npostscript b.rs\npostscript c_d.rs\n",
            {"a.rs": "", "b.rs": "", "c_d.rs": ""},
        )
        code, out, _ = run(root, "--cargo-args", "postscript")
        self.assertEqual(code, 0)
        self.assertEqual(out.split("\n")[:2], ["--test b", "--test c_d"])

    def test_refuses_to_print_from_a_bad_manifest(self):
        root = tree("postscript b.rs\n", {"b.rs": "", "new.rs": ""})
        code, out, _ = run(root, "--cargo-args", "postscript")
        self.assertEqual(code, 1)
        self.assertEqual(out, "")


class RealManifest(unittest.TestCase):
    def test_the_repository_manifest_passes(self):
        code, _, err = run(c.ROOT)
        self.assertEqual(code, 0, err)


if __name__ == "__main__":
    unittest.main()
