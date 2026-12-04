#!/usr/bin/env python3
"""Regenerate src/cmyk_ink_table.bin, pscat's own CMYK ink model (#1717).

    python3 scripts/gen_cmyk_ink_table.py src/cmyk_ink_table.bin
    python3 scripts/gen_cmyk_ink_table.py --report      # model and grid checks

The table maps DeviceCMYK to sRGB through a Yule-Nielsen modified Neugebauer
model of four process inks on coated paper. Every number in the model is set
below with its source; the reasoning is in notes/1717-cmyk-press-profile-licence.md ("pscat's own ink model"). No
measured characterization data (FOGRA, CGATS/SWOP/GRACoL data sets), no ICC
profile and no Ghostscript output or source went into it: the inputs are the
published colour aims of the paper and solids, a published tone value increase,
and textbook colorimetry. The model and the table are pscat's own work, under
pscat's licence (MIT OR Apache-2.0).

Output: GRID**4 nodes, C slowest and K fastest, each node three little-endian
u16 values, sRGB-encoded R, G, B scaled to 0..65535. Re-running this must
reproduce the committed file byte for byte (pure Python floats, no libraries).
"""
import struct
import sys

# --- Published aims ----------------------------------------------------------
# CIELAB (D50, 2 degree) aims of paper, the four solids and the three two-colour
# overprints for GRACoL 2006 (coated #1), as printed in "Printer's Guide to G7",
# Techkon USA / Datacolor, June 2014, the page footed "Page 6", table "GRACol 2006":
# https://techkon.datacolor.com/wp-content/uploads/2014/06/Techkon-G7-Guide-063014.pdf
# These are print-condition aims (what a press is steered to), not
# characterization data.
PAPER = (95.0, 0.0, -2.0)
SOLIDS = {
    "C": (55.0, -37.0, -50.0),
    "M": (48.0, 74.0, -3.0),
    "Y": (89.0, -5.0, 93.0),
    "K": (15.0, 0.0, 0.0),
    "MY": (47.0, 68.0, 48.0),  # red
    "CY": (50.0, -68.0, 25.0),  # green
    "CM": (24.0, 17.0, -46.0),  # blue
}

# Tone value increase at a 50% input, in percent: 14.3, the value for ISO
# 12647-2 paper types 1 and 2 (gloss and matte coated) in Esko, "Printing
# Standards" (Color Pilot 20 documentation), the table under "In below table
# the available standards are listed". Pairing it with GRACoL's coated aims is
# pscat's choice: both describe coated stock.
# https://docs.esko.com/docs/en-us/colorpilot/20/otherdocs/PrintingStandards.pdf
# One value for all four inks, as that table gives one.
TVI_50 = 14.3

# Yule-Nielsen n: pscat's own choice of a round value, not fitted. The factor
# is Yule and Nielsen's (TAGA Proceedings, 1951); n = 1 would be the plain
# Neugebauer model with no optical dot gain. D. R. Wyble and R. S. Berns review
# these models in "A critical review of spectral models applied to binary
# color printing", Color Research and Application 25(1), 2000.
YN_N = 2.0

# Print order, pscat's choice of a common offset order: an ink printed later
# traps onto the earlier ones (it matters only for the estimated primaries).
ORDER = "KCMY"

# Grid points per axis of the shipped table.
GRID = 9

# --- Colorimetry -------------------------------------------------------------
# D50 white (ICC PCS), CIE 15 Lab, the sRGB curve of IEC 61966-2-1. The Bradford
# D50->D65 and XYZ->linear sRGB matrices are the 7-digit ones derived from the
# primaries and white points and tabulated by Bruce Lindbloom
# (brucelindbloom.com, "RGB/XYZ Matrices" and "Chromatic Adaptation").
D50 = (0.9642, 1.0, 0.8249)
BRADFORD_D50_TO_D65 = (
    (0.9555766, -0.0230393, 0.0631636),
    (-0.0282895, 1.0099416, 0.0210077),
    (0.0122982, -0.0204830, 1.3299098),
)
XYZ_TO_LINEAR_SRGB = (
    (3.2404542, -1.5371385, -0.4985314),
    (-0.9692660, 1.8760108, 0.0415560),
    (0.0556434, -0.2040259, 1.0572252),
)


def lab_to_xyz(lab):
    L, a, b = lab
    fy = (L + 16.0) / 116.0
    fx = fy + a / 500.0
    fz = fy - b / 200.0
    eps, kappa = 216.0 / 24389.0, 24389.0 / 27.0

    def finv(f):
        return f ** 3 if f ** 3 > eps else (116.0 * f - 16.0) / kappa

    yr = fy ** 3 if L > kappa * eps else L / kappa
    return (finv(fx) * D50[0], yr * D50[1], finv(fz) * D50[2])


def xyz_to_lab(xyz):
    eps, kappa = 216.0 / 24389.0, 24389.0 / 27.0

    def f(t):
        return t ** (1.0 / 3.0) if t > eps else (kappa * t + 16.0) / 116.0

    fx, fy, fz = (f(xyz[i] / D50[i]) for i in range(3))
    return (116.0 * fy - 16.0, 500.0 * (fx - fy), 200.0 * (fy - fz))


def mul(m, v):
    return tuple(sum(m[i][j] * v[j] for j in range(3)) for i in range(3))


def encode_srgb(v):
    v = min(1.0, max(0.0, v))
    return 12.92 * v if v <= 0.0031308 else 1.055 * v ** (1.0 / 2.4) - 0.055


# --- The 16 Neugebauer primaries ---------------------------------------------
PAPER_XYZ = lab_to_xyz(PAPER)


def density(xyz):
    """Density relative to paper, per X, Y, Z channel."""
    import math

    return tuple(-math.log10(xyz[i] / PAPER_XYZ[i]) for i in range(3))


def from_density(d):
    return tuple(PAPER_XYZ[i] * 10.0 ** (-d[i]) for i in range(3))


SOLID_D = {k: density(lab_to_xyz(v)) for k, v in SOLIDS.items()}


def trap_fraction():
    """The share of an ink's density that adds when it prints over another,
    least squares over the three published overprints and their X, Y, Z
    channels: D(first + second) = D(first) + t * D(second)."""
    num = den = 0.0
    for pair in ("MY", "CY", "CM"):
        first, second = sorted(pair, key=ORDER.index)
        for i in range(3):
            extra = SOLID_D[pair][i] - SOLID_D[first][i]
            num += extra * SOLID_D[second][i]
            den += SOLID_D[second][i] ** 2
    return num / den


TRAP = trap_fraction()


def primary_xyz(inks):
    """XYZ of the solid overprint of `inks` (a set of 'C', 'M', 'Y', 'K')."""
    key = "".join(sorted(inks, key="CMYK".index))
    if not key:
        return PAPER_XYZ
    if key in SOLIDS:  # published: exact by construction
        return lab_to_xyz(SOLIDS[key])
    # Estimated (CMY and every overprint with K): the first ink down at full
    # density, each later one trapping at TRAP.
    seq = sorted(key, key=ORDER.index)
    d = list(SOLID_D[seq[0]])
    for ink in seq[1:]:
        for i in range(3):
            d[i] += TRAP * SOLID_D[ink][i]
    return from_density(d)


INKS = "CMYK"
PRIMARIES = []  # (mask, xyz**(1/n))
for mask in range(16):
    inks = {INKS[i] for i in range(4) if mask >> (3 - i) & 1}
    xyz = primary_xyz(inks)
    PRIMARIES.append((mask, tuple(v ** (1.0 / YN_N) for v in xyz)))


# --- Dot gain ----------------------------------------------------------------
def yn_one_ink(ink, a, ch):
    """One ink's halftone at effective coverage a, one channel, Yule-Nielsen."""
    p = PAPER_XYZ[ch] ** (1.0 / YN_N)
    s = lab_to_xyz(SOLIDS[ink])[ch] ** (1.0 / YN_N)
    return ((1.0 - a) * p + a * s) ** YN_N


def mechanical_gain(ink):
    """The mechanical gain g (effective coverage a + 4 g a (1 - a)) that, with
    the optical gain Yule-Nielsen's n already models, gives the published TVI
    at 50%, measured the way a densitometer does (Murray-Davies) in the ink's
    densest channel. Never negative: when n alone gives more than the aim, g
    is 0."""
    ch = max(range(3), key=lambda i: SOLID_D[ink][i])
    rp, rs = PAPER_XYZ[ch], lab_to_xyz(SOLIDS[ink])[ch]
    want = 0.5 + TVI_50 / 100.0

    def apparent(g):
        r = yn_one_ink(ink, 0.5 + g, ch)
        return (rp - r) / (rp - rs)

    if apparent(0.0) >= want:
        return 0.0
    lo, hi = 0.0, 0.5
    for _ in range(100):
        mid = (lo + hi) / 2.0
        if apparent(mid) < want:
            lo = mid
        else:
            hi = mid
    return (lo + hi) / 2.0


GAIN = {ink: mechanical_gain(ink) for ink in INKS}


def effective(ink, a):
    return a + 4.0 * GAIN[ink] * a * (1.0 - a)


# --- The model ---------------------------------------------------------------
def model_xyz(c, m, y, k):
    cov = [effective(ink, v) for ink, v in zip(INKS, (c, m, y, k))]
    acc = [0.0, 0.0, 0.0]
    for mask, root in PRIMARIES:
        w = 1.0
        for i in range(4):
            w *= cov[i] if mask >> (3 - i) & 1 else 1.0 - cov[i]
        for ch in range(3):
            acc[ch] += w * root[ch]
    return tuple(v ** YN_N for v in acc)


# Media-relative colorimetric with black-point compensation: paper maps to the
# PCS white and the four-ink solid to black, linearly in XYZ (the issue's plan
# step 2, and the usual default for a print-to-display conversion).
BLACK_XYZ = model_xyz(1.0, 1.0, 1.0, 1.0)


def to_srgb(xyz):
    rel = []
    for i in range(3):
        w = (xyz[i] - BLACK_XYZ[i]) / (PAPER_XYZ[i] - BLACK_XYZ[i])
        rel.append(w * D50[i])
    lin = mul(XYZ_TO_LINEAR_SRGB, mul(BRADFORD_D50_TO_D65, rel))
    return tuple(encode_srgb(v) for v in lin)


def model_srgb(c, m, y, k):
    return to_srgb(model_xyz(c, m, y, k))


# --- Table -------------------------------------------------------------------
def build(grid=GRID):
    out = bytearray()
    for ic in range(grid):
        for im in range(grid):
            for iy in range(grid):
                for ik in range(grid):
                    v = [i / (grid - 1) for i in (ic, im, iy, ik)]
                    for ch in model_srgb(*v):
                        out += struct.pack("<H", int(round(ch * 65535.0)))
    return bytes(out)


def interp(table, grid, cmyk):
    """Simplex interpolation, as the runtime does it (in floats here)."""
    pos = [min(max(v, 0.0), 1.0) * (grid - 1) for v in cmyk]
    base = [min(int(p), grid - 2) for p in pos]
    frac = [p - b for p, b in zip(pos, base)]
    order = sorted(range(4), key=lambda i: -frac[i])
    stride = [grid ** 3, grid ** 2, grid, 1]

    def node(idx):
        off = sum(idx[i] * stride[i] for i in range(4)) * 3
        return [struct.unpack_from("<H", table, 2 * (off + ch))[0] / 65535.0 for ch in range(3)]

    idx = list(base)
    acc = [0.0, 0.0, 0.0]
    prev = 1.0
    for step in range(5):
        f = frac[order[step]] if step < 4 else 0.0
        w = prev - f
        for ch, v in enumerate(node(idx)):
            acc[ch] += w * v
        if step < 4:
            idx[order[step]] += 1
        prev = f
    return acc


def report():
    print(f"trap fraction t = {TRAP:.4f}")
    print("mechanical gain at 50%: " + ", ".join(f"{k} {100 * v:.2f}%" for k, v in GAIN.items()))
    print("primaries (Lab, sRGB 0..255):")
    for mask in range(16):
        inks = "".join(INKS[i] for i in range(4) if mask >> (3 - i) & 1) or "paper"
        cmyk = [float(mask >> (3 - i) & 1) for i in range(4)]
        lab = xyz_to_lab(model_xyz(*cmyk))
        rgb = [round(255 * v) for v in model_srgb(*cmyk)]
        print(f"  {inks:5s} Lab {lab[0]:6.1f} {lab[1]:6.1f} {lab[2]:6.1f}  sRGB {rgb}")
    import random

    rng = random.Random(1717)
    pts = [[rng.random() for _ in range(4)] for _ in range(4000)]
    for grid in (5, 7, 9, 11, 13, 17):
        table = build(grid)
        worst = total = 0.0
        for p in pts:
            exact = model_srgb(*p)
            got = interp(table, grid, p)
            e = max(abs(a - b) for a, b in zip(exact, got)) * 255.0
            worst = max(worst, e)
            total += e
        print(
            f"grid {grid:2d}: {len(table):7d} bytes, interpolation error vs the model "
            f"(8-bit levels): mean {total / len(pts):.3f}, max {worst:.3f}"
        )


def main():
    if sys.argv[1:] == ["--report"]:
        report()
        return
    if len(sys.argv) != 2:
        sys.exit(__doc__)
    with open(sys.argv[1], "wb") as f:
        f.write(build())


if __name__ == "__main__":
    main()
