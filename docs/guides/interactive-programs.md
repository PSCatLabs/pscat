# Interactive programs: the `/redraw` convention

Some programs are drawn many times with different inputs: a gauge that shows a
number, a button that is pressed or not, a form field with a value. A host (a
widget in a page, a desktop app, a preview in an editor, `pscat` itself) sets
the inputs, asks for a picture, and asks again when an input changes. Every
host can already do that with `define_value` and a procedure call, but each
would invent its own protocol. The `/redraw` convention is one protocol, so
one program draws the same way in every host.

It has no time in it: no clock, no scenes, no events. A host with a timeline
(psanim, a movie) puts those on top; a host without one (a form, a gauge) needs
nothing else.

## A program

[`examples/gauge.ps`](../../examples/gauge.ps) defines its inputs with
defaults and one procedure:

```postscript
/value 0.5 def     % how full, 0 to 1
/label (LOAD) def  % the caption

/redraw {
  /v value 0 max 1 min def
  0.10 0.11 0.15 setrgbcolor  0 0 260 176 rectfill
  % ... the arc, the ticks, the needle, the number ...
} def
```

Run on its own it paints nothing: it only defines names. A host sets the
inputs and calls `/redraw`.

## From the command line

```sh
pscat --call redraw --define value=0.15 --png low.png    examples/gauge.ps
pscat --call redraw --define value=0.55 --png middle.png examples/gauge.ps
pscat --call redraw --define value=0.95 --define label=DISK --png high.png examples/gauge.ps
```

`--call NAME` runs the program, then draws one frame with its procedure `NAME`
(usually `redraw`); `--define NAME=VALUE` sets an input, as many times as you
like. A value is an integer or a real if it reads as one (`3`, `-3`, `0.5`,
`1e3`) and a string otherwise (`DISK`; `nan` and `inf` are strings). A text that looks like a number is a
number, so `label=2024` is the integer 2024 (a Rust host sends the string it
means). Text goes to the program as its UTF-8 bytes, which a Helvetica `show`
draws one byte per character. The inputs
are set after the program has run, so they replace its own defaults, and
`/init` (below) runs between the two. The picture goes to `--png`, `--svg` or
`--pdf` as for any run; `--call` needs one of them, `--headless` or `-e`, and
does not combine with `--bands`, `--sweep`, `--spool` or `--interactive`. An
error in the program fails the run with the usual report and backtrace, and
`--pstack-on-error` prints the operands it left.

## From Rust

```rust
use pscat::host::Value;

let mut interp = pscat::Interp::with_page(260, 176).expect("valid page size");
interp.run_source(&std::fs::read("examples/gauge.ps")?)?;     // setup
interp.redraw_init(&[("value", Value::Real(0.0))])?;         // optional /init
for value in [0.15, 0.55, 0.95] {
    let page = interp.redraw(&[("value", Value::Real(value))])?;
    page.save_png(format!("gauge-{value}.png"))?;
}
```

`redraw` returns a copy of the page. A host that draws frame after frame
and reads the pixels in place calls `redraw_named("redraw", inputs)` and reads
`canvas_premultiplied_rgba8()`. `pscat::host` has all three methods
(`redraw`, `redraw_named`, `redraw_init`); the module documentation is the
reference for the details below.

## The contract

**Setup.** The host runs the program once. It defines `/redraw`, a procedure
that takes no operands and leaves none, and may define `/init` and defaults for
its inputs. Setup does not paint.

**Inputs** are names the host defines before each call (`define_value`
semantics, in the current dictionary, `userdict` unless the program left
another one open). They override the program's defaults, they stay defined
between calls, and the host may set only the ones that changed. A program
reads them as ordinary names, so it can test one with `where` or give it a
default with `/value where { pop } { /value 0 def } ifelse`. A value is a
number, string, boolean, name, array or dictionary: whatever `Value` can hold.
If any input is refused, or the procedure is missing, none is set.

**`/init`**, optional, runs once, after setup and the first inputs and before
the first redraw. It is plain PostScript: what it defines stays and it paints
nothing. Put work there that does not depend on the inputs: `(lib/artkit.ps)
run`, a font to `definefont`, a table to build. The host decides when to call it (again
after an error it wants to recover from, say); nothing calls it twice on its
own.

**One call is one job.** `redraw` does this, in order:

1. sets the inputs;
2. finds the procedure (`undefined` if there is none, `typecheck` if the name
   is not a procedure; the page is untouched in both cases);
3. resets the graphics state (`initgraphics`) and the page (`erasepage`);
4. runs the procedure between a `save` and a `restore`;
5. closes any dictionary the procedure left open, and, on success, cuts the
   operand stack back to its depth before the call.

So the procedure can assume **a fresh page** (the background, nothing painted),
**a fresh graphics state** (what `initgraphics` gives: default matrix, black,
line width 1, no clip; the current font is the one setup left, so `setfont` in
the procedure), and that
**what it does to VM is undone**: a counter it increments, an array it fills, a
name it defines, a `gsave` or `begin` it forgets to close. The picture is a
function of the inputs and of the state `/init` left. That is what makes "the
same input, the same pixels" true, and what lets a host redraw for hours
without the interpreter growing.

**What is not undone.** The pixels, which the next call erases. The contents of
strings, which `restore` does not roll back (a `(abc) 0 66 put` stays). The
random-number state: `rand` carries on from one call to the next, so a program
that draws noise seeds itself from its inputs (`seed srand`) to repeat. Files it
writes, if the host let it. A library loaded with `run` (or a font made with
`definefont`) inside `/redraw` is rolled back with the rest, so it is loaded
again every call: put it in `/init`. (`findfont` of a built-in face only looks
it up, which is why `gauge.ps` calls it in `/redraw`.) `quit` in `/redraw` ends
that call only.

**Do not call `showpage` or `copypage`.** The picture is the canvas as it
stands. A page a call emits is kept by the interpreter (`pages()`), so a host
that redraws forever would collect one per call.

**Errors.** (For `redraw`; `/init` is not a job, so after an error in it whatever it did stays.) `redraw` returns the program's `PsError`; `Interp::error_details`
gives the name, the offending command, the line and a backtrace of the
procedures that were running. After an error the VM, the graphics state, the
`gsave` stack and the dictionary stack are cleaned up as after a success, and
the canvas keeps the partial picture. The one thing left is the operand stack:
the operands the failed call left stay on it, so a host can show them. A host
that retries calls `clear_operands()` first.

**`--lint`** cannot see a forgotten `gsave` in `/redraw`, because the job's
restore closes it; lint the program's own drawing code by running it without
`--call`. **`--profile`** lists the procedures the program calls but not
`/redraw` itself.

**Limits and panics** are those of a run: each call has the step count and
time of one `run_str` (`--max-steps` and `--max-time` restart for it), the
memory limit applies, `set_interrupt` stops it, and a panic comes back as
`PsError::Panicked` and poisons that interpreter (the `Panics` section of the
`pscat::host` documentation). `redraw` is for the host between completed runs: not part way through a
`begin_source` program, and not from inside a host operator. Each call is a new
program, so it replaces the diagnostics of the run before it (the last error's
details, the lint traces). An error from a refused call (a missing procedure)
reports the previous run's position, since no program ran; an error inside the
procedure has no line of its own at the top (the call is a program with no
source text), and the real line is in the backtrace below it. On the command line, setup,
`/init` and the call each get the `--max-steps` and `--max-time` budget.

## Writing one

- Give every input a default at the top, so the program draws something when
  a host sets nothing.
- Clamp or check an input before using it; a host sends what a person typed.
- Draw the whole page every call. The page is blank at the start.
- Do not keep state in the program between calls (a click count, a toggle).
  It would be rolled back. State lives in the host, which sends the current
  value as an input: the program draws what it is given.
- Set the font, line width and colour in `/redraw`; do not rely on a previous
  call.

## Hit regions

A host that shows a picture usually wants to know what a click landed on.
The program knows its shapes while it paints, so it names them there, and
the host asks afterwards. [`examples/buttons.ps`](../../examples/buttons.ps)
is a dialog with a card, two buttons and a status ring:

```postscript
16 16 248 128 14 roundbox
/card hitregion                      % name the current path...
0.20 0.22 0.29 setrgbcolor fill      % ...which is still there to fill

x y 104 36 8 roundbox
/ok hitregion
0.22 0.62 0.38 setrgbcolor fill
```

`key hitregion` keeps a copy of the current path, as it stands in device
space (the CTM applied), under the name `key` (a name or a string). It
leaves the path and the operand stack alone, so the `fill` that draws the
shape follows it. `key eohitregion` is the same by the even-odd rule, as
`eofill` paints: the hole of a ring is not part of the ring. A stroked line
is tagged by its outline: `gsave strokepath /line hitregion grestore stroke`.

The host asks which regions hold a point, in device pixels (x from the
left edge, y down from the top, as a click on the canvas comes in):

```sh
pscat --call redraw --headless --hit 200,110 --hit 232,48 --hit 5,5 examples/buttons.ps
```

```text
200,110: ok card
232,48: card
5,5:
```

The names come topmost first (the last tagged first), each once, so the
first name is the shape a person sees under the pointer; `232,48` is the
ring's hole, which is the card's alone, and `5,5` is the page outside the
card. From Rust, `interp.hit_regions_at(200.0, 110.0)?` returns the same
list. A region holds a point when `fill` of its path would paint the pixel
the point is in: the answer `infill` gives for the same path. The clip is
not part of a region.

**The regions belong to the page.** `erasepage` clears them, so each
`redraw` call starts with none and ends with the regions of the picture it
drew; ask after the call. After a `showpage` they stay with the finished
page until the next page starts, as its picture does, so a program that
ends with `showpage` can still be asked. `restore` and `grestore` do not
remove them. A tag with no current path, under `nulldevice` or inside a
pattern's `PaintProc` records nothing. A host that draws frame after frame
without erasing calls `clear_hit_regions()` itself.

**Limits.** A tag copies the path, so it is charged for it: the copy is
asked of `--max-memory` before it is made, and a step is counted for every
64 segments. A refused tag leaves the page's regions, its picture and the
operand stack as they were.

## Shown text

A screen reader, a test that looks for a label and a hit target for a string
all need what a program wrote. The program already says it: every `show`.
A host asks for it, because recording is off by default (and then costs a
render nothing it could notice):

```rust
interp.set_text_recording(true);                 // before the program runs
interp.run_source(&std::fs::read("examples/gauge.ps")?)?;
interp.redraw(&[("value", Value::Real(0.7))])?;
for t in interp.shown_text()? {
    println!("{:?} in {} at {}px, {} degrees, box {:?}, ink {:?}",
             t.text, t.font, t.size, t.angle, t.bbox, t.ink);
}
for (n, page) in interp.shown_text_pages()?.iter().enumerate() {
    println!("page {n}: {} strings", page.len());      // parallel to interp.pages()
}
```

From the command line, `pscat --call redraw --define value=0.7 --text-json
out.json --png out.png examples/gauge.ps` writes the same list next to the
picture (boxes shortened here):

```json
{"width":260,"height":176,"strings":[
  {"text":"70","font":"Helvetica-Bold","size":30.0,"angle":0.0,"box":[99.98,126.84,133.35,160.36],"ink":[101.27,133.05,132.12,154.29]},
  {"text":"%","font":"Helvetica-Bold","size":30.0,"angle":0.0,"box":[133.35,126.84,160.02,160.36],"ink":[134.09,133.13,159.23,154.23]},
  {"text":"LOAD","font":"Helvetica","size":12.0,"angle":0.0,"box":[113.66,159.14,146.34,172.54],"ink":[114.65,161.62,145.76,170.12]}
],"pages":[{"width":260,"height":176,"strings":[ ...the same list... ]}]}
```

(The file is one line; it is wrapped here, and the numbers are rounded to two decimals.)

Each entry is one `show` (or `ashow`, `kshow`, `xshow`, `glyphshow` ...) in
one font at one size, in drawing order; a `kshow` whose proc changes the font
is two entries, and two shows on one baseline are two. `text` is Unicode where
the font maps it: a Unicode-mode font's scalars, a standard face's glyph
names (`eacute` is `é`), a Symbol glyph by that face's table (`alpha` is
`α`), a Type 3 font's `Encoding` names. A code that has no glyph in a
byte-mode font's `Encoding` is U+FFFD. `font` is the font dict's `FontName`,
`size` the em in device pixels (for a Type 1 or Type 3 font, which has no em that
survives `scalefont`, the height of its `FontBBox`). `box` is `[x0, y0, x1, y1]` in device pixels
(x from the left, y down, the space `hit_regions_at` takes): the glyphs'
advances by the face's ascent and descent (a Type 1 or Type 3 font's
`FontBBox`), so a space has a box and a click on a word's gap lands in it.
Ink can leave the box by a tall accent or a slanted overhang; rotated text
gets the axis-aligned box of its rotated glyph boxes. `ink` is the exact box
of the outlines the string painted (the extremes of its curves, before the
clip): `null` for a string of spaces and for a Type 3 font, whose glyph
procedures paint with any operator. `angle` is the direction the text runs,
in degrees counterclockwise as seen on the page (0 reads left to right, 90
reads upward, 180 is upside down or mirrored in x), so a host can tell
rotated text apart and draw its box.

**The clip decides what is shown.** A string is listed when any of its
glyphs reaches the part of the page the clip leaves, tested by the glyph's
line box and ink box against the tight box of the clip mask's nonzero pixels
(the page itself without a clip, so text off the page is not shown either).
A string a rectangle clip hides is dropped, as is one under an empty clip. A
string that is partly visible is listed whole, with its whole box. A
circular clip counts its bounding box, not its curve.

**The text belongs to the page**, as hit regions do: `erasepage` clears it,
each `redraw` call starts with none and ends with its picture's, a `showpage`
keeps it until the next page starts (so the top-level `strings` of
`--text-json` for a program that ends with `showpage` is the last page's), and
`restore` and `grestore` leave it unless they put back another page device, which
clears it as `setpagedevice` does. **A host that keeps an index or a range into
`shown_text()` stores `shown_text_generation()` with it** (#1779): the counter changes on
every clear (an erase, a new page device, `redraw`'s start, `clear_shown_text()`, recording
turned off), so a range whose generation no longer matches belongs to a record that was
cleared and regrown, however much text was drawn after. Compare it for equality only: one clear
can advance it by more than one, and each new `Interp` starts at 0. **Each page keeps its text** (#1652):
`shown_text_pages()` and the `pages` array of `--text-json` have a list for each page
`showpage` or `copypage` emitted, parallel to `pages()` (so two `showpage`s
with nothing between give the same text twice, as they give the same picture
twice), each with its own `width` and `height`. A `copypage`d page keeps what
it had drawn when it was emitted. An erase, a clear and a new page device
take the page in progress's text only. Not recorded: text under
`nulldevice`, in a pattern's `PaintProc`, inside a Type 3 glyph procedure (its text is part of
that glyph), `charpath` and `stringwidth` (they draw nothing), and a blank glyph that would open a page whose erase is still
pending. A host that draws again without erasing calls `clear_shown_text()`.

**Limits.** Recording is held to them. The memory a glyph's record may take
is asked of `--max-memory` before the glyph is painted, so a refusal leaves
the picture and the list as they were; the bytes kept are charged as steps,
one per KiB; reading the list asks the memory limit for its copy.

## What comes next

A handle-based C interface that drives an interpreter from C, Swift,
JavaScript or Python (#1562) will use this convention, and expose the hit
region query as one more call on the handle; the design note
([`notes/1564-redraw-convention.md`](../../notes/1564-redraw-convention.md)) says how
it builds on it. A WebAssembly build does not export `redraw` or the hit
region query yet.

psanim runs its movies by time and signals, not by this convention; a widget
written against pscat alone, with no timeline, uses `redraw` directly.
