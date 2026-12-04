# Getting started

pscat is a PostScript interpreter that renders documents and art to PNG,
SVG and PDF, and can show a program drawing in a live window as it runs.
This guide covers building it, installing a ready-made bundle, and the
command-line flags you will use most. If PostScript itself is new to you, skim the
[site](https://pscatlabs.github.io/pscat/) first; every
example below is a plain `.ps` text file.

## Build and run

You need a stable Rust toolchain. From a checkout of the repo:

```sh
cargo run -- --page 500x500 examples/sierpinski.ps      # watch it draw, live
cargo run -- --png out.png examples/sierpinski.ps       # or render it headlessly to a PNG
```

The `examples/` directory has three recursive fractals (Sierpinski triangle,
Koch snowflake, golden spiral), a test card written like a found file, and a
type specimen (`specimen.ps`). They render identically in pscat and
Ghostscript.

## Command-line flags

Every flag, with the most useful ones first:

```sh
cargo run -- --page 500x500 file.ps       # canvas size; always wins (default: the
                                          # program's setpagedevice /PageSize, else
                                          # an EPSF file's %%BoundingBox, else 612x792)
cargo run -- --bbox --png out.png file.ps # any file's %%BoundingBox is the page
                                          # (without it, a non-EPSF file's box is ignored and a one-line
                                          # `pscat: note:` on stderr says so)
cargo run -- --speed 10 file.ps           # slower (steps per frame, default 100)
cargo run -- --png out.png file.ps        # headless render to PNG
cargo run -- --svg out.svg file.ps        # export SVG (also --pdf out.pdf)
cargo run -- --dpi 300 --png out.png file.ps   # print-resolution rendering
                                          # (the PNG records 300 dpi, so it prints at true size)
cargo run -- --bands 4 --png out.png file.ps   # render on 4 threads, 4 bands
cargo run -- --spool jobs/                # act like a lab printer: render
                                          # each .ps/.eps dropped into jobs/
cargo run -- --halftone file.ps           # classic 45° halftone dots, like a
                                          # mono laser printer (window/PNG)
cargo run -- --lint --png out.png file.ps # self-check: blank page? unbalanced
                                          # gsave? stuff left on the stack?
                                          # an operator name (/sub) redefined
                                          # as a plain value? (silence it with
                                          # a %lint: allow shadowed-operator
                                          # comment line) UTF-8 text (π, ≠)
                                          # shown in a font that reads bytes?
                                          # (the fix is /PSCatUnicode true;
                                          # %lint: allow utf8-in-byte-font)
cargo run -- --lint-strict file.ps        # ...and exit non-zero on any finding
                                          # (a run that errored is never "clean":
                                          # lint prints [run-error] and exits 1)
cargo run -- --selftest lib/paintkit.ps   # run a library's %%SelfTest blocks
./scripts/selftest.sh                     # every library's blocks, plus strict
                                          # lint over every rendering driver
cargo run -- file.ps --sweep-seed 1:12 \  # render 12 seeds, one grid PNG
    --contact-sheet grid.png
cargo run                                 # terminal REPL (headless canvas)
cargo run -- -i                           # REPL + live window: watch what you type draw
cargo run -- -i lib/handscript.ps         # ...with a library preloaded
cargo run -- -e '3 4 add ='               # evaluate a snippet
cargo run -- --allow-write cache/ f.ps    # let f.ps write files in cache/
cargo run -- --version                    # print "pscat X.Y.Z" (also -V; pscat-mcp too); a git build adds +<commit>
cargo test                                # language + pixel-level render tests
```

More on the less obvious ones:

- **Streams.** stdout is the program's own output (`print`, `=`, `==`, and the
  Ghostscript newline-less `=only` and `==only`) and
  nothing else: `pscat: wrote FILE` and every other note go to stderr, so
  `pscat --pdf out.pdf prog.ps | jq .` pipes cleanly. If the reader of stdout
  goes away (`| head`) pscat ends quietly with status 141, after writing the
  page and flushing any files the program left open. A file (or `-`) run with
  no output flag opens a window; when neither stdin nor stdout is a terminal
  (a script, an agent's shell) pscat says so on stderr first, as a hint to pass
  `--headless`, `--png`/`--svg`/`--pdf` or `-e` for batch use.
- **Multi-page output.** `showpage` ends a page. The window keeps showing the
  finished page, and `--png` numbers the pages (`out-001.png`, ...).
  `--svg` and `--pdf` export the same paint pipeline. A PDF is a real
  document: `%%Title:` and `%%For:` header comments become its title and
  author metadata, so a multi-page piece opens in any reader or e-reader with
  a proper title.
- **`pdfmark`** (#1032). With `--pdf`, the Distiller/Ghostscript `pdfmark`
  operator sets document info and attaches files:

  ```postscript
  [ /Title (Tune) /Subject (X:1 abc) /Keywords (folk) /DOCINFO pdfmark
  [ /_objdef {f1} /type /stream /OBJ pdfmark
  [ {f1} (X:1\nK:C\nCDE|) /PUT pdfmark
  [ {f1} << /Subtype (text/vnd.abc) cvn >> /PUT pdfmark
  [ /Name (tune.abc) /FS << /Type /Filespec /F (tune.abc) /EF << /F {f1} >> >> /EMBED pdfmark
  ```

  `/DOCINFO` takes any keys. A key it sets wins over `%%Title:`/`%%For:`,
  as in Ghostscript, and `/Producer` stays pscat's own (`pscat X.Y.Z`; `--meta Producer=...` replaces it). Non-ASCII UTF-8 text is
  written as UTF-16, so a reader shows it as typed. `/OBJ` makes a named
  `/stream`, `/dict` or `/array`; `/PUT` adds a string, a file or dict entries
  to it (an array takes `index value`), and `/APPEND` adds to an array. A
  file is one the program opened with `file`, so `--read-root` applies, or
  inline data from `currentfile /ASCIIHexDecode filter`. The browser build
  writes the same bytes as the CLI for strings and `currentfile` data; it has
  no files to open. `/EMBED` needs `/Name` and `/FS`. Write a MIME subtype as
  `(text/plain) cvn`: a `#` in a PostScript name is a literal `#`. Other marks
  (`/ANN`, `/OUT`, `/DEST`, and the `{Catalog}`/`{ThisPage}` objects) are
  ignored for now. The data all marks of one document hold is capped at
  64 MiB. On PNG, SVG and the window, `pdfmark` just clears the stack
  to the mark, so the same program renders everywhere. Inline `currentfile`
  data is then read as program text, so keep a portable program's
  attachments in strings.
- **Who made the file (`--meta`, `--no-meta`).** Every PNG, SVG and PDF says
  which pscat wrote it, so a copy found in the wild can be traced. A PNG gets
  a `tEXt` chunk, `Software` = `pscat X.Y.Z` (the crate version, an
  `-rc.N` included); an SVG gets a `<!-- Generator: pscat X.Y.Z -->` comment
  and a `<metadata>` element; a PDF gets `/Producer (pscat X.Y.Z)`. There is
  no timestamp and no user or host name, so the same program at the same
  version still gives the same bytes, and the pixels never change. A PNG
  and an SVG also carry an XMP packet (a PNG `iTXt` chunk, keyword
  `XML:com.adobe.xmp`; the first child of the SVG `<metadata>`) holding
  `xmp:CreatorTool` = `pscat X.Y.Z` and the IPTC `Iptc4xmpExt:DigitalSourceType`
  = `http://cv.iptc.org/newscodes/digitalsourcetype/algorithmicMedia` (made by
  software from a formula). XMP is the form that survives more re-encoding:
  macOS's ImageIO keeps it through a PNG to JPEG conversion, which loses the
  `tEXt` chunk. It does not survive a screenshot, Pillow, or most uploads, and
  a PDF has no packet. A program a model wrote may be better described as
  `compositeWithTrainedAlgorithmicMedia`: `--meta
  DigitalSourceType=http://cv.iptc.org/newscodes/digitalsourcetype/compositeWithTrainedAlgorithmicMedia`
  sets the type in the packet (the entry is also kept as an ordinary one),
  `--meta Software=...` sets the tool name in it, and `--meta
  'XML:com.adobe.xmp=<x:xmpmeta ...>'` replaces the whole packet with yours (in a
  PNG it is the packet; in an SVG it is an ordinary `<pscat:entry>` and the SVG
  then has no XMP).
  Add entries of your own with `--meta KEY=VALUE` (repeatable): a PNG `iTXt`
  chunk (UTF-8), a child of the SVG `<metadata>`, a PDF Info entry. Text is
  escaped for each format, and a later `--meta` for the same key replaces the
  earlier one. A key that is where a format keeps `pscat X.Y.Z` (`Software`
  for PNG and SVG, `Producer` for PDF) replaces that entry there, and a PDF
  `--meta Title=...` wins over `%%Title:` and a `/DOCINFO` mark. A key is 1 to 79
  printable ASCII characters, a value at most 64 KiB, at most 256 entries. `--no-meta` writes none of it, not even the default or the XMP packet;
  a PDF's own `%%Title:` and `/DOCINFO` entries stay. Give `--meta` and
  `--no-meta` together and pscat refuses. `pscat chalk`, `handwrite`,
  `typewrite`, `photo-etch` and `sheet` take both flags too. pscat never
  guesses who is running it: an agent that knows its harness and model says
  so, `--meta Generator="Claude Code" --meta Model=<model id>`, and a
  person who wants a date or a name passes `--meta "Creation Time=2026-12-02"`
  (the PNG keyword for it) or `--meta Author=...`.
- **SVG text (`--svg-text`).** By default SVG draws every glyph as its
  outline, which looks exact everywhere but is large: a 600x400 pt page
  with three short lines is about 52 KB. With `--svg-text`, text set in
  Helvetica, Times or Courier (any style) becomes `<text>`, which you can
  select, search and copy, and which is far smaller (the same page is
  1.5 KB). The browser draws it in a metric-compatible face (Arial,
  Times New Roman, Courier New or Liberation), and every glyph sits at the
  position pscat computed, so the layout, baselines and sizes match
  the outline version. The letter shapes are the viewer's own face, not
  the ones in the PNG. Other fonts (the rest of the standard 35, Symbol,
  font packs, Type 3 and Type 1 fonts from a program) and `charpath` text
  stay outlines. PNG and PDF output are not affected
  (`notes/1119-svg-text.md`).
- **PDF text, and `--text-as-paths`.** A PDF writes `show` text as real
  PDF text in an embedded subset of the font pscat drew it with, so it can
  be selected, searched, copied and read by a screen reader (`pdftotext`
  extracts it). That covers the standard 35, the font catalog and font
  packs, Korean, Japanese and Thai included. It looks the same as outlines
  would (the glyphs are the same shapes at the same positions,
  `ashow`/`kshow`/`xyshow` spacing included), and a text page is far
  smaller (a page of Times is 8 KB as text, 741 KB as outlines). Symbol's
  Greek letters and maths signs and ZapfDingbats' dingbats extract as their
  Unicode characters (`notes/1026-pdf-text-symbol-dingbats.md`). Type 1 and
  Type 3 fonts from a program, `charpath` text, the few Symbol and Dingbats
  glyphs with no Unicode value (bracket, brace and radical pieces, arrow
  extenders, the ornamental brackets), and fonts whose licence bits forbid
  embedding stay outlines. `--text-as-paths` draws every glyph as its
  outline instead, with no fonts in the file, as pscat did before 0.7.1.
  `--pdf-text`, which turned text on before it was the default, is still
  accepted and changes nothing. PNG and SVG output are not affected
  (`notes/1193-pdf-text.md`, `notes/1026-pdf-text-default.md`). The
  browser build and npm package do the same: `{ pdf: true }` writes text,
  `{ pdf: true, pdfText: false }` outlines, the same bytes as the command
  line (`notes/1205-pdf-text-wasm.md`).
- **Seed sweeps.** `--sweep-seed` renders a file once per value instead of
  once, so exploring seeds or a parameter is one command instead of many
  hand edits. It overrides every `srand` call, so found art with a hardcoded
  `N srand` line sweeps unmodified. (A restore of a value saved with `rrand`
  puts the saved stream back instead.) It also seeds the native noise
  operators (`N noiseseed`, #753), so noise art varies per frame; a program
  that calls `noiseseed` itself keeps its own table. `--sweep NAME=...` predefines `/NAME`
  in `userdict` for a program that reads it. `--png` writes numbered
  per-frame files; `--contact-sheet PATH` composites every frame into one
  grid PNG instead (`--grid COLSxROWS` overrides the layout). Use either or
  both. Each frame renders as a standalone run would: of its seed, or with
  the program's own default for `/NAME` set to that value; so does each
  `pscat sheet` sweep cell (#891). One exception: a program that puts the
  swept name itself into a dict it `forall`s (or `forall`s `userdict`) may
  visit that dict in another order.
  `examples/sweep_demo.ps` is the specimen. Sweeps are CLI-only; the
  `pscat-mcp` server does not expose one.
- **Review sheets.** `pscat sheet -o sheet.png --page 384x384 --dpi 96,9
  a.ps b.ps` lays several files out as labelled rows, each at several sizes:
  every cell at its own true pixel size, centred in its column, with the row
  label (the file name, or `--label TEXT`) above and a `WxH px` caption
  below. A `--dpi` entry such as `9x4` adds an exact, unsmoothed 4x
  enlargement of the 9 dpi render. `--page` and `--dpi` apply to the files
  after them, so one sheet can mix page sizes. Labels can be accented Latin,
  Korean, Japanese, Chinese or Thai (the face follows the script; Korean,
  Japanese and Thai need the `cjk-thai` font pack). Where `--contact-sheet` can
  only grid same-size sweep frames, this builds icon-size comparisons and
  candidate review sheets without an imaging library. Four more controls
  (#706). `--sweep-seed 1:12` or `--sweep NAME=10,20,40` before a file turns it
  into one cell per seed or value, each captioned `seed=7` or `NAME=20`, with
  the flag CLI's own sweep grammar. A `--dpi` cell takes a mat, `9@#222`: it is
  drawn on a transparent page, set on a dark (or `white`) tile padded 10 px,
  to judge an icon on both backgrounds. `+` stacks cells in one column
  (`'96,9+9@#222'`: a 96 dpi cell, then the 9 dpi render over its dark-mat
  copy), so small cells stop taking a wide column each. `--cols N` wraps a long
  row onto more lines, for sweeps and sheets that would pass 8000 px. Quote a
  `--dpi` list that has `#` or `+`. A sweep's captions can be words instead of
  `seed=7` (#1000): `--captions '(a) before,(b) after'` gives one per value, and
  `--no-values` leaves the value out for cells that already say what they are.
  `pscat sheet --help` has the rest.
- **Gradients.** `shfill` paints axial and radial gradients (`ShadingType`
  2 and 3, with exponential, stitching and sampled functions, so multi-stop ramps
  work). Raster and window output use real gradients, SVG uses native
  `<linearGradient>`/`<radialGradient>`, and PDF uses real PDF shadings
  (`sh` with a `/Shading` resource). Function-based shadings (`ShadingType`
  1: colour from a sampled function of x and y over a `/Domain` rectangle)
  paint too; SVG has no equivalent, so it embeds them as an image. Mesh
  shadings paint too: Gouraud triangle meshes (types 4 and 5) and Coons and
  tensor-product patch meshes (types 6 and 7), from an array, string or file
  `/DataSource`. SVG embeds them as an image, and PDF writes a real mesh
  shading. `/Extend [start end]` says whether each
  end paints on past its point or circle; without the key neither does, as in
  Ghostscript. [artkit](artkit.md) has helpers that build the shading
  dictionaries for you; `examples/gradients.ps` is the specimen sheet.
- **Patterns.** `makepattern` and `setpattern` paint with tiling patterns
  (PatternType 1): hatching, dots, tiled motifs, coloured or uncoloured
  (`[/Pattern /DeviceRGB] setcolorspace r g b pattern setcolor` paints one
  pattern in any colour). `fill`, `stroke`, text and `imagemask` all take
  them, and the tiles are seamless. A pattern can paint with another
  pattern inside its `PaintProc` (a hatch inside a motif) and lands where
  Ghostscript puts it. SVG output gets a real `<pattern>` and PDF a real
  `/Pattern` resource. `examples/patterns.ps` is the specimen sheet.
  Shading patterns (PatternType 2) make a shading the current colour: a
  gradient that fills text, strokes or any path, fixed where `makepattern`
  made it, with the shading's `/Background` painted where the gradient does
  not reach. SVG gets the gradient (or a `<pattern>` around it) and PDF a
  real `/PatternType 2` pattern. Mesh shadings work as patterns too.
  `examples/shading_patterns.ps` is the specimen sheet.
- **The lab printer.** `--spool DIR` turns the window into the printer in the
  corner of the lab. It idles, watches the directory, and renders each
  `.ps`/`.eps` that lands there, page by page, each job in a fresh
  interpreter on a thread of its own, so a job draws exactly as a
  standalone run of the same file would.
- **Writing files.** A program writes nothing to disk unless you name a
  directory with `--allow-write DIR` (repeatable). Then `(DIR/f) (w) file`
  (or `(a)` to append), `writestring`, `writehexstring`, `renamefile` and
  `deletefile` work inside it; any path outside it, a `..`, or a symlink
  leading out is `invalidfileaccess`. A relative name is relative to the
  current directory. `(%stdout) (w) file` and `(%stderr) (w) file` need no
  flag. `filenameforall` lists files where `run` would look for them
  (`/` between directories on every platform, Windows too: `C:/dir/*.ps`;
  `\` is the escape character). `pscat-mcp` never lets a program write.
  Writes are buffered and flushed by `closefile`, `flushfile`, `flush`,
  `showpage`, `quit` and at exit, even when a program never closes a file;
  `fileposition`, `setfileposition` and `resetfile` work on files. At most 64
  files can be open for writing, and `--max-write-bytes N` (`k`, `m`, `g`
  suffixes; default 1g, `0` for none) stops a program that writes more than N
  bytes: the write is a `limitcheck`.
- **Confining reads.** Reading is open by default. `--read-root DIR`
  (repeatable) confines `(f) (r) file`, `run`, `readreals` and
  `filenameforall` to files inside the named directories: a path outside, a
  `..`, a symlink leading out or `/dev/zero` is `invalidfileaccess`, and
  `filenameforall` lists nothing outside. The embedded `lib/` still works.
  `--confine-reads` alone allows only that. `pscat-mcp` always confines its
  renders this way (see the [agents guide](agents.md)).
- **Saving numeric arrays.** `array (path) writereals` writes the numbers as
  packed little-endian binary64 (8 bytes each), and `(path) n readreals` reads
  `n` of them back into a new array, bit for bit (`-0.0`, infinities and NaN
  included). It is far faster than printing the numbers (about 10x to read, and much more to write) and
  `run`ning the text, and exact where text is not (`inf` has no literal).
  `array (path) /f32 writereals` and `(path) n /f32 readreals` use binary32
  (4 bytes each; lossy on the way in, exact on the way out). Writing needs
  `--allow-write` like `(w) file`; reading follows the `(r) file` rules.
  Integers are written as reals; any other element is `typecheck` (before the
  file is touched). A file shorter than `n` values is `rangecheck`; extra bytes
  are ignored. `readreals` reads the whole file, then keeps the first `n`
  values, so for a huge file it is as costly as `(path) (r) file`. Both honour
  `--max-steps`, `--max-time` and `--max-memory`.

  To read everything, give `/all` for the count: `(path) /all readreals` (a
  `-1` is a `rangecheck`, so a count that went negative by mistake is not a
  silent whole-file read). To read part of a file, put an offset, counted in
  values and not bytes, before the count, as `getinterval` does:
  `(path) 100 50 readreals` is values 100 to 149, and `(path) 100 /all
  readreals` is value 100 to the end. An offset past the last value is a
  `rangecheck`; a result over the 16,777,216-element array cap is a
  `limitcheck`.

  Both operators also take an open file. `array file writereals` writes at the
  file's position, so it works with `(%stdout) (w) file`, an `(a)` append file
  (two calls give two arrays back to back) and `setfileposition`, and it
  counts a disk file's bytes against `--max-write-bytes`, as `writestring` does; it does not close the file, and a
  closed or input file is an `ioerror`. `file n readreals` (or `file /all
  readreals`) reads from an input file's position and leaves it just after
  the values, so a file can be read in pieces, `setfileposition` (in bytes)
  jumps, and `currentfile 4 readreals` reads binary data inline in a program.
  A file that has fewer than `n` values left is a `rangecheck` and keeps its
  position (a decode filter cannot say how much is left, so it has already
  given up what it read). There is no offset form for a file: `setfileposition` is the
  offset.
- **A fixed clock.** `--clock fixed:MS` makes `realtime` and `usertime` both
  return MS milliseconds (a whole number, negative allowed) on every read, so a
  program that seeds from the clock (`realtime srand`) renders the same page
  every time with one build, and the same across `--bands` and `--sweep` frames.
  `--clock wall` is the default. Time stands still under it: a program that
  waits for the clock to move runs until `--max-time`, which still counts real
  time. It does not combine with `--spool`, and the tool subcommands do not
  take it. A Rust host sets the same thing with `Interp::set_clock_source`
  ([the library guide](library.md)).
- **One frame of an interactive program.** `--call NAME` runs the program, then
  draws one frame with its procedure `NAME` (`redraw` by the convention) on a
  fresh page; `--define NAME=VALUE` (repeatable) sets an input first, an integer
  or real if the value reads as one and a string otherwise. `pscat --call redraw
  --define value=0.7 --png gauge.png examples/gauge.ps` draws the gauge at 70%.
  It needs `--png`, `--svg`, `--pdf`, `--headless` or `-e`, and does not combine
  with `--bands`, `--sweep`, `--spool` or `--interactive`. See
  [Interactive programs](interactive-programs.md).
- **Which shape holds a point.** `--hit X,Y` (repeatable) prints, after the run
  and any `--call`, `X,Y:` and the names of the hit regions the program tagged
  (`/name hitregion`) that hold the device point X,Y, in pixels from the left
  and down from the top, topmost first: `pscat --call redraw --hit 200,110
  --headless examples/buttons.ps` prints `200,110: ok card`. The same modes as
  `--call` refuse it. See [Interactive programs](interactive-programs.md),
  "Hit regions".
- **What text a page drew.** `--text-json FILE` writes, after the run and any
  `--call`, the strings the page's `show`s drew as JSON: each with its font,
  its size, its direction (`angle`), its line box and its ink box `[x0, y0, x1,
  y1]` (pixels, y down), in drawing order, for a PNG as for SVG and PDF: `pscat
  --png out.png --text-json out.json label.ps`. `strings` is the last page's
  text and `pages` has every page's; text the clip hides is not listed. The
  same modes as `--hit` refuse it. See [Interactive programs](interactive-programs.md), "Shown text".
- **Limits on every run.** `--max-steps N`, `--max-time SECS` and
  `--max-memory MIB` (0 = no limit, the default) apply to one program run, and
  `--spool` and the tool subcommands take them too (`pscat handwrite`,
  `typewrite`, `photo-etch`, `chalk`, `sheet`). A stopped run exits non-zero
  with `limitexceeded (steps|time|memory)`. The unit is the run, not the page:
  a multi-page program is one run; each `--spool` job, `--sweep` frame
  and `pscat sheet` cell is its own run with the whole budget (so is each
  `--bands` band, for steps and time; memory is shared by the bands);
  `handwrite`, `typewrite` and `photo-etch` run a measuring pass and then the
  render and give each the full limits. Reading a whole file (`file`, `run`)
  charges one step per KiB. On Linux and macOS a program's write to stdout or
  `%stderr` that waits on a pipe or stream socket nobody reads stops at
  `--max-time` too (what was written stays written), and with the limit not
  reached the output and its order against stderr are what they are without
  one. The guarantee is for pscat as the pipe's one writer: another process
  writing into the same pipe can still leave a write waiting. To a terminal,
  a file, a datagram socket or (macOS) a named FIFO, on Windows, and for
  pscat's own messages after the run, a write still waits for as long as it
  takes.
- **Parallel bands.** `--bands N` (1 to 64) renders a PNG on N threads and
  stitches it into one page; the PNG is byte for byte the plain `--png`
  render. The page is cut into more horizontal bands than threads (by
  default two per thread, none under 8 device rows; one band for
  `--bands 1`; `--band-rows R` picks bands about R rows tall instead), and
  each thread takes the next band from a queue when it finishes one. So a
  scene whose cost is uneven down the page, a cheap sky over expensive
  terrain, doesn't wait on the one thread that drew the expensive strip.
  Each band is a full run of the program with
  `/BandIndex` (0 is the top band), `/BandCount` and `/BandBBox
  [llx lly urx ury]` (the band's area in default user space, points) defined
  in `userdict`, all describing the queued band: `/BandCount` is the number
  of bands, not threads. They are ordinary `userdict` entries, visible to the
  program, and their values differ from band to band. A program that hashes or
  serialises `userdict` (a cache key, a state snapshot) or walks it with
  `forall` sees different contents in each band, so leave the three names out
  of such keys. One project's bake cache missed in every band but one for this
  reason ([#844](https://github.com/PSCatLabs/pscat/issues/844#issuecomment-6429744992)).
  Defining them doesn't change the `forall` order of the program's other
  dicts against a plain run
  ([#868](https://github.com/PSCatLabs/pscat/issues/868)), unless a band name
  is itself a key there. A program that reads them can skip the work outside its band:
  an expensive `colorimage` procedure computes only the image rows that reach
  `BandBBox`, plus a row of margin. That is where the speed comes from. A
  program that doesn't read them still renders correctly, but every band runs
  all of it, so with K bands it does about K times the work of a plain render
  and is slower than one; only image rasterization skips the other bands'
  rows. Each band also repeats the program's setup and any margin rows, which
  is why the default doesn't cut finer. Band `i` of `K` keeps device rows
  `floor(i*H/K)` to `floor((i+1)*H/K)`. `clippath` and the rest of the
  graphics state still see the whole page. Every page of a multi-page program
  is banded, and every band must emit the same number of pages. PNG only: it
  refuses `--svg`, `--pdf`, sweeps, `--progress` and `--profile` (which would
  report N copies of the same calls: profile a plain run). `--allow-write`
  works, with the same roots in every band and one `--max-write-bytes` budget
  that all the bands spend together. But every band runs the whole program, so
  an unaware one writes its file once per band, at the same time as the others
  and in no fixed order: write from band 0 only (`BandIndex 0 eq`), or write a
  temporary name and `renamefile` it, which is atomic.
  `--lint` and `--lint-strict` do work, and lint once, after the run, with a
  `pscat: lint: note:` line saying so: band 0 (the top band) is checked for
  the declared page count, unbalanced `gsave` and leftover operands, which are
  the same in every band unless the program branches on `/BandIndex` (a leak
  in another band only goes unseen), and the blank-page check runs on the
  stitched page, since a band-aware program leaves its own canvas empty
  outside its band. An error in any band makes the verdict "not clean".
  `--max-steps`
  and `--max-time` apply to each band on its own, and the first band to hit
  any limit stops the queue: bands already running finish, no new one starts,
  and the rows of bands that never ran are left blank in the partial page. `--max-memory` is one
  budget for the whole render, counted from before the threads start; each
  running thread holds its own canvas (N times a plain render's), which the
  budget leaves out as a plain render's leaves out its one canvas. Only the top band's
  stdout and stderr (`(%stderr)` writes, `handleerror`) are printed; an uncaught error is
  reported once, from the first band that hit it (`band i/N failed`), and the stitched
  partial page is still written. A font stand-in note that only a lower band raised is
  printed once at the end; an error a program catches and reports itself in a lower band
  only is not heard. A piece seeded from
  `realtime` or `usertime` can tear at the seams, since the bands read
  different clocks; `--clock fixed:MS` gives every band the same one (see "A fixed clock", above).
- **Profile.** `pscat --profile prog.ps` runs the program headlessly, then
  prints to stderr one line per procedure bound to a name: the call count,
  the exclusive time (its own, without the named procedures it called) and
  the inclusive time (call to return), sorted by exclusive time, 20 rows
  (`--profile-top N`; 0 is all; `--profile-json` prints the same as one line
  of JSON, and `--profile-json out.json --allow-write DIR` writes that line
  to a file inside DIR instead, printing nothing; a path is taken only when
  it ends in `.json`, so `--profile-json prog.ps` still profiles `prog.ps`).
  It works with `-e`, `-`, `--png`, `--svg`, `--pdf` and `--lint`,
  and prints after a failed run too. Rules to read it by:
  - A procedure counts under the name it was *called through*. A body run
    by `exec`, an `if` or `ifelse` branch, a `forall` body or a Type 3 glyph
    has no name of its own and counts toward the procedure that ran it.
    Rebinding a name merges both procedures into one row.
  - Recursion counts every call, but inclusive time once per outermost call.
  - Time inside a procedure's last element is its own, and a procedure
    called from the last position is part of its caller's inclusive time (a
    plain run drops the caller's frame first; the profile does not).
  - `stop`/`stopped`, errors, `exit` and `quit` close the calls they unwind,
    so a run that dies still reports where its time went.
  - With mutual tail recursion (`a` ends by calling `b`, `b` by calling `a`)
    the chain stays one call deep, as it does without `--profile`; the calls
    are all counted, and the time goes to the last one to open a call (with
    `ping`/`pong`, to `pong`; `ping` keeps the time before its first call).
  - Each open call holds one more exec-stack slot than a plain call, so
    non-tail recursion that runs about 10,000 levels deep in a plain run
    stops with `execstackoverflow` at about 5,000 under `--profile`. The
    report still prints.
  - It costs time: about 55 ns per named procedure call (the clock is read
    twice), so `fib 30` runs about a third slower and a typical piece 5%.
    Times include that cost, so small procedures read high. Without the flag
    the cost is one flag test per procedure call (under 3% on `fib 27`).
  - `--profile-graph` adds the call graph: one line per caller -> callee pair
    (`<top level>` for a call made outside every procedure) with the calls
    along it and the time the callee ran when called from there, children
    included, longest first. Calls into a callee, summed over its edges, are
    its call count. A recursive edge (`fib -> fib`) counts its time once per
    outermost frame, and a tail call back into a procedure already open adds
    to the calls and adds no time (it is part of the call it continues).
    `--profile-top` limits the edges as well, and `--profile-json` gains
    `edges` (`caller` is `null` at the top level) and `total_edges`. About
    10% more than `--profile` on `fib`.
  - `--profile-ops` adds time per built-in operator, so `fill` can be weighed
    against `add`: calls, total time and time per call, longest first
    (`operators` and `total_operators` in the JSON). It reads the clock around
    every operator, so a run takes about three times as long and the
    procedure times grow too: the "per call" of a cheap operator (`add`) is
    mostly that clock cost, about 20 ns. It times an operator's own code. `for`,
    `if`, `repeat` and `forall` only push a frame (their bodies are timed
    as the operators they run), and `show` and `image` do most of their work
    afterwards, in steps the clock does not see, so they read cheap here: use
    the procedure table for those. Each operator has its own
    row, under its registered name (`readonly` and `executeonly` are two rows
    although they share one function). Without the flag the cost
    is one check per slice of 4,096 steps, and no slowdown was measured on
    `fib` (`notes/799-profile-followups.md`).
  - Not with `--bands` (each band is a full run, so a merged table would be N
    copies of the same calls), sweeps, `--spool`, `--interactive` or a
    windowed run: it refuses them.
- **Binary object sequences.** The Level 2 operators `setobjectformat`,
  `currentobjectformat`, `printobject` and `writeobject` write one object (a
  number, boolean, name, string, `null`, `mark` or an array of those, nested)
  in the PLRM's compact binary form, and the scanner reads it back: `run`,
  `token` and `cvx exec` all accept a token that starts with byte 128 to 131, or 149 (a homogeneous number
  array: `149`, a representation byte, a count, then the numbers, which
  scans to a literal array).
  `obj tag printobject` writes to stdout and `file obj tag writeobject` to an
  output file from `(path) (w) file`, so it needs `--allow-write` like any
  write. Reals are stored as binary32 (`0.1` comes back as
  `0.10000000149011612`), integers as 32 bits, and a string, name or array is at
  most 65535 long; past any of those, or for a dictionary, file or operator,
  the operator raises `limitcheck` or `typecheck`. For a long numeric array use
  `writereals`. The default format is 2 (IEEE, low byte first), as in
  Ghostscript; format 0 makes both operators `undefined`. The byte-for-byte
  layout matches Ghostscript's.
- **Halftone.** `--halftone` screens the raster like a mono laser printer's
  RIP: classic dots on a 45° lattice, with coverage tracking darkness.
- **CMYK colour.** DeviceCMYK colours (`setcmykcolor`, CMYK images and
  shadings, CMYK alternates of Separation and DeviceN spaces) become RGB by
  the plain formula, `r = (1 - c)(1 - k)` and so on, by default. `--cmyk ink`
  uses pscat's own press-ink model instead: duller, darker colours, close to
  what Ghostscript and Adobe show for print files (a pure cyan is about
  `0 160 228` rather than `0 255 255`). From PostScript,
  `<< /UseFastColor false >> setpagedevice` picks the ink model and `true` the
  formula, the same parameter Ghostscript uses; `currentpagedevice` reports it.
  Like any `setpagedevice` it erases the page and resets the graphics state,
  so put it at the top of the program; `grestore` and `restore` bring the
  earlier choice back. Colours read back (`currentrgbcolor`) are the
  formula's in either mode, as in Ghostscript.
  The ink model is built from published press aims only; its sources and
  accuracy are in `notes/1717-cmyk-press-profile-licence.md`.

## Installing pscat without the repo

With a Rust toolchain, install from [crates.io](https://crates.io/crates/pscat):

```sh
cargo install pscat                          # pscat and pscat-mcp, with the live window
cargo install pscat --no-default-features    # headless: PNG/SVG/PDF only, no window
pscat fonts install                          # the font catalog, as font packs
```

You don't need a git checkout or a Rust toolchain just to *use* pscat. Each
[GitHub Release](https://github.com/PSCatLabs/pscat/releases)
carries a ready-built archive per platform, made by
`scripts/package_release.sh` in the release workflow
(`.github/workflows/release.yml`):

| Platform | Archive |
|---|---|
| macOS, Apple silicon | `pscat-<version>-aarch64-apple-darwin.tar.gz` |
| macOS, Intel | `pscat-<version>-x86_64-apple-darwin.tar.gz` |
| Linux x86_64 (static, headless) | `pscat-<version>-x86_64-unknown-linux-musl.tar.gz` |
| Linux ARM64 (static, headless) | `pscat-<version>-aarch64-unknown-linux-musl.tar.gz` |
| Windows x86_64 | `pscat-<version>-x86_64-pc-windows-msvc.zip` |

Each holds `pscat` and `pscat-mcp`, their runtime libraries (`lib/`), the
licences (`LICENSE-MIT`, `LICENSE-APACHE`, `LICENSE-OFL`,
`THIRD_PARTY_NOTICES.md`) and the licences of the Rust libraries linked into
the binaries (`THIRD_PARTY_LICENSES.html`). `SHA256SUMS` on the release lists
every archive's checksum. The handwriting, typewriter and photo-etching tools
are subcommands of `pscat` itself (`pscat handwrite`, `pscat typewrite`,
`pscat photo-etch`), so they come with the binary.

To use one:

```sh
shasum -a 256 -c SHA256SUMS --ignore-missing     # optional: check the download
tar xzf pscat-<version>-<target>.tar.gz
export PATH="$PWD/pscat-<version>-<target>:$PATH"
pscat --png out.png some_file.ps
pscat fonts install                               # the font catalog, as font packs
```

Releases published since provenance was added (#635; not 0.6.0) also carry
a signed build-provenance attestation for every archive. To check that an archive was built by pscat's release workflow
from a tagged commit (needs the [GitHub CLI](https://cli.github.com)):

```sh
gh attestation verify pscat-<version>-<target>.tar.gz --repo PSCatLabs/pscat
```

`pscat --version` prints the version you have installed.

The Linux archives are fully static (musl), so they run on any distribution,
but they are **headless**: they render to PNG, SVG and PDF and have no live
window, because a static binary cannot load the system's X11/Wayland
libraries. For the window on Linux, build from source. In a headless build
`pscat file.ps`, `-i` and `--spool` print an error that leads with the
alternative, `pscat --png out.png file.ps`.

`lib/` resolves automatically as long as it stays next to the `pscat` binary.
That is the point of the bundle layout. The libraries (`lib/artkit.ps` and the
rest) are also compiled into the binary, so a bare `pscat` binary, or one from
`cargo install`, runs them with nothing on disk. (`cargo install pscat
--no-default-features` builds a headless pscat without the live window; see
[pscat as a Rust library](library.md#supported-builds).) If you move the binary
away from the bundle, set `PSCAT_HOME` to wherever the bundle ended up. The
font catalog is not in the archive: `pscat fonts install` downloads it as font
packs ([Fonts](fonts.md#font-packs-the-catalog-outside-a-checkout)).

### Where pscat finds its files

This is the one place the search order is written down (`src/paths.rs`
implements it). For a relative name a program loads with `run` or `file`,
such as `(lib/artkit.ps) run`, pscat uses the first of these that exists:

1. `$PSCAT_LIB`, for `lib/...` names only: a directory that stands in for
   `lib/`, so `$PSCAT_LIB/artkit.ps` serves `lib/artkit.ps`. Use it to try
   edited libraries without rebuilding.
2. `$PSCAT_HOME`, a pscat tree holding `lib/` and `fonts/catalog/`. Its old
   name, `$PSCAT_ROOT`, still works.
3. The name relative to the current directory. Inside a checkout this is
   the checkout's own `lib/`, so edits there take effect immediately.
4. The per-user data directory: `$XDG_DATA_HOME/pscat` (by default
   `~/.local/share/pscat`) on Linux, `~/Library/Application Support/pscat`
   on macOS, `%APPDATA%\pscat` on Windows.
5. The directory holding the `pscat` binary (the release bundle).
6. The copy of `lib/` compiled into the binary.
7. Development builds only (a debug build, or `--profile ci`): the
   checkout the binary was built in. A release build never looks there,
   so `target/release/pscat` run from outside the checkout uses its
   compiled-in `lib/` and finds no font catalog unless `$PSCAT_HOME`
   points at the checkout or the font packs are installed. The repo's own
   scripts that read the font catalog (`build_site.sh`,
   `build_font_gallery.sh`) set `$PSCAT_HOME` to their checkout themselves;
   `handwrite`, `typewrite` and `photo-etch` need neither (they are `pscat`
   subcommands now, and use only the compiled-in `lib/`).

Each of those places must hold a regular file. A FIFO, device, socket or
directory at one of them (a workspace can put one at `lib/artkit.ps`) is
skipped as if it were not there (pscat opens each place once, without
blocking, and checks what it opened), and the
search goes on to the next place and finally the compiled-in copy. A `lib/`
file larger than 64 MiB (the biggest real one is 0.6 MB) is skipped too. The
library API (`pscat::paths::open`) also refuses, with a note on stderr, any
resource above 512 MiB (font files are far below that; the largest in the
catalog is 10 MB).

An absolute name is read as written. A plain font catalog directory
(`fonts/catalog/`, not compiled in) is looked for in steps 2, 4, 5 and
7, then the current directory, and every one found is used. After those
come the installed font packs (`fonts/packs/`, written by `pscat fonts
install`) in `$PSCAT_HOME`, the per-user data directory and the binary's
directory. See [Fonts](fonts.md#font-packs-the-catalog-outside-a-checkout).

`PSCAT_TRACE_RESOURCES=1 pscat ...` (any non-empty value except `0`) prints
one line per file to stderr, naming the step that served it
(`pscat: resource lib/artkit.ps <- embedded`). `pscat --help` ends with the
same variables.

**Your own libraries.** A `lib/` directory in the per-user data directory
(step 4) is a supported place for a library of your own: `(lib/mylib.ps) run`
finds it from any directory. `$PSCAT_LIB` takes one directory, not a path
list. The search follows the read roots: with `--read-root` (which `pscat-mcp`
passes to every render) a `lib/` file is found only inside a read root, the
per-user data directory and `$PSCAT_HOME` being among the MCP server's.

`pscat lib install` puts a library there for you:

```
pscat lib install path/to/sheet_music            # copies it to lib/sheet_music/
pscat lib install path/to/sheet_music --name sm  # or under a name of your own
pscat lib list                                   # what is installed, and where
pscat lib remove sheet_music                     # uninstall it again
```

`install` copies the files of DIR (not dotfiles or symbolic links) into
`lib/NAME/` in the per-user data directory, or in `$PSCAT_HOME` when that is
set (the same choice `pscat fonts install` makes), and prints where they went.
`(lib/sheet_music/engrave.ps) run` then works from any directory, with the
command line and with `pscat mcp`, whose read roots already include both
places. NAME defaults to DIR's own name and is letters, digits, `-` and `_`.
Running `install` again replaces the package: the new copy is built beside
the old one and swapped in, so a file that DIR no longer has is removed
(the command says which), never merged. It refuses a directory it did not
create (same test as `remove`), and a refused install changes nothing. It also refuses any NAME that matches a library built into pscat
(`artkit`, `qr`, `fonts`, ...; case does not matter), because a file in the
per-user `lib/` ranks before the built-in copy and would replace it for
every program and for the MCP server; no file of a package may land on a
built-in name either. Nothing about the search order or the read roots
changes.

`pscat lib remove NAME` deletes `lib/NAME/` again and prints how many files
went and from where. It removes only a directory `install` made (one whose
`.pscat-lib` marker is a plain file, not a link, holding the line `install`
writes); `install`, `list` and `remove` all use that one test. A directory you
made by hand under `lib/`, or one whose marker is a link or any other text, is
refused, and `--force` deletes it anyway (`pscat lib list` marks those "not made
by pscat lib install"). A file or a symbolic link named NAME is never removed. If it is
interrupted and leaves part of a directory, `pscat lib remove NAME --force`
finishes the job.

**A library that loads its own files.** `currentfilename`
(`- currentfilename string`) returns the name the running file was opened
with, exactly as it was given: `lib/sheet_music/main.ps` for a library, the
path as written to `run`, the file argument as written on the command line.
It is the file an error report's `Line:` names. With no named file it raises
`undefined`: under `-e`, on stdin (`-`), in the REPL, and in the program an
MCP tool call sends. So a library can find the files beside it:

```postscript partial
% dirname: the path up to and including the last "/" or "\" (empty if none).
/dirname { dup length { dup 0 eq { pop pop () exit } if
    1 sub 2 copy get dup 47 eq exch 92 eq or { 1 add 0 exch getinterval exit } if } loop } def
/concat { /b exch def /a exch def
    a length b length add string dup 0 a putinterval dup a length b putinterval } def

% At the top level of the library file, while it is being loaded:
/mylib-dir currentfilename dirname def
mylib-dir (engrave.ps) concat run        % lib/mylib/engrave.ps
```

The name is exactly as it was given, so on Windows it may hold backslashes
(`vendor\pkg\main.ps`); `dirname` above splits on both separators. Read the
name while the file loads, as above: a procedure that calls
`currentfilename` later reports the file running when it is called, which is
its caller's. `currentfilename` is a pscat extension, not a PostScript
operator, so Ghostscript has no such name; guard code that must run in both
with `systemdict /currentfilename known`.

## Error reports

An uncaught error prints one line on stderr and exits nonzero:

```
%%[ Error: undefined; OffendingCommand: bogus; Line: 3 ]%%
```

`Line` is a line of the program you ran. When the error happens while a file
loaded with `run` is being read, the line is that file's, followed by the file's
name as the program gave it, and the chain of open `run` frames, innermost first
(`line N` is the top-level program):

```
%%[ Error: undefinedresult; OffendingCommand: div; Line: 5 (inner3.ps); Run chain: inner3.ps:5 <- lib/util.ps:12 <- line 2 ]%%
```

`Line` is where execution was, so an error inside a procedure reports the line
that called it: a procedure from a library, called from your program, reports
your program's line. The lines after the report say where each procedure that
was running is written, innermost first, with the element that was running
marked (`>>> ... <<<`), so you can jump to it:

```
%%[ Error: typecheck; OffendingCommand: add; Line: 15 ]%%
  in inner, line 3 (art.ps): ... 2 add pop (x) 3 >>> add <<< pop
  in mid, line 8 (art.ps): 0 pop >>> inner <<< 1 pop
  in outer, line 12 (art.ps): >>> mid <<< 2 pop
```

A procedure made while the program ran (`array`, `copy`), or read from a string,
has no line; its entry shows the name and the elements. At most eight are
shown. A tool reading the error should read the `%%[ ... ]%%` line only. The
same fields are `frame.line`, `frame.file` and `frame.procedure` for a program
that embeds pscat ([library guide](library.md)).
`;`, `]` and line breaks in a file name are shown percent-escaped (`%3B`,
`%5D`, `%0A`, `%0D`). `--pstack-on-error`
adds the operand stack to the report.

`OffendingCommand` is the operator that failed, also when it ran inside a
procedure (`curveto`, not the procedure that called it). As in Ghostscript, a
failed operator leaves its operands on the stack as they were before it ran,
so the stack `--pstack-on-error` shows, or that a program sees after
`stopped`, still holds them, and `$error /command` is the operator itself.

## Which pscat is running

`product` returns `(pscat)`. `revision` is the release as one integer,
`major*10000 + minor*100 + patch` with any pre-release tag dropped (0.7.0 and
0.7.0-rc.4 are both 700), so a program can test for a release that has a
feature it needs:

```postscript
/revision where { pop product (pscat) eq revision 700 ge and } { false } ifelse
```

`serialnumber` returns 0. Other interpreters answer these too (Ghostscript's
`product` is `(GPL Ghostscript)`), so check `product` before reading `revision`
as a pscat release.

`version` is the PostScript version, not pscat's release, as in Ghostscript
(`(3010)`): a string that `cvr` reads, `(2017)` while `languagelevel` is 2.
Prologs from Illustrator and other programs compare it (`version cvr 2012 ge`).
For the release, read `revision`; `pscat --version` prints the full version
string, pre-release tag included.

`languagelevel`, `product`, `version` and `revision` are values in `systemdict`,
as in Ghostscript, not operators: `systemdict /languagelevel get 2 ge` works,
and `/version load type` is `/stringtype`. A procedure can keep any of these
names as a local variable (`dict begin /version exch def ... end`) even when it
is `bind`-ed.

## Caching objects by number

`defineuserobject` stores an object under an integer index, `execuserobject`
runs it (a procedure runs, anything else is pushed) and `undefineuserobject`
clears the slot. This is the Level 2 way for a generated program to name a
procedure once and call it by number:

```postscript
0 { 72 72 moveto 100 0 rlineto stroke } defineuserobject
1 (cached text) defineuserobject
0 execuserobject      % draws the line
1 execuserobject      % pushes (cached text)
0 undefineuserobject
```

The objects live in the `UserObjects` array in `userdict`, which grows as
needed. An index over 65535 is `rangecheck`, an index never defined holds
`null`, and the error names and growth are those of Ghostscript.

## Parameters, caches and jobs

A prolog written for a printer often sets parameters before it draws. These
all run, as Ghostscript runs them, with the cheapest honest meaning:

```postscript
<< /JobName (poster) /MaxFormItem 50000 >> setuserparams
currentuserparams /JobName get =        % (poster)
10000 setcachelimit cachestatus 7 array astore ==   % [0 1000000 0 200 0 5000 10000]
0.5 setsmoothness true setoverprint     % stored, read back, kept by gsave
```

`setuserparams`/`currentuserparams` and `setsystemparams`/`currentsystemparams`
store and read back the PLRM parameters that mean something here (cache sizes,
`JobName`, `VMThreshold`, ...); a bad value is `typecheck` or `rangecheck` and
changes nothing. User parameters follow `save` and `restore`. A parameter that
would change a limit or reach outside the sandbox (`MaxOpStack`, the file
permission arrays, a password, `setdevparams` on `%os%`) is `invalidaccess`.
Nothing is cached, overprinted or smoothed: `cachestatus` reports an empty
cache, overprint is a flag, and `startjob` always answers `false` (there is
no job server to leave). `shareddict`, `setshared` and `currentshared` are
`globaldict`, `setglobal` and `currentglobal`.

## Transfer functions

A print prolog often sets a calibration curve (a gamma, an inversion) with
`settransfer`, or one curve a channel with `setcolortransfer`. They run, as
Ghostscript runs them, and change what is painted:

```postscript
{ 1 exch sub } settransfer       % a negative: black paints white
0.25 setgray 72 72 100 100 rectfill     % lands as 0.75 gray
{ pop 0.9 } {} {} {} setcolortransfer   % red, green, blue, gray
currenttransfer ==                      % {} (the gray procedure)
```

The procedure is called 256 times when it is set, with 0, 1/255, ... 1, and the
256 answers (clamped to 0..1) are kept as a table; painting reads the table, so
the procedure never runs again and a side effect happens 256 times, once. (A
`setcolortransfer` runs gray, blue, green, then red.) The table is read
between samples, so a smooth curve is smooth. A procedure that leaves a
result each call is the whole contract: one that leaves none is a
`stackunderflow`, and one that leaves a non-number a `typecheck`, as in gs.
Extra values it leaves stay on the stack.

The output is RGB, so the red, green and blue procedures drive everything, a
`setgray` or an image sample included; the gray one is read back only. The
colour you set is not changed (`currentgray` still says what you set): the
curve applies where the colour reaches the page, to fills, strokes, text,
images, image masks and shadings, and to the colour the erase after a
`showpage` fills with, so an inverting curve leaves the next page black. The
`--svg` and `--pdf` exports write the transferred colours, so all three
outputs agree. A curve is part of the graphics state: `gsave`, `grestore` and
gstate objects carry it, `initgraphics` and `showpage` leave it alone. The
page's backdrop agrees too: after a `showpage` or an `erasepage` an inverting
curve leaves the SVG and PDF page black as it does the PNG. A shading pattern
takes the curve in force when `makepattern` made it, not the one it is painted
under, as a tiling pattern does. A gradient is shaded in a straight line
between its mapped stops (a leg that is linear in the source colour is not cut
up). A mesh is mapped where Ghostscript maps it: a triangle or lattice
(types 4 and 5) and a patch whose colour is a plane have their vertex
colours mapped and the colour blended linearly between them, a mesh's
`/Function` has its stops mapped and is read straight between them, and a
function-based shading or a patch with a cross term in its colour is mapped at
each pixel. A curved table such as `{dup mul}` therefore leaves the middle of
a triangle at the blend of its mapped corners, not at the mapped blend. The
native PDF forms carry the mapped colours too: the same for a triangle mesh
and a ramp, and a function-based shading on a finely sampled grid; a patch's
corners are blended linearly by the reader, so a patch with a cross term
differs a little from the PNG under a curved table.

## Screens and halftone dictionaries

Print prologs set a halftone screen with `setscreen` (frequency, angle, spot
function), `setcolorscreen` (one for each of red, green, blue and gray) or
`sethalftone` (a dictionary: a spot function, four of them, a threshold array
and more), and read it back with `currentscreen`, `currentcolorscreen` and
`currenthalftone`. They run, and check what they are given as Ghostscript
does, but **a screen changes no pixel**: pscat's output is contone RGB, and on
Ghostscript's `png16m` a ramp is byte-identical under any screen.

```postscript
60 45 { dup mul exch dup mul add 1 exch sub } setscreen
currentscreen          % 60.0 45.0 { ... }: the numbers come back as reals
<< /HalftoneType 3 /Width 2 /Height 2 /Thresholds <00 80 40 c0> >> sethalftone
currenthalftone /HalftoneType get =     % 3
```

After a type 1 `sethalftone`, `currentscreen` gives that dictionary where a
procedure would be (`currentscreen setscreen` puts the very dictionary back).
`sethalftone` takes types 1 (a spot function), 2 (four), 3 and 6 (a threshold
array), 4 (four arrays), 5 (a `/Default` and colorants), 10 and 16, with gs's
errors: a missing entry is `undefined`, one of the wrong type `typecheck`, an
out of range one (a frequency below 0.1, a threshold array of the wrong size)
`rangecheck`. Each spot function is called when the screen is set, as gs
calls it, with x and y inside -1 to 1 and one result from -1 to 1 to leave;
pscat calls it on a grid of at most 32 by 32 points (gs: once per pixel of its
cell), keeps nothing, and `--max-steps` and `--max-time` count the calls. The
initial screen is the device's default, read from the page resolution (4.4997
lines at 0 degrees at 72 dpi, 60 at 45 at 300). It is part of the graphics
state, so `gsave`, `grestore` and gstate objects carry it; `initgraphics` and
`showpage` leave it alone and `setpagedevice` puts the default back, as in gs.
The `--halftone` render mode is its own look and does not read these.
`sethalftonephase` and `currenthalftonephase` are not defined, as in gs.

## Black generation, undercolor removal and colour rendering

Print prologs set how an RGB colour becomes CMYK with `setblackgeneration` and
`setundercolorremoval` (a procedure each, taking the smallest of c, m, y and
leaving a number), and name a CIE colour rendering dictionary with
`setcolorrendering`. They run, check what they are given as Ghostscript does,
and are read back with `currentblackgeneration`, `currentundercolorremoval`
and `currentcolorrendering`. **None of them changes a pixel**: the output is
RGB, and on Ghostscript's `png16m` the same pixels come out under any of them.
They do change one answer, `currentcmykcolor` of a colour that was not set as
CMYK, as the PLRM says (the black is `BG(min)`, and each of c, m, y loses
`UCR(min)`):

```postscript
0.2 0.4 0.6 setrgbcolor currentcmykcolor     % 0.8 0.6 0.4 0.0
{} setblackgeneration {} setundercolorremoval
0.2 0.4 0.6 setrgbcolor currentcmykcolor     % 0.4 0.2 0.0 0.4
```

Each procedure is called 256 times when it is set, and the table that makes is
used, so a procedure with side effects runs 256 times and then never again.
`setcolorrendering` takes a type 1 dictionary (`TransformPQR` is required, a
`WhitePoint` with Y = 1) and keeps it; `currentcolorrendering` gives it back,
or gs's sRGB one, which is also `/DefaultColorRendering /ColorRendering
findresource`. `intent findcolorrendering` gives a `ColorRendering` resource
name for an intent and `true`, or `/DefaultColorRendering` and `false`. CIE
colour spaces are not there yet, so a dictionary is stored and nothing renders
through it.

## Drawing a form more than once

A form is a dictionary with a `/FormType 1`, a `/BBox`, a `/Matrix` and a
`/PaintProc`. `execform` paints it: it saves the graphics state, applies the
`/Matrix`, clips to the `/BBox`, runs the `/PaintProc` with the form on the
stack, and restores the state (when the `/PaintProc`'s own `gsave`s and
`grestore`s balance, as they should). Draw the same picture at any size or place by
moving the page before the call:

```postscript
/Badge << /FormType 1 /BBox [0 0 40 40] /Matrix [1 0 0 1 0 0]
  /PaintProc { pop 0.9 0.3 0.1 setrgbcolor 20 20 18 0 360 arc fill } >> def
gsave  20 20 translate Badge execform grestore
gsave 100 20 translate 2 2 scale Badge execform grestore
```

The `/PaintProc` gets the form to `pop` (or `begin`). Anything it draws
outside the `/BBox` is clipped. `/Badge /Form defineresource` and `/Badge
/Form findresource` keep a form by name. A form that calls itself stops with
`execstackoverflow`.

## Where next

- [Handwriting](handwriting.md): turn a string into a handwriting-style PNG.
- [Fonts](fonts.md): the font library and the 67-face catalog.
- [artkit](artkit.md): the generative-art toolkit.
- [All guides](README.md).
