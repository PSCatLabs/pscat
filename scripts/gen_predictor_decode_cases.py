#!/usr/bin/env python3
"""Regenerate tests/data/predictor_decode_cases.txt, the decode predictor
fixtures (#1704).

Not used by normal tests. It needs Ghostscript 10.07.1 (`gs`), which runs
every case and says what it reads:

    python3 scripts/gen_predictor_decode_cases.py [--gs gs] [--check]

`--check` regenerates the whole file in memory and says `same` or
`DIFFERENT` against the one on disk, without writing. CI's gs is older, so
tests/predictor_decode.rs compares against the pinned values only.

Each line is `name <TAB> program <TAB> expected`. The program leaves a file
on the stack; the harness (PROLOGUE and EPILOGUE below; the test has the
same text) reads it to its end in strings of `/RS` bytes and prints each
byte as two hex digits, inside `{ ... } stopped`: an error prints
`%ERR name` after the bytes read before it. `expected` is what was printed:
the hex when it is short, else `len:N:fnv:H` (the decoded length and the
64-bit FNV-1a hash of the decoded bytes).

The predicted data is made here (zlib by Python, LZW by `LZWEncode` as the
case runs) from seeded pseudo-random bytes, so the cases cover arbitrary input,
not only what an encoder writes. Cases where gs never finishes (a
PixelDifferenceDecode row that is not whole pixel groups, past one buffer of
data) are left out: notes/1704-decode-predictors.md says what pscat does.
"""

import argparse
import os
import random
import subprocess
import sys
import tempfile
import zlib

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
OUT = os.path.join(ROOT, "tests", "data", "predictor_decode_cases.txt")

# Keep in step with PROLOGUE and EPILOGUE in tests/predictor_decode.rs.
PROLOGUE = "/h (0123456789abcdef) def /RS 4096 def "
EPILOGUE = (
    " /f exch def /buf RS string def "
    "{ f buf readstring exch { dup -4 bitshift h exch 1 getinterval print "
    "15 and h exch 1 getinterval print } forall not { exit } if } loop"
)


def wrap(prog):
    return (
        "{ " + PROLOGUE + prog + EPILOGUE + " } stopped "
        "{ (%ERR ) print $error /errorname get 40 string cvs print } if flush"
    )


def fnv(data):
    h = 0xCBF29CE484222325
    for b in data:
        h = ((h ^ b) * 0x100000001B3) & 0xFFFFFFFFFFFFFFFF
    return h


def record(out):
    """The expectation for what gs printed (hex digits, maybe %ERR)."""
    text = out.decode("latin-1")
    err = ""
    if "%ERR" in text:
        text, err = text.split("%ERR", 1)
        err = "%ERR" + err
    data = bytes.fromhex(text)
    if len(data) <= 120:
        body = data.hex()
    else:
        body = "len:%d:fnv:%016x" % (len(data), fnv(data))
    return (body + err) or "-"


def run_gs(gs, prog):
    with tempfile.TemporaryDirectory() as d:
        path = os.path.join(d, "case.ps")
        with open(path, "w") as f:
            f.write(wrap(prog) + "\n")
        r = subprocess.run(
            [gs, "-q", "-dNODISPLAY", "-dNOSAFER", "-dBATCH", "-dNOPAUSE", path],
            capture_output=True,
            timeout=60,
        )
        return r.stdout


def payload(n, seed, tags=None):
    """`n` pseudo-random bytes; with `tags` (a row length), every row starts
    with a PNG tag byte 0 to 4."""
    rng = random.Random(seed)
    data = bytearray(rng.randrange(256) for _ in range(n))
    if tags:
        for i in range(0, n, tags + 1):
            data[i] = rng.randrange(5)
    return bytes(data)


def source(data, filt):
    """The program text for a string holding `data` compressed. LZW is
    compressed by the interpreter's own `LZWEncode` as the case runs (gs's,
    and pscat's, which writes gs's bytes), into a string with room to spare:
    the decoder stops at the end-of-data code."""
    if filt == "LZW":
        return "/s %d string def s /LZWEncode filter dup <%s> writestring closefile s" % (
            2 * len(data) + 64,
            data.hex(),
        )
    return "<%s>" % zlib.compress(data).hex()


def cases():
    out = []

    def add(name, prog):
        out.append((name, prog))

    # PixelDifferenceDecode: every component size, colours 1 to 5 and a few
    # wide ones, short and long data, whole and partial last pixels.
    seed = 1
    for bpc in (1, 2, 4, 8, 16):
        for colors in (1, 2, 3, 4, 5, 6, 7, 8, 9, 12, 16, 17, 60):
            for columns in (1, 3, 7):
                bits = colors * bpc
                row = (bits * columns + 7) // 8
                nb = bits // 8
                whole = nb < 2 or row % nb == 0
                for n in (1, 2, 3, row, row + 1, 3 * row - 1, 3 * row, 500, 2500):
                    if not whole and n > 1500:
                        continue  # gs never finishes (see the docstring)
                    if (n == 2500 and columns != 7) or (n == 500 and columns != 3):
                        continue  # the long cases at one width each
                    seed += 1
                    d = "<< /Predictor 2 /Colors %d /BitsPerComponent %d /Columns %d >>" % (
                        colors,
                        bpc,
                        columns,
                    )
                    filt = "LZW" if seed % 3 == 0 else "Flate"
                    add(
                        "pdiff b%d c%d w%d n%d %s" % (bpc, colors, columns, n, filt),
                        "%s %s /%sDecode filter" % (source(payload(n, seed), filt), d, filt),
                    )
    # PNGPredictorDecode: each tag in every row (rows change predictor row
    # by row), every pixel size, a truncated last row, long data, the
    # dictionary's Predictor 10 to 15 (it picks nothing when decoding).
    for bpc in (1, 2, 4, 8, 16):
        for colors in (1, 2, 3, 4, 5, 256):
            for columns in (1, 5, 33):
                bits = colors * bpc * columns
                row = (bits + 7) // 8
                for rows, extra in ((1, 0), (4, 0), (4, 1), (4, row // 2 + 1), (60, 3)):
                    n = rows * (row + 1) + extra
                    if n > 12000 or (rows == 60 and n > 6000):
                        continue
                    seed += 1
                    pred = 10 + seed % 6
                    d = "<< /Predictor %d /Colors %d /BitsPerComponent %d /Columns %d >>" % (
                        pred,
                        colors,
                        bpc,
                        columns,
                    )
                    filt = "LZW" if seed % 4 == 0 else "Flate"
                    add(
                        "png p%d b%d c%d w%d n%d %s" % (pred, bpc, colors, columns, n, filt),
                        "%s %s /%sDecode filter"
                        % (source(payload(n, seed, tags=row), filt), d, filt),
                    )
    # A tag byte past 4: an ioerror after the rows before it.
    good = payload(3 * 9, 77, tags=8)
    for bad in (5, 6, 255):
        data = good + bytes([bad]) + b"\x01" * 8
        add(
            "png bad tag %d" % bad,
            "%s << /Predictor 12 /Columns 8 >> /FlateDecode filter" % source(data, "Flate"),
        )
    add(
        "png bad first tag",
        "%s << /Predictor 10 >> /FlateDecode filter" % source(b"\x07abc", "Flate"),
    )
    # Bad data stays bad: a read after the ioerror is one too.
    for name, data in (("first", b"\x07abcdefgh\x01abcdefgh"), ("later", b"\x01abcdefgh\x09abcdefgh")):
        add(
            "png bad tag read again %s" % name,
            "/f %s << /Predictor 10 /Columns 8 >> /FlateDecode filter def "
            "{ f 100 string readstring } stopped pop clear f" % source(data, "Flate"),
        )
    # A corrupt zlib stream under a predictor.
    rng = random.Random(4242)
    plain = bytes((i % 101 == 0) and 0 or (i * 31) & 255 for i in range(4040))
    z = bytearray(zlib.compress(plain))
    for k in range(len(z) // 2, len(z) // 2 + 3):
        z[k] ^= rng.randrange(1, 256)
    for rs in (1, 4096):
        add(
            "png corrupt flate read %d" % rs,
            "/RS %d def <%s> << /Predictor 10 /Columns 100 >> /FlateDecode filter" % (rs, bytes(z).hex()),
        )
    # Odd read sizes over long data.
    for rs in (1, 3, 7, 100, 2047, 2049):
        add(
            "png read %d" % rs,
            "/RS %d def %s << /Predictor 14 /Colors 3 /Columns 50 >> /FlateDecode filter"
            % (rs, source(payload(151 * 40 + 17, 900 + rs, tags=150), "Flate")),
        )
        add(
            "pdiff read %d" % rs,
            "/RS %d def %s << /Predictor 2 /Colors 3 /Columns 50 >> /FlateDecode filter"
            % (rs, source(payload(150 * 40 + 17, 950 + rs), "Flate")),
        )
    # 16-bit runs long enough to carry a sample past 16 bits.
    ff = b"\xff" * (2 * 70000)
    for colors in (1, 2, 5):
        add(
            "pdiff b16 c%d carry" % colors,
            "%s << /Predictor 2 /BitsPerComponent 16 /Colors %d /Columns 100000 >> /FlateDecode filter"
            % (source(ff, "Flate"), colors),
        )
    # The source stops right after the compressed data: what follows it is
    # read back from the file below.
    z = zlib.compress(b"\x01abcd\x00efgh") + b"XYZ"
    add(
        "png source position",
        "/B <%s> 0 () /SubFileDecode filter def B << /Predictor 11 /Columns 4 >> "
        "/FlateDecode filter 100 string readstring pop pop B" % z.hex(),
    )
    # `<010203040506> LZWEncode` as gs 10.07.1 writes it, then XYZ.
    add(
        "pdiff source position",
        "/B <800040403020140D0158595A> 0 () /SubFileDecode filter def "
        "B << /Predictor 2 /Colors 2 >> /LZWDecode filter 100 string readstring pop pop B",
    )
    # Parameters and their order.
    errs = [
        "<< /Predictor 16 >>",
        "<< /Predictor 3 >>",
        "<< /Predictor 9 >>",
        "<< /Predictor -1 >>",
        "<< /Predictor 2.0 >>",
        "<< /Predictor 2.5 >>",
        "<< /Predictor (a) >>",
        "<< /Predictor 0 >>",
        "<< /Predictor 1 /Colors 0 >>",
        "<< /Predictor 2 /Colors 61 >>",
        "<< /Predictor 2 /Colors 0 >>",
        "<< /Predictor 2 /Colors 2.0 >>",
        "<< /Predictor 2 /BitsPerComponent 3 >>",
        "<< /Predictor 2 /BitsPerComponent 32 >>",
        "<< /Predictor 2 /BitsPerComponent 0 >>",
        "<< /Predictor 2 /Columns 0 >>",
        "<< /Predictor 2 /Columns 2.0 >>",
        "<< /Predictor 2 /Columns 2.5 >>",
        "<< /Predictor 2 /Columns 268435455 >>",
        "<< /Predictor 2 /Columns 268435456 >>",
        "<< /Predictor 2 /Columns 2147483648 >>",
        "<< /Predictor 2 /Colors 60 /BitsPerComponent 16 /Columns 2236962 >>",
        "<< /Predictor 2 /Colors 60 /BitsPerComponent 16 /Columns 2236963 >>",
        "<< /Predictor 2 /Colors 61 /BitsPerComponent 3 >>",
        "<< /Predictor 2 /Colors (x) /BitsPerComponent 3 >>",
        "<< /Predictor 12 /Columns 2.0 >>",
        "<< /Predictor 12 /Columns -1 >>",
        "<< /Predictor 12 /Columns 0 >>",
        "<< /Predictor 12 /Columns 4294967296 >>",
        "<< /Predictor 12 /Columns 4294967295 >>",
        "<< /Predictor 12 /Columns 3758096384 >>",
        "<< /Predictor 12 /Columns 3758096385 >>",
        "<< /Predictor 12 /Colors 257 >>",
        "<< /Predictor 12 /Colors 256 >>",
        "<< /Predictor 12 /Colors 2 /BitsPerComponent 16 /Columns 1000000000 >>",
        "<< /Predictor 10 /Colors 300 /BitsPerComponent (x) >>",
        "<< /Predictor 10 /BitsPerComponent (x) /Columns (y) >>",
        "<< /Predictor 10 /BitsPerComponent 6 /Columns (y) >>",
    ]
    for d in errs:
        for filt in ("Flate", "LZW"):
            add(
                "params %s %s" % (filt, d),
                "%s %s /%sDecode filter" % (source(b"", filt), d, filt),
            )
    lzw_errs = [
        "<< /EarlyChange 2 /Predictor 16 >>",
        "<< /EarlyChange (a) /Predictor 16 >>",
        "<< /EarlyChange 1.0 >>",
        "<< /InitialCodeLength 12 /Predictor (a) >>",
        "<< /InitialCodeLength 1 >>",
        "<< /FirstBitLowOrder 1 /Predictor 99 >>",
        "<< /BlockData 1 /Predictor 99 >>",
        "<< /LowBitFirst 1 /Predictor 99 >>",
        "<< /UnitSize 9 /Predictor (a) >>",
        "<< /UnitSize 2 >>",
        "<< /UnitSize 3 /Predictor 99 >>",
        "<< /Predictor 99 /EarlyChange 1 >>",
        "<< /Predictor 2 /Colors 0 /EarlyChange 0 >>",
    ]
    for d in lzw_errs:
        add("params LZW %s" % d, "%s %s /LZWDecode filter" % (source(b"", "LZW"), d))
    return out


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--gs", default="gs")
    ap.add_argument("--check", action="store_true")
    args = ap.parse_args()
    ver = subprocess.run([args.gs, "--version"], capture_output=True, text=True).stdout.strip()
    if ver != "10.07.1":
        sys.exit("need Ghostscript 10.07.1, found %s" % ver)
    lines = [
        "# Decode predictor cases for tests/predictor_decode.rs (#1704). Every expectation is what",
        "# gs 10.07.1 (`gs -q -dNODISPLAY -dNOSAFER -dBATCH -dNOPAUSE`) printed for the case.",
        "# Regenerate with scripts/gen_predictor_decode_cases.py (it needs gs; `--check` compares).",
        "# name <TAB> program <TAB> decoded bytes (hex, - for none, or len:N:fnv:H), then %ERR name",
    ]
    for name, prog in cases():
        lines.append("%s\t%s\t%s" % (name, prog, record(run_gs(args.gs, prog))))
    text = "\n".join(lines) + "\n"
    if args.check:
        with open(OUT) as f:
            print("same" if f.read() == text else "DIFFERENT")
        return
    with open(OUT, "w") as f:
        f.write(text)
    print("wrote %d cases to %s" % (len(lines) - 4, OUT))


if __name__ == "__main__":
    main()
