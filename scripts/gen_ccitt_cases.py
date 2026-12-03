#!/usr/bin/env python3
"""Regenerate tests/data/ccitt_cases.txt, the CCITTFaxDecode fixtures (#1277).

Not used by normal tests. It needs Ghostscript 10.07.1 (`gs`), which encodes
the images (`CCITTFaxEncode`) and decodes every case to say what gs gives:

    python3 scripts/gen_ccitt_cases.py [--gs gs] [--check]

Pillow, if it is installed, adds the strips libtiff writes for Group 3 and
Group 4 (they are what real scanners and fax software produce). `--check`
regenerates the expectations of the cases already in the file and reports any
that gs now answers differently, without writing.

The file has two kinds of line, tab separated:

    D  params  data(hex)  output(hex or -)  error
    F  params  data(hex)  what the program reads after the data

`D` decodes a string of `data` through `<< params >> /CCITTFaxDecode filter`
and reads it to the end: the bytes it gives, and the error that stopped it
(`none` for the end of the data). `F` gives the filter the program's own
file (`currentfile`), with the data in the program text and `tk NEXT` just
after it: `NEXT` says the filter left the file exactly after the data (an
error name, or another token, says it took more or less).
"""

import argparse
import os
import random
import subprocess
import sys
import tempfile

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
OUT = os.path.join(ROOT, "tests", "data", "ccitt_cases.txt")

HEADER = """\
# CCITTFaxDecode cases for tests/ccitt.rs (#1277). Every expectation is what gs 10.07.1
# (`gs -q -dNODISPLAY -dNOSAFER -dBATCH -dNOPAUSE`) gave for the case. Regenerate with
# scripts/gen_ccitt_cases.py (it needs gs; `--check` compares without writing).
# D <TAB> params <TAB> data hex <TAB> output hex (- for none) <TAB> error name (none: the end of the data)
# F <TAB> params <TAB> data hex <TAB> the token read after the data (NEXT: the filter left the file just after it)
# The images were encoded by gs's CCITTFaxEncode, or by libtiff (Pillow); the damaged streams are those
# with a bit flipped, a byte cut or a tail added; the short ones are written by hand.
"""

PRELUDE = r"""
/drain { /f exch def /o 400000 string def /n 0 def
  { { f read not {exit} if o n 3 -1 roll put /n n 1 add def } loop } stopped
  { $error /errorname get } { /none } ifelse
  o 0 n getinterval exch } def
/hexs { /s exch def /r s length 2 mul string def
  0 1 s length 1 sub { /i exch def s i get 16 2 string cvrs /h exch def
    h length 1 eq { r i 2 mul 48 put r i 2 mul 1 add h 0 get put }
                  { r i 2 mul h 0 get put r i 2 mul 1 add h 1 get put } ifelse } for r } def
/tk { currentfile token pop } def
"""


def bits(s):
    s = s.replace(" ", "")
    s += "0" * (-len(s) % 8)
    return bytes(int(s[i : i + 8], 2) for i in range(0, len(s), 8))


def pdict(p):
    out = []
    for k, v in p.items():
        if isinstance(v, bool):
            v = "true" if v else "false"
        out.append(f"/{k} {v}")
    return " ".join(out)


def parse_params(text):
    p = {}
    toks = text.split()
    for i in range(0, len(toks), 2):
        k, v = toks[i][1:], toks[i + 1]
        p[k] = True if v == "true" else False if v == "false" else int(v)
    return p


def gs_run(gs, program, binary=False):
    with tempfile.TemporaryDirectory() as d:
        fn = os.path.join(d, "c.ps")
        with open(fn, "wb") as f:
            f.write(program if isinstance(program, bytes) else program.encode())
        r = subprocess.run(
            [gs, "-q", "-dNODISPLAY", "-dNOSAFER", "-dBATCH", "-dNOPAUSE", fn],
            capture_output=True,
            timeout=120,
            cwd=d,
        )
    return (r.stdout + r.stderr).decode("latin-1")


def gs_decode_all(gs, cases):
    """cases: list of (params text, data bytes) -> list of (hex or -, error)."""
    prog = PRELUDE
    for i, (p, data) in enumerate(cases):
        prog += f"(#{i} ) print <{data.hex()}> << {p} >> /CCITTFaxDecode filter drain exch hexs print ( ) print =\n"
    out = gs_run(gs, prog)
    res = {}
    for line in out.splitlines():
        if line.startswith("#"):
            head, rest = line.split(" ", 1)
            h, err = rest.rsplit(" ", 1)
            res[int(head[1:])] = (h.strip() or "-", err)
    return [res[i] for i in range(len(cases))]


def file_program(p, data):
    """The program of an F case: the filter reads `currentfile`, the data is
    the program's next bytes, and `tk` (read the next token) follows them."""
    head = PRELUDE.encode() + f"currentfile << {p} >> /CCITTFaxDecode filter drain".encode()
    return head + b"\n" + data + b"tk\nNEXT\n"


def gs_file_case(gs, p, data):
    out = gs_run(gs, file_program(p, data) + b"(result ) print ==\n")
    for line in out.splitlines():
        if line.startswith("result "):
            return line[len("result ") :].strip()
    for line in out.splitlines():
        if line.startswith("Error: "):
            return "error:" + line.split("/")[1].split(" ")[0]
    return "none"


def gs_encode_all(gs, items):
    prog = (
        "/enc { /d exch def /img exch def (e.out) (w) file dup /ff exch def d "
        "/CCITTFaxEncode filter dup img writestring closefile ff closefile "
        "(e.out) (r) file dup 10000000 string readstring pop exch closefile } def\n"
        "/hexl { { 16 2 string cvrs dup length 1 eq { (0) print } if print } forall (\\n) print } def\n"
    )
    for img, p in items:
        prog += f"<{img.hex()}> << {pdict(p)} >> enc hexl\n"
    out = gs_run(gs, prog).splitlines()
    return [bytes.fromhex(l) for l in out[: len(items)]]


def rand_img(rng, cols, rows):
    bpr = (cols + 7) // 8
    img = bytearray()
    prev = None
    for _ in range(rows):
        mode = rng.random()
        if prev is not None and mode < 0.5:
            row = bytearray(prev)
            for _ in range(rng.randint(0, 3)):
                x = rng.randrange(cols)
                row[x // 8] ^= 0x80 >> (x % 8)
        elif mode < 0.6:
            row = bytearray([rng.choice([0, 255])] * bpr)
        else:
            run = []
            c = rng.randint(0, 1)
            while len(run) < cols:
                n = rng.choice([1, 2, 3, 5, 8, 13, 40, 100, 300, rng.randint(1, cols)])
                run += [c] * n
                c ^= 1
            run = run[:cols] + [0] * (bpr * 8 - cols)
            row = bytearray(
                int("".join(map(str, run[i : i + 8])), 2) for i in range(0, bpr * 8, 8)
            )
        if cols % 8:
            row[-1] &= (0xFF << (8 - cols % 8)) & 0xFF
        prev = bytes(row)
        img += row
    return bytes(img)


def tiff_strips():
    try:
        import io
        from PIL import Image, ImageDraw
    except ImportError:
        return []
    out = []
    for seed, (w, h) in enumerate([(200, 40), (64, 64), (17, 9), (1, 5)]):
        rng = random.Random(seed)
        im = Image.new("1", (w, h), 1)
        d = ImageDraw.Draw(im)
        for _ in range(rng.randint(5, 25)):
            x, y = rng.randrange(w), rng.randrange(h)
            if rng.random() < 0.5:
                d.rectangle([x, y, x + rng.randint(1, 40), y + rng.randint(1, 20)], fill=0)
            else:
                d.ellipse([x, y, x + rng.randint(2, 30), y + rng.randint(2, 30)], outline=0)
            d.line([x, y, rng.randrange(w), rng.randrange(h)], fill=0)
        for comp, base in (
            ("group4", {"K": -1}),
            ("group3", {"K": 0, "EndOfLine": True}),
            ("tiff_ccitt", {"K": 0, "EncodedByteAlign": True}),
        ):
            b = io.BytesIO()
            im.save(b, format="TIFF", compression=comp)
            t = Image.open(io.BytesIO(b.getvalue()))
            off, cnt = t.tag_v2[273], t.tag_v2[279]
            if isinstance(off, int):
                off, cnt = (off,), (cnt,)
            data = b"".join(b.getvalue()[o : o + c] for o, c in zip(off, cnt))
            p = dict(base, Columns=w)
            out.append((p, data))
            out.append((dict(p, Rows=h, EndOfBlock=False), data))
    return out


def build_cases(gs):
    rng = random.Random(1277)
    cases = []  # (kind, params dict, data)

    def D(p, data):
        cases.append(("D", p, data))

    # Handwritten: rows, EOLs, RTC, EOFB.
    row = "1011" + "10" + "1000"
    E = "000000000001"
    p0 = {"K": 0, "Columns": 10}
    for k, b in [
        ("one row", row),
        ("two rows", row * 2),
        ("truncated", row[:-2]),
        ("eol between", row + "0000" + E + row),
        ("fill eol", row + "0" * 30 + "1" + row),
        ("short eol", row + "0" * 10 + "1" + row),
        ("rtc", row + E * 6),
        ("rtc then more", row + E * 7 + row),
        ("two eols", row + E * 2 + row),
        ("five eols", row + E * 5 + row),
        ("too long", row + "1000" + "10" + "1000"),
        ("garbage code", "01111" + row),
        ("zeros no eol", row + "00000000" + row),
        ("short row eol", "1011" + "10" + E + row),
        ("zeros at the end", row + "0" * 12),
        ("11 zeros at the end", row + "0" * 11),
    ]:
        D(dict(p0), bits(b))
        D(dict(p0, EndOfBlock=False), bits(b))
        D(dict(p0, EndOfLine=True), bits(b))
        D(dict(p0, Rows=1), bits(b))
        D(dict(p0, Rows=1, EndOfBlock=False), bits(b))
        D(dict(p0, EncodedByteAlign=True), bits(b))
        D(dict(p0, BlackIs1=True), bits(b))
    p4 = {"K": -1, "Columns": 10}
    for b in [
        "1" * 3,
        "1" * 5,
        "1" * 16,
        "1" * 3 + E + E,
        "1" * 3 + E + E + "1",
        "1" + E,
        "1" + E + "1",
        "1" + E + "1" + E + "1",
        E + "1",
        "1" + "010" + E + E,
        "1" + "010" + E,
        "1" + "001" + E + E,
        "1" + "0" * 8 + "1" + "1",
        "1" + "0" * 11 + "1" + "1",
        "1" + "0000000" + E + E,
        "1" + "000" + E + E,
        "1" + "0000001111",
        "1" + "0" * 7,
        "1" * 5 + "0" * 7,
        "1" * 5 + "0" * 12,
    ]:
        for extra in (
            {},
            {"EndOfBlock": False},
            {"Rows": 2},
            {"Rows": 2, "EndOfBlock": False},
            {"EncodedByteAlign": True},
            {"EndOfLine": True},
            {"BlackIs1": True},
        ):
            D(dict(p4, **extra), bits(b))
    # Horizontal and vertical codes, overshoot, zero-length runs, Pass.
    import re

    src = open(os.path.join(ROOT, "src", "ccitt.rs")).read()

    def tbl(name):
        m = re.search(r"const %s: \[\(&str, u16\); \d+\] = \[(.*?)\];" % name, src, re.S)
        return {int(v): c for c, v in re.findall(r'\("([01]+)", (\d+)\)', m.group(1))}

    WT, BT = tbl("WHITE_TERM"), tbl("BLACK_TERM")
    r0 = "001" + WT[8] + BT[1]
    p9 = {"K": -1, "Columns": 9}
    for b in [
        r0 + "1" + "010" + "1",
        r0 + "1" + "010" + "1" + "1",
        r0 + "1" + "010" + "1" + "0001" + "010" + "1",
        r0 + "1" + "010" + "1" + "0001" + "010" + "001" + BT[2] + WT[0],
        r0 + "1" + "010" + "1" + "0001" + "010" + "001" + BT[1] + WT[0],
        r0 + "1" + "010" + "1" + "0001" + "010" + "001" + BT[0] + WT[1],
        r0 + "1" + "010" + "1" + "0001" + "010" + "001" + WT[1] + BT[0],
        r0 + "1" + "010" + "1" + "1" + "1" + "1",
        "001" + WT[12] + BT[0],
        "001" + WT[4] + BT[9],
        "001" + WT[4] + BT[6] + "1" + "1",
        "001" + WT[10] + BT[0] + "1",
        "1" + "0000011" + "1",
        "1" + "0000010" + "0000010" + "1",
        "001" + WT[2] + BT[2] + "0000011" + "1",
    ]:
        D(dict(p9), bits(b))
        D(dict(p9, BlackIs1=True), bits(b))
    # Runs of every length: a black run after a white one, 1D and 2D.
    for n in (1, 63, 64, 65, 127, 128, 1727, 1728, 1729, 1791, 1792, 2559, 2560, 2561, 4000):
        cols = n + 3
        img = bytearray()
        row = ([1] * 3 + [0] * n)[:cols]
        row += [0] * (-len(row) % 8)
        img = bytes(int("".join(map(str, row[i : i + 8])), 2) for i in range(0, len(row), 8))
        for k in (0, -1):
            cases.append(("E", {"K": k, "Columns": cols, "Rows": 1}, img))
    # Random images from gs's encoder.
    items = []
    for _ in range(70):
        cols = rng.choice([1, 2, 7, 8, 9, 10, 16, 17, 31, 64, 100, 200])
        rows = rng.randint(1, 8)
        k = rng.choice([-1, -1, 0, 0, 1, 3, 4])
        p = {"K": k, "Columns": cols, "Rows": rows}
        if rng.random() < 0.3:
            p["EndOfLine"] = True
        if rng.random() < 0.3:
            p["EncodedByteAlign"] = True
        if rng.random() < 0.3:
            p["EndOfBlock"] = False
        if rng.random() < 0.2:
            p["BlackIs1"] = True
        items.append((rand_img(rng, cols, rows), p))
    items.append((rand_img(rng, 1728, 3), {"K": 0, "Columns": 1728, "Rows": 3}))
    items.append((rand_img(rng, 1728, 3), {"K": -1, "Columns": 1728, "Rows": 3}))
    enc = gs_encode_all(gs, items)
    for (img, p), e in zip(items, enc):
        D(dict(p), e)
        if len(e) > 1 and p["Columns"] < 1000:
            b = bytearray(e)
            D(dict(p), bytes(b[: rng.randrange(1, len(b))]))
            c = bytearray(b)
            i = rng.randrange(len(c))
            c[i] ^= 1 << rng.randrange(8)
            D(dict(p), bytes(c))
            c = bytearray(b)
            del c[rng.randrange(len(c))]
            D(dict(p), bytes(c))
            D(dict(p), bytes(b) + bytes(rng.randrange(256) for _ in range(rng.randint(1, 4))))
            q = dict(p)
            q["EndOfBlock"] = not q.get("EndOfBlock", True)
            D(q, e)
            q = dict(p)
            q["K"] = rng.choice([-1, 0, 2])
            D(q, e)
    for p, data in tiff_strips():
        D(p, data)
    # F: where the filter leaves the program's file.
    for (img, p), e in list(zip(items, enc))[:30]:
        cases.append(("F", dict(p), e))
    return cases


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--gs", default="gs")
    ap.add_argument("--check", action="store_true")
    a = ap.parse_args()
    v = subprocess.run([a.gs, "--version"], capture_output=True, text=True).stdout.strip()
    if v != "10.07.1":
        sys.exit(f"gs {v}: the expectations are gs 10.07.1's")
    cases = build_cases(a.gs)
    # E cases (one row each): encode with gs from the packed image
    fixed = []
    for kind, p, data in cases:
        if kind == "E":
            enc = gs_encode_all(a.gs, [(data, p)])[0]
            fixed.append(("D", p, enc))
        else:
            fixed.append((kind, p, data))
    cases = fixed
    dec = gs_decode_all(a.gs, [(pdict(p), d) for k, p, d in cases if k == "D"])
    lines = []
    di = 0
    for kind, p, data in cases:
        if kind == "D":
            h, err = dec[di]
            di += 1
            lines.append(f"D\t{pdict(p)}\t{data.hex()}\t{h}\t{err}")
        else:
            lines.append(f"F\t{pdict(p)}\t{data.hex()}\t{gs_file_case(a.gs, pdict(p), data)}")
    text = HEADER + "\n".join(lines) + "\n"
    if a.check:
        old = open(OUT).read()
        print("same" if old == text else "DIFFERENT")
        return
    open(OUT, "w").write(text)
    print(f"wrote {len(lines)} cases to {OUT}")


if __name__ == "__main__":
    main()
