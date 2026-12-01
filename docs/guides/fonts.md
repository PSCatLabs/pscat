# Fonts

pscat supports the following kinds of fonts, and they all work through the ordinary
PostScript operators (`findfont`, `scalefont`, `setfont`, `show`).

- **Standard fonts.** All of the LaserWriter 35, compiled into pscat
  (native and wasm alike): Helvetica, Times and Courier from the
  metric-compatible Liberation faces; Palatino, Bookman, New Century
  Schoolbook, Avant Garde, Zapf Chancery and Helvetica-Narrow from TeX
  Gyre; Symbol and ZapfDingbats from URW, with their PLRM encodings.
  Everything else comes through the catalog below, which an installed
  pscat gets as font packs.
- **Type 3 fonts.** Glyphs that are programs. pscat's own display faces, its
  handwriting font and its typewriter font are all Type 3. Because a glyph is
  code, it can be different every time it is drawn (`examples/type3_ransom.ps`
  invents every glyph fresh at show time). Bitmap Type 3 fonts stamp their
  raster with `imagemask`.
- **Type 1 fonts.** The real thing: `currentfile eexec`, encrypted charstrings
  and the `N RD <binary>` idiom. Ghostscript accepts the Type 1 file the test
  suite generates, byte for byte.
- **Embedded Type 42 fonts.** A document may supply TrueType outlines in
  `sfnts` and integer glyph indices in `CharStrings`. The native and Wasm
  builds use the document's Encoding to select those glyphs. Each assembled
  face is limited to 16 MiB, and the copy counts against `--max-memory`.
  A ttcf collection, or `sfnts` that do not parse as one face, is
  `invalidfont`; a `definefont` that fails leaves no face and no `/FID`.
  In a PDF the embedded subset is named after the dict's `/FontName`, or
  the face's own PostScript name without one. Its name takes precedence
  over a host font while the binding is in scope. A PostScript `restore` releases faces defined
  since the matching save. Dropping the interpreter releases all remaining
  document faces. A host font installed with the
  Wasm wrapper's `addFont` remains available for later runs.

This guide covers accented text in the standard fonts, UTF-8 text and emoji, placing each glyph
yourself, the Type 3 display library, the retro screen and printer faces, the typewriter, and the runtime catalog of 67 outline faces. For the handwriting font see
[handwriting](handwriting.md). For the design behind all of it, see `docs/dev/FONTS.md`
in the repo root.

## Accented Latin text in the standard fonts

The standard fonts come in `StandardEncoding`, which has no `é`, `ñ` or `ü`.
There are two standard ways to reach them, and both work in every outline face.

Re-encode the font to `ISOLatin1Encoding` (the usual Level 1 idiom), then write
the Latin-1 byte as an octal escape:

```postscript
/reencode { % /NewName /BaseName -> -
  findfont dup length dict begin
    { 1 index /FID ne { def } { pop pop } ifelse } forall
    /Encoding ISOLatin1Encoding def
  currentdict end definefont pop
} def
/Times-Roman-ISO /Times-Roman reencode
/Times-Roman-ISO findfont 24 scalefont setfont
72 700 moveto (Fr\350re Jacques, caf\351) show
```

The copy keeps the face's outlines and metrics; only the encoding changes
(`dup length dict copy` works too). Or draw one glyph by name, whatever the
encoding holds, with Level 2 `glyphshow`:

```postscript
/Times-Roman findfont 24 scalefont setfont
72 650 moveto (caf) show /eacute glyphshow
```

`glyphshow` takes a glyph name (a string is a `typecheck`); a name the face
lacks advances by `.notdef`'s width. On a Type 3 font it calls `BuildGlyph`
with the name. A Type 3 font with only `BuildChar` gets the first Encoding
slot holding the name, or 0, as in Ghostscript. Latin faces do not read UTF-8:
a byte is an Encoding slot, unless the font is Unicode-mode (next section).
`pscat --lint` reports a string of well-formed UTF-8 text shown in a byte-mode
font as `[utf8-in-byte-font]`, since `(aπb) show` there draws a stray accent
and nothing fails.

## Unicode text and emoji

Put `/PSCatUnicode true` in a copy of any outline font and its strings are
read as UTF-8: accented names, Greek, Cyrillic, arrows, math signs and colour
emoji, straight from a UTF-8-saved `.ps` file, with no re-encoding.

```postscript
/Helvetica findfont dup length dict copy dup /PSCatUnicode true put
/Helvetica-U exch definefont 18 scalefont setfont
72 700 moveto (Zoë Saldaña · Ωμέγα · Жук · Café ☕ 👍🏽 🇫🇷) show
```

(`/Helvetica findfont 18 scalefont dup /PSCatUnicode true put setfont` works
too. On Symbol and ZapfDingbats the key means characters, not codes: `α` is
Symbol's alpha, `✓` Dingbats' check mark, and `A` falls back to a Latin A.) Each character is looked up by code point in the font's own face first.
A character it lacks comes from the compiled-in fallback faces, in order:
Liberation Sans, Serif and Mono (Latin, Greek, Cyrillic, Hebrew letters, most
punctuation and symbols), Symbol (math, arrows) and ZapfDingbats (✓ ✔ ★ ☎).
An emoji comes from the bundled colour face, [Twemoji](../../fonts/emoji/PROVENANCE.md),
drawn as coloured vector layers in PNG, SVG and PDF alike, one em wide on the
baseline with a slight descent, at the size of the text around it.

- **Emoji or text.** A character that is an emoji by default (😀, 🍕, ☕)
  draws as one. One that is text by default (❤ ☺ #) draws from the text faces
  unless U+FE0F follows it (`❤️` is the red heart); U+FE0E keeps it text.
- **Sequences.** Flags (🇺🇸), skin tones (👍🏽), keycaps (#️⃣) and ZWJ
  sequences (👨‍👩‍👧) join into one glyph when the emoji face has it; an
  unknown sequence draws its parts.
- **Invisible characters.** Joiners, variation selectors and the other
  default-ignorable characters take no width; a control character (a `\n`
  left in a string) is blank with a space's width, as in byte mode.
- **Missing characters.** A character no face has is drawn as the font's
  `.notdef` box and reported once on stderr (and in `Interp::font_warnings` and
  the npm `warnings`): `pscat: warning: no glyph for U+AC00 (가) in /Helvetica
  or its fallback faces; drew .notdef`. Korean, Japanese and Thai are not in
  the compiled-in chain; the warning names the Unicode-mode catalog face that
  has them (`/NotoSansKR`, `/NotoSansJP`, `/NotoSansThai`). Up to 32
  characters are reported per run.
- **Measuring.** `stringwidth` and `charpath` take the same path as `show`, so
  a width measured to wrap or centre a line is the width drawn. `kshow`,
  `cshow` and `xshow` see one character per code point; the extra code points
  of a joined emoji draw nothing and take no width (with `xshow` they still
  take a number each), and `ashow`/`widthshow` add no spacing after them or
  after a joiner or variation selector.
- **Not supported.** No shaping, ligatures or bidi for text: Arabic and Hebrew
  come out in logical order and unjoined, and Thai marks stack by their
  advances. Fallback faces are regular weight, whatever the font's.

`pscat --lint` tells you when you forgot it: `[utf8-in-byte-font]` names the
font, the characters and the line, for any show, `stringwidth` or `charpath` of
a string that is wholly well-formed UTF-8 with a non-ASCII character in a font
without the key. It stays quiet for Latin-1 and binary strings (`(caf\351)`), a
string that mixes UTF-8 with a stray Latin-1 byte, Symbol and ZapfDingbats, a
font with `/PSCatUnicode false` (bytes on purpose), a font with
a custom Encoding (anything but StandardEncoding or ISOLatin1Encoding: its
codes may be assigned on purpose), `kshow` (its proc may change the font),
strings over 4096 bytes, and any program with a `%lint: allow utf8-in-byte-font`
comment line.

It also reports UTF-8 shown in a Type 3 font that has no glyph for it (#1556):
the pixel faces (`/Phosphor` and the rest, which cover ASCII only), draw `.notdef`
for each byte of `(café) show`, so a movie that shows a name or an emoji in
`/Phosphor` gets a blank cell. The message says the font has no glyph, since
`/PSCatUnicode` does not help a Type 3 font: show that text in a Unicode-mode
face (`/Courier-Bold` in a copy with `/PSCatUnicode true`, say), or keep it to
ASCII. A Type 3 font is reported only when its `Encoding` is a 256-entry array
that maps every non-ASCII byte of the string to `.notdef`; one that names a
glyph at those bytes, has no `Encoding` array or opted into UTF-8 with
`/UnicodeBuildChar true` is left alone (its program may mean those codes). The
check cannot see into `BuildChar`, so a font that ignores its `Encoding` and
draws high codes itself would be reported wrongly (none in `lib/` does); put
`/PSCatUnicode false` in that font, or use the comment line, to silence it.

The key is a pscat extension: Ghostscript ignores it and shows the bytes. The
four catalog faces for Korean, Japanese and Thai have always been
Unicode-mode, and now fall back the same way (an emoji in Korean text works).
`examples/unicode_text.ps` is a specimen: a text-message conversation, film
credits and signs.

The emoji artwork is Twemoji, under CC BY 4.0. A render with an emoji in it
carries that art, so a shared image or video credits it, for example: "Emoji
graphics by Twemoji (Twitter, Inc and other contributors), CC BY 4.0"
(`THIRD_PARTY_NOTICES.md`, "Colour emoji").

## Placing each glyph: xshow, yshow, xyshow and cshow

`show` moves the current point by each glyph's own width. The Level 2
`xshow`, `yshow` and `xyshow` paint the same glyphs but move it by numbers
you give, one per glyph (`xyshow`: an x and a y per glyph), in user space.
Typesetters and PDF-to-PostScript converters use them to place every
glyph exactly:

```postscript
/Helvetica 18 selectfont
72 700 moveto (SPACED) [20 20 20 20 20 20] xshow
72 600 moveto (DOWN) [-22 -22 -22 -22] yshow
72 500 moveto (wave) [14 6 14 -6 14 6 14 -6] xyshow
```

The numbers can also be an encoded number string (PLRM 3.14.5): byte 149,
a representation byte, a 16-bit count and the packed numbers, so
`<95 20 0003 0014 0014 0014>` is three 16-bit integers of 20. Too few
numbers for the glyphs is a `rangecheck` and a non-number a `typecheck`,
both before anything is painted; extra numbers are ignored.

`cshow` paints nothing. For each character it pushes the character code and
its width (`wx wy`, user space) and calls your procedure, which does the
drawing. Here every character is centred in a 20-point cell:

```postscript
/Helvetica 18 selectfont
72 400 moveto
(cells) {
  pop 20 exch sub 2 div            % code gap: the cell's spare width
  dup 0 rmoveto exch
  1 string dup 0 4 -1 roll put show
  0 rmoveto
} cshow
```

During the procedure the current font is the one `cshow` started with, and
it is set back after each call, so a `setfont` inside lasts only for that
character. pscat accepts the operands in either order, as Ghostscript does.

## The display font library

`lib/fonts/` — original display faces, each one a self-contained
pure-PostScript file that defines a Type 3 font and draws nothing on
load (the `lib/handscript.ps` doctrine: embeddable wholesale, runs
unchanged in Ghostscript). Because Type 3 glyphs are programs, the
letterforms do things outline fonts can't:

| Face | Material |
|---|---|
| `/Neon` | Bent glass tube — the glow is five widening strokes of overdraw, no alpha anywhere |
| `/Marquee` | Theater-sign bulbs along every stroke, halos, glints, and the occasional burnt-out bulb (seeded rand) |
| `/Constellation` | Letters as star charts: magnitudes and tints rand-drawn, hairline asterism lines, field stars |
| `/Lapidary` | Chiseled capitals: shadow, raised face, dark incision, and a hairline of sunlight on the arris |
| `/Circuitry` | Copper PCB runs — solder-mask channel, specular seam, through-hole pads at every terminal, vias at pitch |
| `/Stitchwork` | Cross-stitch X's pinned to the 45° aida grid, three passes of floss, a seeded-jitter hand |
| `/Confetti` | A thrown handful — paper slips and dots in a six-color party palette, still falling |

All seven share one capital skeleton set (both cases map to the same
capitals; digits and `.,-'!?` included) and take dials through their
scratch dicts — retube `/Neon` in pink, dial `/Marquee`'s burnout
rate, warm up `/Lapidary`'s stone, re-spool `/Stitchwork` in blue
floss. `examples/font_library.ps` and `examples/font_library2.ps`
are the specimen posters:

<p><img src="../../lib/fonts/specimen.png" width="45%" alt="The pscat font library specimen"/>
<img src="../../lib/fonts/specimen2.png" width="45%" alt="The second folio"/></p>

```sh
cargo run --release -- --png poster.png examples/font_library.ps
cargo run --release -- --png poster2.png examples/font_library2.ps
```

## Retro screen and printer faces

Four more files in `lib/fonts/` hold bitmap faces for old machines (issue #1426),
our own pixel designs, not copies of any terminal, printer or LED controller's
character ROM:

| Face | File | Grid |
|---|---|---|
| `/Phosphor`, `/Phosphor-Scan` | `phosphor.ps` | a video terminal: 8x16 cell (cap height 10, descenders 3), square pixels; `-Scan` leaves the dark gap between scan lines |
| `/Pinpoint-Draft`, `/Pinpoint-NLQ` | `pinpoint.ps` | a nine-pin dot-matrix printer: 9 pins x 8 columns, round dots; NLQ adds a pass of dots between neighbours, so strokes print solid |
| `/Pinpoint-Sparse` | `pinpoint.ps` | the same printer on a sparser grid (issue #1539): 9 pins x 6 columns (five dot columns and a dark one), one-dot strokes, a one-dot period, dots a little under the pitch; for a small print size, and for a program that reads `/Bitmaps` and draws its own dots, where Draft's eight columns run together into lines |
| `/Diode7` | `diode7.ps` | an LED sign: 7 lamps high plus a descender row, proportional |
| `/Diode5` | `diode5.ps` | a very low LED strip: 5 lamps high, capitals only (a-z print as capitals), proportional |

All cover printable ASCII (32-126). They draw in the current colour, so a
green or amber screen and a red sign are one `setrgbcolor`, and the em is the
cell height in pixels: `16 scalefont` on `/Phosphor`, `9` on `/Pinpoint-*`,
`8` on `/Diode7` and `5` on `/Diode5` put one font pixel on one unit. With
square marks the size of the pitch (`/Phosphor`'s default), 72 dpi and
whole-number coordinates, a glyph lands exactly on device pixels. For a raw LED
grid (a 65x5 page as a real 65x5 strip, each lamp fully on or off) make that
variant of the round-lamp faces:
`/Diode5-Grid /Diode5 << /DotShape /square /DotSize 1 >> pf-variant`. Round dots
and scan-line gaps are a look, not a grid: they need at least two device pixels
per font pixel (a scan gap at 16 points and 72 dpi just dims the text).

```postscript
(lib/fonts/phosphor.ps) run
0 setgray clippath fill  0.3 1 0.45 setrgbcolor
/Phosphor findfont 16 scalefont setfont
36 700 moveto (READY.) show
```

The look is set by dials in the font dict: `/DotShape` (`/square` or
`/round`), `/DotSize` (the mark as a fraction of the pixel pitch; below 1 the
marks stand apart), `/ScanGap` (the fraction of each row left dark, square
marks) and `/Interpolate` (the in-between dots, round marks). Make a variant
with `pf-variant`, which every one of these files defines, or with the usual
copy-and-`definefont` idiom:

```postscript
(lib/fonts/phosphor.ps) run
/Amber-Dots /Phosphor << /DotShape /round /DotSize 0.85 >> pf-variant
/Amber-Dots findfont 32 scalefont setfont
```

`pf-variant` checks the dials: `/DotSize` above 0 up to 4, `/ScanGap` from 0 up to
(not including) 1, a wrong type is a `typecheck` and a value out of range a
`rangecheck`, and nothing is defined. Do not `put` into a defined font to change a dial: Ghostscript makes a defined
font read-only, and a glyph it has already cached would not change. The glyph
data is public: `/Diode5 findfont /Bitmaps get /A get` is the A's rows, top to
bottom, `#` lit and `.` dark, for a program that drives a real LED grid or
writes a frame at grid size. Look a character up through the font's `/Encoding`
(code, then glyph name, then `/Bitmaps`): `/Diode5` has no lowercase bitmaps,
its Encoding maps a-z to the capitals. `/space` is one row of dark pixels on
every face, as wide as the face's glyph box: the advance less the dark gap
after a glyph (the font's `/Gap` on `/Diode7` and `/Diode5`, on `/Phosphor`,
`/Pinpoint-Draft` and `-NLQ` the last of the 8 cell columns, which every glyph
but `underscore` leaves dark, so 7 there; on `/Pinpoint-Sparse` the last of its
6, so 5, and every row of every glyph there is exactly 5 wide), and a program
reading the rows needs no special case for it. Each face has a `/FontName`, the name it
is registered under; a `pf-variant` copy gets its own.

Loading. Run the file before the first `findfont` of one of its faces: a
`findfont` before it gives the Helvetica substitute under that name, with no
message, and `FontDirectory /Phosphor known` is then true. Run it once, in a
program's setup, not per page or animation frame: preparing the glyphs takes
some milliseconds (about 13 to 30 ms for `phosphor.ps`, measured on a loaded
machine). A file leaves one name in the dictionary current when it runs,
`pf-variant`, the stable entry point for making a variant (its name and its
`/New /Base << dials >> pf-variant` form do not change); its other helpers are
not left behind. A program with a `pf-variant` of its own runs the file inside
a dictionary and calls the file's `pf-variant` from there:

```postscript
/fontlib 10 dict def
fontlib begin (lib/fonts/phosphor.ps) run end
/Green-Round /Phosphor << /DotShape /round >> fontlib /pf-variant get exec
```

`examples/retro_fonts.ps` is the specimen:

<p><img src="../dev/design/retro_fonts/specimen.png" width="60%" alt="Every glyph of /Phosphor, /Pinpoint-Draft, /Pinpoint-NLQ, /Pinpoint-Sparse, /Diode7 and /Diode5, magnified and at true size"/></p>

The designs are original work for pscat, under the same licence as the rest of
`lib/` (MIT OR Apache-2.0). At these sizes some letters have only one legible
form, so a likeness to other pixel fonts there comes from the grid.

## The /Typewriter font

`lib/typewriter.ps` (design notes in `docs/dev/design/TYPEWRITER.md`) defines
`/Typewriter`, a Type 3 font that types like a real machine. The glyphs
are Courier Prime's outlines (`lib/typewriter_outlines.ps`, generated by
`scripts/gen_typewriter_outlines.py`), redrawn at every strike with three
layers of variation measured from real typed pages: each key's fixed
quirks on the machine (`/Machine`), each line's carriage return and tilt,
and each strike's offset, rotation and pressure (`/Seed`). `/Wear` scales
them all: 1 is a good manual and the default, 2.5 a battered one. The
same seeds give the same page in pscat and Ghostscript, and the caller's
`rand` stream is never touched.

```postscript
(lib/typewriter_outlines.ps) run (lib/typewriter.ps) run
72 700 moveto << /Machine 7 /Seed 3 >> tw-setup
(Dear Sir, I enclose the specimens.) show
```

`tw-setup` starts a block (options, cell frame, font); `tw-set` changes
options inside one: a red ribbon run (`/Ink`), a strikeover (`/Strike`).
It also takes pica and elite pitch (`/Pitch 10` or `12`) and the `/manual`,
`/electric` and `/worn` presets. `examples/typewriter_specimen.ps` shows the full ASCII
set from no variation to a battered machine:

<p><img src="../dev/design/typewriter_specimen.png" width="60%" alt="The /Typewriter specimen"/></p>

The ink is ribbon ink: the face pressed through inked fabric, so the weave's
voids show in the letter, the edge feathers, clogged keys fill their counters,
and density follows pressure and `/Ribbon` (wetness). `/InkModel false` gives
flat ink. Strike weight varies as it does in the scans: most strikes are alike, a
few are light, and a rare one is nearly blank (`/Preset /electric` is much more
even). `docs/dev/design/typewriter/ink_vs_real.png` sets it beside the reference scans.

Two ribbon extras are opt-in. `/WornBand` (`0..1`) wears the lane of ribbon every
x-height strike hits, so the middle of each letter prints lighter than its tops and
tails, at the same height in every strike. `/Bleed` (`0..1`, with `/BleedInk` and
`/BleedSide`) is a black/red ribbon a little out of register: the part of a letter
past the colour boundary prints in the other colour, with a ragged edge, and the
boundary wanders from strike to strike. `/BleedGap` (yarns, default 0) leaves a white
pin stripe of that many yarns (one is 0.48 pt) at the boundary, as some ribbons are inked,
and needs `/Bleed` above 0. `/WornBand`, `/Bleed` and `/BleedGap` default to 0 (nothing changes) and are shown at
the foot of the specimen (`/BleedGap` in `docs/dev/design/typewriter/ribbon_extras_538.png`). `/WornBand` is a look, not a measurement: no scan shows a grey middle with
dark tops, so keep it small (0.3) if you want it realistic. `/Bleed` 1 moves the boundary in by up to 540 glyph
units from outside the face, and most real two-colour ribbons show no bleed at all. A clogged counter
is ribbon ink like the rest of the letter, so it takes the other colour (and the worn lane's lighter weave) where the zones put it.

Mis-strikes are the machine's and the typist's: a loose typebar or a sloppy
segment, a hurried or uneven hand. `/MisStrike` (`0..1`, default `0.01`, the
measured board) is the fraction of strikes that land well off their place (0 is
never) and `/MisStrikeScale` (default `1`) is how far, as a multiple of the
measured jump (4x the normal x offset, 2x the y; `2` is 8x and 4x). They
scale with `/Wear`, so `/Wear 0` has none, the presets do not set them, and a
page with the defaults is unchanged. `/MisStrike 0.05 /MisStrikeScale 2` against
the defaults is in `docs/dev/design/typewriter/misstrike_554.png`:

<p><img src="../dev/design/typewriter/misstrike_554.png" width="60%" alt="The same text with the default mis-strikes and with /MisStrike 0.05 /MisStrikeScale 2"/></p>

### Typing a page: `tw-type`

`tw-type` takes one options dict and types a whole text the way a typist would,
the same `/Machine`, `/Seed`, `/Wear`, `/Pitch`, `/Ink` and other `tw-setup`
keys alongside its layout keys:

```postscript
(lib/typewriter_outlines.ps) run (lib/typewriter.ps) run
<< /Text (Dear Sir,\n\nI enclose the <u>specimens</u> you asked for.)
   /Margin 72 /Spacing 1.5 /Machine 7 /Seed 3 >> tw-type
showpage
```

- **Page:** `/Width` and `/Height` (612 x 792), `/Margin` (72) or a side at
  a time (`/MarginLeft` ...). Pica gives 10 characters to the inch, `/Pitch 12`
  elite. Text wraps by word at the margins; a word wider than a line is split.
- **Spacing and tabs:** `/Spacing` 1, 1.5 or 2 (single is 12pt, and the platen
  steps in half-lines). The font gives each line its own carriage-return
  offset, advance error and baseline drift. `/Tabs` is a stop every N columns
  (5), or an array of columns. `/Indent` indents each paragraph's first line.
- **Markup in `/Text`** (nothing to escape; any other `<` is literal):
  `<u>underlined</u>` (backspace and type underscores), `<x>crossed out</x>`
  (x struck over each letter) and `<o>old|new</o>` (new typed over old, one
  unbreakable token as wide as the longer side) and `<r>redacted</r>` (typed,
  then covered by a bar over the whole run; see the released-document look
  below). Each pass strikes at its own
  strike index, so an x over an `x` is a second blow, not a copy of the first.
- **Memo:** `/Memo << /To (...) /From (...) /Subject (...) /Date (...) >>`
  types a centred, underlined MEMORANDUM title, the TO / FROM / SUBJECT / DATE
  block with long fields hung under their text, and an underscore rule. Also
  `/Cc`, `/Title` and `/Rule`.
- **Pages:** text that runs past the bottom margin continues after a `showpage`;
  `/PageNumbers /bottom` types "- 2 -" and `/top` types "2" from page 2.
  `/PageStart { ... }` runs before every page, the first included, inside a
  `gsave`: paint the paper there, so a page you composed is not cleared. Pages
  after the first follow a `showpage`, so they are typed in the default
  graphics state, not a rotated or scaled one. `/PageEnd { ... }` runs the same
  way after every page, the last included, with the page's frame still set:
  draw over the page there. The caller does the
  last `showpage`, as with `hs-write`. `tw-type` leaves the carriage at the start
  of the next line, so `show` can carry on.
- **Measuring:** `<< ... >> tw-linecount` returns the number of lines and
  `tw-pageheight` the page height that holds them, drawing nothing and
  changing no option. They share the layout with `tw-type`, so they always
  agree on the line breaks.
- Bytes above 126 are not on the machine: each is a blank cell. The text is
  one PostScript string, so Ghostscript's 65,535-byte string limit caps it at
  about 30 pages.

`pscat typewrite` does the same from a text file, to PNG, SVG or PDF:

```sh
pscat typewrite --reflow --memo-to "All Third Floor Staff" \
    --memo-from "R. M. Albright, Office Manager" \
    --memo-subject "Daily visitor log, beginning Monday" \
    --memo-date "March 6, 1964" --machine 6 --seed 21 --page-numbers bottom \
    --dpi 200 -o memo.png examples/typewriter_memo.txt
```

<p><img src="../dev/design/typewriter_memo.png" width="50%" alt="A typed memo, rendered by pscat typewrite"/></p>

`-o` picks the format by its extension (`.png`, `.svg`, `.pdf`, any case; any other
name is an error, not a PNG in a misnamed file). An SVG page is large (the ribbon's
weave is vector clipping: roughly 40 KB a character), so prefer PNG or PDF for a
full page. `--height fit` sizes the page to its text, `--ps PATH` writes the driver for
Ghostscript (`gs -dNOSAFER`; the render above beside the same page in
[gs](../dev/design/typewriter_memo_gs.png)), `--reflow` joins each paragraph's lines.
Typographic quotes and dashes become ASCII; any other non-ASCII letter becomes
`?`, since the machine has no such key. `--help` lists every option.

### The released-document look

`lib/released.ps` (issue #214; needs `lib/artkit.ps` and `lib/surfacekit.ps`,
and `lib/handscript.ps` for margin notes) makes a typed page look like a
document that was released decades later:

```postscript
(lib/artkit.ps) run (lib/surfacekit.ps) run (lib/handscript.ps) run
(lib/typewriter_outlines.ps) run (lib/typewriter.ps) run (lib/released.ps) run
{ << /Text (The matter was raised with <r>Mr. L. T. Voss</r> and is now closed.)
     /Memo << /To (All Staff) /Subject (Daily log) >>
     /Redactor { rel-redact } >> tw-type }
<< /Age 0.6 /EdgeDark 0.5 /Folds 0.5 /Lamp 0.25 /Skew 0.3 /Punch 3
   /Generation 3
   /Stamps [ << /Lines [ (RECEIVED) (14 MAR 1964) ] /X 480 /Y 700 /Angle 3 >> ]
   /Notes  [ << /Text (ok to file - jb) /X 360 /Y 128 /Angle 5 >> ] >> rel-page
showpage
```

`rel-page` runs the content proc (any drawing; `tw-type` is the intended one)
inside a stack of effects, each optional and each off at strength 0:

- **Paper** (under the type): `/Age` (ivory tone, blotches, foxing, fibres),
  `/EdgeDark`, `/Lamp` (the scanner's gradient), `/Folds` at `/FoldAt`, `/Punch`
  holes, and `/Skew` on a `/Backdrop`.
- **Photocopies**: `/Generation` 1 to 8. Each generation is a sheet the last
  one was copied onto, with its own small rotation and shift, black specks,
  streaks and a lid-dark sliver at the edge (`/Speckle`, `/CopyEdge`). A copy
  is grey and contrasty: paper and stains go white, but not to flat white:
  `/Haze` (0 to 1, default 0.6) leaves the light grey of a real copy's toner
  fog, with a crumpled-paper wave (tilted noise and a few long creases) and a fine grain, under the type (0.6 is about 0.90
  against T14's 0.91; 1 is T2's 0.84; 0 is the old white copy; it needs
  `/Generation` above 0, and a high generation that should read bitonal, like
  T15, wants it low: the specimen's third sheet uses 0.2). The content's type gets the
  typewriter's `/Copies` key, which thickens strokes, closes counters and drops
  light strikes and thins the thin horizontal strokes by the glyph's outline
  (`rel-page` sets it for you): serifs and joins break and the bars of `e` and
  `E` thin on every strike alike, while the vertical stems stay fat, as in T15. (`rel-page /Dropout`, a field of holes that did this at random,
  is gone: #547.) The ribbon's colour goes through the copier's grey curve too:
  `rel-page` sets the typewriter's `/InkMap` (a procedure `r g b -> r g b` applied to
  `/Ink` and `/BleedInk` just before each is set), so a red ribbon typed on a copy
  prints grey like the stamps beside it, and near-black ink comes out black (#595);
  an original keeps its colours. `/Soften`
  (0 to 1, default 1) blurs the marks a copy copies (stamps, notes, redaction
  bars) with a soft fringe, more with each generation; an original is never
  blurred and 0 keeps a copy's marks crisp. `rel-stamp` and `rel-note` take
  their own `/Soften`.
- **Marks** over the content: `/Stamps` (`rel-stamp`: ink through a clip with
  holes, so the page shows through), `/Notes` (`rel-note`: handwriting),
  `/Staple`, `/Clip` (a gem clip hung from the top edge: its outer loop on the
  sheet, the inner loop as a dent in the paper, a rust ghost browner with `/Age`).
- **Redactions**: `<r>words</r>` in a `tw-type` text; `/Redactor { rel-redact }`
  makes the bar a marker's, otherwise it is a plain black bar. The bar covers
  whole cells, so a word is always covered.

A document of several pages is a paged `rel-page`: give it `/Paged true` and wire
`tw-type`'s two hooks, `/PageStart { rel-page-start } /PageEnd { rel-page-end }`.
Every sheet then gets the paper, its own copier dirt, the lid and edge shadow,
the redaction bars and the marks; the staple and the clips go on the first sheet
only, and a stamp or note with `/Page 2` goes on page 2 only
(`examples/released_pages.ps`). Use `rel-paper` alone as `/PageStart` to age the
pages of a long document without the copy layers. The same `/Seed` draws the
same page. Every stamp, name and note in a piece must be invented: no real
agency's seal or marking.

<p><img src="../dev/design/released_specimen.png" alt="One memo through 0, 1 and 3 photocopy generations"/></p>

A two-page memo through a paged `rel-page` (`examples/released_pages.ps`):

<p><img src="../dev/design/released_pages_1.png" alt="Page 1: aged, photocopied, stapled, redacted, stamped" width="300"/> <img src="../dev/design/released_pages_2.png" alt="Page 2: the same copier, its own dirt, a note, no staple" width="300"/></p>

`examples/released_specimen.ps` renders this (gs: [the same](../dev/design/released_specimen_gs.png));
`docs/dev/design/typewriter/release_vs_real.png` sets crops of it beside the reference
scans T14, T15 and T10.

The gallery piece *Released in Part* (`gallery/released_memo.ps`, issues #215 and
#531) is a whole page made this way, the released copy where *The Man from 2026*
below is the original that never left the file: an elite manual at the even hand
that piece settled (`/Wear 1.0 /MachineWear 0.4 /StrikeWear 0.5 /Ribbon 0.75`),
tabbed numbered paragraphs, a strikeover, an x-out, underscores, marker redactions
with an exemption code stamped beside each, an office-use-only marking typed at the
head and foot with `tw-set` and ruled through by a reviewer's pen (drawn in the
content proc, so the copier copies it), received, records-review and released-in-part
stamps, a document number, a gem clip, initials and a note, through two copies
(`/Generation 2 /Haze 0.8`). Every office, code and name on it is invented. One tip
from it: `rel-page` gives
the type `/Copies` equal to `/Generation`; set a smaller `/Copies` (0.35 there) in the
`tw-type` dict to keep the type at a light first-copy loss, counters open and only
a little of #547's erosion, while the page itself goes through two generations.
`docs/dev/design/typewriter/tools/blind_compare.py` sets crops of it, unlabelled and
shuffled, among strips from three reference scans (`docs/dev/design/typewriter/blind_grid.png`), and the
whole page beside T1 (`docs/dev/design/typewriter/memo_vs_real.png`).

*The Man from 2026* (`gallery/time_traveler_memo.ps`, issue #590) is the other
side: an original that was never copied (`/Generation 0`). After `tw-type`, the
same machine types more on the same cell frame: `tw-set` with a fresh `/Strike`
and a red `/Ink` (with `/Bleed 0.85 /BleedSide /above`, so a few letters take a
black top) types the
classification lines at the head and foot, as a typist would with the ribbon
lifted to its red half; another `tw-set` puts the black ink back. For a one-page,
single-spaced text, the carriage that `tw-type` leaves plus `tw-linecount` lines
of 12pt gives the first baseline to place them from (on more pages the carriage
is on the last page, and other spacings step by more).

## The font catalog

**Every name in the classic LaserWriter 35 resolves to a
metric-compatible libre face with nothing installed** (issue #757): the
Liberation faces cover Helvetica/Times/Courier, TeX Gyre covers
Palatino, Bookman, New Century Schoolbook, Avant Garde, Zapf Chancery
and Helvetica-Narrow, and the URW symbol faces give `/Symbol` and
`/ZapfDingbats` real glyphs with their proper PLRM encodings. All 35
are compiled in; the TeX Gyre and URW files live in `fonts/base35/`,
with their licences.

`fonts/catalog/` adds 44 libre outline faces loaded from disk at
`findfont` time (never compiled in). In a checkout they are simply
there; an installed pscat gets them as
[font packs](#font-packs-the-catalog-outside-a-checkout): 38 curated
display and text families — Garamond to Playfair, Poppins to Oswald,
Great Vibes to Permanent Marker, fraktur, western, horror, arcade,
terminal, sci-fi, stencil, comic — and the Korean, Japanese and Thai
faces.

```sh
cargo run -- --fonts                 # list every reachable face and alias
cargo run -- -e '/Palatino-Roman findfont 24 scalefont setfont ...'
cargo run -- --png sheets.png examples/font_catalog.ps   # the specimen sheets
```

[`fonts/catalog/README.md`](../../fonts/catalog/README.md) is the manifest (families, genres,
licenses — all OFL or Apache 2.0;
per-family license files ride alongside the fonts). **Your own fonts:**
drop a `.ttf`, `.otf` or `.ttc` file into a subdirectory of `fonts/catalog/`
in the current directory, `$PSCAT_HOME`, the per-user data directory or beside
the binary (`mkdir -p fonts/catalog/mine && cp SomeFont.ttf fonts/catalog/mine/`),
and `/<FileStem> findfont` finds it (the file stem, case-insensitive; a
`.ttc` gives its first face). `pscat --help` and `pscat fonts help` say so, and
`pscat fonts list` shows the directories in use. The browser build's counterpart
is `renderer.addFont(name, bytes)`. The [font gallery](https://pscatlabs.github.io/pscat/fonts.html)
on the project site shows every face — Type 3 library included, with a card
for `/Typewriter` (one key struck twenty times) beside Courier Prime's — one
card at a time.

### Font packs: the catalog outside a checkout

An installed pscat (a release bundle, `cargo install`, the npm package)
carries the standard 35 and nothing else. The catalog comes as
separately versioned **font packs**, released on their own
`fonts-YYYY.MM` train:

| Pack | What | Size |
|---|---|---|
| `extras` | the display, text and mood faces, Courier Prime and Special Elite (OFL, Apache-2.0) | ~3 MB |
| `cjk-thai` | Noto Sans KR/JP/Thai and Nanum Brush Script (OFL) | ~10 MB |

The `texgyre` pack is retired: its faces are compiled in.
`pscat fonts install --pack texgyre` says so and exits 0 without
fetching anything, and a plain `pscat fonts install` from an older index
that still lists it (`fonts-2026.10`, the index pinned when the faces
moved in) skips it. That index's `extras` pack still carries the URW
symbol faces; installed, they are the same bytes as the built-in copies.

```sh
pscat fonts install                    # the packs this pscat release pins
pscat fonts install --pack extras      # just one
pscat fonts install --version fonts-2026.11   # another release (user-selected)
pscat fonts install --version latest   # the newest release (user-selected)
pscat fonts install --from font-index.json    # offline, from downloaded assets
pscat fonts list                       # what is installed, re-verified
pscat fonts remove extras              # or no name: remove all
```

Packs go into `$PSCAT_HOME/fonts/packs/`, otherwise the per-user data
directory (`~/.local/share/pscat`, `~/Library/Application Support/pscat`,
`%APPDATA%\pscat`). `pscat fonts install` is the only command in pscat
that uses the network (it runs `curl`), and only when you run it. Every
pack carries a `manifest.json` giving each file's licence, copyright and
SHA-256, alongside the upstream licence files themselves.

**Checksums.** Each pscat release pins one pack index: its tag and the
SHA-256 of its `font-index.json`. The index lists each pack's SHA-256,
and each pack's manifest lists every file's. Plain `pscat fonts install`
refuses an index that does not match the pin, a pack that does not match
the index, and a file that does not match the manifest, and installs
nothing at all unless everything checks out.

**A missing pack face stands in (issue #728).** `/Bangers findfont`
with the `extras` pack not installed does not fail: it gets a built-in
face and prints one line on stderr naming the pack and the
`pscat fonts install --pack extras` command; the run exits 0. The choice
keeps weight and slant, as Ghostscript's font substitution does:

| Not installed | Stands in as |
|---|---|
| Courier Prime, Special Elite, JetBrains Mono (`extras`) | Courier |
| every other `extras` face, the `cjk-thai` faces | Helvetica |

The Korean, Japanese and Thai faces become a face that cannot draw those
scripts. With the pack installed (or a `fonts/catalog/` override
present) the real face is used and nothing changes. The note prints once
per name per run. The libraries that verify their `/Font` (`lettering`,
`headline`, `jersey`) still raise their own `*-font-not-found` for a
stand-in, since an asked-for face that is not there should not ship in
another type. Names no pack has (`/Arial`) get the Helvetica substitute
with no note, as in Ghostscript. The wasm build has no packs and no
stderr, so there a pack face becomes its stand-in silently.

**Test for a face before using it (issue #1214).** `findfont` never fails,
so ask `resourcestatus`: `/NotoSansKR-Regular /Font resourcestatus { pop pop
} { (install the cjk-thai pack) = quit } ifelse`. It answers `status size
true` for every face `findfont` would load (the standard 35, catalog and
pack faces, anything you `definefont`ed) and `false` for a name nothing
provides, including a pack face whose pack is not installed. Status is 2
("not loaded, available") before the first `findfont` and 0 once the face
is in `FontDirectory`; size is -1 (unknown). Ghostscript reports the same
2 and -1, and 1 with the file size for a face it has loaded; pscat says 0
there. Looking does not change what `findfont` does.

**Which fonts win.** A plain `fonts/catalog/` directory (in
`$PSCAT_HOME`, the per-user data directory, beside the binary, in a
checkout, or in the current directory) is an explicit override and wins
over installed packs; among packs, `$PSCAT_HOME` wins over the per-user
data directory. The compiled-in TeX Gyre and URW faces come after both,
so a file with the same name on disk (`texgyrepagella-regular.otf`) is
used instead; the twelve Liberation faces always win. `pscat --fonts` ends with `#` lines saying what is in
use, starting with every directory it searched, in order (`# font-search override|pack-dir exists|missing <path>`), and `pscat --capabilities` has the same in `font_packs`.

**The reproducibility contract.** The same pscat version, with the
installed and verified pinned packs, and identical render settings,
reproduces the golden pixels. A pack counts as **pinned** when the index
it was installed from is the one this pscat pins, byte for byte (so
`--version` naming the pinned tag, or `--from` the pinned
`font-index.json`, is pinned too). Everything else is **user-selected**:
another `--version`, `latest`, a lone `--from` pack file (it has no index
to compare), and any `fonts/catalog/` override. Packs share a
`manifest_schema` so newer packs install on older pscat, but that is a
compatibility promise, not a promise of identical pixels. A bug report
should paste the `#` lines from `pscat --fonts`.

