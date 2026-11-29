#!/usr/bin/env python3
"""A small Rust source scanner shared by the lint scripts (issue #1526).

Not a parser. It does the three things a line-based lint needs and a plain
regex gets wrong:

* `lex(src)` blanks out string literals (raw, byte and plain), char literals
  and comments, keeping every newline and every other byte at the same offset.
  The tests are full of PostScript inside raw strings, so a brace or a call
  name in a string must not count, and `check_alloc` inside a comment is not a
  preflight.
* `functions(code)` finds each `fn` with its body span and attributes, by
  matching braces on the blanked text.
* `cfg_test_spans(code)` finds the `#[cfg(test)]` items, so a lint of
  shipping code can skip them.

Used by check_alloc_sites.py and check_test_vacuity.py; tested in
test_rustscan.py.
"""

import bisect
import re
from dataclasses import dataclass, field


@dataclass
class Lexed:
    src: str
    code: str  # comments and string/char contents blanked
    text: str  # comments blanked only (string contents kept)
    comments: dict = field(default_factory=dict)  # 1-based line -> comment text on it
    _starts: list = field(default_factory=list)

    def line_of(self, offset):
        """1-based line number of a character offset."""
        return bisect.bisect_right(self._starts, offset)


def _blank(chars, a, b):
    for i in range(a, b):
        if chars[i] != "\n":
            chars[i] = " "


def lex(src):
    n = len(src)
    code = list(src)
    text = list(src)
    comments = {}
    starts = [0] + [i + 1 for i, c in enumerate(src) if c == "\n"]
    lx = Lexed(src, "", "", comments, starts)

    def note(a, b):
        for i in range(a, b):
            if src[i] != "\n":
                comments.setdefault(lx.line_of(i), []).append(src[i])

    i = 0
    while i < n:
        c = src[i]
        nxt = src[i + 1] if i + 1 < n else ""
        if c == "/" and nxt == "/":
            j = src.find("\n", i)
            j = n if j < 0 else j
            note(i, j)
            _blank(code, i, j)
            _blank(text, i, j)
            i = j
        elif c == "/" and nxt == "*":
            depth, j = 1, i + 2
            while j < n and depth:
                if src.startswith("/*", j):
                    depth, j = depth + 1, j + 2
                elif src.startswith("*/", j):
                    depth, j = depth - 1, j + 2
                else:
                    j += 1
            note(i, j)
            _blank(code, i, j)
            _blank(text, i, j)
            i = j
        elif c in "rb" and (i == 0 or not (src[i - 1].isalnum() or src[i - 1] == "_")):
            # r"..", r#".."#, b"..", br#".."#, b'x'
            j = i
            if src[j] == "b":
                j += 1
            raw = j < n and src[j] == "r"
            if raw:
                j += 1
            hashes = 0
            if raw:
                while j < n and src[j] == "#":
                    hashes += 1
                    j += 1
            if j < n and src[j] == '"' and (raw or src[i] == "b"):
                body = j + 1
                if raw:
                    end = src.find('"' + "#" * hashes, body)
                    end = n if end < 0 else end
                    close = min(n, end + 1 + hashes)
                else:
                    end = body
                    while end < n and src[end] != '"':
                        end += 2 if src[end] == "\\" else 1
                    close = min(n, end + 1)
                _blank(code, body, min(end, n))
                i = close
            elif j < n and src[j] == "'" and src[i] == "b" and not raw:
                i = _char(src, code, j, n)
            else:
                i += 1
        elif c == '"':
            end = i + 1
            while end < n and src[end] != '"':
                end += 2 if src[end] == "\\" else 1
            _blank(code, i + 1, min(end, n))
            i = min(n, end + 1)
        elif c == "'":
            i = _char(src, code, i, n)
        else:
            i += 1
    lx.code = "".join(code)
    lx.text = "".join(text)
    for k, v in list(comments.items()):
        comments[k] = "".join(v)
    return lx


def _char(src, code, i, n):
    """A char literal at src[i] == "'" (blank its contents), or a lifetime (leave it)."""
    if i + 1 < n and src[i + 1] == "\\":
        end = src.find("'", i + 3)  # past the escaped character: '\\'' ends at the third quote
        end = n if end < 0 else end
        _blank(code, i + 1, end)
        return min(n, end + 1)
    if i + 2 < n and src[i + 2] == "'" and src[i + 1] != "'":
        code[i + 1] = " "
        return i + 3
    return i + 1


def match_brace(code, open_at):
    """Offset just past the `}` matching the `{` at `open_at` (len(code) if unclosed)."""
    depth = 0
    for j in range(open_at, len(code)):
        c = code[j]
        if c == "{":
            depth += 1
        elif c == "}":
            depth -= 1
            if depth == 0:
                return j + 1
    return len(code)


@dataclass
class Fn:
    name: str
    sig_line: int  # line of the `fn` keyword
    start: int  # offset of the `fn` keyword
    body_start: int  # offset of `{`
    body_end: int  # offset just past `}`
    attrs: str  # attribute text above (and before `fn` on its line)

    def has_attr(self, name):
        return re.search(r"#\[\s*" + re.escape(name) + r"\b", self.attrs) is not None


_FN_RE = re.compile(r"\bfn\s+([A-Za-z_]\w*)")


def functions(lx):
    """Every `fn` that has a body, in source order (nested fns and closures' owners included)."""
    code = lx.code
    out = []
    for m in _FN_RE.finditer(code):
        depth, j = 0, m.end()
        while j < len(code):
            c = code[j]
            if c in "([":
                depth += 1
            elif c in ")]":
                depth -= 1
            elif depth == 0 and c in "{;":
                break
            j += 1
        if j >= len(code) or code[j] != "{":
            continue  # a trait method without a body
        end = match_brace(code, j)
        line = lx.line_of(m.start())
        out.append(Fn(m.group(1), line, m.start(), j, end, _attrs_above(lx, m.start())))
    return out


def _attrs_above(lx, fn_start):
    """Attribute text on the `fn` line before the keyword and on the lines just above it
    (an attribute that wraps over several lines is taken whole)."""
    code = lx.code
    line = lx.line_of(fn_start)
    parts = [code[lx._starts[line - 1] : fn_start]]
    k = line - 1

    def text(i):
        return code[lx._starts[i - 1] : lx._starts[i]].strip()

    while k >= 1:
        s = text(k)
        if s == "":
            k -= 1  # a blank line, or a comment line (blanked)
        elif s.startswith("#["):
            parts.append(s)
            k -= 1
        elif s.endswith("]"):  # the tail of a wrapped attribute: find its `#[` line
            j = k
            while j > 1 and k - j < 40 and not text(j).startswith("#["):
                j -= 1
            if not text(j).startswith("#["):
                break
            parts.extend(text(i) for i in range(k, j - 1, -1))
            k = j - 1
        else:
            break
    return " ".join(reversed(parts))


def cfg_test_spans(lx):
    """(start, end) offsets of items under `#[cfg(test)]` (a `mod`, `fn`, `impl`, ...)."""
    code = lx.code
    spans = []
    for m in re.finditer(r"#\[\s*cfg\s*\(\s*test\s*\)\s*\]", code):
        j = m.end()
        while True:  # skip stacked attributes
            k = re.compile(r"\s*#\[").match(code, j)
            if not k:
                break
            depth, p = 0, k.end() - 1
            while p < len(code):
                if code[p] == "[":
                    depth += 1
                elif code[p] == "]":
                    depth -= 1
                    if depth == 0:
                        break
                p += 1
            j = p + 1
        d, p = 0, j
        while p < len(code):
            c = code[p]
            if c in "([":
                d += 1
            elif c in ")]":
                d -= 1
            elif d == 0 and c == "{":
                spans.append((m.start(), match_brace(code, p)))
                break
            elif d == 0 and c == ";":
                spans.append((m.start(), p + 1))
                break
            p += 1
    return spans


def in_spans(spans, offset):
    return any(a <= offset < b for a, b in spans)


def innermost_fn(fns, offset):
    best = None
    for f in fns:
        if f.body_start <= offset < f.body_end and (best is None or f.body_start > best.body_start):
            best = f
    return best


def norm_ws(s):
    return re.sub(r"\s+", " ", s).strip()


def read_baseline(path):
    """{(file, text): count} from a tab-separated baseline file; `#` lines are comments."""
    out = {}
    try:
        f = open(path, encoding="utf-8")
    except FileNotFoundError:
        return out
    with f:
        for raw in f:
            if raw.startswith("#") or not raw.strip():
                continue
            fields = raw.rstrip("\n").split("\t", 2)
            if len(fields) != 3 or not fields[1].isdigit():
                raise ValueError(f"{path}: bad baseline line: {raw!r}")
            out[(fields[0], fields[2])] = int(fields[1])
    return out


def write_baseline(path, counts, header):
    lines = [f"{f}\t{n}\t{t}" for (f, t), n in sorted(counts.items())]
    with open(path, "w", encoding="utf-8") as out:
        out.write("".join(f"# {h}\n" if h else "#\n" for h in header))
        out.write("".join(line + "\n" for line in lines))
