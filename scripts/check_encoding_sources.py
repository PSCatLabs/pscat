#!/usr/bin/env python3
"""Compare the gs-dumped Encoding tables (src/encodings/gs.rs) with the
documented Adobe sources, code for code (#1676, following #563).

The sources are public documents this script does not download or vendor.
Give it the text of each, made with `pdftotext -layout`:

  PDF Reference 1.7 (ISO 32000 draft, Adobe):  --pdfref pdfref.txt
      Appendix D.1 (name, STD/MAC/WIN/PDF codes), D.3 (MacExpert), Table 5.12
  PostScript Language Reference, 3rd ed.:       --plrm plrm.txt
      Appendix E.5 (name, STD/ISO/CE codes), E.9 (Expert Character Set)
  Adobe Technical Note 5176 (CFF), 4 Dec 03:    --cff cff.txt
      Appendix B (Standard and Expert encodings), Appendix C (Expert Subset)
  Adobe's stdenc.txt (Unicode Consortium, VENDORS/ADOBE), optional control:
                                                --stdenc stdenc.txt

  python3 -I scripts/check_encoding_sources.py --pdfref ... --plrm ... --cff ...

It prints, per table, how many codes the source names, how many agree, and
every code where gs.rs and the source differ (an exit status of 0 either
way: the output is the record, notes/1676-encoding-sources.md keeps it).
Names are compared as written: nothing is aliased, so `mu` against `micro`
is a disagreement. Exit 2 means a parser failed its own controls (the STD
column must come out identical from three independent sources), so the
comparison is not to be believed.
"""

import argparse
import re
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
GS_RS = ROOT / "src" / "encodings" / "gs.rs"
DUMP = ROOT / "tests" / "data" / "gs_encodings.txt"

DASH = "—"
CODE = r"(—|\d{3})"


def octal(field):
    return None if field == DASH else int(field, 8)


def read_gs_tables():
    """gs.rs: {CONST: {code: name}} (codes not listed are .notdef)."""
    text = GS_RS.read_text(encoding="utf-8")
    tables = {}
    for chunk in text.split("pub(super) const ")[1:]:
        name = chunk.split(":", 1)[0]
        entries = re.findall(r'\((\d+), "([^"]+)"\)', chunk)
        tables[name] = {int(c): n for c, n in entries}
    return tables


def read_dump():
    """tests/data/gs_encodings.txt: {resource: {code: name}}, no .notdef."""
    out = {}
    for line in DUMP.read_text(encoding="utf-8").splitlines():
        if line.startswith("#") or not line.strip():
            continue
        res, code, name = line.split()
        if name != ".notdef":
            out.setdefault(res, {})[int(code)] = name
    return out


def section(lines, start_pat, end_pat):
    """Lines after the first match of start_pat, up to the next end_pat."""
    i = next(i for i, l in enumerate(lines) if re.search(start_pat, l))
    j = next(j for j in range(i + 1, len(lines)) if re.search(end_pat, lines[j]))
    return lines[i:j]


def parse_latin(lines, ncols):
    """PDF Ref D.1 / PLRM E.5: name [footnote digit] then ncols codes."""
    pat = re.compile(r"([A-Za-z]+)(?:\s+[1-6])?\s+" + r"\s+".join([CODE] * ncols))
    cols = [dict() for _ in range(ncols)]
    names = set()
    for line in lines:
        for m in pat.finditer(line):
            name = m.group(1)
            if name in names:
                raise SystemExit(f"duplicate name in source table: {name}")
            names.add(name)
            for k in range(ncols):
                code = octal(m.group(2 + k))
                if code is not None:
                    if code in cols[k]:
                        raise SystemExit(f"duplicate code {code:o} in column {k}")
                    cols[k][code] = name
    return cols, names


def repair_short_rows(lines, cols, names):
    """pdftotext drops a column from a few PLRM E.5 rows (the dash of a
    character that is in neither STD nor ISO). A name the 3-column pattern
    missed, with exactly two fields, is read as (ISO, CE) with STD absent."""
    pat = re.compile(r"([A-Za-z]+)(?:\s+[1-6])?\s+" + CODE + r"\s+(\d{3})(?=\s|$)")
    repaired = []
    for line in lines:
        for m in pat.finditer(line):
            name = m.group(1)
            if name in names:
                continue
            names.add(name)
            iso, ce = octal(m.group(2)), int(m.group(3), 8)
            if iso is not None:
                cols[1][iso] = name
            cols[2][ce] = name
            repaired.append(f"{name} (ISO {m.group(2)}, CE {m.group(3)})")
    return repaired


def parse_name_code(lines):
    """PDF Ref D.3 / PLRM E.9: name, code, two entries a line."""
    pat = re.compile(r"([A-Za-z]+)\s+(\d{3})(?=\s|$)")
    table = {}
    for line in lines:
        for m in pat.finditer(line):
            code = int(m.group(2), 8)
            if code in table:
                raise SystemExit(f"duplicate code {code:o}: {table[code]} {m.group(1)}")
            table[code] = m.group(1)
    return table


def parse_cff_encoding(lines):
    pat = re.compile(r"(?:^|\s{2,})(\d+)\s+(\d+)\s+(\.?[A-Za-z]+)")
    table = {}
    for line in lines:
        if "Appendix" in line:
            continue
        for m in pat.finditer(line):
            if m.group(3) != ".notdef":
                table[int(m.group(1))] = m.group(3)
    return table


def parse_cff_charset(lines):
    pat = re.compile(r"(?:^|\s{2,})(\d+)\s+([A-Za-z]+)")
    names = []
    for line in lines:
        if re.match(r"\s*Appendix D\b", line):
            break
        if "Appendix" in line:
            continue
        names += [m.group(2) for m in pat.finditer(line)]
    return names


def parse_stdenc(path):
    """stdenc.txt: `UUUU<tab>CC<tab># Unicode name<tab># PostScript name`."""
    table = {}
    for line in Path(path).read_text(encoding="utf-8").splitlines():
        m = re.match(r"[0-9A-F]{4}\t([0-9A-F]{2})\t#[^\t]*\t#\s*(\S+)\s*$", line)
        if m:
            table[int(m.group(1), 16)] = m.group(2)
    return table


class Report:
    def __init__(self):
        self.failed_control = False

    def compare(self, title, source, gs, source_label):
        """source and gs: {code: name}; every code 0..255 both ways."""
        agree = [c for c in range(256) if source.get(c) == gs.get(c)]
        diffs = [c for c in range(256) if source.get(c) != gs.get(c)]
        print(f"\n== {title}  [{source_label}]")
        print(
            f"   source names {len(source)} codes, gs.rs names {len(gs)}; "
            f"{len(agree)} of 256 codes agree, {len(diffs)} differ"
        )
        for c in diffs:
            print(
                f"   DIFF code \\{c:03o} ({c:3d}): source "
                f"{source.get(c, '.notdef')!r}, gs {gs.get(c, '.notdef')!r}"
            )
        return diffs

    def control(self, title, got, want):
        ok = got == want
        print(f"control: {title}: {'ok' if ok else 'FAILED'} ({len(got)} vs {len(want)} codes)")
        if not ok:
            for c in sorted(set(got) | set(want)):
                if got.get(c) != want.get(c):
                    print(f"   control diff \\{c:03o}: {got.get(c)!r} vs {want.get(c)!r}")
            self.failed_control = True


def main():
    ap = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    ap.add_argument("--pdfref", required=True)
    ap.add_argument("--plrm", required=True)
    ap.add_argument("--cff", required=True)
    ap.add_argument("--stdenc")
    args = ap.parse_args()

    gs = read_gs_tables()
    dump = read_dump()
    rep = Report()
    pdf = Path(args.pdfref).read_text(encoding="utf-8").splitlines()
    plrm = Path(args.plrm).read_text(encoding="utf-8").splitlines()
    cff = Path(args.cff).read_text(encoding="utf-8").splitlines()

    # --- PDF Reference Appendix D.1: STD, MAC, WIN, PDF -----------------
    d1 = section(pdf, r"^\s*D\.1 Latin Character Set and Encodings\s*$", r"SECTION D\.2")
    (d_std, d_mac, d_win, d_pdf), d_names = parse_latin(d1, 4)
    # --- PLRM Appendix E.5: STD, ISO, CE --------------------------------
    e5 = section(plrm, r"^\s*E\.5 Standard Latin Character Set\s*$", r"^E\.6 ")
    (e_std, e_iso, e_ce), e_names = parse_latin(e5, 3)
    e5_repaired = repair_short_rows(e5, (e_std, e_iso, e_ce), e_names)
    if len(e5_repaired) != 1:
        raise SystemExit(f"PLRM E.5: expected the one known short row, got {e5_repaired}")
    # --- Adobe TN 5176 Appendix B -----------------------------------------
    i_std = next(i for i, l in enumerate(cff) if "Standard Encoding (code / SID / name)" in l)
    i_exp = next(i for i, l in enumerate(cff) if "ExpertEncoding (code / SID / name" in l)
    i_cs = next(i for i in range(i_exp, len(cff)) if cff[i].strip() == "Appendix C")
    i_sub = next(i for i, l in enumerate(cff) if l.startswith("Expert Subset (SID / name)"))
    c_std = parse_cff_encoding(cff[i_std:i_exp])
    c_exp = parse_cff_encoding(cff[i_exp:i_cs])
    c_sub_names = set(parse_cff_charset(cff[i_sub:]))

    print("PARSE COUNTS")
    print(f"  PDF Ref D.1: {len(d_names)} names; STD {len(d_std)}, MAC {len(d_mac)}, WIN {len(d_win)}, PDF {len(d_pdf)} codes")
    print(f"  PLRM E.5:    {len(e_names)} names; STD {len(e_std)}, ISO {len(e_iso)}, CE {len(e_ce)} codes")
    print(f"  PLRM E.5 rows with a column lost to the PDF text layer, repaired: {', '.join(e5_repaired) or 'none'}")
    print(f"  TN 5176 B:   Standard {len(c_std)} codes, Expert {len(c_exp)} codes; Expert Subset charset {len(c_sub_names)} names")

    # --- Controls: three independent sources for StandardEncoding ---------
    print("\nCONTROLS (a failure means the parser, not gs, is wrong)")
    pscat_std = dump["StandardEncoding"]
    rep.control("PDF Ref D.1 STD column = gs StandardEncoding", d_std, pscat_std)
    rep.control("PLRM E.5 STD column = gs StandardEncoding", e_std, pscat_std)
    rep.control("TN 5176 Standard Encoding = gs StandardEncoding", c_std, pscat_std)
    if args.stdenc:
        un = parse_stdenc(args.stdenc)
        rep.control("Adobe stdenc.txt = gs StandardEncoding", un, pscat_std)

    # --- PDF Reference footnotes (D.1) ------------------------------------
    # 3: every unused WinAnsi code above 040 maps to bullet (only 225 is
    #    assigned); 5: 255 is a second hyphen; 6: 240 (Win) and 312 (Mac) a
    #    second space.
    win_table = dict(d_win)
    win_foot = dict(win_table)
    win_foot[0o255] = "hyphen"
    win_foot[0o240] = "space"
    unused = [c for c in range(0o41, 256) if c not in win_foot]
    for c in unused:
        win_foot[c] = "bullet"
    mac_table = dict(d_mac)
    mac_foot = dict(mac_table)
    mac_foot[0o312] = "space"

    print("\nTABLES")
    # WinAnsiEncoding
    rep.compare("WinAnsiEncoding, D.1 name table only", win_table, gs["WIN_ANSI"], "PDF Ref D.1 WIN column")
    rep.compare(
        "WinAnsiEncoding, with footnotes 3, 5, 6 applied",
        win_foot,
        gs["WIN_ANSI"],
        "PDF Ref D.1 WIN column + notes (bullet fill: %s)" % " ".join(f"\\{c:03o}" for c in unused),
    )
    # MacRomanEncoding
    rep.compare("MacRomanEncoding, D.1 name table only", mac_table, gs["MAC_ROMAN"], "PDF Ref D.1 MAC column")
    rep.compare("MacRomanEncoding, with footnote 6 applied", mac_foot, gs["MAC_ROMAN"], "PDF Ref D.1 MAC column + note 6")
    # PDFDocEncoding
    rep.compare("PDFDocEncoding", d_pdf, gs["PDF_DOC"], "PDF Ref D.1 PDF column")

    # MacRomanEncodingForTrueType: MacRoman + Table 5.12 (Euro for currency)
    t512 = section(pdf, r"TABLE 5\.12 Differences between MacRomanEncoding", r"When the font has no Encoding entry")
    delta = {}
    for line in t512:
        m = re.match(r"^\s*([A-Za-z]+)\s+(\d{3})\s+(\d+)\s*$", line)
        if m:
            delta[int(m.group(2), 8)] = m.group(1)
    mac_tt = dict(mac_foot)
    mac_tt.update(delta)  # code 333: Euro replaces currency
    if len(delta) != 16:
        raise SystemExit(f"Table 5.12: expected 16 rows, parsed {len(delta)}")
    print(f"\n(Table 5.12 parsed {len(delta)} entries; the PDF Reference says 15 additions and Euro for currency, 16 rows)")
    rep.compare(
        "MacRomanEncodingForTrueType = MacRoman + Table 5.12",
        mac_tt,
        gs["MAC_ROMAN_TRUETYPE"],
        "PDF Ref D.1 MAC + note 6 + Table 5.12 (5.5.5, pp. 431-432)",
    )

    # MacExpertEncoding: D.3
    d3 = section(pdf, r"^D\.3 Expert Set and\s*$", r"SECTION D\.4")
    mexp = parse_name_code(d3)
    rep.compare("MacExpertEncoding", mexp, gs["MAC_EXPERT"], "PDF Ref D.3")

    # ExpertEncoding: PLRM E.9, and TN 5176 Appendix B
    e9 = section(plrm, r"^\s*E\.9 Expert Character Set\s*$", r"^E\.10 ")
    pexp = parse_name_code(e9)
    rep.compare("ExpertEncoding", pexp, gs["EXPERT"], "PLRM E.9 Expert Character Set")
    rep.compare("ExpertEncoding", c_exp, gs["EXPERT"], "TN 5176 Appendix B ExpertEncoding")
    rep.control("PLRM E.9 = TN 5176 Expert Encoding", pexp, c_exp)

    # ExpertSubsetEncoding: no name-keyed code table; derived (Expert codes
    # whose name is in the TN 5176 Expert Subset charset).
    derived = {c: n for c, n in c_exp.items() if n in c_sub_names}
    missing = sorted(c_sub_names - set(derived.values()))
    print(f"\n(Expert Subset charset: {len(c_sub_names)} names; {len(missing)} not in Expert Encoding: {missing})")
    rep.compare(
        "ExpertSubsetEncoding (derived: Expert Encoding restricted to the Expert Subset charset)",
        derived,
        gs["EXPERT_SUBSET"],
        "TN 5176 Appendix B + C",
    )
    same = sum(1 for c, n in gs["EXPERT_SUBSET"].items() if c_exp.get(c) == n)
    print(f"   {same} of gs ExpertSubset's {len(gs['EXPERT_SUBSET'])} codes carry the name Expert has at that code")

    # CEEncoding: PLRM E.5 CE column
    # Footnote 5: space is also at 240 in ISOLatin1Encoding and CE; the E.8
    # vector shows a hyphen at 255 as well (the E.5 table lists CE hyphen 055).
    ce_foot = dict(e_ce)
    ce_foot[0o240] = "space"
    ce_foot[0o255] = "hyphen"
    rep.compare("CEEncoding, E.5 name table only", e_ce, gs["CE"], "PLRM E.5 CE column")
    rep.compare("CEEncoding, with the 240 space and 255 hyphen duplicates", ce_foot, gs["CE"], "PLRM E.5 CE column + footnote 5 + E.8 vector")

    # gs-only tables
    print("\nGS-ONLY (no documented source found)")
    ext = gs["GS_EXTENDED_SYMBOL"]
    sym = dump["SymbolEncoding"]
    added = [c for c in range(256) if c in ext and c not in sym]
    changed = [c for c in range(256) if c in ext and c in sym and ext[c] != sym[c]]
    dropped = [c for c in range(256) if c in sym and c not in ext]
    print(
        f"  .GS_extended_SymbolEncoding: {len(ext)} codes; against SymbolEncoding "
        f"(PLRM E.13): {len(added)} codes added, {len(changed)} renamed, {len(dropped)} dropped"
    )
    print("    added: " + " ".join(f"\\{c:03o}={ext[c]}" for c in added))
    print(f"  Wingdings: {len(gs['WINGDINGS'])} codes")
    print(f"  NotDefEncoding: {len(gs['NOT_DEF'])} named codes (all .notdef when 0)")

    return 2 if rep.failed_control else 0


if __name__ == "__main__":
    sys.exit(main())
