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
    ccitt_cases(add)
    predictor_cases(add)
    return out


def rows_of_runs(columns, rows, black_is_1=False):
    """Rows of `columns` pixels from lists of run lengths (white first), as
    the encoder takes them: BlackIs1 false has 0 for black."""
    out = b""
    for runs in rows:
        bits = []
        black = False
        for r in runs:
            bits += [black] * r
            black = not black
        bits = (bits + [black] * columns)[:columns]
        bits += [False] * (-columns % 8)
        row = bytearray()
        for i in range(0, len(bits), 8):
            v = 0
            for b in bits[i : i + 8]:
                v = v * 2 + (1 if b == black_is_1 else 0)
            row.append(v)
        out += bytes(row)
    return out


def ccitt_cases(add):
    """CCITTFaxEncode: every mode and flag, the row widths around a byte,
    the run tables' make-up codes, gs's buffers, chains, strings, probes."""
    enc = "/F (%stdout) (w) file << {} >> /CCITTFaxEncode filter def "

    # Every combination of the flags, over a few images.
    for k in [0, -1, 1, 2, 4]:
        for eol in [False, True]:
            for eba in [False, True]:
                for eob in [True, False]:
                    for black in [False, True]:
                        d = f"/Columns 61 /K {k} /EndOfLine {str(eol).lower()} /EncodedByteAlign {str(eba).lower()} /EndOfBlock {str(eob).lower()} /BlackIs1 {str(black).lower()}"
                        for kind, n in [(1, 8 * 23), (3, 8 * 9 + 5)]:
                            add(
                                f"ccitt flags K{k} eol{int(eol)} eba{int(eba)} eob{int(eob)} b{int(black)} k{kind}",
                                enc.format(d) + f"F {n} {kind} {k + 50} gen writestring F closefile",
                            )
    # Row widths around a byte, each kind of image, 1-D and 2-D.
    for columns in [1, 2, 7, 8, 9, 15, 16, 17, 31, 32, 33, 100, 1728, 2600]:
        raster = (columns + 7) // 8
        for k in [0, -1, 3]:
            for kind in range(4):
                n = raster * max(3, 600 // raster)
                add(
                    f"ccitt width {columns} K{k} k{kind}",
                    enc.format(f"/Columns {columns} /K {k}") + f"F {n} {kind} {columns + kind} gen writestring F closefile",
                )
        for fill in ["00", "ff", "55", "aa", "0f", "f0"]:
            add(
                f"ccitt width {columns} fill {fill}",
                enc.format(f"/Columns {columns} /K -1") + f"F {raster * 5} string dup length 1 sub 0 1 3 -1 roll {{ 1 index exch 16#{fill} put }} for writestring F closefile",
            )
    # The run tables: make-up codes up to 2560, and runs past it.
    lengths = [63, 64, 65, 127, 128, 1663, 1664, 1727, 1728, 1729, 1791, 1792, 2559, 2560, 2561, 2623, 2624, 2625, 5183, 5184, 5185, 7000]
    columns = 7300
    rows = []
    for r in lengths:
        rows.append([r, r])
        rows.append([0, r, 3])
        rows.append([1, r, r])
    for k in [0, -1, 2]:
        for black in [False, True]:
            data = rows_of_runs(columns, rows, black)
            for i in range(0, len(rows), 6):
                part = data[i * 913 : (i + 6) * 913]
                add(
                    f"ccitt runs K{k} b{int(black)} rows {i}",
                    enc.format(f"/Columns {columns} /K {k} /BlackIs1 {str(black).lower()}") + f"F {hexs(part)} writestring F closefile",
                )
    # 2-D modes: rows that pass, vertical offsets of every size, and changes
    # at the row's end (the sentinel bits decide b1 there).
    pats = [[5, 5, 5, 5], [6, 5, 5, 5], [4, 5, 5, 5], [7, 2, 7, 2], [2, 9, 2, 9], [10, 1, 1, 1, 10], [0, 30, 2], [29, 2], [30, 1], [31], [0, 31], [28, 3], [1, 1, 1, 1, 1, 1, 1, 1, 1, 1]]
    for columns in [31, 32]:
        for black in [False, True]:
            for a in range(len(pats)):
                data = rows_of_runs(columns, [pats[a], pats[(a + 1) % len(pats)], pats[(a + 5) % len(pats)], pats[a]], black)
                for k in [-1, 2]:
                    add(
                        f"ccitt 2d {columns} b{int(black)} K{k} p{a}",
                        enc.format(f"/Columns {columns} /K {k} /BlackIs1 {str(black).lower()}") + f"F {hexs(data)} writestring F closefile",
                    )
    # DecodedByteAlign pads each row; FirstBitLowOrder reverses the bytes.
    for columns in [5, 12, 17, 40]:
        for align in [1, 2, 4, 8, 16]:
            # gs encodes every bit of the padded row but sizes its buffer for
            # `Columns`: a row much wider than that overruns it (undefined in
            # gs, so not pinned; pscat keeps such a row in a buffer of its own).
            raster = -(-((columns + 7) // 8) // align) * align
            if raster * 8 - (-columns % 8) - columns > 16:
                continue
            for k in [0, -1]:
                add(
                    f"ccitt align {columns} a{align} K{k}",
                    enc.format(f"/Columns {columns} /DecodedByteAlign {align} /K {k}") + f"F 300 1 {columns + align} gen writestring F closefile",
                )
    for k in [0, -1, 2]:
        for eba in ["false", "true"]:
            add(
                f"ccitt reversed K{k} eba {eba}",
                enc.format(f"/Columns 50 /K {k} /FirstBitLowOrder true /EncodedByteAlign {eba} /EndOfLine true") + "F 350 1 9 gen writestring F closefile",
            )
    # A row not complete at the end is dropped.
    for extra in [0, 1, 7, 12]:
        add(
            f"ccitt partial row {extra}",
            enc.format("/Columns 100 /K -1") + f"F {13 * 4 + extra} 1 3 gen writestring F closefile",
        )
    # gs's buffers: one byte at a time, flushfile between, print between,
    # rows wider than %stdout's buffer, and a disk file's 2048 bytes.
    for columns in [64, 300, 1728]:
        for chunk, flush in [(1, False), (7, True), (500, True), (3000, False)]:
            add(
                f"ccitt chunks {columns} c{chunk} f{int(flush)}",
                f"/FL {'true' if flush else 'false'} def " + enc.format(f"/Columns {columns} /K -1") + f"F 3000 1 {chunk} gen {chunk} W F closefile",
            )
        for k in [1, 60, 127]:
            add(
                f"ccitt fill {columns} k{k}",
                f"{k} dots " + enc.format(f"/Columns {columns} /K 0") + f"F 2000 0 {k} gen 1 W (|) print F closefile (|) print",
            )
    for columns in [100, 1728, 2600]:
        for k in [0, 2047]:
            add(
                f"ccitt disk {columns} k{k}",
                f"/G (OUTFILE) (w) file def G {k} 2 {k} gen writestring /F G << /Columns {columns} /K -1 >> /CCITTFaxEncode filter def "
                f"F 6000 0 {columns} gen 333 W F closefile G closefile (OUTFILE) (r) file 100000 string readstring pop print",
            )
    # Strings too short, chains, CloseTarget.
    for size in [3, 20, 100, 700]:
        add(
            f"ccitt string s{size}",
            f"/S {size} string def /F S << /Columns 40 /K -1 >> /CCITTFaxEncode filter def "
            "{ F 500 1 4 gen writestring F closefile } stopped { (E ) print } if F status = S print",
        )
    for top in ["/ASCIIHexEncode", "/ASCII85Encode", "0 /RunLengthEncode", "/LZWEncode"]:
        add(
            f"ccitt over {top}",
            f"/t (%stdout) (w) file {top} filter def /F t << /Columns 77 /K 2 >> /CCITTFaxEncode filter def "
            "F 3000 1 6 gen 100 W F closefile (|) print t closefile",
        )
        add(
            f"ccitt under {top}",
            "/t (%stdout) (w) file << /Columns 77 /K -1 /CloseTarget true >> /CCITTFaxEncode filter def "
            f"/F t {top} filter def F 1000 3 6 gen 100 W F closefile t status =",
        )
    probes = [
        "(%stdout) (w) file /CCITTFaxEncode filter",
        "/CCITTFaxEncode filter",
        "<< >> /CCITTFaxEncode filter",
        "(%stdout) (w) file << >> /CCITTFaxEncode filter type =",
        "5 << >> /CCITTFaxEncode filter",
        "(abc) readonly << >> /CCITTFaxEncode filter",
        "(%stdout) (w) file << /Columns 8.0 >> /CCITTFaxEncode filter",
        "(%stdout) (w) file << /Columns -1 >> /CCITTFaxEncode filter",
        "(%stdout) (w) file << /Columns 54613334 >> /CCITTFaxEncode filter",
        "(%stdout) (w) file << /Columns 54613333 >> /CCITTFaxEncode filter type =",
        "(%stdout) (w) file << /K 1000001 >> /CCITTFaxEncode filter",
        "(%stdout) (w) file << /K -1000000 >> /CCITTFaxEncode filter type =",
        "(%stdout) (w) file << /K 1.0 >> /CCITTFaxEncode filter",
        "(%stdout) (w) file << /Rows -1 >> /CCITTFaxEncode filter",
        "(%stdout) (w) file << /Rows 1000001 >> /CCITTFaxEncode filter",
        "(%stdout) (w) file << /DamagedRowsBeforeError -1 >> /CCITTFaxEncode filter",
        "(%stdout) (w) file << /DecodedByteAlign 3 >> /CCITTFaxEncode filter",
        "(%stdout) (w) file << /DecodedByteAlign 32 >> /CCITTFaxEncode filter",
        "(%stdout) (w) file << /DecodedByteAlign 0 >> /CCITTFaxEncode filter",
        "(%stdout) (w) file << /Uncompressed 1 >> /CCITTFaxEncode filter",
        "(%stdout) (w) file << /Uncompressed true >> /CCITTFaxEncode filter type =",
        "(%stdout) (w) file << /ErrsAsEOD 1 >> /CCITTFaxEncode filter",
        "(%stdout) (w) file << /BlackIs1 1 >> /CCITTFaxEncode filter",
        "(%stdout) (w) file << /FirstBitLowOrder 0 >> /CCITTFaxEncode filter",
        "(%stdout) (w) file << /K 2000000 /BlackIs1 1 >> /CCITTFaxEncode filter",
        "(%stdout) (w) file << /K 2000000 /CloseTarget 1 >> /CCITTFaxEncode filter",
        "5 << /K 2000000 >> /CCITTFaxEncode filter",
        "5 << /CloseTarget 1 >> /CCITTFaxEncode filter",
        "(%stdout) (w) file << /Columns 8 >> /CCITTFaxEncode filter dup 255 write dup flushfile (|) print closefile",
        "(%stdout) (w) file << /Columns 8 >> /CCITTFaxEncode filter dup (ab) writestring dup resetfile dup (c) writestring closefile",
        "(%stdout) (w) file << /Columns 8 /EndOfBlock false >> /CCITTFaxEncode filter closefile",
        "(%stdout) (w) file << /Columns 8 >> /CCITTFaxEncode filter closefile",
        "(%stdout) (w) file << /Columns 8 /K 1 >> /CCITTFaxEncode filter closefile",
        "(%stdout) (w) file << /Columns 8 /K -1 >> /CCITTFaxEncode filter closefile",
    ]
    for i, prog in enumerate(probes):
        add(f"ccitt probe {i}", prog)


def predictor_cases(add):
    """LZWEncode's predictors: PixelDifferenceEncode (2) and
    PNGPredictorEncode (10 to 15) over every component size, partial pixels
    and rows, gs's buffers, CloseTarget, probes."""

    def lzw(d):
        return f"/F (%stdout) (w) file << {d} >> /LZWEncode filter def "

    for bpc in [1, 2, 4, 8, 16]:
        for colors in [1, 2, 3, 4, 5, 7, 8, 9, 12, 16, 33, 60]:
            for columns in [1, 3, 10]:
                row = (colors * bpc * columns + 7) // 8
                for extra in [0, 1, 5]:
                    n = row * 4 + extra
                    if n > 3000:
                        continue
                    add(
                        f"pdiff b{bpc} c{colors} w{columns} x{extra}",
                        lzw(f"/Predictor 2 /BitsPerComponent {bpc} /Colors {colors} /Columns {columns}")
                        + f"F {n} 0 {bpc + colors + columns} gen writestring F closefile",
                    )
    for pred in range(10, 16):
        for bpc in [1, 2, 4, 8, 16]:
            for colors in [1, 3, 4, 7]:
                for columns in [1, 5, 33]:
                    row = (colors * bpc * columns + 7) // 8
                    for extra in [0, 3]:
                        n = row * 3 + extra
                        add(
                            f"png p{pred} b{bpc} c{colors} w{columns} x{extra}",
                            lzw(f"/Predictor {pred} /BitsPerComponent {bpc} /Colors {colors} /Columns {columns}")
                            + f"F {n} 0 {pred + bpc + colors} gen writestring F closefile",
                        )
        add(
            f"png p{pred} c256",
            lzw(f"/Predictor {pred} /Colors 256 /Columns 3") + "F 2000 0 5 gen writestring F closefile",
        )
    # gs's buffers: big data, writes of one byte and odd chunks with
    # flushfile, print between, a disk file; EarlyChange 0.
    for d in [
        "/Predictor 2 /Colors 3 /Columns 100",
        "/Predictor 2 /Colors 3 /BitsPerComponent 16 /Columns 33",
        # A row whose bytes are not whole pixels (Colors 5 at 4 bits, 33
        # columns) leaves its last byte untaken until the data ends, so gs
        # loops forever on a full buffer; 32 columns do not.
        "/Predictor 2 /Colors 5 /BitsPerComponent 4 /Columns 32",
        "/Predictor 11 /Colors 3 /Columns 100",
        "/Predictor 12 /Colors 4 /Columns 77",
        "/Predictor 13 /Colors 2 /BitsPerComponent 16 /Columns 50",
        "/Predictor 14 /Colors 3 /Columns 2000",
        "/Predictor 15 /Columns 5 /EarlyChange 0",
    ]:
        for kind in range(3):
            add(f"predict big {d} k{kind}", lzw(d) + f"F 20000 {kind} {kind + 3} gen 65536 W F closefile")
        for chunk, flush in [(1, False), (2, True), (7, True), (999, False), (2047, True)]:
            add(
                f"predict chunks {d} c{chunk} f{int(flush)}",
                f"/FL {'true' if flush else 'false'} def " + lzw(d) + f"F 3000 1 {chunk} gen {chunk} W F closefile",
            )
        for k in [1, 127]:
            add(
                f"predict fill {d} k{k}",
                f"{k} dots " + lzw(d) + f"F 1500 0 {k} gen 1 W (|) print F closefile (|) print",
            )
        add(
            f"predict disk {d}",
            f"/G (OUTFILE) (w) file def G 100 2 1 gen writestring /F G << {d} >> /LZWEncode filter def "
            "F 7000 0 1 gen 333 W F closefile G closefile (OUTFILE) (r) file 100000 string readstring pop print",
        )
        add(
            f"predict string {d}",
            f"/S 300 string def /F S << {d} >> /LZWEncode filter def "
            "{ F 1000 1 4 gen writestring F closefile } stopped { (E ) print } if F status = S print",
        )
    # The LZW filter under the predictor: closed with it, CloseTarget
    # carried up, resetfile, and output after.
    for ct in ["true", "false"]:
        for pred in [2, 12]:
            add(
                f"predict close target {ct} p{pred}",
                f"/a (%stdout) (w) file /ASCIIHexEncode filter def /F a << /Predictor {pred} /Colors 3 /Columns 4 /CloseTarget {ct} >> /LZWEncode filter def "
                "F 500 0 2 gen writestring F closefile a status = F status = a status { a (tail) writestring a closefile } if",
            )
            add(
                f"predict print after close {ct} p{pred}",
                f"/F (%stdout) (w) file << /Predictor {pred} /Colors 3 /Columns 4 /CloseTarget {ct} >> /LZWEncode filter def "
                "F 3000 0 2 gen writestring F closefile (|) print /G (%stdout) (w) file /ASCIIHexEncode filter def G 300 0 3 gen writestring G closefile",
            )
    for pred in [2, 11, 14]:
        add(
            f"predict resetfile p{pred}",
            lzw(f"/Predictor {pred} /Colors 3 /Columns 4") + "F 2500 0 3 gen writestring F resetfile F (abcdef) writestring F closefile",
        )
        add(
            f"predict flushfile p{pred}",
            lzw(f"/Predictor {pred} /Colors 3 /Columns 4") + "F (abcdefg) writestring F flushfile (|) print F (hij) writestring F closefile",
        )
    probes = [
        "(%stdout) (w) file << /Predictor 2 /Colors 61 >> /LZWEncode filter",
        "(%stdout) (w) file << /Predictor 2 /Colors 60 >> /LZWEncode filter type =",
        "(%stdout) (w) file << /Predictor 2 /Colors 0 >> /LZWEncode filter",
        "(%stdout) (w) file << /Predictor 2 /BitsPerComponent 3 >> /LZWEncode filter",
        "(%stdout) (w) file << /Predictor 2 /BitsPerComponent 32 >> /LZWEncode filter",
        "(%stdout) (w) file << /Predictor 2 /Columns 0 >> /LZWEncode filter",
        "(%stdout) (w) file << /Predictor 2 /Columns 2147483647 >> /LZWEncode filter type =",
        "(%stdout) (w) file << /Predictor 2 /Columns 2147483648 >> /LZWEncode filter",
        "(%stdout) (w) file << /Predictor 2 /Columns 2147483647 /Colors 2 >> /LZWEncode filter",
        "(%stdout) (w) file << /Predictor 2 /Columns 268435455 /Colors 1 /BitsPerComponent 8 >> /LZWEncode filter type =",
        "(%stdout) (w) file << /Predictor 2 /Colors 2.0 /Columns 3.0 >> /LZWEncode filter type =",
        "(%stdout) (w) file << /Predictor 2 /Colors 2.5 >> /LZWEncode filter",
        "(%stdout) (w) file << /Predictor 2 /Colors (x) >> /LZWEncode filter",
        "(%stdout) (w) file << /Predictor 2.0 >> /LZWEncode filter type =",
        "(%stdout) (w) file << /Predictor 12 /Colors 257 >> /LZWEncode filter",
        "(%stdout) (w) file << /Predictor 12 /Colors 256 >> /LZWEncode filter type =",
        "(%stdout) (w) file << /Predictor 12 /BitsPerComponent 0 >> /LZWEncode filter",
        "(%stdout) (w) file << /Predictor 12 /Columns 0 >> /LZWEncode filter",
        "(%stdout) (w) file << /Predictor 12 /Columns 4294967295 /BitsPerComponent 1 >> /LZWEncode filter type =",
        "(%stdout) (w) file << /Predictor 12 /Columns 4294967296 >> /LZWEncode filter",
        "(%stdout) (w) file << /Predictor 12 /Columns 3.0 >> /LZWEncode filter type =",
        "(%stdout) (w) file << /Predictor 12 /Columns 2.5 >> /LZWEncode filter",
        "5 << /Predictor 2 /Colors 61 >> /LZWEncode filter",
        "5 << /Predictor 2 >> /LZWEncode filter",
        "5 << /Predictor 12 /EarlyChange 2 >> /LZWEncode filter",
        "(%stdout) (w) file << /Predictor 2 /CloseTarget 1 >> /LZWEncode filter",
        "(%stdout) (w) file << /Predictor 2 /Colors 61 /CloseTarget 1 >> /LZWEncode filter",
        "(abc) readonly << /Predictor 12 >> /LZWEncode filter",
        "5 << /Predictor 2 /Columns 2147483647 /Colors 2 >> /LZWEncode filter",
        "(%stdout) (w) file << /Predictor 12 >> /LZWEncode filter dup (abc) writestring dup closefile status =",
        "(%stdout) (w) file << /Predictor 2 >> /LZWEncode filter closefile",
        "(%stdout) (w) file << /Predictor 10 >> /LZWEncode filter closefile",
    ]
    for i, prog in enumerate(probes):
        add(f"predict probe {i}", prog)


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
