#!/usr/bin/env python3
"""Regenerate tests/data/ycck_cases.txt (#1728): JPEGs with 3 and 4 components and
what Ghostscript 10.07.1 (`gs`, libjpeg-turbo) decodes them to with `DCTDecode`.

Not used by normal tests (CI's gs is older, so the values are pinned):

    python3 scripts/gen_ycck_cases.py [--gs gs] [--check]

`--check` regenerates in memory and says `same` or `DIFFERENT`.

Each JPEG is written by gs's own `DCTEncode` (so it carries the marker gs writes: the
Adobe APP14 marker with transform 2 for YCCK, 1 for YCbCr, 0 for no transform, or none), or
is one of those with its Adobe transform byte rewritten. Line format:

    name <TAB> ColorTransform (-1 = not given) <TAB> JPEG (hex) <TAB> gs's samples (hex)
         <TAB> allowed difference per sample <TAB> raw samples (hex, or -)

`raw` is gs's decode of the same JPEG with the Adobe transform set to 0: the components as
libjpeg's IDCT leaves them, with no colour conversion, which the unit test in
src/jpeg_color.rs runs through pscat's conversion and compares exactly.
"""

import argparse
import os
import subprocess
import sys
import tempfile

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
OUT = os.path.join(ROOT, "tests", "data", "ycck_cases.txt")
W, H = 20, 10


def image(c, edgy=False):
    if edgy:
        # Steep sawtooth ramps: hard edges, where the decoders' upsampling differs most.
        return bytes(
            (x * 9 + y * 5 + k * 37) * 3 % 200 + 20
            for y in range(H)
            for x in range(W)
            for k in range(c)
        )
    return bytes(
        (30 + k * 40 + x * 4 + y * 3 + ((x * y) % 7) * 2) % 256
        for y in range(H)
        for x in range(W)
        for k in range(c)
    )


def gs_run(gs, prog, tmp):
    path = os.path.join(tmp, "p.ps")
    with open(path, "w") as f:
        f.write(prog)
    r = subprocess.run(
        [gs, "-q", "-dNOSAFER", "-dBATCH", "-dNODISPLAY", path],
        capture_output=True,
        text=True,
        check=True,
    )
    return r.stdout


def encode(gs, tmp, c, params, edgy=False):
    raw = image(c, edgy).hex()
    out = os.path.join(tmp, "e.jpg")
    gs_run(
        gs,
        f"/d <{raw}> def /o ({out}) (w) file def "
        f"/F o << /Columns {W} /Rows {H} /Colors {c} {params} >> /DCTEncode filter def "
        "F d writestring F closefile o closefile\n",
        tmp,
    )
    with open(out, "rb") as f:
        return f.read()


def decode(gs, tmp, jpeg, ct):
    path = os.path.join(tmp, "d.jpg")
    with open(path, "wb") as f:
        f.write(jpeg)
    param = "" if ct < 0 else f"<< /ColorTransform {ct} >>"
    out = gs_run(
        gs,
        "/hx (0123456789abcdef) def "
        f"/f ({path}) (r) file {param} /DCTDecode filter def /b 100000 string def "
        "/l f b readstring pop length def "
        "b 0 l getinterval { dup -4 bitshift hx exch 1 getinterval print "
        "15 and hx exch 1 getinterval print } forall\n",
        tmp,
    )
    return bytes.fromhex(out.strip())


def adobe_at(jpeg):
    i = jpeg.find(b"\xff\xee\x00\x0eAdobe")
    return -1 if i < 0 else i + 15


def with_transform(jpeg, t):
    at = adobe_at(jpeg)
    assert at > 0
    return jpeg[:at] + bytes([t]) + jpeg[at + 1 :]


def build(gs):
    with tempfile.TemporaryDirectory() as tmp:
        ycck = encode(gs, tmp, 4, "/ColorTransform 1")
        ycc = encode(gs, tmp, 3, "/ColorTransform 1")
        # (name, jpeg, allowed difference, with a raw column)
        variants = [
            ("ycck", ycck, 3, True),
            ("ycck-transform1", with_transform(ycck, 1), 3, False),
            ("cmyk-adobe", encode(gs, tmp, 4, "/ColorTransform 0"), 3, False),
            ("cmyk-nomarker", encode(gs, tmp, 4, "/ColorTransform 0 /NoMarker true"), 3, False),
            ("ycck-nomarker", encode(gs, tmp, 4, "/ColorTransform 1 /NoMarker true"), 3, False),
            (
                "ycck-subsampled",
                encode(
                    gs, tmp, 4,
                    "/ColorTransform 1 /HSamples [2 1 1 2] /VSamples [2 1 1 2]",
                ),
                3,
                False,
            ),
            # Hard edges and chroma at half resolution: zune-jpeg's upsampling is not
            # libjpeg's "fancy" upsampling, so these are off by far more (the same as
            # for every JPEG pscat decodes with subsampled chroma).
            (
                "ycck-edgy",
                encode(gs, tmp, 4, "/ColorTransform 1", True),
                3,
                False,
            ),
            (
                "ycck-edgy-subsampled",
                encode(
                    gs, tmp, 4,
                    "/ColorTransform 1 /HSamples [2 1 1 2] /VSamples [2 1 1 2]", True,
                ),
                25,
                False,
            ),
            (
                "ycc-edgy-subsampled",
                encode(
                    gs, tmp, 3,
                    "/ColorTransform 1 /HSamples [2 1 1] /VSamples [2 1 1]", True,
                ),
                25,
                False,
            ),
            ("ycc", ycc, 3, True),
            ("ycc-transform3", with_transform(ycc, 3), 3, False),
            ("rgb-adobe", encode(gs, tmp, 3, "/ColorTransform 0"), 3, False),
            # libjpeg writes the ids R, G, B for an RGB image with no marker.
            ("rgb-ids", encode(gs, tmp, 3, "/ColorTransform 0 /NoMarker true"), 3, False),
            ("ycc-nomarker", encode(gs, tmp, 3, "/ColorTransform 1 /NoMarker true"), 3, False),
        ]
        lines = []
        for name, jpeg, tol, with_raw in variants:
            raw = "-"
            if with_raw:
                raw = decode(gs, tmp, with_transform(jpeg, 0), -1).hex()
            for ct in (-1, 0, 1):
                got = decode(gs, tmp, jpeg, ct).hex()
                lines.append(f"{name}\t{ct}\t{jpeg.hex()}\t{got}\t{tol}\t{raw}")
        return lines


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--gs", default="gs")
    ap.add_argument("--check", action="store_true")
    a = ap.parse_args()
    ver = subprocess.run([a.gs, "--version"], capture_output=True, text=True).stdout.strip()
    if ver != "10.07.1":
        sys.exit(f"needs gs 10.07.1, found {ver}")
    head = (
        "# DCTDecode of 3- and 4-component JPEGs, as gs 10.07.1 decodes them (#1728).\n"
        "# Generated by scripts/gen_ycck_cases.py; format in its docstring.\n"
    )
    text = head + "\n".join(build(a.gs)) + "\n"
    if a.check:
        old = open(OUT).read() if os.path.exists(OUT) else ""
        print("same" if old == text else "DIFFERENT")
    else:
        with open(OUT, "w") as f:
            f.write(text)
        print("wrote", OUT)


if __name__ == "__main__":
    main()
