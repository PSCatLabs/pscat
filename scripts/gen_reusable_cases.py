#!/usr/bin/env python3
"""Regenerate tests/data/reusable_cases.txt, the fixtures for the
ReusableStreamDecode filter (#1739).

Not used by normal tests. It needs Ghostscript 10.07.1 (`gs`), which runs
every case under an alarm and records what it printed:

    python3 scripts/gen_reusable_cases.py [--gs gs] [--check]

`--check` regenerates the whole file in memory and says `same` or
`DIFFERENT` against the one on disk, without writing. CI's gs is older, so
tests/reusable_stream.rs compares against the pinned values only.

Each line is `name <TAB> program <TAB> expected`, with backslash, newline and
tab written `\\\\`, `\\n` and `\\t`. The file starts with directives that the
test reads, so the harness is written once, here:

    @prologue   PostScript run before every case (the helpers below)
    @wrap NAME  the template a case of that kind runs in; {prologue} and
                {prog} are filled in, @DATA@ is the path of the data file

Kinds (the first word of the case's name): `ps` prints the stack the program
left (`ERR name` first if it stopped), `err` prints only the error's name,
`file` runs the program as the whole file, so that it can read `currentfile`.
`|c=N` after each is how often the procedure `P` was called.
"""

import argparse
import base64
import os
import subprocess
import sys
import tempfile
import zlib

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
OUT = os.path.join(ROOT, "tests", "data", "reusable_cases.txt")

DATA = b"hello world\nline2"  # what `s` (a disk file) holds

PROLOGUE = (
    "/hx (0123456789abcdef) def "
    "/dumps { { dup -4 bitshift hx exch 1 getinterval print 15 and hx exch 1 getinterval print } forall } def "
    "/dump { count array astore { "
    "dup type /stringtype eq { (<) print dumps (>) print } { "
    "dup type /filetype eq { pop (-file-) print } { "
    "dup type /dicttype eq { pop (-dict-) print } { "
    "dup type /arraytype eq { pop (-array-) print } { "
    "dup type /nametype eq { (/) print =only } { "
    "dup type /nulltype eq { pop (null) print } { =only } ifelse } ifelse } ifelse } ifelse } ifelse } ifelse "
    "( ) print } forall } def "
    "/sum { dup length =only (/) print 0 exch { add } forall =only } def "
    # `P` hands out `src` in pieces of `szs` and counts its calls in st[0].
    # gs runs it with its own scratch dictionary on the dictionary stack
    # (`/pos` and `/filelen`), so it keeps its state in an array and defines
    # nothing.
    "/st [ 0 0 0 ] def /szs [ 1 ] def /src () def "
    "/tick { st 0 st 0 get 1 add put } def "
    "/P { tick src length st 1 get sub dup 0 le { pop () } { "
    "szs st 0 get 1 sub szs length mod get 2 copy gt { exch } if pop "
    "st exch 2 exch put src st 1 get st 2 get getinterval "
    "st 1 st 1 get st 2 get add put } ifelse } def "
    "/s (@DATA@) (r) file def "
)
WRAPS = {
    "ps": "{prologue} {{ {prog} }} stopped {{ (ERR ) print $error /errorname get =only ( ) print }} if "
    "(| ) print dump (|c=) print st 0 get =only flush",
    "err": "{prologue} {{ {prog} }} stopped {{ $error /errorname get =only }} {{ (ok) print }} ifelse "
    "(|c=) print st 0 get =only flush",
    "file": "{prologue}\n{prog}\n(|c=) print st 0 get =only flush",
}


def esc(t):
    return t.replace("\\", "\\\\").replace("\n", "\\n").replace("\t", "\\t")


def run_gs(gs, kind, prog, data_path):
    text = WRAPS[kind].format(prologue=PROLOGUE, prog=prog).replace("@DATA@", data_path)
    with tempfile.TemporaryDirectory() as d:
        path = os.path.join(d, "case.ps")
        with open(path, "w") as f:
            f.write(text + "\n")
        try:
            r = subprocess.run(
                [gs, "-q", "-dNODISPLAY", "-dNOSAFER", "-dBATCH", "-dNOPAUSE", path],
                capture_output=True,
                timeout=20,
            )
        except subprocess.TimeoutExpired:
            return "TIMEOUT"
        out = r.stdout.decode("latin-1")
        if r.returncode != 0 or r.stderr:
            # An error gs printed itself is a bug in the case, not an answer.
            return "GSFAIL " + (r.stderr.decode("latin-1") or out)[:300]
        return out


def hexs(b):
    return "<%s>" % b.hex()


def a85(b):
    return base64.a85encode(b, adobe=False).decode() + "~>"


def a85s(b):
    """The ASCII85 text of `b` as a PostScript hex string (it may hold
    parentheses and backslashes)."""
    return hexs(a85(b).encode())


def runlen(b):
    out = bytearray()
    for i in range(0, len(b), 100):
        c = b[i : i + 100]
        out += bytes([len(c) - 1]) + c
    out.append(128)
    return bytes(out)


TEXT = b"The quick brown fox jumps over the lazy dog. " * 4
BIG = bytes((i * 7 + i // 251) % 256 for i in range(5000))
Z = zlib.compress(TEXT)
ZBIG = zlib.compress(BIG)

CASES = []


def case(name, prog, kind="ps"):
    CASES.append((f"{kind} {name}", kind, prog))


def rsd(src, d="<< >>"):
    return f"{src} {d} /ReusableStreamDecode filter"


# ---- the stream: reads, positions, closing ----------------------------------
SOURCES = {
    "string": "(hello world)",
    "empty": "()",
    "file": "s",
}
TAILS = {
    "readstring": "dup 100 string readstring",
    "read2": "dup read exch dup read",
    "avail-pos": "dup bytesavailable exch fileposition",
    "eof-state": "dup 100 string readstring pop pop dup fileposition exch dup bytesavailable exch read",
    "seek-3": "dup 3 setfileposition dup bytesavailable exch 100 string readstring",
    "seek-back": "dup 100 string readstring pop pop dup 0 setfileposition dup 100 string readstring",
    "seek-end": "dup 11 setfileposition dup read exch fileposition",
    "seek-past": "dup 12 setfileposition",
    "seek-far": "dup 4294967296 setfileposition",
    "seek-neg": "dup -1 setfileposition",
    "seek-real": "dup 1.5 setfileposition",
    "reset": "dup read pop dup resetfile dup fileposition exch read",
    "reset-eof": "dup 100 string readstring pop pop dup resetfile dup read exch fileposition",
    "close": "dup closefile dup status exch bytesavailable",
    "closed-read": "dup closefile dup read exch 5 string readstring",
    "closed-pos": "dup closefile fileposition",
    "closed-seek": "dup closefile 0 setfileposition",
    "closed-misc": "dup closefile dup resetfile dup flushfile dup closefile dup token",
    "flush": "dup flushfile dup fileposition exch read",
    "status": "dup status exch dup 100 string readstring pop pop status",
    "token": "dup token",
    "readline": "dup 4 string readline",
    "readhex": "dup 4 string readhexstring",
    "type": "dup type exch dup xcheck exch rcheck",
    "twice": "dup 100 string readstring pop pop dup 0 setfileposition dup 100 string readstring pop pop "
    "dup 6 setfileposition dup 100 string readstring",
    "as-source": "dup /ASCIIHexDecode filter 100 string readstring",
    "as-source-twice": "dup dup 0 () /SubFileDecode filter pop dup 3 string readstring pop pop 0 setfileposition "
    "dup 100 string readstring",
    "equal": "dup dup eq exch dup currentfile eq",
}
for sname, src in SOURCES.items():
    for tname, tail in TAILS.items():
        if sname == "empty" and tname not in (
            "readstring",
            "read2",
            "avail-pos",
            "eof-state",
            "seek-3",
            "reset",
        ):
            continue
        if sname == "file" and tname not in (
            "readstring",
            "avail-pos",
            "eof-state",
            "seek-back",
            "reset",
            "twice",
        ):
            continue
        case(f"{sname} {tname}", f"{rsd(src)} {tail}")

# no dictionary, a dictionary, other dictionary entries
case("nodict", f"(abc) /ReusableStreamDecode filter dup 100 string readstring")
case("dict-intent", "(abc) << /Intent 2 >> /ReusableStreamDecode filter dup 100 string readstring")
case("dict-extra", "(abc) << /Foo (bar) /Intent 1 >> /ReusableStreamDecode filter dup 100 string readstring")
case("under", "1 (abc) /ReusableStreamDecode filter")
case("under-dict", "1 (abc) << >> /ReusableStreamDecode filter")
case("twice", f"{rsd('(abc)')} pop {rsd('(def)')} dup 100 string readstring")
case("repeat", f"{rsd('(abc)')} /a exch def a 100 string readstring pop pop a 0 setfileposition a 2 string readstring")
case("string-copied", "/t (abc) 3 string copy def t << >> /ReusableStreamDecode filter /r exch def t 0 120 put r 100 string readstring")

# ---- what is checked and in what order ---------------------------------------
BAD = [
    ("filter-int", "<< /Filter 42 >>"),
    ("filter-string", "<< /Filter (ASCIIHexDecode) >>"),
    ("filter-null", "<< /Filter null >>"),
    ("filter-elem-int", "<< /Filter [ 42 ] >>"),
    ("filter-elem-string", "<< /Filter [ (ASCIIHexDecode) ] >>"),
    ("filter-encode", "<< /Filter [ /ASCIIHexEncode ] >>"),
    ("filter-short", "<< /Filter [ /Dec ] >>"),
    ("filter-decode", "<< /Filter [ /Decode ] >>"),
    ("filter-unknown", "<< /Filter [ /FooDecode ] >>"),
    ("filter-second-bad", "<< /Filter [ /ASCIIHexDecode 42 ] >>"),
    ("filter-second-encode", "<< /Filter [ /ASCIIHexDecode /Foo ] >>"),
    ("parms-no-filter", "<< /DecodeParms 42 >>"),
    ("parms-dict-no-filter", "<< /DecodeParms << >> >>"),
    ("parms-name-ok", "<< /Filter /ASCIIHexDecode /DecodeParms << >> >>"),
    ("parms-name-null", "<< /Filter /ASCIIHexDecode /DecodeParms null >>"),
    ("parms-name-int", "<< /Filter /ASCIIHexDecode /DecodeParms 42 >>"),
    ("parms-name-array", "<< /Filter /ASCIIHexDecode /DecodeParms [ << >> ] >>"),
    ("parms-array-dict", "<< /Filter [ /ASCIIHexDecode ] /DecodeParms << >> >>"),
    ("parms-array-null", "<< /Filter [ /ASCIIHexDecode ] /DecodeParms null >>"),
    ("parms-array-int", "<< /Filter [ /ASCIIHexDecode ] /DecodeParms 42 >>"),
    ("parms-short", "<< /Filter [ /ASCIIHexDecode ] /DecodeParms [ ] >>"),
    ("parms-long", "<< /Filter [ /ASCIIHexDecode ] /DecodeParms [ << >> << >> ] >>"),
    ("parms-elem-int", "<< /Filter [ /ASCIIHexDecode ] /DecodeParms [ 42 ] >>"),
    ("parms-elem-null", "<< /Filter [ /ASCIIHexDecode ] /DecodeParms [ null ] >>"),
    ("parms-empty-filter", "<< /Filter [ ] /DecodeParms [ ] >>"),
    ("parms-empty-filter-null", "<< /Filter [ ] /DecodeParms null >>"),
    ("parms-empty-filter-dict", "<< /Filter [ ] /DecodeParms << >> >>"),
    ("parms-empty-filter-1", "<< /Filter [ ] /DecodeParms [ 1 ] >>"),
    ("size-before-elem", "<< /Filter [ (x) ] /DecodeParms [ 1 2 ] >>"),
    ("encode-before-parm", "<< /Filter [ /ASCIIHexEncode ] /DecodeParms [ 42 ] >>"),
    ("intent-ok", "<< /Intent 1 >>"),
    ("intent-high", "<< /Intent 3 >>"),
    ("intent-neg", "<< /Intent -1 >>"),
    ("intent-real", "<< /Intent 1.5 >>"),
    ("intent-string", "<< /Intent (x) >>"),
    ("intent-null", "<< /Intent null >>"),
    ("intent-bool", "<< /Intent true >>"),
    ("async-int", "<< /AsyncRead 1 >>"),
    ("async-null", "<< /AsyncRead null >>"),
    ("async-true", "<< /AsyncRead true >>"),
    ("closesource-int", "<< /CloseSource 1 >>"),
    ("closesource-null", "<< /CloseSource null >>"),
    ("closesource-true", "<< /CloseSource true >>"),
    ("closesource-int-filter", "<< /Filter [ /ASCIIHexDecode ] /CloseSource 1 >>"),
    ("closesource-int-async", "<< /CloseSource 1 /AsyncRead true >>"),
    ("filter-bad-first", "<< /Filter 42 /Intent (x) /AsyncRead 1 >>"),
    ("params-before-filters", "<< /Filter [ /FooDecode ] /Intent (x) >>"),
    ("intent-before-async", "<< /Intent (x) /AsyncRead 1 >>"),
    ("array-exec", "<< /Filter { /ASCIIHexDecode } >>"),
]
for name, d in BAD:
    case(f"check {name}", f"(616263>) {d} /ReusableStreamDecode filter dup 100 string readstring")
for name, src in [
    ("int", "42"),
    ("name", "/abc"),
    ("array", "[ 1 ]"),
    ("dict", "<< >>"),
    ("null", "null"),
    ("mark", "mark"),
    ("real", "1.5"),
    ("bool", "true"),
]:
    case(f"source {name}", f"{src} << >> /ReusableStreamDecode filter")
    case(f"source {name} nodict", f"{src} /ReusableStreamDecode filter")
    case(f"source {name} filter", f"{src} << /Filter /ASCIIHexDecode >> /ReusableStreamDecode filter")
case("source empty-stack", "/ReusableStreamDecode filter")
case("source nothing-but-dict", "<< >> /ReusableStreamDecode filter")
case("source two-dicts", "<< >> << >> /ReusableStreamDecode filter")
case("source out-file", "(%stdout) (w) file << >> /ReusableStreamDecode filter")
case("source out-file async", "(%stdout) (w) file << /AsyncRead true >> /ReusableStreamDecode filter")
case("source proc-empty-body", "{ } << >> /ReusableStreamDecode filter", "err")
case("source proc-exec-array", "[ /ASCIIHexDecode ] cvx << >> /ReusableStreamDecode filter", "err")
case("source readonly", "(abc) readonly << >> readonly /ReusableStreamDecode filter dup 100 string readstring")

# ---- filters and their parameters ---------------------------------------------
HEXSRC = "(68656c6c6f20776f726c64>)"
case("hex", f"{HEXSRC} << /Filter /ASCIIHexDecode >> /ReusableStreamDecode filter dup 100 string readstring")
case("hex-array", f"{HEXSRC} << /Filter [ /ASCIIHexDecode ] >> /ReusableStreamDecode filter dup 100 string readstring")
case("hex-null-parms", f"{HEXSRC} << /Filter [ /ASCIIHexDecode ] /DecodeParms [ null ] >> /ReusableStreamDecode filter dup 100 string readstring")
case("hex-dict-parms", f"{HEXSRC} << /Filter [ /ASCIIHexDecode ] /DecodeParms [ << /Foo 1 >> ] >> /ReusableStreamDecode filter dup 100 string readstring")
case("hex-no-eod", "(68656c6c6f) << /Filter /ASCIIHexDecode >> /ReusableStreamDecode filter dup 100 string readstring")
case("hex-odd", "(68656c6c6) << /Filter /ASCIIHexDecode >> /ReusableStreamDecode filter dup 100 string readstring")
case("hex-garbage", "(68zz>) << /Filter /ASCIIHexDecode >> /ReusableStreamDecode filter dup 100 string readstring", "err")
case("hex-garbage-late", "(68656c6c6f20776f726c64 zz>) << /Filter /ASCIIHexDecode >> /ReusableStreamDecode filter dup 100 string readstring", "err")
case("hex-after-eod", "(6162>6364>) << /Filter /ASCIIHexDecode >> /ReusableStreamDecode filter dup 100 string readstring")
case("a85", f"{a85s(TEXT[:40])} << /Filter /ASCII85Decode >> /ReusableStreamDecode filter dup 100 string readstring")
case("a85-bad", "(<~zz~>) << /Filter /ASCII85Decode >> /ReusableStreamDecode filter dup 100 string readstring", "err")
case("runlength", f"{hexs(runlen(TEXT[:60]))} << /Filter /RunLengthDecode >> /ReusableStreamDecode filter dup 100 string readstring")
case("runlength-short", f"{hexs(runlen(TEXT[:60])[:20])} << /Filter /RunLengthDecode >> /ReusableStreamDecode filter dup 200 string readstring")
case("flate", f"{hexs(Z)} << /Filter /FlateDecode >> /ReusableStreamDecode filter dup 400 string readstring pop sum")
case("flate-big", f"{hexs(ZBIG)} << /Filter /FlateDecode >> /ReusableStreamDecode filter dup 10000 string readstring pop sum")
case("flate-big-pos", f"{hexs(ZBIG)} << /Filter /FlateDecode >> /ReusableStreamDecode filter dup bytesavailable exch dup 4999 setfileposition dup read exch fileposition")
case("flate-garbage", f"{hexs(b'not zlib data at all')} << /Filter /FlateDecode >> /ReusableStreamDecode filter", "err")
case("flate-truncated", f"{hexs(Z[:-12])} << /Filter /FlateDecode >> /ReusableStreamDecode filter dup 400 string readstring pop sum", "ps")
case("flate-truncated-big", f"{hexs(ZBIG[:-300])} << /Filter /FlateDecode >> /ReusableStreamDecode filter dup 10000 string readstring pop sum", "ps")
bad = bytearray(ZBIG)
for i in range(len(bad) - 400, len(bad) - 200):
    bad[i] ^= 0x5A
case("flate-damaged-big", f"{hexs(bytes(bad))} << /Filter /FlateDecode >> /ReusableStreamDecode filter dup 10000 string readstring pop sum", "ps")
case("flate-damaged-big-err", f"{hexs(bytes(bad))} << /Filter /FlateDecode >> /ReusableStreamDecode filter", "err")
case("flate-predictor", f"{hexs(zlib.compress(bytes([2] + [1] * 8) * 3))} << /Filter /FlateDecode /DecodeParms << /Predictor 12 /Columns 8 >> >> /ReusableStreamDecode filter dup 100 string readstring", "ps")
case("flate-predictor-array", f"{hexs(zlib.compress(bytes([2] + [1] * 8) * 3))} << /Filter [ /FlateDecode ] /DecodeParms [ << /Predictor 12 /Columns 8 >> ] >> /ReusableStreamDecode filter dup 100 string readstring", "ps")
case("flate-bad-parms", f"{hexs(Z)} << /Filter /FlateDecode /DecodeParms << /Predictor 99 >> >> /ReusableStreamDecode filter")
case("two", f"{a85s(Z)} << /Filter [ /ASCII85Decode /FlateDecode ] >> /ReusableStreamDecode filter dup 400 string readstring pop sum")
case("two-parms", f"{a85s(zlib.compress(bytes([2] + [1] * 8) * 3))} << /Filter [ /ASCII85Decode /FlateDecode ] /DecodeParms [ null << /Predictor 12 /Columns 8 >> ] >> /ReusableStreamDecode filter dup 100 string readstring")
case("two-second-bad", f"{a85s(Z)} << /Filter [ /ASCII85Decode /FooDecode ] >> /ReusableStreamDecode filter")
case("three", f"{a85s(Z)} << /Filter [ /ASCIIHexDecode /ASCII85Decode /FlateDecode ] >> /ReusableStreamDecode filter", "err")
case("subfile", "(hello world) << /Filter /SubFileDecode /DecodeParms << /EODCount 0 /EODString (o) >> >> /ReusableStreamDecode filter dup 100 string readstring")
case("subfile-count", "(hello world, hello) << /Filter [ /SubFileDecode ] /DecodeParms [ << /EODCount 2 /EODString (o) >> ] >> /ReusableStreamDecode filter dup 100 string readstring")
case("subfile-noparms", "(hello world) << /Filter /SubFileDecode >> /ReusableStreamDecode filter")
case("subfile-hex", "(6162634445>) << /Filter [ /ASCIIHexDecode /SubFileDecode ] /DecodeParms [ null << /EODString (D) >> ] >> /ReusableStreamDecode filter dup 100 string readstring")
case("nested", "(abc) << /Filter [ /ReusableStreamDecode ] >> /ReusableStreamDecode filter dup 100 string readstring")
case("nested-hex", "(6162>) << /Filter [ /ReusableStreamDecode ] /DecodeParms [ << /Filter /ASCIIHexDecode >> ] >> /ReusableStreamDecode filter dup 100 string readstring")
case("nested-hex-twice", "(6162>) << /Filter [ /ASCIIHexDecode /ReusableStreamDecode ] >> /ReusableStreamDecode filter dup 100 string readstring")
case("nested-name", "(6162>) << /Filter /ReusableStreamDecode /DecodeParms << /Filter /ASCIIHexDecode >> >> /ReusableStreamDecode filter dup 100 string readstring")
case("nested-bad", "(6162>) << /Filter [ /ReusableStreamDecode ] /DecodeParms [ << /Filter 42 >> ] >> /ReusableStreamDecode filter")
case("nested-self", "/d 1 dict def d /Filter [ /ReusableStreamDecode ] put d /DecodeParms [ d ] put (abc) d /ReusableStreamDecode filter", "err")

# ---- the source ---------------------------------------------------------------------
case("file hex", f"s << /Filter /SubFileDecode /DecodeParms << /EODCount 0 /EODString (o) >> >> /ReusableStreamDecode filter dup 100 string readstring pop s fileposition")
case("file chain-keeps-source", f"s << /Filter /SubFileDecode /DecodeParms << /EODCount 0 /EODString (o) >> /CloseSource true >> /ReusableStreamDecode filter pop s status s fileposition")
case("file read-first", "s read pop s << >> /ReusableStreamDecode filter dup 100 string readstring")
case("file async", "s << /AsyncRead true >> /ReusableStreamDecode filter pop s status s fileposition")
case("file async read-first", "s read pop s << /AsyncRead true >> /ReusableStreamDecode filter dup 100 string readstring pop s status s fileposition")
case("file async-readable-after", "s << /AsyncRead true >> /ReusableStreamDecode filter pop s read pop s read")
case("file async-closesource", "s << /AsyncRead true /CloseSource true >> /ReusableStreamDecode filter dup closefile s status")
case("file async-keep", "s << /AsyncRead true >> /ReusableStreamDecode filter dup closefile s status")
case("file async-closesource-unclosed", "s << /AsyncRead true /CloseSource true >> /ReusableStreamDecode filter pop s status")
case("file async-closed-source", "s closefile s << /AsyncRead true >> /ReusableStreamDecode filter dup 100 string readstring")
case("file closed", "s closefile s << >> /ReusableStreamDecode filter dup 100 string readstring")
case("file closed hex", "s closefile s << /Filter /ASCIIHexDecode >> /ReusableStreamDecode filter dup 100 string readstring")
case("file async-chain", "s << /AsyncRead true /Filter /SubFileDecode /DecodeParms << /EODCount 0 /EODString (o) >> >> /ReusableStreamDecode filter dup 100 string readstring pop s fileposition")
case("filter-source", "(hello world) 0 () /SubFileDecode filter << >> /ReusableStreamDecode filter dup 100 string readstring")
case("filter-source async", "(hello world) 0 () /SubFileDecode filter << /AsyncRead true >> /ReusableStreamDecode filter dup 100 string readstring")
case("filter-source hex", "(6162>) /ASCIIHexDecode filter << >> /ReusableStreamDecode filter dup 100 string readstring")
case("filter-source chain", "(6162>) 0 () /SubFileDecode filter << /Filter /ASCIIHexDecode >> /ReusableStreamDecode filter dup 100 string readstring")
case("filter-source closed", "(hello world) 0 () /SubFileDecode filter dup closefile << >> /ReusableStreamDecode filter dup 100 string readstring")
case("rsd-source", f"{rsd('(hello)')} << >> /ReusableStreamDecode filter dup 100 string readstring")
case("rsd-source-read", f"{rsd('(hello)')} dup read pop pop << >> /ReusableStreamDecode filter dup 100 string readstring")
case("rsd-source-hex", f"{rsd('(6162>)')} dup << /Filter /ASCIIHexDecode >> /ReusableStreamDecode filter dup 100 string readstring pop pop fileposition")
case("rsd-source async", f"{rsd('(hello)')} /a exch def a << /AsyncRead true >> /ReusableStreamDecode filter dup 100 string readstring pop pop a fileposition a status")
case("rsd-source async-closesource", f"{rsd('(hello)')} /a exch def a << /AsyncRead true /CloseSource true >> /ReusableStreamDecode filter dup closefile pop a status")
case("rsd-source async-partial", f"{rsd('(hello)')} /a exch def a read pop pop a << /AsyncRead true >> /ReusableStreamDecode filter dup 100 string readstring pop pop a fileposition")
case("filter-source nested-then-hex", "(6869>trailer) 0 () /SubFileDecode filter /t exch def t << /Filter [ /ReusableStreamDecode /ASCIIHexDecode ] >> /ReusableStreamDecode filter dup 100 string readstring pop pop t 100 string readstring")
case("filter-source hex-trailer", "(6869>trailer) 0 () /SubFileDecode filter /t exch def t << /Filter [ /ASCIIHexDecode ] >> /ReusableStreamDecode filter dup 100 string readstring pop pop t 100 string readstring")
case("filter-source nested-last", "(6869>trailer) 0 () /SubFileDecode filter /t exch def t << /Filter [ /ASCIIHexDecode /ReusableStreamDecode ] >> /ReusableStreamDecode filter dup 100 string readstring pop pop t 100 string readstring")
case("filter-source nested-nested", "(6869>trailer) 0 () /SubFileDecode filter /t exch def t << /Filter [ /ReusableStreamDecode /ASCIIHexDecode ] /DecodeParms [ << /Filter [ /ReusableStreamDecode ] >> null ] >> /ReusableStreamDecode filter dup 100 string readstring pop pop t 100 string readstring")
case("noaccess string", "(abc) noaccess << >> /ReusableStreamDecode filter", "err")
case("noaccess string chain", "(616263>) noaccess << /Filter /ASCIIHexDecode >> /ReusableStreamDecode filter", "err")
case("noaccess string plain-filter", "(616263>) noaccess /ASCIIHexDecode filter", "err")
case("rsd-source-reuse", f"{rsd('(6162>)')} /a exch def a << /Filter /ASCIIHexDecode >> /ReusableStreamDecode filter pop a fileposition a 0 setfileposition a << /Filter /ASCIIHexDecode >> /ReusableStreamDecode filter 100 string readstring")

# ---- a procedure as the source --------------------------------------------------------
for piece in (1, 3, 100):
    sz = f"/szs [ {piece} ] def"
    case(f"proc plain {piece}", f"{sz} /src (hello world) def {{ P }} << >> /ReusableStreamDecode filter dup 100 string readstring")
    case(f"proc plain-after {piece}", f"{sz} /src (hello world) def {{ P }} << >> /ReusableStreamDecode filter dup 100 string readstring pop pop dup 0 setfileposition dup 5 string readstring")
    case(f"proc hex {piece}", f"{sz} /src (68656c6c6f20776f726c64>) def {{ P }} << /Filter /ASCIIHexDecode >> /ReusableStreamDecode filter dup 100 string readstring")
    case(f"proc a85 {piece}", f"{sz} /src {a85s(TEXT[:60])} def {{ P }} << /Filter /ASCII85Decode >> /ReusableStreamDecode filter dup 100 string readstring")
    case(f"proc flate {piece}", f"{sz} /src {hexs(Z)} def {{ P }} << /Filter /FlateDecode >> /ReusableStreamDecode filter dup 400 string readstring pop sum")
    case(f"proc two {piece}", f"{sz} /src {a85s(Z)} def {{ P }} << /Filter [ /ASCII85Decode /FlateDecode ] >> /ReusableStreamDecode filter dup 400 string readstring pop sum")
    case(f"proc big {piece}", f"{sz} /src {hexs(ZBIG)} def {{ P }} << /Filter /FlateDecode >> /ReusableStreamDecode filter dup 10000 string readstring pop sum")
case("proc empty", "/src () def { P } << >> /ReusableStreamDecode filter dup 100 string readstring")
case("proc empty-hex", "/src () def { P } << /Filter /ASCIIHexDecode >> /ReusableStreamDecode filter dup 100 string readstring")
case("proc bytesavailable", "/szs [ 4 ] def /src (hello world) def { P } << >> /ReusableStreamDecode filter dup bytesavailable exch fileposition")
case("proc nothing", "{ } << >> /ReusableStreamDecode filter", "err")
case("proc int", "{ 42 } << >> /ReusableStreamDecode filter", "err")
case("proc two-objects", "{ (a) (b) } << >> /ReusableStreamDecode filter", "err")
case("proc int-late", "{ tick st 0 get 3 lt { (ab) } { 42 } ifelse } << >> /ReusableStreamDecode filter", "err")
case("proc int-hex", "{ 42 } << /Filter /ASCIIHexDecode >> /ReusableStreamDecode filter", "err")
case("proc error", "{ 1 0 div } << >> /ReusableStreamDecode filter", "err")
case("proc error-late", "{ tick st 0 get 3 lt { (ab) } { 1 0 div } ifelse } << >> /ReusableStreamDecode filter", "err")
case("proc bad-hex", "/src (6g>) def { P } << /Filter /ASCIIHexDecode >> /ReusableStreamDecode filter")
case("proc bad-filter", "{ (ab) } << /Filter /FooDecode >> /ReusableStreamDecode filter")
case("proc stack-seen", "/src (ab) def (under) { P } << >> /ReusableStreamDecode filter dup 5 string readstring")
case("proc stopped-then-reuse", "/src (abcdef) def /szs [ 2 ] def { P } << >> /ReusableStreamDecode filter /r exch def r 100 string readstring pop pop r 0 setfileposition r 100 string readstring")
case("proc nested", "/src (6162>) def { P } << /Filter [ /ReusableStreamDecode ] /DecodeParms [ << /Filter /ASCIIHexDecode >> ] >> /ReusableStreamDecode filter dup 100 string readstring")
case("proc async", "/src (hello) def { P } << /AsyncRead true >> /ReusableStreamDecode filter dup 100 string readstring")
case("proc closesource", "/src (hello) def { P } << /CloseSource true >> /ReusableStreamDecode filter dup 100 string readstring")
case("closesource-bad string", "(hello) << /CloseSource 1 >> /ReusableStreamDecode filter")

# ---- the shapes a real file uses -----------------------------------------------------
case("inline hex", "currentfile << /Filter /ASCIIHexDecode >> /ReusableStreamDecode filter\n68656c6c6f>\n/d exch def\nd 100 string readstring pop (after) print dup == d 0 setfileposition d 100 string readstring pop == ", "file")
case("inline a85", f"currentfile << /Filter /ASCII85Decode >> /ReusableStreamDecode filter\n{a85(TEXT[:60])}\n/d exch def\n(next) print d 100 string readstring pop == d 0 setfileposition d 3 string readstring pop ==", "file")
case("inline a85-flate", f"currentfile << /Filter [ /ASCII85Decode /FlateDecode ] >> /ReusableStreamDecode filter\n{a85(Z)}\n/d exch def\nd 400 string readstring pop sum d 5 setfileposition d 5 string readstring pop ==", "file")
case("inline parms", f"currentfile << /Filter [ /ASCII85Decode /FlateDecode ] /DecodeParms [ null << /Predictor 12 /Columns 8 >> ] >> /ReusableStreamDecode filter\n{a85(zlib.compress(bytes([2] + [1] * 8) * 3))}\n/d exch def\nd 100 string readstring pop ==", "file")
case("inline subfile", "currentfile << /Filter /SubFileDecode /DecodeParms << /EODCount 0 /EODString (END) >> >> /ReusableStreamDecode filter\nhello there END (after) print\n/d exch def\nd 100 string readstring pop ==", "file")
case("inline nothing-after", "currentfile << /Filter /ASCIIHexDecode >> /ReusableStreamDecode filter\n6162>", "file")
case("inline everything", "currentfile << >> /ReusableStreamDecode filter\nsome text\nmore\n", "file")
case("inline as-source", "currentfile << /Filter /ASCIIHexDecode >> /ReusableStreamDecode filter\n6162 6364>\n/d exch def\nd /ASCIIHexDecode filter 100 string readstring pop ==", "file")
case("exec", "(1 2 add = (done) =) << >> /ReusableStreamDecode filter cvx exec")
case("exec-hex", "(312032206164 64203d20>) << /Filter /ASCIIHexDecode >> /ReusableStreamDecode filter cvx exec")
case("token-loop", "(1 2 add 3) << >> /ReusableStreamDecode filter /r exch def r token r token r token r token pop r 0 setfileposition r token")
case("image", "(\\000\\377\\200\\100) << >> /ReusableStreamDecode filter /r exch def 2 2 8 [ 2 0 0 2 0 0 ] r image r fileposition")


def build(gs):
    with tempfile.TemporaryDirectory() as d:
        data_path = os.path.join(d, "data.txt")
        with open(data_path, "wb") as f:
            f.write(DATA)
        lines = []
        for name, kind, prog in CASES:
            out = run_gs(gs, kind, prog, data_path)
            if out == "TIMEOUT" or out.startswith("GSFAIL"):
                sys.exit(f"{name}: {out}\n  {prog}")
            lines.append(f"{name}\t{esc(prog)}\t{esc(out)}")
    return lines


def header():
    out = [
        "# ReusableStreamDecode (#1739) pinned against gs 10.07.1. Regenerate with scripts/gen_reusable_cases.py.",
        "# Read by tests/reusable_stream.rs; the directives and the case format are in the generator's docstring.",
        f"@prologue\t{esc(PROLOGUE)}",
    ]
    for k, v in WRAPS.items():
        out.append(f"@wrap {k}\t{esc(v)}")
    out.append(f"@data\t{esc(DATA.decode())}")
    return out


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--gs", default="gs")
    ap.add_argument("--check", action="store_true")
    a = ap.parse_args()
    text = "\n".join(header() + build(a.gs)) + "\n"
    if a.check:
        old = open(OUT).read() if os.path.exists(OUT) else ""
        print("same" if old == text else "DIFFERENT")
        return
    with open(OUT, "w") as f:
        f.write(text)
    print(f"wrote {len(CASES)} cases to {OUT}")


if __name__ == "__main__":
    main()
