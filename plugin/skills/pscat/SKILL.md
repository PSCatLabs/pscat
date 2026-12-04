---
name: pscat
description: Render, preview, and debug PostScript with the pscat interpreter — PNG/SVG/PDF out, lint, seed sweeps, handwriting-style notes, typewritten letters and memos, photo-to-engraving, watch-it-draw window, halftone mode. Use for any .ps/.eps file work, generating diagrams or art in PostScript, producing notes, cards and lettering in a natural, hand-drawn script, or typed documents, or when the pscat MCP tools are available.
---
<!-- Contributors: tests/skill_blocks.rs runs every postscript code fence under plugin/skills on a bare install (no font packs) and fails on any error or font-pack warning. A fragment that cannot run alone is fenced as "postscript partial". -->

# pscat — PostScript as a tool

`pscat` is a PostScript (Level 2) interpreter: one binary, with its
PostScript library (`lib/*.ps`) compiled in, so `(lib/artkit.ps) run`
works from any directory. Check it is installed with `pscat --help`. With
the pscat plugin installed, `pscat` is normally on `PATH` already: the
plugin links it into `~/.local/bin` (or `~/bin`) when that directory is on
`PATH`. If `pscat` is not found, use the plugin's one stable path,
`~/Library/Caches/pscat/plugin/bin/pscat` (macOS) or
`~/.cache/pscat/plugin/bin/pscat` (Linux); `pscat-mcp` is beside it. The
plugin's session-start note names it. If that file does not exist yet, run
`sh "${CLAUDE_PLUGIN_ROOT}/scripts/pscat-mcp" --locate` (in PowerShell,
`& "${CLAUDE_PLUGIN_ROOT}/scripts/pscat-mcp.cmd" --locate`): it downloads
the plugin's pinned release, links it onto `PATH` (macOS and Linux) and
prints the directory holding `pscat`. On Windows nothing is linked onto
`PATH`: use that directory's `pscat.exe` by its full path (the download is
under `%LOCALAPPDATA%\pscat\plugin`). The first use downloads the release
(about 14 MB, a few seconds), so a pause then is not a hang; later runs
make no request.
Without the plugin, install it:
a release from <https://github.com/PSCatLabs/pscat/releases>, or
`cargo install --git https://github.com/PSCatLabs/pscat`
(installs `pscat` and `pscat-mcp`).

**Headless on Linux:** the plugin's Linux binary has no live window, so `pscat file.ps`, `-i` and `--spool` fail there; render with `pscat --png out.png file.ps` (`cargo install pscat` builds the window). For a live preview without a window, see "In the browser or Node" below.

**When to reach for pscat.** Use it when the picture must be exact and
checkable (text, QR codes, charts, math, a layout that prints at size, vector
PDF/SVG, seeded art you will edit and re-render), or when you have no image
output of your own and need a real picture you can look at and refine. For
a photo-like image or a loose mood picture with nothing exact in it, suggest
an image model instead, or combine the two. Decision table:
[When to use pscat](https://github.com/PSCatLabs/pscat/blob/main/docs/guides/when-to-use-pscat.md).

## No MCP, or a cloud sandbox

The MCP tools are optional, and where they are connected they may run on the
user's own computer (a device bridge), not in your sandbox. To render where you
are, use the CLI: run `sh "${CLAUDE_PLUGIN_ROOT}/scripts/pscat-mcp.sh" --locate`
once (it downloads the plugin's pinned release and puts `pscat` on `PATH`), then
every render is a shell call, `pscat --lint --png out.png piece.ps`. `pscat
--version` prints the release in use, so you can tell which build drew a page.
A picture an MCP tool returns may be visible only to you: write the PNG with
`--png` and send or link the file, as "Show the result to the user" below says
(in a claude.ai cloud workspace, with the host's file-send tool).

## In the browser or Node

pscat also builds to WebAssembly: a live or step-by-step preview where there is
no window (a cloud sandbox, a Chromebook, a chat artifact), and pages that render
with no server. `npm install pscat`, then `createRenderer()`, `render()` (pixels;
SVG and PDF from 0.7.0), `frames()` (watch it draw) and `paintTo(canvas)`. The
`lib/` libraries are built in; there is no window, filesystem or clock. From
0.7.0 the standard 35 fonts are built in; older npm packages have only the
Liberation base faces and swap the rest for a stand-in, silently, and any other
face comes from `addFont(name, bytes)`. Try it in the
[playground](https://pscatlabs.github.io/pscat/playground.html); the API and the
build are in the
[browser guide](https://github.com/PSCatLabs/pscat/blob/main/docs/guides/browser.md).
npm can lag the plugin's CLI (a release candidate is on GitHub, not npm): compare
`npm view pscat version` with `pscat --version`, since output can differ.

## Render a file (the common case)

```sh
pscat --png out.png file.ps            # headless render to PNG
pscat --svg out.svg file.ps            # vector SVG (one file per page)
pscat --pdf out.pdf file.ps            # multi-page PDF
pscat --text-as-paths --pdf out.pdf f.ps  # PDF text as glyph outlines (default: selectable text, embedded fonts)
pscat --page 500x500 --png out.png f.ps  # canvas in points (default 612x792)
pscat --dpi 300 --png out.png f.ps     # print resolution (default 72)
pscat --halftone --png out.png f.ps    # screen like a mono laser printer
pscat --transparent --png out.png f.ps # no page background
pscat --meta Generator="Claude Code" --meta Model=<model id> --png out.png f.ps  # say who made it
generate | pscat --png out.png -       # `-` reads the program from stdin
```

**Provenance metadata.** Every PNG, SVG and PDF pscat writes already says `pscat X.Y.Z`
(PNG `Software` chunk and XMP packet, SVG `<metadata>` with the XMP packet and a generator comment, PDF `/Producer`; the XMP says `CreatorTool` and IPTC `DigitalSourceType` `algorithmicMedia`), with no timestamp
or user name. When you are an agent making a file for someone, add what you know with
`--meta KEY=VALUE` (repeatable; PNG `iTXt`, SVG `<metadata>`, PDF Info), at least
`--meta Generator="<your harness, e.g. Claude Code>" --meta Model=<your model id>`, so a copy found
later can be traced. Pass only what you really know: pscat never guesses it, and leave the value out
rather than invent one. `--no-meta` writes none, the default included; use it only when asked. The
same flags work on `pscat chalk`, `handwrite`, `typewrite`, `photo-etch` and `sheet`. Over MCP the
render tools carry just the default (no per-call argument yet). The flags came with the pscat release
that includes #1071: if your `pscat` answers `unknown option: --meta`, drop them.

Multi-page documents number their pages: `out.png` → `out-001.png`,
`out-002.png`, … SVG does the same; PDF is naturally multi-page.

**PDF metadata and attachments (`pdfmark`).** With `--pdf` (or `pdf: true` in the browser build), the Distiller `pdfmark` operator works. `[ /Title (T) /Subject (S) /Keywords (k) /DOCINFO pdfmark` sets document info; a key you set wins over `%%Title:`/`%%For:`, `/Producer` stays pscat's own (`pscat X.Y.Z`), and UTF-8 text is fine. To attach a file: `[ /_objdef {f1} /type /stream /OBJ pdfmark  [ {f1} (data) /PUT pdfmark  [ {f1} << /Subtype (text/plain) cvn >> /PUT pdfmark  [ /Name (x.txt) /FS << /Type /Filespec /F (x.txt) /EF << /F {f1} >> >> /EMBED pdfmark`. Write MIME subtypes with `(a/b) cvn` (a `#` in a PS name is literal). Data can be a string, a file opened with `file` (read roots apply; not in the browser build), or inline `currentfile /ASCIIHexDecode filter` data. On PNG/SVG/window output pdfmark only clears to the mark. `/ANN` (links), `/OUT` (bookmarks) and `{Catalog}`/`{ThisPage}` marks are ignored for now. Mark data is capped at 64 MiB per document. (Needs the pscat release that includes PR #1073.)

Page size: `--page` always wins. Without it, a `<< /PageSize [w h] >>
setpagedevice` in the program sets the page (other page-device keys are
ignored with a warning). Without that, an EPSF file (first line
`%!PS-Adobe-3.0 EPSF-3.0`) is cropped to its `%%BoundingBox` (or
`%%HiResBoundingBox`), with the box's lower-left corner at the page's; a
plain `.ps` file gets 612x792 unless you pass `--bbox`. MCP: leave out
`width`/`height` for the same rule, `bbox: true` for `--bbox`.

Slow render? `--profile` shows where the time goes and `--bands N` splits it
over threads; which forms are cheap, and when `kernelimage` and `--bands` pay
off: [references/bands-profile.md](references/bands-profile.md).

## Show the result to the user

A render that succeeded is not an image the user has seen. The MCP render
preview is an image block for you, the model: the user usually cannot see it. A
picture returned inside a tool call (that block, a file you viewed yourself)
shows only in the tool trace, which hosts collapse; the user reads your final
message.
When they asked to see something, the final message must contain it. Check two
things separately: the render worked (exit 0, clean `Lint:`), and the image is
in the final answer.

1. Save the PNG where the user can open it (the project or working folder), by
   `--png` or `out_path`, and keep the source `.ps` beside it when they may want
   changes. Over MCP, pass `out_path` on the first render (a render without it
   leaves no file to hand over, so you would render twice). `out_path`'s reply
   says `wrote <absolute path>`; use that path.
2. Put the image in the final message twice over, as an embed and as a plain
   link, so that a host that does not draw the embed still gives the user the
   file, then link the source: `![a colourful spiral](ABSOLUTE_PNG_PATH)`,
   `[spiral.png](ABSOLUTE_PNG_PATH)`, `[spiral.ps](ABSOLUTE_PS_PATH)`, each with
   the real absolute path in place of the placeholder.
   - **Codex desktop:** the embed with an absolute path is what showed the image in
     the v0.7.0-rc.1 trial (#911); a tool-call image alone did not.
   - **Claude desktop (Cowork and the Code tab):** save into the user's folder and
     give the plain link; that part is documented (the Code tab opens a clicked
     path). Do not say the image is shown inline unless you can see that it is.
   - **Claude Code in a terminal:** it cannot draw images; say where the file is.
   - **claude.ai cloud workspace (no device bridge):** markdown embeds of local
     paths mean nothing there. Save the PNG and send it with the host's file-send
     tool (`SendUserFile`).
3. Never paste base64 or a `data:` URI into a reply. Do not write "rendered
   above" or "as you can see" unless the final message carries the image or path.
4. If the user says they cannot see it, do not re-render or repeat the claim:
   confirm the saved file exists, then put it in the answer as in step 2.


## Debug a program

```sh
pscat --headless file.ps               # run without rendering; errors → stderr
pscat --headless --pstack-on-error f.ps  # + gs-style operand stack post-mortem
pscat -e '3 4 add ='                   # evaluate a snippet
pscat --lint --png out.png file.ps     # self-check the render (see below)
```

Exit code 0 = clean run; nonzero = a PostScript error, reported on
stderr as `%%[ Error: undefined; OffendingCommand: bogus; Line: 3 ]%%`
(an error while a `run` file is being read gives that file's line and
name, `Line: 5 (inner.ps); Run chain: inner.ps:5 <- line 2`). `--png`
still writes the partial canvas after an error: useful to see how far a
program got.

**`--lint`** catches mistakes that don't *error*: a blank page, an
unbalanced `gsave`/`grestore`, stuff left on the operand/dict stack, a built-in operator name such as `/sub` redefined as a plain value (`[shadowed-operator]`; silence a deliberate one with a `%lint: allow shadowed-operator` comment line), and UTF-8 text such as `π` or `≠` in a string shown in a font that reads bytes (`[utf8-in-byte-font]`; the fix is a font copy with `/PSCatUnicode true`, see the fonts guide; `%lint: allow utf8-in-byte-font` silences it).
Findings print to stderr as `pscat: lint: [check] message` (or
`pscat: lint: clean`); the exit code is unchanged (`--lint-strict` makes
findings fail). A run that errored prints `pscat: lint: [run-error]`.

Seed and parameter sweeps (`--sweep-seed 1:12 --contact-sheet grid.png`) and
labelled side-by-side sheets of several files or sizes (`pscat sheet`):
[references/sheets.md](references/sheets.md).

## Fonts

```sh
pscat --fonts                          # every findfont-reachable face
```

**All of the standard 35 (the LaserWriter 35) are built in**, so a bare
install has them: Helvetica, Times and Courier; Palatino, Bookman,
NewCenturySchlbk, AvantGarde, ZapfChancery and Helvetica-Narrow; Symbol
and ZapfDingbats. Everything else is a font pack, installed with
`pscat fonts install` (all packs) or `--pack <name>`:

| Pack | Faces |
|---|---|
| `extras` | the display families (`/EBGaramond-Regular`, `/Bangers`, `/GreatVibes-Regular`, …), Courier Prime, Special Elite, JetBrains Mono |
| `cjk-thai` | the Korean, Japanese and Thai faces |

`pscat --fonts` lists what this install can reach. Plugin installs have no
packs, so **design with the standard 35** unless the user has run
`pscat fonts install`. A name that is not available never fails the
render. Two cases:

- **A name from a pack that is not installed** (`/Bangers`) falls back to
  a built-in face, keeping weight and slant: the monospaced extras
  (Courier Prime, Special Elite, JetBrains Mono) become Courier; the other
  `extras` faces and the Korean/Japanese/Thai faces become Helvetica,
  which cannot draw those scripts. pscat prints one line on stderr per
  name, `pscat: warning: font /Bangers is in the extras font pack, which
  is not installed; using Helvetica. Run ...` with the
  `pscat fonts install --pack extras` command, and the run exits 0. Treat
  that line as a defect in a sketch meant to work on a bare install.
- **A name nothing knows** (`/NoSuchFont`) becomes Helvetica with no
  warning, so check `--fonts` before relying on a face.

With the pack installed the real face is used and nothing changes. The Type
3 program faces load from the built-in library anywhere:
`(lib/fonts/neon.ps) run` (/Neon, /Marquee, /Constellation, /Lapidary,
/Circuitry, /Stitchwork, /Confetti), and the retro bitmap faces in the caller's
colour: /Phosphor and /Phosphor-Scan (terminal, `phosphor.ps`), /Pinpoint-Draft,
/Pinpoint-NLQ and the sparser /Pinpoint-Sparse (dot matrix, `pinpoint.ps`), /Diode7 and /Diode5 (LED,
`diode7.ps`, `diode5.ps`); `pscat fonts list` names each but /Pinpoint-Sparse
with its `run` line.

**Your own font files** (`.ttf`, `.otf`, `.ttc`) need no pack: put one in a
subdirectory of `fonts/catalog/` in the current directory, `$PSCAT_HOME`, the
per-user data directory or beside the binary
(`mkdir -p fonts/catalog/mine && cp SomeFont.ttf fonts/catalog/mine/`), and
`/SomeFont findfont` finds it by file name (case does not matter). It wins over
an installed pack, and `pscat fonts list` shows the directory. This is the
command-line counterpart of the browser build's `renderer.addFont(name, bytes)`.

`pscat --capabilities` prints the machine-readable inventory of what this build
has (fonts, palettes, templates, procedures, native operators) as JSON; prefer
it over guessing a name from prose, this file included.

The whole inventory is over 300,000 characters, which an MCP client may cut
short. `pscat --capabilities --brief` lists names with one-line descriptions;
`--name N` (repeatable), `--kind K` (`font`, `type3_face`, `palette`,
`template`, `procedure`, `operator`, `dial`) and `--source FILE` (`paintkit`,
`systemdict`) pick entries, in full unless `--brief`. The MCP tool
`describe_art_capabilities` takes the same as `names`, `kind`, `source` and `brief`.

## Where `(lib/...) run` finds a file

A `lib/` name tries, in order: `$PSCAT_LIB` (one directory that stands in for
`lib/`: `$PSCAT_LIB/artkit.ps` serves `lib/artkit.ps`; a single directory, not a
path list), `$PSCAT_HOME/lib`, `lib/` in the current directory, `lib/` in the
per-user data directory (`~/Library/Application Support/pscat` on macOS,
`~/.local/share/pscat` on Linux, `%APPDATA%\pscat` on Windows), `lib/` beside
the binary, then the copy compiled into pscat. The first that exists wins, so a
file in the per-user `lib/` is a place for your own library. A file there
named like a built-in one (`artkit.ps`) overrides the built-in everywhere, the
command line and MCP, so a stale copy is a trap. `PSCAT_TRACE_RESOURCES=1`
prints one line on stderr naming the copy that served each file `run` loaded
(it does not cover fonts). Reads honour `--read-root`: a
`$PSCAT_LIB` outside the read roots is not found. The `pscat-mcp` tools can read
the per-user data directory, so a library installed there works over MCP too;
another directory needs the server's `--allow-read` (see
[references/mcp.md](references/mcp.md)). The full list:
[Where pscat finds its files](https://github.com/PSCatLabs/pscat/blob/main/docs/guides/getting-started.md#where-pscat-finds-its-files).

**Install a library of your own** with `pscat lib install DIR [--name NAME]`: it
copies DIR's files to `lib/NAME/` in the per-user data directory (in
`$PSCAT_HOME` if that is set; the command prints where), and
`(lib/NAME/x.ps) run` then works from any directory, in the CLI and over MCP.
`pscat lib list` shows what is installed, `pscat lib remove NAME` uninstalls a
package (a directory the command did not make needs `--force`). Running install
again replaces the package
(files DIR no longer has are removed). NAME may not match a built-in library
(`artkit`, `qr`, ...), so an install cannot shadow one. `currentfilename`
(`- currentfilename string`, a pscat extension: not in Ghostscript, probe with
`systemdict /currentfilename known`) returns the name the running file was
loaded by, so a library can load siblings: read it at the file's top level
(`/mydir currentfilename dirname def`, with your own `dirname`), because a
procedure called later reports its caller's file. It is `undefined` for `-e`,
stdin and the main program of an MCP call.

## QR codes (lib/qr.ps)

```postscript
(lib/qr.ps) run
72 72 moveto                                  % lower-left of the quiet zone
(https://github.com/PSCatLabs/pscat) << /Level /M >> qrencode
<< /ModuleSize 4 >> qrdraw                    % or /Side 57.6 (whole square, pt)
showpage
```

`qrencode` returns `<< /Version /Level /Mask /Size /Modules >>`: `/Modules`
is `Size` rows, top row first, of `Size` booleans (true = dark), quiet zone
excluded. `qrdraw` options: `/QuietZone` (default and minimum 4), `/Dark`,
`/Light` (gray, `[r g b]` or `[c m y k]`; `/Light null` paints no
background). It keeps the caller's graphics state and path. Byte mode only:
raw bytes, no Unicode/ECI. Full reference: `docs/guides/qr-codes.md`.

## What else pscat makes (read the file when the task calls for it)

Each line says when to open which reference file in `references/`.

- **Notes, cards, lettering in a hand-drawn script** (`pscat handwrite "text" -o
  note.png`; lowercase only) and **a formula on a chalkboard** (`pscat chalk
  'x = \frac{1}{2}' -o board.png`, single backslashes):
  [references/handwriting-chalk.md](references/handwriting-chalk.md). The
  handwriting is for generic hands only: it is not for imitating a named or real
  person's handwriting or passing writing off as someone else's. Decline that part
  of a request and offer a generic hand (the default /HandScript, another `--seed`).
- **Typed letters, memos, pages, an aged "released document"** (`pscat typewrite
  letter.txt -o letter.png`):
  [references/typewriter.md](references/typewriter.md).
- **Seed or parameter sweeps, contact sheets, labelled review sheets** comparing
  files or sizes (`pscat sheet`, `review_sheet`):
  [references/sheets.md](references/sheets.md).
- **A slow render, or performance** (measuring, cheap forms, `kernelimage`, `--profile`, `--bands`):
  [references/bands-profile.md](references/bands-profile.md).
- **pscat-only operators and small tools**: `setalpha` / `setblendmode`,
  `begingroup` / `endgroup` (fade a whole drawing as one),
  native noise (`gnoise2`, `fbm2`, ...), `writereals` / `readreals` for big
  arrays, `pscat photo-etch` (photo to engraving), the live window (`pscat
  file.ps`, `-i`, `--spool`), the `--capabilities` inventory:
  [references/extensions.md](references/extensions.md).
- **MCP details**: render jobs, time limits, `bands`, `gpu_preview` (a fast
  f32 preview of a `kernelimage` piece), the `limit_exceeded` error,
  registering the server:
  [references/mcp.md](references/mcp.md).
- **Art** (palettes, turtle, L-systems, brushes, paint and dry media,
  chalkboards, TeX on a board): the `psart` skill.
- **Charts and plots for papers** (`lib/dataviz.ps`, `lib/graph.ps`): the
  `psviz` skill.

## MCP

`pscat-mcp` (installed beside `pscat`) serves ten tools over stdio:
`render_postscript` (source → PNG images inline, or SVG text, or a PDF
written to `out_path`; adds a `Lint:` block when the page looks wrong),
`eval_postscript`, `handwrite`, `chalkboard_math` (LaTeX → a chalkboard PNG),
`review_sheet`, `describe_art_capabilities`, plus render jobs for anything slow
(`start_render`, `render_status`, `render_result`, `cancel_render`; each call
has a 60 s limit by default). `out_path` must be inside the server's output
root (the server's instructions name it; `--out-root DIR`, which the plugin
takes from `out-root = DIR` in `~/.config/pscat/plugin.conf`), end in the output
format's extension (`.png`, `.svg`, `.pdf`) and not sit in a dot-directory such
as `.git/`, and large inline images are refused: lower `dpi` or pass `out_path`.
A workspace outside the root: save there, then `cp` the file; never decode an
inline image. Jobs, limits, `bands`, `gpu_preview` and registering the server:
[references/mcp.md](references/mcp.md).

## Pitfalls

- **No `showpage`, no page** in Ghostscript. pscat's `--png` is
  forgiving (it writes trailing art), but add `showpage` to any file
  that should also work in gs.
- `--page WxH` is in points and sets the canvas; `--dpi` scales device
  resolution without changing coordinates. For a 2× PNG of a 612x792
  page use `--dpi 144`, not `--page 1224x1584`. Canvases are capped at
  8000×8000 device pixels.
- pscat is not a sandbox: a program can read any file you can read
  (`(path) (r) file`; the MCP tools confine reads to the working directory,
  the pscat data directories and `--allow-read DIR`), and on the command line nothing stops an infinite
  loop unless you ask: `--max-steps N`, `--max-time SECS` and `--max-memory
  MIB` stop a runaway with a `limitexceeded` error. Run untrusted PostScript
  as you would an untrusted script.
- Writing files is off by default. On the command line, `--allow-write DIR`
  (repeatable) lets a program write inside DIR with `(DIR/f) (w) file`,
  `(a) file`, `renamefile` and `deletefile`; anything outside is
  `invalidfileaccess`. `(%stdout) (w) file` needs no flag. The MCP tools
  never write from PostScript: use their `out_path` instead.
- The interpreter targets Level 2 PostScript. If a construct misbehaves,
  compare against Ghostscript, the behavioural oracle.
- `cvs` (and `=`, `==`) on a real prints the shortest digits that read back
  exactly, up to 17 significant digits, so the text can be 24 characters
  (`-3.3333333333333334e-301`). Ghostscript prints six. Size the string for
  that (`30 string`), or round first. `0.38612390214204787 12 string cvs`
  is a `rangecheck` here; rounding it to `0.386` first and then printing
  with `30 string` gives `(0.386)`.
- Files the docs call `examples/...`, `gallery/...` or `docs/...` are in
  the [repository](https://github.com/PSCatLabs/pscat),
  not in an install.
- Big numeric arrays: use `writereals` / `readreals`, not printed text
  ([references/extensions.md](references/extensions.md)).
- Rounded corners: `x1 y1 x2 y2 r arcto` (it leaves four numbers, so
  `4 { pop } repeat`) or `arct` (leaves nothing), available from 0.7.0.
