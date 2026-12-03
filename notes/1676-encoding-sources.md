## Encoding tables checked against Adobe's documents (issue #1676, 2026-12-03)

#1658 added eleven 256-entry `Encoding` tables (`src/encodings/gs.rs`), dumped from Ghostscript 10.07.1.
#563 had checked Symbol and Dingbats against documented sources; this does the same for the eleven, and
`THIRD_PARTY_NOTICES.md` now says what each table matches. **No table data changed**: `src/` and
`tests/data/` are untouched, so output is byte-identical, and where a table and its source disagree the
table keeps gs's value (gs is the oracle).

### How it was checked

`scripts/check_encoding_sources.py` parses the `pdftotext -layout` text of each source and compares every one
of the 256 codes both ways with the tables in `gs.rs` (names compared as written, nothing aliased).

```sh
pdftotext -layout pdfreference1.7old.pdf pdfref.txt   # likewise PLRM.pdf, 5176.CFF.pdf
python3 -I scripts/check_encoding_sources.py --pdfref pdfref.txt --plrm plrm.txt --cff cff.txt --stdenc stdenc.txt
```

The parsers prove themselves first: the STD column of the PDF Reference D.1, the STD column of the PLRM E.5,
TN 5176's Standard Encoding and Adobe's `stdenc.txt` all give pscat's `StandardEncoding` exactly (149 codes),
and the PLRM E.9 Expert vector equals TN 5176's Expert Encoding (165 codes). A failed control exits 2.
A mutation (`(65, "A")` to `(65, "B")` in `WIN_ANSI`) shows up as a `DIFF` at code `\101`.

The sources (public, fetched 2026-12-03, not vendored; sha256 of the files used):

| Source | URL | sha256 |
|---|---|---|
| PDF Reference, sixth edition, version 1.7 (Adobe) | `https://opensource.adobe.com/dc-acrobat-sdk-docs/pdfstandards/pdfreference1.7old.pdf` | `4aa598e7e2cc88867565fae793db38c140a10ca2b5551dccdb45e2124282ce29` |
| PostScript Language Reference, third edition (Adobe) | `https://www.adobe.com/jp/print/postscript/pdfs/PLRM.pdf` | `6b29e79e4ab64aaa61a3fb27a0f36838c01f2530362873ac316bdb493a1bab6b` |
| Adobe Technical Note 5176, The Compact Font Format Specification (4 Dec 03) | `https://adobe-type-tools.github.io/font-tech-notes/pdfs/5176.CFF.pdf` | `60e0696c4fac326de597722af37bcdbbd688e0337a548709a287405ff3b3996a` |
| Adobe `stdenc.txt` (control only) | `https://www.unicode.org/Public/MAPPINGS/VENDORS/ADOBE/stdenc.txt` | `4bcda13f60f43b79fa403240f3557dc3f8018e80495d61e2b089b2607a372a9d` |

Adobe's directory at the Unicode Consortium (`www.unicode.org/Public/MAPPINGS/VENDORS/ADOBE/`, listing read
2026-12-03) holds `ReadMe.txt`, `stdenc.txt`, `symbol.txt` and `zdingbat.txt`, so it documents none of the
eleven. The parsers depend on the `pdftotext -layout` text layout (poppler 26.06.0 here); page numbers in the
sources are the running heads at the top of each page.

### Result per table

| gs.rs table | Source | Result |
|---|---|---|
| `WIN_ANSI` | PDF Ref D.1, WIN column, notes 3, 5, 6 | 256 of 256 codes agree. Without the notes 8 codes differ: the six unused codes `\177 \201 \215 \217 \220 \235` (bullet, note 3), `\240` space (note 6), `\255` hyphen (note 5) |
| `MAC_ROMAN` | PDF Ref D.1, MAC column, note 6 | 256 of 256 agree (without the note, `\312` space differs) |
| `PDF_DOC` | PDF Ref D.1, PDF column | 256 of 256 agree (229 codes) |
| `MAC_EXPERT` | PDF Ref D.3 | 256 of 256 agree (165 codes) |
| `EXPERT` | PLRM E.9, and TN 5176 App. B | 256 of 256 agree with each (165 codes) |
| `EXPERT_SUBSET` | derived: TN 5176 Expert Encoding restricted to the Expert Subset charset (App. C, 86 glyphs); the PLRM's E.11 is a glyph chart with no names to compare | 254 of 256 agree, 2 differ (below) |
| `CE` | PLRM E.5, CE column, note 5 and the E.8 vector | 251 of 256 agree, 5 differ (below) |
| `MAC_ROMAN_TRUETYPE` | PDF Ref D.1 MAC + note 6 + Table 5.12 (5.5.5, pp. 431-432), which describes Mac OS Roman; the name is gs's | 255 of 256 agree, 1 differs (below) |
| `NOT_DEF` | none needed | 256 `.notdef` |
| `GS_EXTENDED_SYMBOL` | none: gs-only | SymbolEncoding (PLRM E.13) plus 67 placeholder names `x0`..`x255` in every code SymbolEncoding leaves empty; no code renamed or dropped |
| `WINGDINGS` | none: gs-only | 224 codes, no Adobe or Microsoft table found |

### Disagreements (gs's value kept)

| Table, code | Source says | gs says | Likely cause |
|---|---|---|---|
| `EXPERT_SUBSET` 123 (`\173`) | `colonmonetary` | `Colonmonetary` | misspelling in gs's `Resource/Encoding/ExpertSubsetEncoding` (line 39) |
| `EXPERT_SUBSET` 203 (`\313`) | `threesuperior` | `thresuperior` | the same file (line 54) |
| `CE` 45 (`\055`) | `hyphen` (E.5 CE column) | `minus` | gs's `CEEncoding` file has `/minus` there, as its ISOLatin1Encoding does |
| `CE` 145-148 (`\221`-`\224`) | `quoteleft quoteright quotedblleft quotedblright` (E.5; E.8 draws the four quotes) | `grave acute circumflex tilde` | gs's file has ISOLatin1's accent names at these four codes |
| `MAC_ROMAN_TRUETYPE` 219 (`\333`) | `Euro` (Table 5.12 replaces `currency`) | `currency` | gs applies the 15 additions of Table 5.12 but not the Euro replacement |

Not disagreements, for the record: the PDF Reference's own text says MacRomanEncoding keeps `currency` at 333
(D.1 note 1); the PLRM's E.5 table lists one code per name, so a second code (`space` at 240, `hyphen` at 255)
only shows in its footnote or the E.8 vector. E.8 is a glyph grid that draws a plain `-` at both 055 and 255, so the `CE` 45 disagreement rests on the E.5 CE column alone; the two duplicates are typed into the script from footnote 5 and the grid, not parsed. One PLRM E.5 row (`ohungarumlaut`) loses a column in the PDF's
text layer; the script repairs it as (ISO none, CE 365) and says so.

Also not changed here, and worth knowing: `ISOLatin1Encoding` code 055 is `hyphen` in pscat and `minus` in
gs and the PLRM (#1658's deviations table), unrelated to the table above.

### Proposed follow-ups

- Whether to follow the documents (PDF Reference, PLRM, TN 5176) for the disagreements (eight slots) instead of gs (each is a one-slot change in
  `gs.rs`, and a program that re-encodes a font with `CEEncoding` or `ExpertSubsetEncoding` would draw
  differently): an owner call, since gs is the oracle for these resources.
- A licence question for the owner (not blocking): `Wingdings` and `NotDefEncoding` have no other source than
  Ghostscript's `Resource/Encoding` files, which carry an Artifex copyright header (`CEEncoding`,
  `ExpertEncoding` and `ExpertSubsetEncoding` come from the same directory but are now documented, apart from
  the two misspellings above). `THIRD_PARTY_NOTICES.md` treats the tables as factual glyph-name lists with no
  copyright claimed, as for Symbol and Dingbats; whether that is enough for the gs-only ones is the owner's call.
