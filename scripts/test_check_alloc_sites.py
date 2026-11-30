#!/usr/bin/env python3
"""Tests for check_alloc_sites.py: python3 scripts/test_check_alloc_sites.py"""
import contextlib
import io
import os
import sys
import atexit
import shutil
import tempfile
import unittest

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import check_alloc_sites as c  # noqa: E402


def tree(files):
    """A scratch repo root holding `files` {relative path: text}."""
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
        code = c.main(["--root", root, "--baseline", os.path.join(root, "baseline.txt"), *args])
    return code, out.getvalue()


def sites(root):
    return c.scan_tree(root)


UNCHECKED = """\
fn op(it: &mut Interp) -> Result<(), PsError> {
    let n = it.pop_int()?;
    let buf = Vec::with_capacity(n as usize);
    Ok(())
}
"""


class Detect(unittest.TestCase):
    def test_a_new_unchecked_site_fails_with_the_fix(self):
        root = tree({"src/ops/a.rs": UNCHECKED})
        code, out = run(root)
        self.assertEqual(code, 1)
        self.assertIn("src/ops/a.rs:3", out)
        self.assertIn("Vec::with_capacity(n as usize)", out)
        self.assertIn("it.check_alloc(bytes)?", out)  # the message says how to fix it
        self.assertIn("// alloc-checked:", out)

    def test_check_alloc_above_in_the_same_fn_passes(self):
        src = UNCHECKED.replace("    let buf", "    it.check_alloc(n as usize * 16)?;\n    let buf")
        root = tree({"src/ops/a.rs": src})
        self.assertEqual(run(root)[0], 0)
        self.assertEqual(sites(root)[0].status, "preflighted")

    def test_a_check_in_the_previous_fn_does_not_count(self):
        src = "fn other(it: &mut Interp) { it.check_alloc(8)?; }\n" + UNCHECKED
        root = tree({"src/ops/a.rs": src})
        self.assertEqual(run(root)[0], 1)

    def test_a_check_named_only_in_a_comment_or_string_does_not_count(self):
        src = UNCHECKED.replace("    let buf", '    // it.check_alloc(n)?;\n    let s = "check_alloc(";\n    let buf')
        root = tree({"src/ops/a.rs": src})
        self.assertEqual(run(root)[0], 1)

    def test_steps_only_calls_are_not_a_preflight(self):
        src = UNCHECKED.replace("    let buf", "    it.poll_limits(n as u64)?;\n    it.charge_probed_steps(1);\n    let buf")
        self.assertEqual(run(tree({"src/ops/a.rs": src}))[0], 1)

    def test_charge_copy_and_wrappers_count(self):
        for call in ("it.charge_copy(n)?;", "preflight(it, n, 0)?;", "probe.check_alloc(n)?;"):
            src = UNCHECKED.replace("    let buf", f"    {call}\n    let buf")
            self.assertEqual(run(tree({"src/ops/a.rs": src}))[0], 0, call)

    def test_the_window_ends(self):
        gap = "    let _ = 0;\n" * (c.WINDOW + 2)
        src = UNCHECKED.replace("    let buf", "    it.check_alloc(8)?;\n" + gap + "    let buf")
        self.assertEqual(run(tree({"src/ops/a.rs": src}))[0], 1)

    def test_annotation_on_the_line_or_above_passes(self):
        above = UNCHECKED.replace("    let buf", "    // alloc-checked: bounded by the operand stack\n    let buf")
        same = UNCHECKED.replace("(n as usize);", "(n as usize); // alloc-checked: the caller asked the cap")
        for src in (above, same):
            root = tree({"src/ops/a.rs": src})
            self.assertEqual(run(root)[0], 0)
            self.assertEqual(sites(root)[0].status, "annotated")

    def test_an_annotation_without_a_reason_does_not_count(self):
        src = UNCHECKED.replace("    let buf", "    // alloc-checked:\n    let buf")
        self.assertEqual(run(tree({"src/ops/a.rs": src}))[0], 1)

    def test_each_pattern(self):
        body = {
            "with_capacity": "let v = Vec::with_capacity(n);",
            "vec_repeat": "let v = vec![0u8; n * 4];",
            "to_vec": "let v = s.to_vec();",
            "lossy_owned": "let v = String::from_utf8_lossy(&b).into_owned();",
            "collect": "let v = xs.iter().collect::<Vec<_>>();",
            "rc_dict": "let d = Rc::new(RefCell::new(Dict::with_capacity(n)));",
        }
        for name, line in body.items():
            root = tree({"src/gfx.rs": f"fn f() {{\n    {line}\n}}\n"})
            s = sites(root)
            self.assertEqual([x.pattern for x in s], [name], name)

    def test_fixed_size_and_constant_forms_are_not_sites(self):
        src = (
            "fn f() {\n"
            "    let a = vec![0u8; 16];\n"
            "    let b = vec![0u8; TABLE_LEN];\n"
            '    let c = b"pscat".to_vec();\n'
            '    let d = "x".as_bytes().to_vec();\n'
            '    let e = env!("CARGO_PKG_VERSION").as_bytes().to_vec();\n'
            "    let g = vec![0u8; 3 * WIDTH];\n"
            "    let f = Rc::new(RefCell::new(Dict::new()));\n"
            "}\n"
        )
        self.assertEqual(sites(tree({"src/ops/a.rs": src})), [])

    def test_a_fn_named_like_a_preflight_does_not_preflight_itself(self):
        src = "pub fn check_alloc(it: &Interp, n: usize) {\n    let s = vec![0u8; n];\n}\n"
        self.assertEqual(run(tree({"src/ops/a.rs": src}))[0], 1)

    def test_cfg_test_code_and_other_directories_are_not_checked(self):
        test_mod = "#[cfg(test)]\nmod tests {\n    fn t() { let v = s.to_vec(); }\n}\n"
        root = tree({"src/ops/a.rs": test_mod, "src/interp.rs": UNCHECKED, "tests/x.rs": UNCHECKED})
        self.assertEqual(sites(root), [])

    def test_a_string_literal_holding_the_pattern_is_not_a_site(self):
        root = tree({"src/ops/a.rs": 'fn f() { let s = "Vec::with_capacity(n)"; let t = ".to_vec()"; }\n'})
        self.assertEqual(sites(root), [])


class Baseline(unittest.TestCase):
    def test_update_then_check_is_green_and_a_second_copy_fails(self):
        root = tree({"src/ops/a.rs": UNCHECKED})
        self.assertEqual(run(root, "--update")[0], 0)
        self.assertEqual(run(root)[0], 0)
        two = UNCHECKED + UNCHECKED.replace("fn op", "fn op2")
        root2 = tree({"src/ops/a.rs": two})
        os.replace(os.path.join(root, "baseline.txt"), os.path.join(root2, "baseline.txt"))
        code, out = run(root2)
        self.assertEqual(code, 1)
        self.assertIn("the baseline allows 1", out)

    def test_a_fixed_site_leaves_a_stale_entry_that_fails(self):
        root = tree({"src/ops/a.rs": UNCHECKED})
        run(root, "--update")
        fixed = UNCHECKED.replace("    let buf", "    it.check_alloc(n as usize * 16)?;\n    let buf")
        with open(os.path.join(root, "src/ops/a.rs"), "w") as f:
            f.write(fixed)
        code, out = run(root)
        self.assertEqual(code, 1)
        self.assertIn("the baseline lists 1 unchecked site", out)
        self.assertEqual(run(root, "--update")[0], 0)
        self.assertEqual(run(root)[0], 0)

    def test_baseline_survives_line_shifts(self):
        root = tree({"src/ops/a.rs": UNCHECKED})
        run(root, "--update")
        with open(os.path.join(root, "src/ops/a.rs"), "w") as f:
            f.write("// a new header\n// and another\n" + UNCHECKED)
        self.assertEqual(run(root)[0], 0)

    def test_stats_prints_counts_and_never_fails(self):
        root = tree({"src/ops/a.rs": UNCHECKED})
        code, out = run(root, "--stats")
        self.assertEqual(code, 0)
        self.assertIn("1 raw sites", out)


if __name__ == "__main__":
    unittest.main()
