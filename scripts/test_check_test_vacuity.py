#!/usr/bin/env python3
"""Tests for check_test_vacuity.py: python3 scripts/test_check_test_vacuity.py"""
import contextlib
import io
import os
import sys
import atexit
import shutil
import tempfile
import unittest

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import check_test_vacuity as c  # noqa: E402


def tree(files):
    d = tempfile.mkdtemp()
    atexit.register(shutil.rmtree, d, ignore_errors=True)
    for rel, text in files.items():
        p = os.path.join(d, rel)
        os.makedirs(os.path.dirname(p), exist_ok=True)
        with open(p, "w") as f:
            f.write(text)
    return d


def run(root, *args):
    out = io.StringIO()
    with contextlib.redirect_stdout(out):
        code = c.main(["--root", root, *args])
    return code, out.getvalue()


NO_LIMIT = """\
use pscat::{Interp, Limits};

#[test]
fn the_count_stays_small() {
    let mut it = Interp::new();
    it.run_str("1 2 add").unwrap();
    assert!(it.steps_used() < 40);
}
"""

WITH_LIMIT = NO_LIMIT.replace(
    "    it.run_str", '    it.set_limits(Limits::none().with_max_steps(1_000_000)).unwrap();\n    it.run_str'
)


class Steps(unittest.TestCase):
    def test_reading_steps_without_a_limit_fails_with_name_and_line(self):
        code, out = run(tree({"tests/a.rs": NO_LIMIT}))
        self.assertEqual(code, 1)
        self.assertIn("tests/a.rs:4: test `the_count_stays_small` reads steps_used", out)
        self.assertIn("with_max_steps", out)

    def test_setting_a_limit_passes(self):
        self.assertEqual(run(tree({"tests/a.rs": WITH_LIMIT}))[0], 0)

    def test_each_kind_of_limit_counts(self):
        for setter in (
            "Limits::none().with_max_time(D)",
            "Limits::none().with_max_memory(1 << 20)",
            "Limits::none().with_max_interp_memory(1 << 20)",
            "Limits::untrusted()",
        ):
            src = NO_LIMIT.replace("    it.run_str", f"    it.set_limits({setter}).unwrap();\n    it.run_str")
            self.assertEqual(run(tree({"tests/a.rs": src}))[0], 0, setter)

    def test_limits_none_is_not_a_limit(self):
        src = NO_LIMIT.replace("    it.run_str", "    it.set_limits(Limits::none()).unwrap();\n    it.run_str")
        self.assertEqual(run(tree({"tests/a.rs": src}))[0], 1)

    def test_a_limit_set_by_a_helper_passes_and_one_set_nowhere_fails(self):
        helper = "fn limited() -> Interp {\n    let mut it = Interp::new();\n    it.set_limits(Limits::none().with_max_steps(9)).unwrap();\n    it\n}\n"
        ok = helper + NO_LIMIT.replace("Interp::new()", "limited()")
        bad = NO_LIMIT.replace("Interp::new()", "plain()") + "fn plain() -> Interp { Interp::new() }\n"
        self.assertEqual(run(tree({"tests/a.rs": ok}))[0], 0)
        self.assertEqual(run(tree({"tests/a.rs": bad}))[0], 1)

    def test_a_helper_that_reads_steps_is_followed_from_the_test(self):
        src = (
            "fn used(it: &Interp) -> u64 { it.steps_used() }\n"
            "#[test]\nfn t() {\n    let it = Interp::new();\n    assert!(used(&it) < 5);\n}\n"
        )
        code, out = run(tree({"tests/a.rs": src}))
        self.assertEqual(code, 1)
        self.assertIn("through `used`", out)
        self.assertEqual(run(tree({"tests/a.rs": src.replace("let it = Interp::new();", "let it = Interp::new(); it.set_limits(Limits::none().with_max_steps(5)).unwrap();")}))[0], 0)

    def test_a_helper_in_tests_common_counts(self):
        common = "pub fn limited() -> Interp { let mut it = Interp::new(); it.set_limits(Limits::none().with_max_steps(9)).unwrap(); it }\n"
        test = NO_LIMIT.replace("Interp::new()", "common::limited()")
        self.assertEqual(run(tree({"tests/a.rs": test, "tests/common/mod.rs": common}))[0], 0)

    def test_an_off_file_helper_on_the_allow_list_counts(self):
        # `limited_run` lives in another test file: the name scan cannot see it.
        src = NO_LIMIT.replace("it.run_str(\"1 2 add\").unwrap();", "other::limited_run(&mut it);")
        root = tree({"tests/a.rs": src})
        self.assertEqual(run(root)[0], 1)
        self.assertEqual(run(root, "--limit-helper", "limited_run")[0], 0)
        self.assertEqual(run(root, "--limit-helper", "some_other_name")[0], 1)

    def test_an_allow_listed_helper_is_found_through_a_same_file_helper(self):
        src = (
            "fn go(it: &mut Interp) { other::limited_run(it); }\n"
            + NO_LIMIT.replace("it.run_str(\"1 2 add\").unwrap();", "go(&mut it);")
        )
        self.assertEqual(run(tree({"tests/a.rs": src}), "--limit-helper", "limited_run")[0], 0)

    def test_the_vacuity_ok_marker_exempts_one_test(self):
        marked = NO_LIMIT.replace("#[test]", "// vacuity-ok: asserts that nothing is counted without a limit\n#[test]")
        inside = NO_LIMIT.replace("    it.run_str", "    // vacuity-ok: the zero is the point\n    it.run_str")
        self.assertEqual(run(tree({"tests/a.rs": marked}))[0], 0)
        self.assertEqual(run(tree({"tests/a.rs": inside}))[0], 0)
        self.assertEqual(run(tree({"tests/a.rs": NO_LIMIT.replace("#[test]", "// vacuity-ok:\n#[test]")}))[0], 1)

    def test_steps_in_a_string_or_comment_is_not_a_read(self):
        src = '#[test]\nfn t() {\n    // it.steps_used() is 0 here\n    let s = "steps_used";\n}\n'
        self.assertEqual(run(tree({"tests/a.rs": src}))[0], 0)

    def test_a_test_whose_attributes_wrap_is_still_a_test(self):
        src = '#[test]\n#[should_panic(\n    expected = "boom"\n)]\nfn t() { assert!(it.steps_used() < 3); }\n'
        self.assertEqual(run(tree({"tests/a.rs": src}))[0], 1)

    def test_ps_steps_used_is_a_different_name(self):
        src = "#[test]\nfn t() {\n    let n = ps_steps_used();\n}\n"
        self.assertEqual(run(tree({"tests/a.rs": src}))[0], 0)

    def test_src_test_modules_are_checked_and_shipping_code_is_not_followed(self):
        shipping = "pub fn begin_source() { let n = self.steps_used; }\n"
        tests = "#[cfg(test)]\nmod tests {\n    #[test]\n    fn t() { begin_source(); }\n}\n"
        self.assertEqual(run(tree({"src/x.rs": shipping + tests}))[0], 0)
        direct = "#[cfg(test)]\nmod tests {\n    #[test]\n    fn t() { assert!(it.steps_used < 3); }\n}\n"
        self.assertEqual(run(tree({"src/x.rs": direct}))[0], 1)


ALLOC = '#[global_allocator]\nstatic ALLOC: pscat::TrackingAllocator = pscat::TrackingAllocator;\n'
MEM = "#[test]\nfn heap_stays_flat() {\n    let before = pscat::memtrack::live_bytes();\n    assert!(pscat::memtrack::live_bytes() - before < 100);\n}\n"


class Memory(unittest.TestCase):
    def test_live_bytes_without_an_allocator_fails(self):
        code, out = run(tree({"tests/m.rs": MEM}))
        self.assertEqual(code, 1)
        self.assertIn("tests/m.rs:2: test `heap_stays_flat` reads live_bytes()", out)

    def test_an_installed_allocator_passes(self):
        self.assertEqual(run(tree({"tests/m.rs": ALLOC + MEM}))[0], 0)

    def test_a_counting_allocator_that_forwards_passes(self):
        src = "struct Peak;\n#[global_allocator]\nstatic A: Peak = Peak;\n" + MEM
        self.assertEqual(run(tree({"tests/m.rs": src}))[0], 0)

    def test_an_allocator_named_only_in_a_comment_does_not_count(self):
        self.assertEqual(run(tree({"tests/m.rs": "// #[global_allocator]\n" + MEM}))[0], 1)

    def test_max_memory_alone_is_not_flagged(self):
        src = '#[test]\nfn t() { it.set_limits(Limits::none().with_max_memory(1 << 20)).unwrap(); }\n'
        self.assertEqual(run(tree({"tests/m.rs": src}))[0], 0)


if __name__ == "__main__":
    unittest.main()
