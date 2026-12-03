#!/usr/bin/env python3
"""Regenerate tests/data/encode_cases.txt, the encode filter fixtures (#1685).

Not used by normal tests. It needs Ghostscript 10.07.1 (`gs`), which runs
every case and says what it writes:

    python3 scripts/gen_encode_cases.py [--gs gs] [--check]

`--check` regenerates the whole file in memory and says `same` or
`DIFFERENT` against the one on disk, without writing. CI's gs is older, so
tests/encode_filters.rs compares against the pinned values only.

Each line is `name <TAB> program <TAB> expected`. The program runs after
`PRELUDE` (below; tests/encode_filters.rs has the same text) inside
`{ ... } stopped`, and an error prints `<NL>%ERR name`. `expected` is
everything the program wrote to `%stdout`: hex when it is short, else
`len:N:fnv:H` (its length and its 64-bit FNV-1a hash). `OUTFILE` in a
program is a disk file the test names; a disk case prints the file back.
"""

import argparse
import os
import subprocess
import sys
import tempfile

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
OUT = os.path.join(ROOT, "tests", "data", "encode_cases.txt")

# Keep in step with PRELUDE in tests/encode_filters.rs.
PRELUDE = (
    "/seed 1 def "
    "/rnd { /seed seed 1103515245 mul 12345 add 2147483648 mod def seed -16 bitshift 255 and } def "
    "/gen { /seed exch def /kind exch def /n exch def /s n string def /i 0 def "
    "{ i n ge { exit } if "
    "kind 0 eq { s i rnd put /i i 1 add def } if "
    "kind 1 eq { rnd /b exch def rnd 3 mod 0 eq { rnd 1 add } { rnd 7 mod 1 add } ifelse "
    "{ i n ge { exit } if s i b put /i i 1 add def } repeat } if "
    "kind 2 eq { s i rnd 3 and 97 add put /i i 1 add def } if "
    "kind 3 eq { s i rnd 23 mod 0 eq { rnd } { 0 } ifelse put /i i 1 add def } if "
    "} loop s } def "
    "/FL false def "
    "/W { /c exch def /d exch def /f exch def /o 0 def "
    "{ o d length ge { exit } if d length o sub c 2 copy gt { exch } if pop /k exch def "
    "f d o k getinterval writestring /o o k add def FL { f flushfile } if } loop } def "
    "/dots { { (.) print } repeat } def "
)

FILTERS = [
    "/NullEncode",
    "/ASCIIHexEncode",
    "/ASCII85Encode",
    "0 /RunLengthEncode",
    "1 /RunLengthEncode",
    "7 /RunLengthEncode",
    "128 /RunLengthEncode",
    "1000 /RunLengthEncode",
    "/LZWEncode",
    "<< /EarlyChange 0 >> /LZWEncode",
]


def wrap(prog):
    return (
        "{ " + prog + " } stopped { (\\n%ERR ) print $error /errorname get 40 string cvs print } if flush"
    )


def run_gs(gs, prog, outfile):
    with tempfile.TemporaryDirectory() as d:
        path = os.path.join(d, "case.ps")
        with open(path, "w") as f:
            f.write(PRELUDE + "\n" + wrap(prog.replace("OUTFILE", outfile)) + "\n")
        r = subprocess.run(
            [gs, "-q", "-dNODISPLAY", "-dNOSAFER", "-dBATCH", "-dNOPAUSE", path],
            capture_output=True,
            timeout=120,
        )
        return r.stdout


def fnv(data):
    h = 0xCBF29CE484222325
    for b in data:
        h ^= b
        h = (h * 0x100000001B3) & 0xFFFFFFFFFFFFFFFF
    return h


def expected(data):
    if len(data) <= 300:
        return data.hex() if data else "-"
    return "len:%d:fnv:%016x" % (len(data), fnv(data))


def a85_word(digits):
    w = 0
    for d in digits:
        w = w * 85 + d
    return w.to_bytes(4, "big")


def hexs(b):
    return "<" + b.hex() + ">"


def cases():
    out = []

    def add(name, prog):
        out.append((name, prog))

    # Each filter over %stdout: data kinds and sizes around every boundary.
    sizes = [0, 1, 2, 3, 4, 5, 31, 32, 33, 64, 127, 128, 129, 300, 2047, 2048, 2049, 5000]
    for fi, flt in enumerate(FILTERS):
        for kind in range(4):
            for n in sizes:
                if n > 300 and kind == 3 and fi % 2:
                    continue
                add(
                    f"size {flt} k{kind} n{n}",
                    f"/F (%stdout) (w) file {flt} filter def F {n} {kind} {n + fi + 7} gen 65536 W F closefile",
                )
        # Big inputs: LZW resets, long runs, many lines (under the test's
        # 64 KiB capture of %stdout).
        for kind in range(3):
            add(
                f"big {flt} k{kind}",
                f"/F (%stdout) (w) file {flt} filter def F 30000 {kind} {fi * 3 + kind} gen 65536 W F closefile",
            )
        # Write patterns: one byte at a time, odd chunks, flushfile between.
        for chunk, flush in [(1, False), (3, True), (100, True), (999, False), (2047, True)]:
            add(
                f"chunks {flt} c{chunk} f{int(flush)}",
                f"/FL {'true' if flush else 'false'} def /F (%stdout) (w) file {flt} filter def "
                f"F 3000 1 {chunk} gen {chunk} W F closefile",
            )
        # Output interleaved with print, and %stdout's buffer part full.
        for k in [1, 50, 127, 129]:
            for n in [500, 1000, 2000]:
                add(
                    f"fill {flt} k{k} n{n}",
                    f"{k} dots /F (%stdout) (w) file {flt} filter def F {n} 0 {k + n} gen 1 W "
                    f"(|) print F closefile (|) print",
                )

    # Chains: one encode filter over another, with prints between writes.
    tops = ["/ASCIIHexEncode", "/ASCII85Encode", "3 /RunLengthEncode", "/LZWEncode", "/NullEncode"]
    mids = ["/NullEncode", "/ASCII85Encode", "/ASCIIHexEncode", "0 /RunLengthEncode", "/LZWEncode"]
    for mid in mids:
        for top in tops:
            for n in [700, 5000]:
                add(
                    f"chain {mid} under {top} n{n}",
                    f"/t (%stdout) (w) file {mid} filter def /f t {top} filter def "
                    f"0 1 {n - 1} {{ dup dup 7 mul exch 300 idiv add 256 mod f exch write 97 mod 0 eq {{ (|) print }} if }} for "
                    f"f closefile (|) print t closefile",
                )
    add(
        "chain three deep",
        "/a (%stdout) (w) file /ASCII85Encode filter def /b a /LZWEncode filter def "
        "/c b 0 /RunLengthEncode filter def c 9000 1 5 gen 333 W c closefile (|) print b closefile (|) print a closefile",
    )
    add(
        "chain flushfile reaches the bottom",
        "/a (%stdout) (w) file /ASCII85Encode filter def /b a /ASCIIHexEncode filter def "
        "b (hello world) writestring b flushfile (|) print b closefile (|) print a closefile",
    )
    add(
        "chain closefile leaves the target open",
        "/a (%stdout) (w) file /ASCIIHexEncode filter def /b a /ASCII85Encode filter def "
        "b (abcdefg) writestring b closefile a status ( ) print = a closefile a status =",
    )
    add(
        "CloseTarget closes the target",
        "/a (%stdout) (w) file /ASCIIHexEncode filter def /b a << /CloseTarget true >> /ASCII85Encode filter def "
        "b (abcdefg) writestring b closefile a status ( ) print = b status =",
    )
    add(
        "CloseTarget with RunLengthEncode",
        "/a (%stdout) (w) file /ASCIIHexEncode filter def /b a << /CloseTarget true >> 0 /RunLengthEncode filter def "
        "b (aaaaabc) writestring b closefile a status =",
    )

    # String targets: filled from the start, an ioerror past the end.
    for flt in FILTERS:
        for n, size in [(10, 64), (10, 21), (10, 20), (10, 12), (10, 5), (40, 81), (40, 70), (3000, 7000), (3000, 3000)]:
            add(
                f"string {flt} n{n} s{size}",
                f"/S {size} string def /F S {flt} filter def "
                f"{{ F {n} 0 {n} gen writestring F closefile }} stopped {{ (E ) print }} if F status = S print",
            )
        add(
            f"string flushfile {flt}",
            f"/S 200 string def /F S {flt} filter def F (abc) writestring F flushfile F (abc) writestring F closefile S print",
        )
    add(
        "string target is the string written",
        "/S 40 string def S 0 (hello) putinterval /F S /NullEncode filter def F S 0 10 getinterval writestring F closefile S print",
    )

    # Disk targets: gs's 2048-byte buffer for the file.
    for flt in ["/ASCIIHexEncode", "/ASCII85Encode", "0 /RunLengthEncode"]:
        for k in [0, 1, 50, 2047, 2500]:
            for n in [1000, 2000]:
                add(
                    f"disk {flt} k{k} n{n}",
                    f"/G (OUTFILE) (w) file def G {k} 2 {k} gen writestring /F G {flt} filter def "
                    f"F {n} 0 {n + k} gen 65536 W F closefile G closefile "
                    f"(OUTFILE) (r) file 100000 string readstring pop print",
                )

    # ASCII85: lines that would start with %% or %!, and z at the line end.
    pct = a85_word([4, 4, 10, 10, 10])
    bang = a85_word([4, 0, 10, 10, 10])
    ppp = a85_word([4, 4, 4, 10, 10])
    pppb = a85_word([4, 4, 4, 0, 10])
    pppp = a85_word([4, 4, 4, 4, 4])
    endp = a85_word([10, 10, 10, 10, 4])
    lonep = a85_word([4, 10, 10, 10, 10])
    filler = a85_word([10, 10, 10, 10, 10])
    for special_name, special in [("%%", pct), ("%!", bang), ("%%%", ppp), ("%%%!", pppb), ("%%%%%", pppp), ("%x", lonep)]:
        for k in [0, 1, 13, 14, 15, 16, 29, 30]:
            for before in [filler, endp]:
                data = before * k + special + filler
                add(
                    f"a85 {special_name} after {k} {'%' if before == endp else 'x'}",
                    f"/F (%stdout) (w) file /ASCII85Encode filter def F {hexs(data)} writestring F closefile",
                )
    for k in range(10, 17):
        for zeros in [1, 2, 5]:
            data = filler * k + b"\0\0\0\0" * zeros + filler
            add(
                f"a85 z after {k} x{zeros}",
                f"/F (%stdout) (w) file /ASCII85Encode filter def F {hexs(data)} writestring F closefile",
            )
    for k in [0, 14, 15]:
        for tail in [b"\x0a", b"\x0a\x0b", b"\x0a\x0b\x0c", pct[:1], pct[:2], pct[:3], bang[:3]]:
            for before in [filler, endp]:
                data = before * k + tail
                add(
                    f"a85 tail {tail.hex()} after {k} {'%' if before == endp else 'x'}",
                    f"/F (%stdout) (w) file /ASCII85Encode filter def F {hexs(data)} writestring F closefile",
                )

    # Operands and parameters, as gs checks them.
    probes = [
        "(%stdout) (w) file /ASCIIHexEncode filter type =",
        "(abc) /ASCIIHexEncode filter type =",
        "(abc) readonly /ASCIIHexEncode filter",
        "5 /ASCIIHexEncode filter",
        "(abc) /ASCIIHexDecode filter /ASCIIHexEncode filter",
        "(%stdout) (w) file dup closefile /ASCIIHexEncode filter",
        "(%stdout) (w) file << /CloseTarget 1 >> /ASCIIHexEncode filter",
        "(%stdout) (w) file << /Foo 1 >> /ASCII85Encode filter type =",
        "(%stdout) (w) file /RunLengthEncode filter",
        "/RunLengthEncode filter",
        "(%stdout) (w) file 1.0 /RunLengthEncode filter",
        "(%stdout) (w) file -1 /RunLengthEncode filter",
        "(%stdout) (w) file 4294967296 /RunLengthEncode filter",
        "(%stdout) (w) file 4294967295 /RunLengthEncode filter type =",
        "(%stdout) (w) file (x) /RunLengthEncode filter",
        "(%stdout) (w) file 3 << /CloseTarget true >> /RunLengthEncode filter",
        "(%stdout) (w) file << /EndOfData 1 >> 0 /RunLengthEncode filter",
        "(%stdout) (w) file << /EndOfData false >> 0 /RunLengthEncode filter dup (aaab) writestring closefile",
        "(%stdout) (w) file << /EarlyChange 2 >> /LZWEncode filter",
        "(%stdout) (w) file << /EarlyChange 1.0 >> /LZWEncode filter type =",
        "(%stdout) (w) file << /EarlyChange 0.5 >> /LZWEncode filter",
        "(%stdout) (w) file << /EarlyChange (x) >> /LZWEncode filter",
        "(%stdout) (w) file << /InitialCodeLength 12 >> /LZWEncode filter",
        "(%stdout) (w) file << /FirstBitLowOrder 1 >> /LZWEncode filter",
        "(%stdout) (w) file << /BlockData 1 >> /LZWEncode filter",
        "(%stdout) (w) file << /Predictor 3 >> /LZWEncode filter",
        "(%stdout) (w) file << /Predictor 16 >> /LZWEncode filter",
        "(%stdout) (w) file << /Predictor 1 >> /LZWEncode filter dup (aaaaaaaaaa) writestring closefile",
        "(%stdout) (w) file /ASCIIHexEncode filter dup (A) writehexstring closefile",
        "(%stdout) (w) file /ASCIIHexEncode filter dup 65 write closefile",
        "(%stdout) (w) file /ASCIIHexEncode filter dup closefile dup closefile status =",
        "(%stdout) (w) file /ASCIIHexEncode filter dup status =",
        "(%stdout) (w) file /ASCIIHexEncode filter dup fileposition",
        "(%stdout) (w) file /ASCIIHexEncode filter (hello) writestring (|) print",
        "(%stdout) (w) file /ASCIIHexEncode filter dup (hello) writestring dup flushfile (|) print closefile",
        "(%stdout) (w) file /ASCII85Encode filter dup (hi) writestring dup flushfile (|) print closefile",
        "(%stdout) (w) file /ASCIIHexEncode filter dup (abc) writestring dup resetfile dup (d) writestring closefile",
        "(%stdout) (w) file /ASCII85Encode filter dup 2050 0 3 gen writestring dup resetfile dup (xy) writestring closefile",
        "(%stdout) (w) file /ASCIIHexEncode filter dup 2100 0 4 gen writestring dup resetfile dup (xy) writestring closefile",
        "(%stdout) (w) file 0 /RunLengthEncode filter dup (aaaab) writestring dup resetfile dup (cc) writestring closefile",
        "(%stdout) (w) file /ASCIIHexEncode filter dup closefile dup resetfile status =",
    ]
    for i, p in enumerate(probes):
        add(f"probe {i}", p)
    return out


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--gs", default="gs")
    ap.add_argument("--check", action="store_true")
    a = ap.parse_args()
    ver = subprocess.run([a.gs, "--version"], capture_output=True, text=True).stdout.strip()
    if ver != "10.07.1":
        print(f"warning: gs is {ver}, the cases are pinned to 10.07.1", file=sys.stderr)
    lines = [
        "# Encode filter cases for tests/encode_filters.rs (#1685). Every expectation is what gs 10.07.1",
        "# (`gs -q -dNODISPLAY -dNOSAFER -dBATCH -dNOPAUSE`) wrote for the case. Regenerate with",
        "# scripts/gen_encode_cases.py (it needs gs; `--check` compares without writing).",
        "# name <TAB> program <TAB> stdout (hex, - for none, or len:N:fnv:H for a long one)",
    ]
    with tempfile.TemporaryDirectory() as d:
        outfile = os.path.join(d, "out.bin")
        for name, prog in cases():
            assert "\t" not in prog and "\n" not in prog
            lines.append(f"{name}\t{prog}\t{expected(run_gs(a.gs, prog, outfile))}")
    text = "\n".join(lines) + "\n"
    if a.check:
        old = open(OUT).read() if os.path.exists(OUT) else ""
        print("same" if old == text else "DIFFERENT")
        return
    with open(OUT, "w") as f:
        f.write(text)
    print(f"wrote {len(lines) - 4} cases to {OUT}")


if __name__ == "__main__":
    main()
