# pscat extensions and smaller tools

Read this for pscat-only operators (translucency, native noise,
`writereals`/`readreals`, `.appendovals`), photo-to-engraving, the live window, or the
capabilities inventory. Back to [SKILL.md](../SKILL.md).

## Translucency: setalpha / setblendmode (pscat extensions)

```postscript
0.3 setalpha              % fill/stroke opacity, 0..1
/Multiply setblendmode    % or /Normal (the default); nothing else
0.8 0.3 0.2 setrgbcolor 72 72 200 200 rectfill   % draws at that alpha and blend mode
currentalpha currentblendmode pop pop              % read them back
```

Graphics state (`gsave`/`grestore` save them, `initgraphics` resets
them). They reach fills, strokes, text, `shfill` and, since #766,
`image`/`imagemask`/`colorimage` (an image at alpha 0.5 is half
see-through; `Multiply` darkens what is under it). An image has one
alpha for the whole image: `ImageType 3` takes a 1-bit stencil (a
`MaskDict` with `/BitsPerComponent 1`; 8 bits is `rangecheck`, and
`InterleaveType` 1 and 2 are `limitcheck`), the stencil gates which pixels
paint, and `setalpha` still applies to those. An `/SMask` entry in an
ImageType 1 dictionary is ignored, so there is no per-pixel soft alpha for
an image in PostScript (the PDF writer emits an `ImageType 3` stencil as a
PDF `/SMask`, a detail of the file, not something a program can set). To
fake one, slice the alpha into N levels and paint each through a 1-bit
mask at that level's `setalpha`. Exported to SVG and
PDF as well as PNG. **Not PLRM
operators**: Ghostscript has no PostScript-level alpha, so hand someone a
`--pdf` or `--png`, not a `.ps`, and probe with `systemdict /setalpha
known` in code that must run in both. Also pscat-only: `gstate .sameclip
bool` (is the clip in force the one the gstate captured).

Fade or blend a whole drawing as one thing (a transparency group; the
overlaps inside do not darken):

```postscript
<< /Alpha 0.5 /Blend /Multiply >> begingroup   % both keys optional
  0 0 1 setrgbcolor 72 72 200 200 rectfill
  1 0 0 setrgbcolor 150 150 200 200 rectfill
endgroup
```

The group composites with `currentalpha` times `/Alpha` and `/Blend` (else
`currentblendmode`); inside, alpha starts at 1 and `/Normal`. Isolated, so
`/Multiply` inside does not reach the page. Nests; `endgroup` restores the
state `begingroup` had. Exported to SVG (`<g opacity>`) and PDF (a group
XObject). An open group ends at `showpage` or the end of the program.

## currentfilename: where a library was loaded from (pscat extension)

```postscript partial
currentfilename           % - currentfilename string
% (lib/mylib/main.ps) run, inside that file:  /dir currentfilename dirname def
```

The name of the file being run, exactly as the program or the command line gave
it: `lib/mylib/main.ps` for a library, the path as written to `run`, the file
argument as written for the main program. It is the file an error report's
`Line:` names. It raises `undefined` where no named file runs (`-e`, stdin,
the REPL, an MCP tool call's program), and a call from a procedure reports the
file running at that moment, its caller's. So read it at the library file's top
level, and build sibling paths from that (the dirname and concat procedures are
in [getting-started.md](https://github.com/PSCatLabs/pscat/blob/main/docs/guides/getting-started.md#where-pscat-finds-its-files)).
Not a PLRM operator: probe with `systemdict /currentfilename known`. Pair it
with `pscat lib install DIR` (SKILL.md, "Where `(lib/...) run` finds a file").

## Noise: gnoise2 / fbm2 / ... (pscat extensions)

```postscript partial
42 noiseseed              % own table; never touches rand (default: 0)
x y gnoise2 n             % gradient noise ~[-0.71,0.71]; x y z gnoise3 ~[-1,1]
x y vnoise2 v             % value noise ~[-0.996,0.996]; x y z vnoise3
x y gnoise2d n dx dy      % with its analytic gradient
x y 5 0.5 2 fbm2 v        % oct gain lacunarity; fbm3 vfbm2 vfbm3 ridged2 ridged3
```

Native, about as cheap as an empty loop step, and bit-identical on every
platform. `lib/noiseref.ps` (`nrgnoise2` ...) is the same algorithm in
PostScript for Ghostscript-bound code; probe with `systemdict /gnoise2
known`. artkit's `noise2` already runs natively. For a heavy per-pixel noise
render, see `--bands` in [bands-profile.md](bands-profile.md).

## Many ellipses in one call: .appendovals (pscat extension)

```postscript
newpath
[ 100 100 30 20   200 120 12 12 ] 4 0.5523 .appendovals   % cx cy rx ry rows
[ 300 100 0.6 0.8 40 15 ] 6 0.5523 .appendovals            % cx cy ux uy a b rows
fill
```

`values stride kappa .appendovals -` appends one ellipse per row of a
flat number array to the current path: a `moveto`, four `curveto`s and a
`closepath` each, in user space. Stride 4 rows are `cx cy rx ry`
(axis-aligned); stride 6 rows are `cx cy ux uy a b`, semi-axis `a` along
the direction `(ux, uy)` and `b` across it. `kappa` places the inner
control points as a fraction of the semi-axis (0.5522847 is a circle's
best fit; drykit and paintkit use 0.5523). The path is bit for bit what
the equivalent `moveto`/`curveto` procedure makes (paintkit's `pjoval`,
drykit's `dkoval`), only without interpreting it per ellipse, which is
what a clip of thousands of small ellipses spends its time on. A bad
operand, a point outside a `setbbox` box, or a limit leaves the path and
the operands as they were. **Not PLRM, not in Ghostscript**: probe with
`systemdict /.appendovals known` and keep a procedure as the fallback.

## Save and reload a big numeric array: writereals / readreals

To save or reload a big numeric array, use `array (path) writereals` and
`(path) n readreals` (packed binary64; add `/f32` before the operator for
binary32), not printing and `run`ning text: exact, and about 10x faster to
read. Writing needs `--allow-write DIR` like `(w) file`. `(path) /all
readreals` reads every value, `(path) 100 50 readreals` is 50 values from
value 100, and `array file writereals` / `file n readreals` take an open
file (`%stdout`, an `(a)` append file). With `pscat --allow-write out f.ps`:

```postscript partial
[ 0 1 99 { 0.1 mul dup 5 0.5 2 fbm2 } for ] (out/field.bin) /f32 writereals
(out/field.bin) /all /f32 readreals length =      % 100
```

## Photo → engraving

```sh
pscat photo-etch photo.jpg -o etching.png      # or .svg / .pdf
pscat photo-etch --spacing 4 --angle 30 photo.jpg -o etch.svg
```

JPEG input only. A PNG, GIF or other format exits 1 with a message naming it;
convert the photo to JPEG first.

## Watch it draw (needs a display)

The plugin's Linux binary is headless, so none of this works there:
render with `--png out.png` instead, or `cargo install pscat`.

```sh
pscat file.ps                          # live window; --speed N paces it
pscat -i                               # REPL + window: type, watch it draw
pscat --spool DIR                      # render every .ps that lands in DIR
```

Arrow keys browse completed pages in any window mode. `--spool` runs
whatever lands in `DIR`: only point it at a directory you trust.

## Capabilities (structured, for agents)

```sh
pscat --capabilities                   # fonts, palettes, templates, procedures, native pscat operators as JSON
```

The machine-readable inventory of what this build actually has: fonts,
Type 3 faces, artkit's palettes, `lib/pagekit.ps`'s templates, and the
library's major procedures with their parameters, plus `pscat_version`.
Prefer it over guessing a name from prose (the skill files included).
