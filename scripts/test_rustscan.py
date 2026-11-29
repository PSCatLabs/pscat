#!/usr/bin/env python3
"""Tests for rustscan.py: python3 scripts/test_rustscan.py"""
import os
import sys
import tempfile
import unittest

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import rustscan as rs  # noqa: E402


class Lex(unittest.TestCase):
    def test_strings_and_comments_are_blanked_but_offsets_hold(self):
        src = 'let a = "x { y"; // check_alloc(\nlet b = r#"}"#; /* { */ c'
        lx = rs.lex(src)
        self.assertEqual(len(lx.code), len(src))
        self.assertNotIn("check_alloc", lx.code)
        self.assertEqual(lx.code.count("{"), 0)
        self.assertEqual(lx.code.count("}"), 0)
        self.assertIn("check_alloc", lx.comments[1])
        self.assertIn("x { y", lx.text)  # strings survive in .text

    def test_char_literals_and_lifetimes(self):
        lx = rs.lex("fn f<'a>(x: &'a str) { let c = '}'; let q = '\\''; let n = '\\n'; }")
        fns = rs.functions(lx)
        self.assertEqual([f.name for f in fns], ["f"])
        self.assertTrue(lx.code[fns[0].body_start : fns[0].body_end].rstrip().endswith("}"))

    def test_byte_and_raw_byte_strings(self):
        lx = rs.lex('let a = b"}{"; let b = br#"}{"#; let c = b\'}\';')
        self.assertEqual(lx.code.count("{") + lx.code.count("}"), 0)

    def test_nested_block_comment(self):
        lx = rs.lex("a /* x /* y */ still comment { */ b")
        self.assertNotIn("still", lx.code)
        self.assertIn("b", lx.code)


class Functions(unittest.TestCase):
    SRC = """\
#[test]
// a note
#[should_panic]
fn first() { let s = r#"fn fake() { "#; }
fn second() -> u8 { 1 }
trait T { fn no_body(&self); }
#[cfg(test)]
mod tests {
    fn helper() {}
}
fn after() {}
"""

    def test_names_attrs_and_bodies(self):
        lx = rs.lex(self.SRC)
        fns = {f.name: f for f in rs.functions(lx)}
        self.assertEqual(set(fns), {"first", "second", "helper", "after"})
        self.assertTrue(fns["first"].has_attr("test"))
        self.assertTrue(fns["first"].has_attr("should_panic"))
        self.assertFalse(fns["second"].has_attr("test"))

    def test_cfg_test_span_covers_the_module_only(self):
        lx = rs.lex(self.SRC)
        spans = rs.cfg_test_spans(lx)
        fns = {f.name: f for f in rs.functions(lx)}
        self.assertTrue(rs.in_spans(spans, fns["helper"].start))
        self.assertFalse(rs.in_spans(spans, fns["after"].start))
        self.assertFalse(rs.in_spans(spans, fns["second"].start))

    def test_innermost_fn(self):
        lx = rs.lex("fn outer() { fn inner() { x } y }")
        fns = rs.functions(lx)
        off = lx.code.index("x")
        self.assertEqual(rs.innermost_fn(fns, off).name, "inner")
        self.assertEqual(rs.innermost_fn(fns, lx.code.index("y")).name, "outer")


class Baseline(unittest.TestCase):
    def test_round_trip(self):
        with tempfile.TemporaryDirectory() as d:
            p = os.path.join(d, "b.txt")
            counts = {("a.rs", "x.to_vec()"): 2, ("b.rs", "y"): 1}
            rs.write_baseline(p, counts, ("head", ""))
            self.assertEqual(rs.read_baseline(p), counts)
            self.assertEqual(rs.read_baseline(os.path.join(d, "missing")), {})

    def test_a_malformed_line_is_an_error(self):
        with tempfile.TemporaryDirectory() as d:
            p = os.path.join(d, "b.txt")
            with open(p, "w") as f:
                f.write("a.rs\tmany\tx\n")
            with self.assertRaises(ValueError):
                rs.read_baseline(p)


if __name__ == "__main__":
    unittest.main()
