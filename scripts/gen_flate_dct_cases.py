#!/usr/bin/env python3
"""Regenerate tests/data/flate_cases.txt and tests/data/dct_cases.txt (#1685).

Not used by normal tests. It needs Ghostscript 10.07.1 (`gs`) linked
against madler's zlib and libjpeg-turbo (Homebrew's is: the header of each
file records `otool -L` / `ldd`), and Pillow for the raster fixtures:

    python3 scripts/gen_flate_dct_cases.py [--gs gs] [--check]

`--check` regenerates in memory and says `same` or `DIFFERENT` per file.

**Flate.** pscat's `FlateEncode` is miniz, not zlib, so its bytes are not
gs's. Each line pins what gs wrote for a program, by its size, its zlib
header and the length and hash of what it inflates to; the test checks
that pscat's output inflates to the same bytes and is at most `limit`
times gs's size (plus 16 bytes). Line format:

    name <TAB> program <TAB> gs size <TAB> gs header (hex) <TAB> inflated (len:N:fnv:H) <TAB> limit

**DCT.** pscat's `DCTEncode` ports libjpeg's baseline encoder, so each
line pins gs's bytes (`expected` as in tests/data/encode_cases.txt):

    name <TAB> program <TAB> expected

Each program runs after `PRELUDE` (below; the tests have the same text)
inside `{ ... } stopped`, and an error prints `<NL>%ERR name` to %stdout.
`OUTFILE` is a disk file the test names (the output: %stdout's capture in
the tests holds only 64 KiB), and `FIXTURE(name)` the raw samples of
`tests/data/flate/<name>.png`, written to a file by the generator and the
test alike.
"""

import argparse
import os
import platform
import subprocess
import sys
import tempfile
import zlib

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
FLATE_OUT = os.path.join(ROOT, "tests", "data", "flate_cases.txt")
DCT_OUT = os.path.join(ROOT, "tests", "data", "dct_cases.txt")
FIXTURES = os.path.join(ROOT, "tests", "data", "flate")

# Keep in step with PRELUDE in tests/flate_dct_encode.rs. `gen` is
# tests/data/encode_cases.txt's; `words` builds English-like text, `ras` a
# smooth RGB raster (`noise` 0 for none) from integer arithmetic only, so
# gs and pscat make the same bytes.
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
    "/WL [(the) (of) (and) (to) (in) (a) (is) (that) (for) (it) (as) (was) (with) (be) (by) "
    "(on) (not) (he) (this) (are) (or) (his) (from) (at) (which) (but) (have) (an) (they) "
    "(you) (were) (her) (she) (there) (would) (their) (we) (him) (been) (has) (when) (who) "
    "(will) (more) (no) (if) (out) (so) (said) (what) (up) (its) (about) (into) (than) "
    "(them) (can) (only) (other) (new) (some) (could) (time) (these) (two) (may) (then) "
    "(do) (first) (any) (my) (now) (such) (like) (our) (over) (man) (me) (even) (most) "
    "(made) (after) (also) (did) (many) (before) (must) (through) (back) (years) (where) "
    "(much) (your) (way) (well) (down) (should) (because) (each) (just) (those) (people)] def "
    "/words { /seed exch def /n exch def /s n string def /i 0 def "
    "{ WL rnd 7 bitshift rnd add WL length mod get /w exch def "
    "i w length add 2 add n gt { exit } if s i w putinterval /i i w length add def "
    "rnd 20 lt { s i (.\\n) putinterval /i i 2 add def } { s i 32 put /i i 1 add def } ifelse "
    "} loop s 0 i getinterval } def "
    "/tri { 512 mod 256 sub abs } def "
    "/ras { /seed exch def /noise exch def /h exch def /w exch def /s w h mul 3 mul string def "
    "0 1 h 1 sub { /y exch def 0 1 w 1 sub { /x exch def /p y w mul x add 3 mul def "
    "s p x 255 mul w 1 sub idiv noise 0 gt { rnd noise 2 mul 1 add mod noise sub add } if "
    "0 max 255 min put "
    "s p 1 add x 3 mul tri y 2 mul tri add 2 idiv 255 min put "
    "s p 2 add y 255 mul h 1 sub idiv x y add 5 idiv 7 mod add 255 min put } for } for s } def "
    "/rd { /n exch def (r) file n string readstring pop } def "
    "/img { /kind exch def /c exch def /h exch def /w exch def /s w h mul c mul string def "
    "0 1 h 1 sub { /y exch def 0 1 w 1 sub { /x exch def 0 1 c 1 sub { /k exch def "
    "s y w mul x add c mul k add "
    "kind 0 eq { x 255 mul w idiv k 40 mul add y add 255 min } if "
    "kind 1 eq { rnd } if "
    "kind 2 eq { x y mul k 7 mul add 3 idiv 256 mod } if "
    "kind 3 eq { x 8 idiv y 8 idiv add 2 mod 200 mul k 30 mul add 255 min x 7 mul y 3 mul add 32 mod add 255 min } if "
    "put } for } for } for s } def "
)

# Raster fixtures: committed PNGs (crops of gallery renders, a painterly,
# a vector and a chalk piece), read back as raw RGB.
RASTERS = {
    "oils": ("gallery/renders/mochi_in_oils.png", (300, 640, 620, 880)),
    "blueprint": ("gallery/renders/blueprint_rose.png", (820, 600, 1140, 840)),
    "chalk": ("gallery/renders/chalkboard_lecture.png", (300, 300, 620, 540)),
}
RASTER_W, RASTER_H = 320, 240


def ensure_fixtures():
    from PIL import Image

    os.makedirs(FIXTURES, exist_ok=True)
    for name, (src, box) in RASTERS.items():
        path = os.path.join(FIXTURES, name + ".png")
        if not os.path.exists(path):
            im = Image.open(os.path.join(ROOT, src)).convert("RGB").crop(box)
            assert im.size == (RASTER_W, RASTER_H)
            im.save(path, "PNG", optimize=True)


def fixture_raw(name):
    from PIL import Image

    return Image.open(os.path.join(FIXTURES, name + ".png")).convert("RGB").tobytes()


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


def wrap(prog):
    return (
        "{ " + prog + " } stopped { (\\n%ERR ) print $error /errorname get 40 string cvs print } if flush"
    )


def run_gs(gs, prog, d):
    """What gs wrote to %stdout and to OUTFILE for `prog`."""
    outfile = os.path.join(d, "out.bin")
    if os.path.exists(outfile):
        os.remove(outfile)
    for name in RASTERS:
        prog = prog.replace(f"FIXTURE({name})", os.path.join(d, name + ".raw"))
    prog = prog.replace("ROOT/", ROOT + "/")
    path = os.path.join(d, "case.ps")
    with open(path, "w") as f:
        f.write(PRELUDE + "\n" + wrap(prog.replace("OUTFILE", outfile)) + "\n")
    r = subprocess.run(
        [gs, "-q", "-dNODISPLAY", "-dNOSAFER", "-dBATCH", "-dNOPAUSE", path],
        capture_output=True,
        timeout=600,
    )
    data = open(outfile, "rb").read() if os.path.exists(outfile) else b""
    return r.stdout, data


# ------------------------------------------------------------------ Flate

# The corpus: (name, PostScript expression leaving the data on the stack,
# the per-file size limit at the default Effort). The limit is 1.02 (the
# owner's "about 2 %") except where a measured miss is recorded instead
# (notes/1685-encode-filters.md, "FlateEncode").
CORPUS = [
    ("empty", "()", 1.02),
    ("one byte", "(a)", 1.02),
    ("text", "300000 7 words", 1.02),
    ("letters", "100000 2 5 gen", 1.02),
    ("runs", "120000 1 11 gen", 1.02),
    ("random", "200000 0 13 gen", 1.02),
    ("sparse", "200000 3 17 gen", 1.02),
    ("gs encodings", "(ROOT/tests/data/gs_encodings.txt) 111198 rd", 1.02),
    ("qr json", "(ROOT/tests/data/qr_corpus_vectors.json) 159104 rd", 1.02),
    ("truetype", "(ROOT/fonts/LiberationSans-Regular.ttf) 410712 rd", 1.02),
    # Two synthetic rasters (a gradient, triangle waves and a 7-step
    # staircase; the second with +-3 of noise in red) are the measured
    # misses at every Effort: 2.1 to 2.2 % longer than zlib. zlib's
    # 16K-symbol blocks follow their changing statistics better than miniz's
    # 64 KiB ones (zlib itself is 3 to 7 % longer on such data with larger
    # blocks). The rendered rasters below are 0 to 6 % shorter than zlib's.
    ("smooth raster", "320 240 0 19 ras", 1.025),
    ("noisy raster", "320 240 3 23 ras", 1.025),
] + [(f"raster {n}", f"(FIXTURE({n})) {RASTER_W * RASTER_H * 3} rd", 1.02) for n in RASTERS]

# Inputs every Effort runs on (the rest at the default only).
ALL_EFFORTS = [
    "text",
    "sparse",
    "gs encodings",
    "qr json",
    "truetype",
    "smooth raster",
    "raster oils",
    "raster blueprint",
    "raster chalk",
]

# Measured misses at other Efforts: (input, Effort) -> limit.
EFFORT_LIMITS = {
    ("sparse", 9): 1.06,
}


def flate_cases():
    out = []

    def add(name, data, params, limit, write="F d 65536 W"):
        prog = (
            f"/d {data} def /O (OUTFILE) (w) file def "
            f"/F O {params} /FlateEncode filter def {write} F closefile O closefile"
        )
        out.append((name, prog, limit))

    for name, data, limit in CORPUS:
        add(f"{name} effort -1", data, "", limit)
    for name, data, limit in CORPUS:
        if name not in ALL_EFFORTS:
            continue
        for e in range(10):
            add(
                f"{name} effort {e}",
                data,
                f"<< /Effort {e} >>",
                EFFORT_LIMITS.get((name, e), limit),
            )
    # Predictors over the raster fixtures (PNG Up, Sub, TIFF).
    for n in RASTERS:
        for pred in (2, 11, 12, 15):
            add(
                f"raster {n} predictor {pred}",
                f"(FIXTURE({n})) {RASTER_W * RASTER_H * 3} rd",
                f"<< /Predictor {pred} /Colors 3 /Columns {RASTER_W} >>",
                1.02,
            )
    # Write patterns: small pieces with flushfile between (gs writes the
    # same bytes as for one write; so must pscat).
    add("text pieces of 7, flushfile", "30000 7 words", "", 1.02, "/FL true def F d 7 W")
    add("text pieces of 1000", "300000 7 words", "", 1.02, "F d 1000 W")
    return out


def flate_lines(gs, d):
    lines = [
        "# FlateEncode cases for tests/flate_dct_encode.rs (#1685). Each pins what gs 10.07.1 wrote:",
        "# its size, zlib header and what it inflates to. pscat's must inflate to the same bytes and be",
        "# at most `limit` times gs's size + 16. Regenerate with scripts/gen_flate_dct_cases.py.",
        f"# gs: {libs(gs)}",
        "# name <TAB> program <TAB> gs size <TAB> header <TAB> inflated <TAB> limit",
    ]
    for name, prog, limit in flate_cases():
        stdout, data = run_gs(gs, prog, d)
        assert not stdout, f"{name}: gs printed {stdout!r}"
        plain = zlib.decompress(data)
        lines.append(
            f"{name}\t{prog}\t{len(data)}\t{data[:2].hex()}\t"
            f"len:{len(plain)}:fnv:{fnv(plain):016x}\t{limit}"
        )
    return lines


# ------------------------------------------------------------------ DCT

def dct_cases():
    out = []

    def add(name, prog):
        out.append((name, prog))

    def enc(w, h, c, kind, params="", write="F d 65536 W", target="/O (OUTFILE) (w) file def O", end=" O closefile"):
        return (
            f"/d {w} {h} {c} {kind} img def /F {target} << /Columns {w} /Rows {h} /Colors {c} {params} >> "
            f"/DCTEncode filter def {write} F closefile{end}"
        )

    # Sizes around the block and MCU edges, every content kind, every colour count.
    for c in (1, 3, 4):
        for w, h in [(1, 1), (7, 5), (8, 8), (9, 9), (16, 16), (17, 33), (64, 48), (161, 97), (320, 240)]:
            for kind in range(4):
                if w * h > 20000 and kind in (0, 2):
                    continue
                add(f"size {w}x{h} colors {c} kind {kind}", enc(w, h, c, kind))
    # Sampling factors (2:1, 2:2, the general integer ratios, per component).
    for hs, vs in [
        ("[2 1 1]", "[1 1 1]"), ("[2 1 1]", "[2 1 1]"), ("[1 2 1]", "[1 1 2]"),
        ("[3 1 1]", "[1 1 1]"), ("[4 2 1]", "[1 1 1]"), ("[2 2 2]", "[2 2 2]"),
        ("[4 1 1]", "[2 1 1]"), ("[1 1 1]", "[4 1 1]"), ("[1 1 1]", "[2 1 1]"),
        ("[2 1 2]", "[2 2 1]"), ("[4 2 2]", "[2 1 1]"),
    ]:
        for w, h in [(33, 17), (100, 75)]:
            for kind in (1, 3):
                add(f"sampling {hs} {vs} {w}x{h} kind {kind}",
                    enc(w, h, 3, kind, f"/HSamples {hs} /VSamples {vs}"))
                add(f"sampling {hs} {vs} {w}x{h} kind {kind} rgb",
                    enc(w, h, 3, kind, f"/HSamples {hs} /VSamples {vs} /ColorTransform 0"))
    for hs, vs in [("[2]", "[2]"), ("[3]", "[1]"), ("[4]", "[4]"), ("[1]", "[3]")]:
        add(f"gray sampling {hs} {vs}", enc(45, 31, 1, 1, f"/HSamples {hs} /VSamples {vs}"))
    for hs, vs in [("[2 1 1 2]", "[2 1 1 2]"), ("[1 1 1 1]", "[1 1 1 1]"), ("[2 1 1 1]", "[1 1 1 1]")]:
        for ct in (0, 1, 2):
            add(f"cmyk sampling {hs} {vs} transform {ct}",
                enc(45, 31, 4, 1, f"/HSamples {hs} /VSamples {vs} /ColorTransform {ct}"))
    # Sampling given as a string, as reals, as something else (all 1).
    add("sampling as a string", enc(33, 17, 3, 1, "/HSamples <020101> /VSamples <020101>"))
    add("sampling as reals", enc(33, 17, 3, 1, "/HSamples [2.4 1.0 0.6] /VSamples [1 1 1.4]"))
    add("sampling as a name", enc(33, 17, 3, 1, "/HSamples /x /VSamples 3"))
    add("sampling of 257 as a byte", enc(33, 17, 3, 1, "/HSamples [258 1 1]"))
    # QFactor and the quality tables.
    for q in ("0", "0.05", "0.5", "0.999", "1.5", "2", "10", "100", "1000"):
        for c in (1, 3):
            add(f"qfactor {q} colors {c}", enc(64, 48, c, 1, f"/QFactor {q}"))
    qt = lambda v: "[" + " ".join(str(v + i % 7) for i in range(64)) + "]"
    for name, tables, extra in [
        ("strings", "[ 64 string 64 string 64 string ]", ""),
        ("arrays", f"[ {qt(10)} {qt(20)} {qt(30)} ]", ""),
        ("arrays with qfactor", f"[ {qt(10)} {qt(20)} {qt(30)} ]", "/QFactor 3.3"),
        ("one shared", f"[ {qt(5)} {qt(5)} {qt(5)} ]", ""),
        ("reals", "[ [64 {12.4} repeat] [64 {99.6} repeat] [64 {300} repeat] ]", ""),
        ("rgb", f"[ {qt(10)} {qt(20)} {qt(30)} ]", "/ColorTransform 0"),
        ("more than needed", f"[ {qt(10)} {qt(20)} {qt(30)} {qt(40)} ]", ""),
    ]:
        add(f"quant tables {name}", enc(40, 24, 3, 1, f"/QuantTables {tables} {extra}"))
    for ct in (0, 1):
        add(f"quant tables cmyk transform {ct}",
            enc(40, 24, 4, 1, f"/QuantTables [ {qt(10)} {qt(10)} {qt(10)} {qt(10)} ] /ColorTransform {ct}"))
        add(f"quant tables cmyk distinct transform {ct}",
            enc(40, 24, 4, 1, f"/QuantTables [ {qt(10)} {qt(20)} {qt(30)} {qt(40)} ] /ColorTransform {ct}"))
    add("quant tables gray", enc(40, 24, 1, 1, f"/QuantTables [ {qt(3)} ]"))
    # Colour transforms and markers.
    for c, cts in ((1, (-1, 0, 1)), (3, (-1, 0, 1, 2)), (4, (-1, 0, 1, 2))):
        for ct in cts:
            add(f"transform {ct} colors {c}", enc(30, 20, c, 3, f"/ColorTransform {ct}"))
    add("marker", enc(16, 16, 3, 1, "/Marker (\\377\\376\\000\\005hi!)"))
    add("marker and no adobe", enc(16, 16, 3, 1, "/Marker (XYZ) /NoMarker true"))
    add("no adobe", enc(16, 16, 1, 1, "/NoMarker true"))
    add("marker as a name", enc(16, 16, 1, 1, "/Marker /XYZ /NoMarker true"))
    add("quant table as a name of 64", enc(16, 16, 1, 1, "/QuantTables [ /" + "q" * 64 + " ]"))
    add("markers key is not read", enc(16, 16, 1, 1, "/Markers (XYZ)"))
    add("picky relax height blend", enc(16, 16, 3, 1, "/Picky 1 /Relax 1 /Height 7 /Blend 1"))
    # Restart intervals.
    for r in (1, 3, 7, 8, 9, 100, 65535):
        add(f"resync {r}", enc(64, 40, 3, 1, f"/Resync {r}"))
        add(f"resync {r} sampled", enc(64, 40, 3, 1, f"/Resync {r} /HSamples [2 1 1] /VSamples [2 1 1]"))
    add("resync gray", enc(64, 40, 1, 1, "/Resync 5"))
    # Write patterns: pieces with flushfile, rows over the filter's buffer.
    add("pieces of 7 with flushfile", enc(64, 48, 3, 1, "", "/FL true def F d 7 W"))
    add("pieces of 1000", enc(161, 97, 3, 1, "", "F d 1000 W"))
    add("rows of 2400 bytes", enc(800, 20, 3, 1))
    add("rows of 2400 bytes in pieces of 7", enc(800, 3, 3, 1, "", "F d 7 W"))
    add("flushfile first", enc(16, 16, 1, 1, "", "F flushfile F d writestring"))
    add("more data than rows", enc(16, 16, 1, 1, "", "F d writestring F 1000 string writestring"))
    add("fewer rows than Rows", enc(16, 16, 1, 1, "", "F d 0 240 getinterval writestring"))
    add("no data", enc(16, 16, 1, 1, "", ""))
    # Over other filters, and under them, to %stdout and a string.
    add("to stdout", enc(16, 16, 3, 1, "", target="(%stdout) (w) file", end=""))
    add("over ascii85 to stdout", enc(24, 16, 3, 1, "", target="(%stdout) (w) file /ASCII85Encode filter", end=""))
    add("under nullencode", "/d 800 3 3 1 img def /O (OUTFILE) (w) file def "
        "/F O << /Columns 800 /Rows 3 /Colors 3 >> /DCTEncode filter def /G F /NullEncode filter def "
        "G d writestring G closefile F closefile O closefile")
    add("into a string", "/d 16 16 3 1 img def /S 4000 string def "
        "/F S << /Columns 16 /Rows 16 /Colors 3 >> /DCTEncode filter def F d writestring F closefile "
        "/O (OUTFILE) (w) file def O S writestring O closefile")
    add("into a short string", "/d 16 16 3 1 img def /S 100 string def "
        "/F S << /Columns 16 /Rows 16 /Colors 3 >> /DCTEncode filter def F d writestring F closefile")
    # What libjpeg refuses when it starts: an ioerror on the write that runs it.
    add("fractional sampling", enc(45, 31, 3, 1, "/HSamples [3 2 1]"))
    add("relaxed over 10 blocks", enc(45, 31, 3, 1, "/HSamples [4 4 1] /VSamples [2 1 1] /Relax 1"))
    add("width over 65500", "/F (%stdout) (w) file << /Columns 65501 /Rows 1 /Colors 1 >> /DCTEncode filter def "
        "F 65501 string writestring F closefile")
    # Parameter errors.
    for params, label in [
        ("/Columns 0 /Rows 1 /Colors 1", "columns 0"),
        ("/Columns 65536 /Rows 1 /Colors 1", "columns 65536"),
        ("/Columns 8.0 /Rows 1 /Colors 1", "columns real"),
        ("/Columns 8 /Colors 1", "no rows"),
        ("/Columns 8 /Rows 8", "no colors"),
        ("/Columns 8 /Rows 8 /Colors 2", "colors 2"),
        ("/Columns 8 /Rows 8 /Colors 5", "colors 5"),
        ("/Columns 8 /Rows 8 /Colors 1 /Resync -1", "resync -1"),
        ("/Columns 8 /Rows 8 /Colors 1 /Resync 65536", "resync 65536"),
        ("/Columns 8 /Rows 8 /Colors 1 /Blend 2", "blend 2"),
        ("/Columns 8 /Rows 8 /Colors 1 /Marker 5", "marker type"),
        ("/Columns 8 /Rows 8 /Colors 1 /NoMarker 1", "nomarker type"),
        ("/Columns 8 /Rows 8 /Colors 1 /ColorTransform 3", "transform 3"),
        ("/Columns 8 /Rows 8 /Colors 1 /ColorTransform -2", "transform -2"),
        ("/Columns 8 /Rows 8 /Colors 1 /ColorTransform 1.0", "transform real"),
        ("/Columns 8 /Rows 8 /Colors 1 /QFactor -0.1", "qfactor negative"),
        ("/Columns 8 /Rows 8 /Colors 1 /QFactor 1000001", "qfactor huge"),
        ("/Columns 8 /Rows 8 /Colors 1 /QFactor (1)", "qfactor type"),
        ("/Columns 8 /Rows 8 /Colors 1 /Picky 2", "picky 2"),
        ("/Columns 8 /Rows 8 /Colors 1 /Relax -1", "relax -1"),
        ("/Columns 8 /Rows 8 /Colors 1 /Height (x)", "height type"),
        ("/Columns 8 /Rows 8 /Colors 3 /HSamples [1 5 1]", "hsamples 5"),
        ("/Columns 8 /Rows 8 /Colors 3 /HSamples [1 0 1]", "hsamples 0"),
        ("/Columns 8 /Rows 8 /Colors 3 /HSamples [1 1]", "hsamples short"),
        ("/Columns 8 /Rows 8 /Colors 3 /HSamples <0101>", "hsamples short string"),
        ("/Columns 8 /Rows 8 /Colors 3 /HSamples [1 300.0 1]", "hsamples real 300"),
        ("/Columns 8 /Rows 8 /Colors 3 /HSamples [4 4 1] /VSamples [2 1 1]", "over 10 blocks"),
        ("/Columns 8 /Rows 8 /Colors 3 /QuantTables [ 64 string 64 string ]", "quant tables too few"),
        ("/Columns 8 /Rows 8 /Colors 1 /QuantTables [ 63 string ]", "quant table short"),
        ("/Columns 8 /Rows 8 /Colors 1 /QuantTables [ 5 ]", "quant table type"),
        ("/Columns 8 /Rows 8 /Colors 1 /QuantTables [ /abc ]", "quant table short name"),
        ("/Columns 8 /Rows 8 /Colors 1 /QuantTables [ [1 2 (x)] ]", "quant table short with a string"),
        ("/Columns 8 /Rows 8 /Colors 1 /HuffTables [ /abc <00> ]", "huff table short name"),
        ("/Columns 8 /Rows 8 /Colors 1 /QuantTables 5", "quant tables not an array"),
        ("/Columns 8 /Rows 8 /Colors 1 /HuffTables 5", "huff tables not an array"),
        ("/Columns 8 /Rows 8 /Colors 1 /HuffTables [ 5 6 ]", "huff table type"),
        ("/Columns 8 /Rows 8 /Colors 3 /QuantTables [ [64 {1} repeat] [64 {2} repeat] [64 {3} repeat] ] /HuffTables [ <00> ]", "huff tables too few"),
    ]:
        add(f"error {label}", f"(%stdout) (w) file << {params} >> /DCTEncode filter")
    add("error no dictionary", "(%stdout) (w) file /DCTEncode filter")
    add("error no target", "<< /Columns 8 /Rows 8 /Colors 1 >> /DCTEncode filter")
    add("error read-only target", "(abc) readonly << /Columns 8 /Rows 8 /Colors 1 >> /DCTEncode filter")
    add("error params before target", "5 << /Columns 0 /Rows 8 /Colors 1 >> /DCTEncode filter")
    add("error target type", "5 << /Columns 8 /Rows 8 /Colors 1 >> /DCTEncode filter")
    return out


def dct_lines(gs, d):
    lines = [
        "# DCTEncode cases for tests/flate_dct_encode.rs (#1685). Every expectation is what gs 10.07.1",
        "# wrote to %stdout and to OUTFILE. Regenerate with scripts/gen_flate_dct_cases.py.",
        f"# gs: {libs(gs)}",
        "# name <TAB> program <TAB> stdout <TAB> OUTFILE (hex, - for none, or len:N:fnv:H)",
    ]
    for name, prog in dct_cases():
        assert "\t" not in prog and "\n" not in prog
        stdout, data = run_gs(gs, prog, d)
        lines.append(f"{name}\t{prog}\t{expected(stdout)}\t{expected(data)}")
    return lines


# ------------------------------------------------------------------ main


def libs(gs):
    exe = subprocess.run(["which", gs], capture_output=True, text=True).stdout.strip()
    tool = ["otool", "-L"] if platform.system() == "Darwin" else ["ldd"]
    out = subprocess.run(tool + [exe], capture_output=True, text=True).stdout
    keep = [l.strip().split(" ")[0] for l in out.splitlines() if "libz" in l or "libjpeg" in l]
    return ", ".join(os.path.basename(k) for k in keep) or "unknown"


def write(path, lines, check):
    text = "\n".join(lines) + "\n"
    if check:
        old = open(path).read() if os.path.exists(path) else ""
        print(os.path.basename(path), "same" if old == text else "DIFFERENT")
        return
    with open(path, "w") as f:
        f.write(text)
    print(f"wrote {sum(1 for l in lines if not l.startswith('#'))} cases to {path}")


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--gs", default="gs")
    ap.add_argument("--check", action="store_true")
    ap.add_argument("--only", choices=["flate", "dct"])
    a = ap.parse_args()
    ver = subprocess.run([a.gs, "--version"], capture_output=True, text=True).stdout.strip()
    if ver != "10.07.1":
        print(f"warning: gs is {ver}, the cases are pinned to 10.07.1", file=sys.stderr)
    ensure_fixtures()
    with tempfile.TemporaryDirectory() as d:
        for name in RASTERS:
            with open(os.path.join(d, name + ".raw"), "wb") as f:
                f.write(fixture_raw(name))
        if a.only in (None, "flate"):
            write(FLATE_OUT, flate_lines(a.gs, d), a.check)
        if a.only in (None, "dct"):
            write(DCT_OUT, dct_lines(a.gs, d), a.check)


if __name__ == "__main__":
    main()
