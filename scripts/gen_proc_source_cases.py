#!/usr/bin/env python3
"""Regenerate tests/data/proc_source_cases.txt, the fixtures for decode
filters whose data source is a procedure (#1697).

Not used by normal tests. It needs Ghostscript 10.07.1 (`gs`), which runs
every case (under an alarm: gs can hang on odd inputs) and says what it
reads and how often the procedure was called:

    python3 scripts/gen_proc_source_cases.py [--gs gs] [--check]

`--check` regenerates the whole file in memory and says `same` or
`DIFFERENT` against the one on disk, without writing. CI's gs is older, so
tests/proc_source.rs compares against the pinned values only.

Each line is `name <TAB> program <TAB> expected`. The program leaves a file
on the stack, made from a procedure that hands out `src` in pieces (`P`:
piece sizes cycle through `szs`, an empty string at the end; it counts its
calls in `ci`). The harness (PROLOGUE and EPILOGUE below; the test has the
same text) reads the file to its end in strings of `/RS` bytes and prints
each byte as two hex digits, inside `{ ... } stopped`: an error prints
`%ERR name` after the bytes read before it, and the call count follows as
`|c=N`. `expected` is the hex when it is short, else `len:N:fnv:H`. The test compares
a `dct` case by its length and call count only: pscat's JPEG decoder rounds
differently from gs's (listed under #1685), which is not about
procedure sources; a separate test checks a procedure source gives the bytes a
string source does.
"""

import argparse
import base64
import os
import random
import subprocess
import sys
import tempfile
import zlib

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
OUT = os.path.join(ROOT, "tests", "data", "proc_source_cases.txt")

# Keep in step with PROLOGUE and EPILOGUE in tests/proc_source.rs.
PROLOGUE = (
    "/h (0123456789abcdef) def /RS 4096 def /ci 0 def /pos 0 def /szs [ 1 ] def "
    "/P { /ci ci 1 add def /left src length pos sub def left 0 le { () } { "
    "szs ci 1 sub szs length mod get left 2 copy gt { exch } if pop /k exch def "
    "src pos k getinterval /pos pos k add def } ifelse } def "
)
EPILOGUE = (
    " /f exch def /buf RS string def "
    "{ f buf readstring exch { dup -4 bitshift h exch 1 getinterval print "
    "15 and h exch 1 getinterval print } forall not { exit } if } loop"
)


def wrap(prog, out_case=False):
    if out_case:
        # The program prints what it means to show (`==`, `=`, `print`).
        return (
            "{ " + PROLOGUE + prog + " } stopped "
            "{ (%ERR ) print $error /errorname get 40 string cvs print } if "
            "(|c=) print ci 20 string cvs print flush"
        )
    return (
        "{ " + PROLOGUE + prog + EPILOGUE + " } stopped "
        "{ (%ERR ) print $error /errorname get 40 string cvs print } if "
        "(|c=) print ci 20 string cvs print flush"
    )


def fnv(data):
    h = 0xCBF29CE484222325
    for b in data:
        h = ((h ^ b) * 0x100000001B3) & 0xFFFFFFFFFFFFFFFF
    return h


def record_out(out):
    """The expectation for an `out` case: what the program printed, its
    newlines and anything unprintable escaped, then |c=N."""
    text = out.decode("latin-1")
    text, calls = text.rsplit("|c=", 1)
    esc = "".join(c if 32 <= ord(c) < 127 else "\\x%02x" % ord(c) for c in text)
    return esc + "|c=" + calls.strip()


def record(out):
    """The expectation for what gs printed (hex digits, maybe %ERR, |c=N)."""
    text = out.decode("latin-1")
    text, calls = text.rsplit("|c=", 1)
    err = ""
    if "%ERR" in text:
        text, err = text.split("%ERR", 1)
        err = "%ERR" + err
    data = bytes.fromhex(text)
    if len(data) <= 120:
        body = data.hex()
    else:
        body = "len:%d:fnv:%016x" % (len(data), fnv(data))
    return (body or "-") + err + "|c=" + calls.strip()


def run_gs(gs, prog, out_case=False):
    with tempfile.TemporaryDirectory() as d:
        path = os.path.join(d, "case.ps")
        with open(path, "w") as f:
            f.write(wrap(prog, out_case) + "\n")
        try:
            r = subprocess.run(
                [gs, "-q", "-dNODISPLAY", "-dNOSAFER", "-dBATCH", "-dNOPAUSE", path],
                capture_output=True,
                timeout=20,
            )
        except subprocess.TimeoutExpired:
            return None
        return r.stdout


def payload(n, seed):
    rng = random.Random(seed)
    return bytes(rng.randrange(256) for _ in range(n))


def compressible(n, seed):
    rng = random.Random(seed)
    out = bytearray()
    while len(out) < n:
        out += bytes([rng.randrange(256)]) * rng.randrange(1, 40)
        out += bytes(rng.randrange(256) for _ in range(rng.randrange(0, 12)))
    return bytes(out[:n])


def strlit(b):
    return "<%s>" % b.hex()


def ascii_hex(data):
    s = " ".join(data[i : i + 7].hex() for i in range(0, len(data), 7))
    return (s + ">").encode()


def ascii85(data):
    enc = base64.a85encode(data, wrapcol=40)
    return enc + b"~>"


def runlength(data, seed):
    rng = random.Random(seed)
    out = bytearray()
    i = 0
    while i < len(data):
        n = min(rng.randrange(2, 140), len(data) - i)
        if rng.random() < 0.5 and n >= 2:
            run = min(n, 128)
            out += bytes([257 - run, data[i]])
            i += run
        else:
            lit = min(n, 128)
            out += bytes([lit - 1]) + data[i : i + lit]
            i += lit
    out.append(128)
    return bytes(out)


def lzw_src(data):
    """Source text: `src` is the data LZW-encoded by the interpreter's own
    `LZWEncode`, as the predictor cases do."""
    return "/src %d string def src /LZWEncode filter dup %s writestring closefile " % (
        2 * len(data) + 64,
        strlit(data),
    )


def ccitt_src(rows, columns, k, seed):
    data = payload(rows * ((columns + 7) // 8), seed)
    return (
        "/src %d string def src << /K %d /Columns %d /Rows %d >> /CCITTFaxEncode filter "
        "dup %s writestring closefile "
        % (rows * columns // 4 + 64, k, columns, rows, strlit(data))
    )


def jpeg(name):
    with open(os.path.join(ROOT, "tests", "data", name), "rb") as f:
        return f.read()


def png_rows(rows, row, seed):
    rng = random.Random(seed)
    data = bytearray()
    for _ in range(rows):
        data.append(rng.randrange(5))
        data += bytes(rng.randrange(256) for _ in range(row))
    return bytes(data)


CHUNKS = [
    ("1", [1]),
    ("2", [2]),
    ("3", [3]),
    ("7", [7]),
    ("mixed", [1, 7, 13, 2, 40]),
    ("64", [64]),
    ("whole", [100000]),
]


def sizes(lst):
    return "/szs [ %s ] def " % " ".join(str(x) for x in lst)


def cases():
    out = []

    def add(name, prog):
        out.append((name, prog))

    def src_lit(data):
        return "/src %s def " % strlit(data)

    # (name, source setup, filter expression after `{ P }`)
    kinds = []
    d1 = payload(300, 11)
    d2 = compressible(3000, 12)
    kinds.append(("hex 300", src_lit(ascii_hex(d1)), "/ASCIIHexDecode filter"))
    kinds.append(("hex 3000", src_lit(ascii_hex(d2)), "/ASCIIHexDecode filter"))
    kinds.append(("a85 300", src_lit(ascii85(d1)), "/ASCII85Decode filter"))
    kinds.append(("a85 3000", src_lit(ascii85(d2)), "/ASCII85Decode filter"))
    kinds.append(("a85 zeros", src_lit(ascii85(bytes(100) + d1[:21] + bytes(8))), "/ASCII85Decode filter"))
    kinds.append(("rl 300", src_lit(runlength(d1, 13)), "/RunLengthDecode filter"))
    kinds.append(("rl 3000", src_lit(runlength(d2, 14)), "/RunLengthDecode filter"))
    kinds.append(("lzw 300", lzw_src(d1), "/LZWDecode filter"))
    kinds.append(("lzw 3000", lzw_src(d2), "/LZWDecode filter"))
    kinds.append(("flate 300", src_lit(zlib.compress(d1)), "/FlateDecode filter"))
    kinds.append(("flate 3000", src_lit(zlib.compress(d2)), "/FlateDecode filter"))
    # Output past one 32 KiB inflate chunk, from a small source.
    kinds.append(("flate 40000", src_lit(zlib.compress(payload(200, 15) * 200)), "/FlateDecode filter"))
    kinds.append(("flate png", src_lit(zlib.compress(png_rows(30, 60, 16))),
                  "<< /Predictor 15 /Colors 3 /Columns 20 >> /FlateDecode filter"))
    kinds.append(("flate tiff", src_lit(zlib.compress(payload(600, 17))),
                  "<< /Predictor 2 /Colors 3 /Columns 20 >> /FlateDecode filter"))
    kinds.append(("lzw png", lzw_src(png_rows(20, 30, 18)),
                  "<< /Predictor 12 /Colors 3 /Columns 10 >> /LZWDecode filter"))
    kinds.append(("sub pass", src_lit(d1), "0 () /SubFileDecode filter"))
    kinds.append(("sub count", src_lit(d1), "50 () /SubFileDecode filter"))
    kinds.append(("sub str", src_lit(b"hello END of the stream, then more" * 3),
                  "0 (END) /SubFileDecode filter"))
    kinds.append(("sub str2", src_lit(b"abcXYabcXYabcXYabc" * 5), "2 (XY) /SubFileDecode filter"))
    kinds.append(("ccitt g4", ccitt_src(40, 64, -1, 21), "<< /K -1 /Columns 64 /Rows 40 >> /CCITTFaxDecode filter"))
    kinds.append(("ccitt g3", ccitt_src(40, 64, 0, 22), "<< /K 0 /Columns 64 /Rows 40 >> /CCITTFaxDecode filter"))
    kinds.append(("ccitt mixed", ccitt_src(40, 50, 4, 23), "<< /K 4 /Columns 50 /Rows 40 >> /CCITTFaxDecode filter"))
    kinds.append(("dct sphere", src_lit(jpeg("sphere.jpg")), "/DCTDecode filter"))
    kinds.append(("dct gray", src_lit(jpeg("gray8.jpg")), "/DCTDecode filter"))
    for name, setup, filt in kinds:
        big = len(setup) > 4000
        for cname, csz in CHUNKS:
            for rs in (1, 4096):
                # Chunking, read size and the filter, for every kind; the
                # long sources (each case repeats its text) take fewer.
                if rs == 1 and cname not in ("1", "7", "mixed", "whole"):
                    continue
                if big and (cname not in ("7", "mixed", "whole") or (rs == 1 and cname != "whole")):
                    continue
                add(
                    "%s chunk %s read %d" % (name, cname, rs),
                    "/RS %d def %s%s{ P } %s" % (rs, sizes(csz), setup, filt),
                )
    # A source cut short at every few points: the end inside a token, a
    # group, a run, a code, a row.
    cut_kinds = [
        ("hex", ascii_hex(d1), "/ASCIIHexDecode filter"),
        # Not cut right after the `~` of `~>`: gs says ioerror for any source
        # there, and pscat takes the end of the data (not about procedures).
        ("a85", ascii85(d1)[:-1], "/ASCII85Decode filter"),
        ("rl", runlength(d1, 13), "/RunLengthDecode filter"),
        ("flate", zlib.compress(d1), "/FlateDecode filter"),
        ("dct", jpeg("sphere.jpg"), "/DCTDecode filter"),
    ]
    for name, data, filt in cut_kinds:
        # An empty JPEG is an `ioerror` in pscat for any source and nothing
        # in gs (not about procedures): the cuts start at one byte.
        for at in sorted({0, 1, 2, 3, 5, 9, len(data) // 3, len(data) // 2, len(data) - 3, len(data) - 1}):
            if at < (1 if name == "dct" else 0) or at > len(data):
                continue
            for cname, csz in (("1", [1]), ("5", [5]), ("mixed", [1, 7, 13, 2, 40])):
                add(
                    "%s cut %d chunk %s" % (name, at, cname),
                    "%s%s{ P } %s" % (sizes(csz), src_lit(data[:at]), filt),
                )
    # What the procedure returns: a non-string, nothing, too much; after
    # good chunks and at the first call.
    for what, body in (
        ("int", "42"),
        ("name", "/x"),
        ("array", "[ ]"),
        ("empty then more", "()"),
    ):
        for at in (1, 2, 4):
            add(
                "proc returns %s at call %d" % (what, at),
                "/P { /ci ci 1 add def ci %d eq { %s } { (wxyz) } ifelse ci 6 gt "
                "{ pop () } if } def { P } 0 () /SubFileDecode filter" % (at, body),
            )
    # No object, or two, is a typecheck at the read, whichever call it is.
    # (Through `readstring`, gs's continuation takes the wrong operand after
    # the first call and says rangecheck or typecheck by what it finds there:
    # an artefact of gs, so these cases read a byte at a time.)
    for what, body in (("none", ""), ("two", "(ab) (cd)")):
        for at in (1, 2, 3):
            add(
                "proc returns %s at call %d read" % (what, at),
                "/P { /ci ci 1 add def ci %d eq { %s } { (wxyz) } ifelse ci 6 gt "
                "{ pop () } if } def { P } 0 () /SubFileDecode filter /ff exch def "
                "1 1 20 { pop ff read pop pop } for ff" % (at, body),
            )
    # Reading again after the data ended and after an error: the procedure
    # is not called again after its empty string, and is after an error.
    add(
        "no call after end",
        "/P { /ci ci 1 add def ci 1 eq { (abc) } { () } ifelse } def { P } 0 () /SubFileDecode filter "
        "dup 10 string readstring pop pop dup 10 string readstring pop pop dup read pop dup read pop",
    )
    add(
        "call again after error",
        "/P { /ci ci 1 add def ci 2 le { 42 } { ci 4 le { (abc) } { () } ifelse } ifelse } def /g { P } 0 () /SubFileDecode filter def "
        "{ g 5 string readstring } stopped pop clear { g 5 string readstring } stopped pop clear g",
    )
    # A procedure that reads its own filter (gs recurses to execstackoverflow).
    add(
        "proc reads own filter",
        "/f { f 3 string readstring pop } 0 () /SubFileDecode filter def f",
    )
    # An empty procedure body and an exhausted source.
    add("empty procedure", "{ () } 0 () /SubFileDecode filter")
    add("empty at once", "{ P } 0 () /SubFileDecode filter /src () def")
    # Parameters beside a procedure source.
    add(
        "flate dict first",
        "/src %s def { P } << /Predictor 1 >> /FlateDecode filter" % strlit(zlib.compress(d1)),
    )
    # The source of a filter over a filter over a procedure.
    add(
        "hex over sub over proc",
        "%s%s{ P } 0 () /SubFileDecode filter /ASCIIHexDecode filter"
        % (sizes([3]), src_lit(ascii_hex(d1))),
    )
    add(
        "flate over a85 over proc",
        "%s%s{ P } /ASCII85Decode filter /FlateDecode filter"
        % (sizes([5]), src_lit(ascii85(zlib.compress(d2)))),
    )
    add(
        "rl over a85 over proc",
        "%s%s{ P } /ASCII85Decode filter /RunLengthDecode filter"
        % (sizes([4]), src_lit(ascii85(runlength(d1, 5)))),
    )
    # Read sizes that are not a multiple of the pieces.
    for rs in (2, 3, 5, 100, 101, 2047, 2048, 2049):
        add(
            "sub pass read %d chunk 100" % rs,
            "/RS %d def %s%s{ P } 0 () /SubFileDecode filter" % (rs, sizes([100]), src_lit(compressible(3000, 31))),
        )
        add(
            "flate read %d chunk 100" % rs,
            "/RS %d def %s%s{ P } /FlateDecode filter"
            % (rs, sizes([100]), src_lit(zlib.compress(compressible(3000, 32)))),
        )
    return out


TOKEN_TEXT = (
    b"12 -7 3.5 .5e2 16#ff 2#101 /name abc (str\\(x\\)\\n) (nest (ed) paren) <48656c6C6f> "
    b"<~87cURD]i,\"Ebo80~> << /a 1 >> [ 1 2 ] { 1 { 2 } add } % comment here\n next%c2\r\n"
    b"   /longname_with_many_characters_in_it 1234567890 )x"
)

EXEC_TEXT = (
    b"1 2 add = (a(b)c) = <4869> = [ 1 2 3 ] == /x 5 def x = % a comment\n"
    b"{ 3 4 mul } exec = 1 1 3 { = } for (end) = % tail"
)


def out_cases():
    out = []

    def add(name, prog):
        out.append(("out " + name, prog))

    def src_lit(data):
        return "/src %s def " % strlit(data)

    for cname, csz in (("1", [1]), ("2", [2]), ("3", [3]), ("mixed", [1, 7, 13, 2, 40]), ("whole", [10000])):
        base = "%s%s{ P } 0 () /SubFileDecode filter /f exch def " % (sizes(csz), src_lit(TOKEN_TEXT))
        add("token chunk %s" % cname, base + "{ f token { == } { (eof) = exit } ifelse } loop")
        add(
            "exec chunk %s" % cname,
            "%s%s{ P } 0 () /SubFileDecode filter cvx exec" % (sizes(csz), src_lit(EXEC_TEXT)),
        )
        add(
            "exec inside stopped chunk %s" % cname,
            "%s%s{ P } 0 () /SubFileDecode filter cvx { exec } stopped { (stopped) = } if"
            % (sizes(csz), src_lit(b"1 = 2 = 99 0 div 3 =")),
        )
        add(
            "token then line chunk %s" % cname,
            "%s%s{ P } 0 () /SubFileDecode filter /f exch def "
            "f token pop == f 30 string readline pop == f 30 string readline pop == f token pop == "
            "f 5 string readstring pop == f 20 string readhexstring pop == f read pop ==" % (
                sizes(csz), src_lit(b"first rest of line one\nsecond line\r\nthird (tok) 0123456789abcdefg4142 4 3x")),
        )
        add(
            "flushfile chunk %s" % cname,
            "%s%s{ P } 0 () /SubFileDecode filter /f exch def f flushfile (flushed) = f read == "
            "ci ="  % (sizes(csz), src_lit(payload(300, 5))),
        )
        add(
            "hex filter token chunk %s" % cname,
            "%s%s{ P } /ASCIIHexDecode filter /f exch def { f token { == } { (eof) = exit } ifelse } loop"
            % (sizes(csz), src_lit(ascii_hex(b"12 (str) /nm [ 1 2 ] { 3 4 add } 5.5"))),
        )
        add(
            "a85 filter exec chunk %s" % cname,
            "%s%s{ P } /ASCII85Decode filter cvx exec"
            % (sizes(csz), src_lit(ascii85(b"1 2 add = (a85) = 3 4 mul ="))),
        )
        add(
            "bytesavailable and closefile chunk %s" % cname,
            "%s%s{ P } 0 () /SubFileDecode filter /f exch def f bytesavailable = f 2 string readstring pop == "
            "f bytesavailable = f closefile f status = { f read } stopped { $error /errorname get = } if"
            % (sizes(csz), src_lit(b"abcdef")),
        )
    # What the data procedure sees: the operand stack, with the reader's own
    # operands on it while it runs (gs leaves them there, so the procedure
    # could take them; a count printed from inside shows it).
    seen = "/P { /ci ci 1 add def (depth ) print count =only ( ) print ci 3 le { (abcdefgh) } { () } ifelse } def "
    for what, read in (
        ("read", "f read pop pop"),
        ("readstring", "f 20 string readstring pop pop"),
        ("readline", "f 20 string readline pop pop"),
        ("readhexstring", "f 20 string readhexstring pop pop"),
        # Not `token`: gs takes its file off the stack while the procedure
        # runs, pscat leaves it there (notes/1697-decode-procedure-source.md).
        ("flushfile", "f flushfile"),
        ("exec", "f cvx exec"),
    ):
        add(
            "operands seen by the procedure in %s" % what,
            "1 2 3 %s{ P } 0 () /SubFileDecode filter /f exch def %s" % (seen, read),
        )
    # An image takes its samples from the procedure and no more: the count of
    # calls is what the samples need, not the whole source (gs does not drain
    # a procedure source after the image).
    for what, setup in (
        ("image", "2 2 8 [2 0 0 2 0 0] f image"),
        ("imagemask", "8 2 true [8 0 0 2 0 0] f imagemask"),
        ("colorimage", "2 2 8 [2 0 0 2 0 0] f false 3 colorimage"),
        ("image 12 bit", "2 2 12 [2 0 0 2 0 0] f image"),
    ):
        for cname, csz in (("1", [1]), ("2", [2]), ("5", [5]), ("mixed", [1, 7, 3]), ("whole", [100])):
            add(
                "%s calls chunk %s" % (what, cname),
                "%s%s{ P } 0 () /SubFileDecode filter /f exch def gsave 10 10 scale %s grestore"
                % (sizes(csz), src_lit(b"abcdefghijklmnopqrstuvwxyz" * 3), setup),
            )
    # A token or line cut by the end of the data.
    for text in (b"12 (unterminated", b"12 <4a4", b"abc /nam", b"1 2 % comment no newline", b"(a\\", b"<~87cURD"):
        for cname, csz in (("1", [1]), ("3", [3])):
            add(
                "token cut %s chunk %s" % (text.decode().replace(" ", "_"), cname),
                "%s%s{ P } 0 () /SubFileDecode filter /f exch def "
                "{ f token { == } { (eof) = exit } ifelse } loop" % (sizes(csz), src_lit(text)),
            )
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
        "# Procedure-source decode cases for tests/proc_source.rs (#1697). Every expectation is what",
        "# gs 10.07.1 (`gs -q -dNODISPLAY -dNOSAFER -dBATCH -dNOPAUSE`) printed for the case.",
        "# Regenerate with scripts/gen_proc_source_cases.py (it needs gs; `--check` compares).",
        "# name <TAB> program <TAB> decoded bytes (hex, - for none, or len:N:fnv:H), then %ERR name, then |c=N",
        "# (N: how many times the data procedure was called); an `out` case is not read to its end: its",
        "# expectation is what its program printed (the escapes are \\xNN), then |c=N",
    ]
    skipped = 0
    for name, prog in cases() + out_cases():
        is_out = name.startswith("out ")
        out = run_gs(args.gs, prog, is_out)
        if out is None:
            skipped += 1
            sys.stderr.write("gs timed out, case left out: %s\n" % name)
            continue
        lines.append("%s\t%s\t%s" % (name, prog, (record_out if is_out else record)(out)))
    text = "\n".join(lines) + "\n"
    if args.check:
        with open(OUT) as f:
            print("same" if f.read() == text else "DIFFERENT")
        return
    with open(OUT, "w") as f:
        f.write(text)
    print("wrote %d cases to %s (%d left out)" % (len(lines) - 5, OUT, skipped))


if __name__ == "__main__":
    main()
