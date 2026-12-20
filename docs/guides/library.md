# pscat as a Rust library

The `pscat` crate is the interpreter behind the command-line tool. A Rust
program can depend on it to render PostScript to PNG, SVG or PDF without
running the `pscat` binary. The API reference is on
[docs.rs/pscat](https://docs.rs/pscat); this page covers setup, features and
the stability policy.

## Add the dependency

```toml
[dependencies]
pscat = { version = "0.6", default-features = false }
```

`default-features = false` turns off the `window` feature, which is the live
window behind `pscat file.ps`, `--interactive` and `--spool`. A library has no
use for it, and leaving it on pulls `winit` and `softbuffer` (and, on Linux,
their X11/Wayland stack) into your build.

## Render a program

```rust
use pscat::Interp;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    // A 300x200-point page at 144 dpi: 600x400 pixels.
    let mut interp = Interp::with_page_scaled(300, 200, 2.0).ok_or("bad page size")?;
    if let Err(e) = interp.run_str(
        "(lib/artkit.ps) run
         0.2 0.4 0.9 setrgbcolor 20 20 260 160 rectfill
         showpage",
    ) {
        return Err(interp.error_report(&e).into());
    }
    for (i, page) in interp.pages().iter().enumerate() {
        page.save_png(format!("page-{}.png", i + 1))?;
    }
    Ok(())
}
```

- `Interp::pages()` returns one `Page` per `showpage`, plus the canvas if the
  program drew after its last `showpage`, the same pages `pscat --png` writes.
  A `Page` gives you `width()`, `height()`, `rgba8()` (straight RGBA bytes),
  `to_png()` and `save_png()`.
- For SVG or PDF, call `interp.enable_svg()` or `interp.enable_pdf()` before
  running, then read `interp.svg_pages()` or `interp.pdf_document()`.
  Under a memory limit (`Limits::with_max_memory`, the whole process's heap,
  or `Limits::with_max_interp_memory`, one interpreter's own share), write the PDF with
  `interp.write_pdf(&mut sink)` (a file: nothing but one compressed stream
  is held besides the program) or read it with `interp.pdf_document_limited()`.
  Both refuse with `PdfWriteError::Memory`, before the allocation, once the
  document would take the heap past the limit plus 16 MiB. `pdf_document()`
  is not limited: it cannot report a refusal.
- The PostScript libraries in `lib/` (artkit, graph, dataviz and the rest) are
  compiled into the crate, so `(lib/artkit.ps) run` works with nothing on disk.
  The search order for files a program loads is in
  [Getting started](getting-started.md#where-pscat-finds-its-files).
- Errors are `pscat::PsError`, named after the PLRM errors (`undefined`,
  `typecheck`, ...). `interp.error_report(&e)` gives the
  `%%[ Error: ...; OffendingCommand: ... ]%%` line the CLI prints.
- An `Interp` is not `Send`. Make one per thread, or one per document; they
  are independent.

## Check syntax without running a program

`pscat::syntax::check_syntax` tokenizes a program with the interpreter's own
scanner, balances `{` and `}`, and executes nothing, so an editor, a service or
an agent can reject a program that cannot scan before it creates an `Interp`:

```rust
use pscat::syntax::check_syntax;

match check_syntax(source.as_bytes()) {
    Ok(summary) => println!("{} tokens", summary.tokens),
    Err(e) => eprintln!("{e}"), // "syntaxerror: unterminated string (line 3, byte 41)"
}
```

The error carries `kind` (`Lexical`, `UnmatchedCloseBrace`,
`UnterminatedProcedure`), `message`, the byte `offset` and 1-based `line` where
the offending token starts (for a missing `}`, the outermost `{` never closed),
and the `tokens` read before it. It finds what a scanner can see, not a
misspelt operator or a type error, and it cannot know that a program reads its
own text as data (`currentfile eexec`, inline `image` samples), so those bytes
can be reported as errors.

## Who made the file: `Metadata`

Every PNG, SVG and PDF pscat writes says `pscat X.Y.Z` (see
[getting-started](getting-started.md), "Who made the file"), and the library
writes the same. `pscat::Metadata` is what to record: `Metadata::default()` is
that one entry plus, in a PNG and an SVG, an XMP packet with `CreatorTool` and the
IPTC `DigitalSourceType` (`pscat::metadata::DIGITAL_SOURCE_TYPE`), `Metadata::none()`
is nothing (`--no-meta`), and
`set(key, value)` adds one of your own (`--meta`; it returns an error for a key
or value a PNG, SVG or PDF cannot carry). `interp.set_metadata(meta)` applies
to `svg_pages()` and every PDF writer whenever it is called before they read
the document out. A PNG comes from a `Page`, which does not hold it: write
`page.to_png_with(interp.metadata())`. A plain `page.to_png()` always writes the
default. The interpreter never guesses a harness or a model: set them if you
know them.

```rust
let mut interp = pscat::Interp::with_page(200, 100).expect("valid page size");
let mut meta = pscat::Metadata::default();
meta.set("Generator", "my app").expect("valid entry");
interp.set_metadata(meta);
interp.run_str("0 0 50 50 rectfill showpage")?;
let png = interp.pages()[0].to_png_with(interp.metadata()).expect("PNG encoding");
# Ok::<(), pscat::PsError>(())
```

## Pages, halftone, review sheets, chalkboards and handwriting

These are the pieces behind `pscat --halftone`, `pscat sheet`, `pscat chalk`
and `pscat --capabilities`, for a program (an MCP server, say) that runs each
PostScript program itself and wants the same output. They all take and return
`Page`, pscat's own raster type, so your build never names a rasterizer type
and does not have to match pscat's version of one.

- **Pages one at a time.** `interp.page_count()` and `interp.page(i)` read the
  pages that `pages()` returns, copying one at a time.
  `interp.into_last_page()` takes the last page out of the interpreter without
  a copy, the page `pscat sheet` uses for a cell. `Page::blank(w, h)` is a
  white page.
- **Output setup.** `interp.set_transparent_background()` before running
  gives PNG pages an alpha channel and SVG pages no white backdrop
  (`pscat --transparent`). After `enable_pdf()`,
  `interp.set_pdf_info_from_dsc(source)` gives the PDF the title and author in
  the program's `%%Title:` and `%%For:` comments (`pscat --pdf` does this).
- **Halftone.** `page.halftone()` screens a page to pure black and white,
  45 degree clustered dots, as `pscat --halftone` does:
  `page.halftone().to_png()` is the same file `pscat --halftone --png` writes.
- **Review sheets.** `pscat::sheet` lays out rows of cells from their sizes
  alone (`SheetLayout::new`, before anything renders, so an oversized sheet
  costs nothing), sets labels and captions with pscat's own fonts
  (`text_strip`), enlarges a small cell pixel by pixel (`zoom`), and draws
  the sheet (`Sheet`). Each cell is a `Page` you rendered:

  ```rust
  use pscat::sheet::{CellSize, RowSize, Sheet, SheetLayout, text_strip};

  let label = text_strip("logo", 16, true)?.expect("non-empty");
  let cell = my_render("logo.ps", 96.0)?; // your own sandboxed render: a Page
  let row = RowSize::new(
      (label.width(), label.height()),
      vec![CellSize::new((cell.width(), cell.height()), (0, 0))],
  );
  let mut sheet = Sheet::new(&SheetLayout::new(&[row])?)?;
  sheet.put_header(0, &label)?;
  sheet.put_image(0, 0, &cell)?;
  sheet.into_page().save_png("sheet.png")?;
  ```

  A sheet is at most `sheet::MAX_SIDE_PX` (8000) pixels on a side. An image
  must be the size its slot was planned for; a label or caption may be
  smaller than its slot.
- **Chalkboards.** `pscat::chalkboard::BoardConfig` reads the
  `pscat chalk --json` config (see
  [From LaTeX to a board](dry-media.md#from-latex-to-a-board-pscat-chalk)),
  and `config.driver(latex)` writes the PostScript program that puts the
  formula on the board. Run it on an `Interp` of `driver.page_size()` at
  `driver.dpi()`, after `driver.prepare(&mut interp)` (which makes the page
  transparent when there is no board, and sets the PDF title; call it after
  `enable_pdf`). When the run fails, turn the
  error back into a TeX error with `driver.explain(interp.captured_stdout(),
  &err)` (call `interp.capture_stdout()` before the run): it carries every
  unsupported command or character in the formula, each with its place.
  `chalkboard::explain(&err)` alone names only the first, with no place. The
  check pass reports on the program's standard output, so to show what the
  program printed to a user, give `chalkboard::user_output(printed)` the same
  bytes: it returns them without the check lines (`CKPROBLEM...`), byte for
  byte otherwise. A
  `ChalkError` has a stable `code()`, the `token()` a TeX error named, and
  `message()`, which names a bad config key by its path
  (`layout.width must be ...`).

  `error.problems()` is the list `pscat chalk` prints and pscat's MCP tool
  returns as `problems`, in the same order and at the same places: a
  `&[chalkboard::Problem]` with `code()`, `message()`, `token`, `line`,
  `column` (both counted from 1) and `offset` (bytes into the LaTeX). It is
  empty for an error that is not a list of TeX problems: a config error, no
  formula, a render failure, or the position-less error from `explain` alone.

  ```rust
  use pscat::chalkboard::BoardConfig;
  use pscat::Interp;

  let board = BoardConfig::default();
  let driver = board.driver("x + \\aleph\n+ ☃")?;
  let (w, h) = driver.page_size();
  let mut interp = Interp::with_page_scaled(w, h, driver.dpi() / 72.0).expect("valid page");
  interp.capture_stdout();
  let err = interp.run_str(driver.source()).expect_err("outside the subset");
  let e = driver.explain(interp.captured_stdout(), &err).expect("a TeX error");

  // two problems from one input, with their places
  let found: Vec<_> = e.problems().iter().map(|p| (p.token.as_str(), p.line, p.column)).collect();
  assert_eq!(found, [(r"\aleph", 1, 5), ("☃", 2, 3)]);
  assert_eq!(e.problems()[0].code(), "unsupported_command");
  assert_eq!(e.problems()[0].message(), r"unsupported LaTeX command \aleph");
  # Ok::<(), pscat::chalkboard::ChalkError>(())
  ```

  (The same example runs as the doctest on `ChalkError::problems`.)
- **Handwriting.** `pscat::handwriting` writes the programs behind
  `pscat handwrite`, as source for you to run in your own sandbox, so you can
  check the page between the two passes and run each under its own limits.
  `HandOptions` is the text and the flags (`Default` is the subcommand's
  defaults, `validate()` checks them against the `MIN_`/`MAX_` consts and
  returns a `HandError` with a stable `code()` and the `field()`):

  ```rust
  use pscat::handwriting::{HandOptions, measure_source, parse_line_count, render_source};

  let mut opts = HandOptions::new("meet me at nine");
  opts.seed = 7;
  opts.validate()?;
  let stdout = my_run(&measure_source(&opts))?; // pass 1: prints the line count
  let lines = parse_line_count(&stdout).expect("a count");
  let height = opts.height_pt(lines) as u32; // check it against your own cap here
  let page = my_render(&render_source(&opts, height), opts.width, height)?; // pass 2
  ```

  `page_height_pt(lines, size)` is `height_pt` at the default margin
  (`DEFAULT_MARGIN`) and leading (`DEFAULT_LEADING`). A note made this way is
  the same PNG `pscat handwrite` writes for the same options. The module's
  own documentation has a complete example that runs as a doctest.

  `has_glyph(c)` and `drawable(text)` say which characters the font draws
  (letters in either case, digits and `. , - ' ! ?` today; a space and
  anything non-ASCII draw nothing), so a server can refuse blank text before
  it spends a worker. They read the font's own table in `lib/handscript.ps`
  (the library text `render_source` embeds, so an override is followed), in a
  bounded run that reads no files and gives no glyphs if the library misbehaves,
  rather than a copy that could drift.

  **Pinning the font.** `lib/handscript.ps` is read in your process, outside
  any interpreter, so the interpreter's read roots do not apply. By default
  (`Library::Resolved`) it is the first match of `$PSCAT_LIB`, `$PSCAT_HOME` (or
  `$PSCAT_ROOT`), the **current directory**, the per-user data directory, the
  executable's directory, then the copy compiled in. A server that does not
  control those should pin the compiled-in font once, and pass the same value to
  the glyph checks:

  ```rust
  use pscat::handwriting::{HandOptions, Library, drawable_in, has_glyph_in};

  let mut opts = HandOptions::new("meet me at nine");
  opts.library = Library::Embedded; // measure_source and render_source carry the compiled-in font
  if !drawable_in(opts.library, &opts.text) {
      // refuse: nothing would be drawn
  }
  assert!(has_glyph_in(opts.library, 'n'));
  ```

  With `Library::Embedded` the glyph checks read a table checked in to the crate
  (a test recomputes it from the font): they run no PostScript and build no
  interpreter, so a process that never runs PostScript can use them. The
  default `has_glyph` and `drawable` answer the same way, without PostScript,
  whenever the resolver lands on the compiled-in copy.
- **The catalog.** `pscat::catalog::capabilities()` is the JSON
  `pscat --capabilities` prints: fonts, Type 3 faces, palettes, templates,
  library procedures and native operators.

## Extend the interpreter from your application

Everything above runs a program and reads its pages. The `pscat::host` module
is for an application that does more: one that gives programs operators of its
own, feeds them data, draws many pictures from one loaded program, or reports
errors as data. psanim, an animation engine that calls one procedure per
frame, is built on it.

**Operators backed by closures.** `register_operator` adds an operator to
systemdict. To a program it is an ordinary operator: `bind` resolves it, an
error it returns names it as the offending command, and the operands it popped
before failing are put back.

```rust
use std::{cell::Cell, rc::Rc};

let clock = Rc::new(Cell::new(0.0_f64));
let mut interp = pscat::Interp::with_page(200, 200).expect("valid page size");
let c = clock.clone();
interp.register_operator("now", move |i| {
    i.push_real(c.get());
    Ok(())
})?;
interp.run_str("/hand { 100 100 translate now 6 mul neg rotate 0 0 moveto 0 80 lineto stroke } def")?;
clock.set(15.0);
interp.run_str("hand")?;
```

Registering the name of a built-in replaces it, which is how a host takes over
`showpage`. An interpreter holds up to 256 host operators.

**A clock of the host's own.** `realtime` and `usertime` read the wall clock.
To give programs another, `set_clock_source` takes a `ClockSource` from
`pscat::host`, so the host does not replace the two operators:

```rust
use pscat::host::{ClockKind, ClockSource};
use std::{cell::Cell, rc::Rc};

let mut interp = pscat::Interp::new();

// A reproducible run: both operators return 0 on every read.
interp.set_clock_source(ClockSource::fixed(0));

// The host's time, in integer milliseconds, asked for on each read.
let movie_ms = Rc::new(Cell::new(0_i64));
let t = movie_ms.clone();
interp.set_clock_source(ClockSource::host(move |_kind: ClockKind| t.get()));
movie_ms.set(1500);
interp.run_str("realtime usertime")?; // 1500 1500

// Back to the default.
interp.set_clock_source(ClockSource::wall());
```

The closure gets which clock was read (`ClockKind::User` for `usertime`,
`ClockKind::Real` for `realtime`), so a host can keep them apart. Only these
two operators read the source. `--max-time` and the other limits count real
time, so a frozen clock cannot hold a program past its limit, though a program
that waits for the clock to move runs until the limit stops it. On wasm32 the
wall clock reads 0, as before; a fixed or host source works there, since it
reads no platform clock (the browser build's `setClock(ms)` sets a fixed one,
see [the browser guide](browser.md#setting-the-clock)). The command line takes `pscat --clock fixed:MS` (or
`--clock wall`) for the same thing.

**Draw one program many times.** A program with inputs that a host draws again
whenever one changes (a gauge, a button, a form field) follows the `/redraw`
convention: it defines `/redraw` and reads its inputs as names. `redraw` sets
the inputs, runs the procedure on a fresh page and graphics state between a
`save` and a `restore`, and returns the page:

```rust
use pscat::host::Value;

let mut interp = pscat::Interp::with_page(260, 176).expect("valid page size");
interp.run_source(&std::fs::read("examples/gauge.ps")?)?;   // setup: defines /redraw
interp.redraw_init(&[])?;                                    // runs /init, if any
let page = interp.redraw(&[("value", Value::Real(0.7))])?;   // one frame
```

What the program may assume, what a call undoes and what it does not, and how
errors, limits and panics are reported are in
[Interactive programs](interactive-programs.md). `redraw_named` takes another
procedure's name and leaves the picture on the canvas, for a host that reads
the pixels in place. The command line takes `pscat --call redraw --define
value=0.7 --png out.png program.ps`.

A program names the shapes a click can land on while it paints (`/ok
hitregion fill`), and the host asks which names hold a device point,
topmost first:

```rust
let names = interp.hit_regions_at(200.0, 110.0)?;            // ["ok", "card"]
```

`hit_region_count` and `clear_hit_regions` go with it; the regions belong to
the page, and each `redraw` call starts with none
([Interactive programs](interactive-programs.md), "Hit regions").

A host that has to say what a page shows asks for the text its program drew,
for a raster render as for SVG and PDF; recording is off until asked:

```rust
interp.set_text_recording(true);                    // before the program runs
interp.run_str("/Helvetica 20 selectfont 10 60 moveto (Hello) show")?;
let text = interp.shown_text()?;                    // [ShownText { text: "Hello", font: "Helvetica", size: 20.0, bbox: [..], ink: Some([..]), angle: 0.0 }]
let pages = interp.shown_text_pages()?;             // one list per page, parallel to interp.pages()
let json = interp.shown_text_json()?;               // what `pscat --text-json` writes
```

Each `ShownText` has its characters, font name, size, direction (`angle`, degrees
counterclockwise), line box and exact ink box (`ink`, `None` for spaces and Type 3
text) in device pixels (y down, the space `hit_regions_at` takes). Text the clip
hides, or that is off the page, is not listed. `shown_text_count` and
`clear_shown_text` go with it; the text belongs to the page, and each `redraw`
call starts with none ([Interactive programs](interactive-programs.md), "Shown
text").

The interpreter looks at its limits (`--max-steps`, `--max-time`,
`--max-memory`, as `Limits`) and the interrupt flag between objects, so an
operator that does a lot of work in one call, such as a loop whose count comes
from the program, should call `check_limits(steps)` as it goes and return its
error with `?`. It charges the steps and gives the same uncatchable error the
interpreter would, or `PsError::Interrupted` for a raised flag.

The time limit and the interrupt flag stop work that is still to do. A program
that has run its last object is not stopped for either, even when the clock
passed its limit during that object or the flag went up after it: the run
succeeds. The step and memory limits measure what the program used, so a
program that finishes over one of them still fails with `limitexceeded`, and
`error_details(&err).completed` is `true`: every object ran (the C API's error
JSON has the same `completed` key, the browser build `ps_error_completed()`). A
limit that stopped the program part way leaves `completed` `false` (#1736).
`true` is a promise, `false` only "not known to have finished": when the last
slice ended on the last object while a loop, a `stopped` context, a `run` file
or a filter was still on the execution stack, the end is not seen without
running more, and the run is reported as stopped, as before.

With a time limit or an interrupt flag set, a program's write to the
process's stdout or stderr that waits on a pipe or socket (Linux, macOS) is
held to them as well: it stops with the limit's error, or `Interrupted`,
instead of blocking on a reader that never reads. With neither set, or with
stdout captured (`capture_stdout`), writing is unchanged, and on that path
stdout keeps std's line buffering, so the output and its order against
stderr are the same as without a limit.

```rust
interp.register_operator("spin", |i| {
    let n = i.pop_int()?;
    for k in 0..n {
        // ... one unit of work ...
        if k % 1000 == 999 {
            i.check_limits(1000)?;
        }
    }
    Ok(())
})?;
```

**Values in and out.** `host::Value` is a PostScript object as plain Rust data:
numbers, booleans, names, strings, arrays, dictionaries. `pop_value` and
`push_value` move one across the operand stack, `lookup` and `define_value`
read and write names, and `pop_f64`, `pop_int`, `pop_bool`, `pop_string`,
`pop_name`, `pop_numbers` and the matching `push_*` cover the common cases. A
procedure or a save object comes back as an opaque value that can be pushed
again, so a host can hold a program's `save` and hand it back to `restore`.
An opaque value belongs to the interpreter it came from: `push_value` and
`define_value` refuse one from another interpreter with `invalidaccess`, since
its host operators and save levels are that interpreter's. A copy is bounded:
past `host::MAX_VALUE_NODES` (about a million elements and entries, however
deep, a string or a dictionary key counting by its size) `pop_value` is
`limitcheck`, and inside an operator the copy, by `pop_value` or `lookup`,
counts against the program's limits like any other work (`lookup`'s at the
program's next look at its limits). A dictionary that once held many entries
keeps its table after `undef`, and copying it passes over the empty slots, so
they count as steps (about 4,096 slots to a step) even when few entries are
left, and a copy that passes over more than 64 million of them is `limitcheck`. A dictionary key that is not a name or a
string comes back as the text `==` prints for it, shortened past a few hundred
bytes.

```rust
use pscat::host::Value;

let mut interp = pscat::Interp::new();
interp.run_str("<< /Size [640 360] /Title (Dawn) >>")?;
let config = interp.pop_value()?;
assert_eq!(config.get("Size").and_then(Value::as_numbers), Some(vec![640.0, 360.0]));
```

**The current path as data.** `current_path` returns the path in user space as
`host::PathSegment`s and `set_current_path` replaces it, so a host operator can
measure a path the program built, walk along it, or cut it short.

**The canvas.** `canvas_premultiplied_rgba8` borrows the pixels of the page in
progress with no copy. `swap_canvas` exchanges the raster the program paints
on for another `Page` of the same size, leaving the graphics state alone: a
host paints part of a picture on a `Page::transparent` layer and composites it
itself (`Page::premultiplied_rgba8_mut`), or keeps a picture from one run to
the next. Inside a pattern's `PaintProc` with no page group open there is no page to
exchange, and the `Page` comes back as the error.

**The fill shadow.** Fills and glyphs that blend with the canvas composite in 16 bits
behind it, so a stack of faint layers reaches the colour the arithmetic gives (1000
fills of white at alpha 0.002 over black reach 221). What blends: translucent fills and
glyphs, Multiply at any alpha, the anti-aliased edge pixels of an opaque fill or glyph,
and a group's composite at `endgroup`; the pixels an opaque Normal fill covers
entirely, strokes and images do not read it. `swap_canvas` throws
that precision away, even swapping out and straight back with no pixel changed: five
faint fills, a swap, and a sixth fill differ from six fills in a row by one level at
every pixel. `drop_fill_shadow()` does the same to the shadow and nothing else, so a
host whose frames must agree however they were reached (played in order, or sought
from a checkpoint, a `Page` rebuilt from 8-bit pixels has no shadow) can say "from
here, painting starts from the 8-bit pixels" without the swap. No pixel changes, no
limit is charged and the shadow's memory (8 bytes a pixel, twice the canvas) is
freed. Unlike the swap it leaves an armed `showpage` erase armed and does not make a
trailing page. With a group open it drops the shadow of the page below the outermost
group, the canvas `swap_canvas` exchanges, and not the shadows of the groups' layers;
inside a `PaintProc` with no page group it does nothing and returns `false`
(`notes/1506-fill-shadow-drop.md`). A host that never calls it sees no change.

```rust
let mut interp = pscat::Interp::with_page(64, 64).expect("valid page size");
interp.run_str("0 setgray 0 0 64 64 rectfill 1 setgray 0.02 setalpha")?;
for _ in 0..5 {
    interp.run_str("0 0 64 64 rectfill")?;
}
let before = interp.canvas_premultiplied_rgba8().to_vec();
assert!(interp.drop_fill_shadow()); // true: there was a canvas
assert_eq!(interp.canvas_premultiplied_rgba8(), &before[..]); // no pixel moved
interp.run_str("0 0 64 64 rectfill")?; // rounds from the 8-bit pixels now
```

**The clip's coverage.** `clip_coverage()` reads how much of each device pixel
the current clip leaves, from the graphics state and without painting, so a
host that draws a layer off to the side and composites it itself can keep it
inside the clip it was drawn under. It returns:

- `None` when every pixel is fully covered: no clip (as after `initclip`), or one
  the size of the page or larger;
- `ClipCoverage::Rect(PixelBox)` when the coverage is solid inside an upright box
  on whole pixels and zero outside it (an empty box when the clip leaves
  nothing, and under `nulldevice`);
- `ClipCoverage::Mask(ClipMask)` for anything else (curved, rotated, a
  fractional edge, several pieces): one byte a pixel, 0 to 255, with
  `bounds()`, the smallest box holding every covered pixel.

It is the coverage painting itself uses: painting opaque black over the page
through the clip leaves each pixel's alpha exactly equal to it, for `rectfill`
and `fill` alike (`tests/clip_coverage.rs`). So the variant comes from the pixels,
not the clip path: a box with one fractional edge is a `Mask`, and a whole-pixel
box cut out of a large circle is a `Rect`. Coordinates are pixels of the raster
being painted, from its top-left, in the layout `canvas_premultiplied_rgba8`
uses (the pattern cell, inside a `PaintProc`). A `ClipMask` shares the
interpreter's mask rather than copying it and may be kept across runs: it stays
the clip as it was when read (it keeps that mask's memory alive, and it is not
`Send`: copy `data()` to composite on another thread). The first read of a clip scans its mask once and
remembers the answer, so later reads of the same clip cost nothing; no limit is
charged and nothing is allocated.

```rust
use pscat::host::ClipCoverage;

let mut interp = pscat::Interp::with_page(200, 100).expect("valid page size");
interp.run_str("newpath 100 50 40 0 360 arc clip")?;
match interp.clip_coverage() {
    None => { /* nothing is clipped: composite the layer anywhere */ }
    Some(ClipCoverage::Rect(b)) => { /* keep the layer inside b.x0..b.x1, b.y0..b.y1 */ }
    Some(ClipCoverage::Mask(m)) => {
        // Scale each layer pixel by m.data()[y * m.width() + x] / 255,
        // and skip everything outside m.bounds().
        assert_eq!(m.data()[50 * 200 + 100], 255);
    }
}
```

**Record a procedure's paint and replay it.** An animation that redraws the same
mark on every frame (a chalk stroke revealed a little more each frame, a wash, a
clipped reveal) can draw it once and replay it after that.
`begin_paint_recording()` and `end_paint_recording()` keep every `fill`, `eofill`,
`rectfill`, `stroke` and `rectstroke` the program makes between them, with the
clips it sets around them, as a `PaintRecording`. `replay_paint(&recording)` paints
those marks again, on any later frame, under the clip in force then. The pixels are
exactly those of running the procedure again under that clip. The replay uses the
rasteriser the operators use, and it intersects the procedure's own clips onto the
current clip in the order the procedure set them. It does not run the procedure, so
a chalk stroke, 94% of whose cost is building its catch in PostScript, replays about
100 times faster (`notes/1738-paint-recording.md`). A recording is
the host's: it survives `restore`, new pages and later runs, and holds paths (plus the
coverage of each clip the procedure made), never the canvas.

A recording is exact only where the replay can reproduce the procedure, so the
rules are strict, and a refusal is never a wrong picture:

- `end_paint_recording` returns `PaintRecordError::Unrecordable(reason)` if the
  procedure painted anything but fills and strokes (text, Type 3 glyphs included, images, `kernelimage`,
  `shfill`, a pattern colour), reset or read the clip (`initclip`, `clippath`, a
  `cliprestore` or a `grestore` back past where the recording began, `setgstate` of an
  older gstate), changed the page device, opened a transparency group, ran
  `showpage`, or left the graphics state changed (wrap the procedure in `gsave` ...
  `grestore`). It painted normally all the same: run it again next time instead.
- `replay_paint` returns `PaintRecordError::Mismatch(what)` and paints nothing
  unless the graphics state matches the one the recording began under, except the
  clip. That covers the CTM, colour, alpha, blend mode, transfer function, line
  parameters, the current path (begin and replay after `newpath`), the page device,
  and the current font if the procedure read it (`charpath`, `stringwidth`): then the
  same font dictionary, so select it once rather than on every frame. Under `nulldevice` it paints nothing, as the procedure would.
- The host answers for the procedure painting the same marks each time: a recording
  cannot see that it read a clock or a frame number.

Each recorded mark is held to the memory limit before it is copied. A replay is
charged a step per mark plus the rasteriser's work, as the operators are, and it
looks at the limits and the interrupt flag before each mark. A host
normally gives programs the three calls as operators of its own:

```rust
use std::cell::RefCell;
use std::rc::Rc;
use pscat::host::PaintRecording;

let mut interp = pscat::Interp::with_page(200, 100).expect("valid page size");
let kept: Rc<RefCell<Option<PaintRecording>>> = Rc::default();
interp.register_operator("beginrec", |i| Ok(i.begin_paint_recording()?))?;
let k = kept.clone();
interp.register_operator("endrec", move |i| {
    *k.borrow_mut() = Some(i.end_paint_recording()?);
    Ok(())
})?;
let k = kept.clone();
interp.register_operator("replayrec", move |i| {
    let rec = k.borrow().clone().ok_or(pscat::PsError::Rangecheck)?;
    Ok(i.replay_paint(&rec)?)
})?;
// Frame 1 draws the stroke and records it; frame 2 reveals part of it.
interp.run_str("newpath beginrec gsave 4 setlinewidth 20 20 moveto 180 80 lineto stroke grestore endrec")?;
interp.run_str("gsave 0 0 100.5 100 rectclip newpath replayrec grestore")?;
```

**Files from memory.** `add_virtual_file(name, bytes)` serves a named source to
the program, so `(components/foo.ps) run`, `(components/foo.ps) (r) file`,
`readreals` and `status` work with no disk: for WebAssembly, a sandboxed
service, or an application with several library files of its own.

```rust
let mut interp = pscat::Interp::with_page(100, 100).expect("valid page size");
interp.add_virtual_file("components/dot.ps", b"/dot { 50 50 5 0 360 arc fill } def")?;
interp.run_str("(components/dot.ps) run dot")?;
```

The name is matched whole and exactly (a leading `./` is ignored), before the
search order: a registered name shadows a disk file and the embedded `lib/` copy
of the same name, which is how a host replaces a library. Every other name
resolves as it always did, so registering a file changes nothing else, and under
read roots an unregistered name outside them is still `invalidfileaccess`.
Virtual files are memory, not disk, so read roots do not gate them, **by
design**: only the host's own code can register a file, so a program can read
exactly the names the host registered and nothing it did not. A sandbox that
confines a program with read roots (`pscat-mcp`, `--allow-read`) stays closed:
registering `components/foo.ps` grants the program that one name and no disk
path. Only reading is served: `(name) (w) file`, `deletefile` and `renamefile`
do not see them. `filenameforall` lists them with the disk and embedded names
(`(components/*.ps) { == } 100 string filenameforall`), and every name it
yields opens, so it lists a virtual file even where read roots refuse the
directory on disk; a name that is also a disk or embedded file is listed once,
and the listing is charged to `--max-steps` like one of a directory. An error inside a file run this way names it,
in `ErrorDetails::file` and in a frame's `file` and `line`, as for a file on disk.

`bytes` is an owned `Vec<u8>` (moved in, never copied) or a borrowed slice
(copied once). Every check runs before the copy, so a refused registration
allocates nothing; a borrowed copy is also held to `--max-memory` and, from a
host operator, charged a step per KiB to the running program. A file is at most
`host::MAX_VIRTUAL_FILE_BYTES` (64 MiB, the bound for a `lib/` file on disk), a
name at most `MAX_VIRTUAL_NAME_BYTES` (4096), a store holds at most
`MAX_VIRTUAL_FILES` (4096) files and `MAX_VIRTUAL_TOTAL_BYTES` (512 MiB, the
bound for any one resource). The store counts what it keeps: each file's name
and its buffer's *capacity*, so `shrink_to_fit` a `Vec` that reserved more than
it holds. An empty name, a NUL, a `%` device name or a `..` component are
refused. A registration past a bound is `limitcheck` and changes nothing. Each
read copies the file into the program's file object and is charged as a read of
that size (a step per KiB, the memory cap checked before the copy), so a program
that loads a large file in a loop meets its limits; with no limits set it costs a
lookup.

**A raster under the transformation.** `draw_page(&page, Sampling)` paints a
`Page` the host holds through the current transformation, clip, `setalpha` and
`setblendmode`, as `image` does for samples a program supplied, so a layer a host
keeps (a motion layer, a rendered component) goes through pscat's own sampler
instead of the host's compositor. The page's pixel grid fills the user-space
unit square with its first row on top, the mapping of
`w h 8 [w 0 0 -h 0 h] image`; the host places it with the PostScript it
already has and scales it to size.

```rust
use pscat::{Interp, Page, host::Sampling};

let mut interp = Interp::with_page(200, 100).expect("valid page size");
let layer = Page::transparent(64, 64).expect("valid size"); // painted elsewhere
interp.run_str("gsave 100 50 translate 30 rotate 0.8 setalpha 80 80 scale -0.5 -0.5 translate")?;
interp.draw_page(&layer, Sampling::Bilinear)?;
interp.run_str("grestore")?;
```

`Sampling::Nearest` takes the pixel under each device pixel's centre (a 1:1
placement reproduces the raster exactly); `Bilinear` blends the four nearest
pixels, which suits a rotated or enlarged layer of soft art. The raster's edge is
anti-aliased either way, its own transparency composes with `setalpha` and the
blend mode, and the clip in force applies. `Page::from_premultiplied_rgba8`
takes premultiplied pixels.

It paints where the program paints: the layer while a transparency group is open
(so a host operator that places a raster inside `begingroup` ... `endgroup` is
composited at the group's alpha and blend mode, and a host reading the canvas
meanwhile still sees the page below), the tile inside a pattern's `PaintProc`
(in an uncoloured one, the raster's coverage in the pattern's colour; SVG
records that as a mask of its alpha and PDF as an image mask, one bit a pixel,
set where the alpha is at least half, since PDF allows no colour image there). A group is closed when a run ends, so draw into one from a host
operator, or between `step_n` slices. A call that has nothing to paint
(`nulldevice`, a singular or non-finite transformation, a footprint wholly off the
canvas) is `Ok` and changes nothing; a transformation so large that the corners
are 1e20 pixels away still covers the canvas it covers (that is decided in the
raster's own unit coordinates; where an edge crosses the canvas at such a scale,
the matrix's single precision decides where).

SVG and PDF output **embed the raster as an image** at its placement, with the
clip, alpha, blend mode and group, as they record `image`: a PNG in SVG, an RGB
image with a soft mask in PDF (no mask when no pixel is transparent). Recording
copies the pixels, so a raster over `host::MAX_EMBEDDED_RASTER_PIXELS` (16
million) is `limitcheck` while either recorder is on, with nothing painted or
recorded; PNG output paints the page in place and has no such limit. (Unlike
`swap_canvas`, whose raster the recorders never see.) A raster wholly off the page
is not embedded either.

Under `--bands` only the band's rows are filled (and charged).

The work is charged before anything is painted. From a host operator, a call
counts a step per 1024 device pixels its footprint reaches on the canvas (not
how far the transformation stretches it) plus a step per 1024 pixels recorded,
looks at the time and memory caps and the interrupt flag, and is refused whole
when one is passed: the canvas stays as it was. The time and memory caps and the
interrupt flag are looked at again between the heavy steps (the recorders' pixel
copies every million pixels, and strips of the fill), and the recorders are
written only after their copies are made, so a limit that fires part way leaves
the canvas and the output as they were. The PNG encode and the zlib compression
inside one SVG or PDF image are single calls, polled before and after, not within. Between runs only the memory cap
(for the recorders' copies) and the interrupt flag apply.

**Transparency groups.** While a program has a group open (`begingroup`, between
slices of `begin_source` and `step_n`, or inside a host operator) its marks go to a
layer, and what a host reads or exchanges is the page below that layer:
`canvas_premultiplied_rgba8`, `pages`, `page`, `into_last_page` and
`swap_canvas` all see the page without the layer's marks, and `swap_canvas` and
`set_transparent_background` replace the page the group will composite onto. A
run the host stops with its interrupt flag drops the open groups, as a time
limit does; a step limit composites what they painted. Either way the next run
starts on a whole page.

`open_group_count()` says how many groups are open on the page (by whatever route
a program opened them: `systemdict /begingroup get exec` too; closed by
`endgroup`, `erasepage`, `showpage`, `copypage`, a `restore` or the end of the
run, but not by a caught error, which leaves a group open as it leaves a
`gsave`), and `innermost_group_serial()` is a number for the innermost one,
`None` with none open. A serial is never reused by the interpreter, so equal
serials are the same group; a count alone cannot tell that a procedure closed
the group and opened another at the same depth. Above 0, `swap_canvas` exchanges
the page below the group's layer (except for a group opened under `nulldevice`,
which has no layer). Both answer for the page from anywhere: inside a pattern's
`PaintProc` they report the page's groups, not the `PaintProc`'s own, and the
`PaintProc`'s `endgroup` with none of its own open does not change them (with no
page group open, the count there is 0 and `swap_canvas` hands the page back).
They are reads: they are charged no steps, take no memory and draw nothing
differently. Their run time is not exempt from the time limit, though: it passes
on the same wall clock as the program's. The serial counter is checked, not
wrapped: after `u64::MAX` groups (out of reach in practice) every `begingroup` is
`limitcheck` and no serial is ever reused
(`notes/1494-open-group-query.md`, `notes/1502-open-group-serial-checked.md`).

```rust
let mut interp = pscat::Interp::with_page(100, 100).expect("valid page size");
interp.begin_source(b"<< >> begingroup 1 0 0 setrgbcolor 0 0 40 48 rectfill");
while interp.open_group_count() == 0 {
    interp.step_n(1)?;
}
let group = interp.innermost_group_serial(); // Some(1)
assert!(group.is_some()); // so `swap_canvas` now addresses the page below it
while interp.step_n(100)? {}
assert_eq!(interp.open_group_count(), 0); // the end of the run closed it
```

`gsave_depth()` is how many `gsave`s are open now (0 on a fresh interpreter), so a
host that runs a caller's procedure reads it before and after and takes the
difference. Do not assume the procedure balanced anything. The rules, each with its
condition (`d` is the depth read just before a `begingroup`):

- `save` adds no level; it records the depth it found. `restore` and `grestoreall`
  only truncate: the depth becomes the lower of what it is and that record, so a
  record left above the depth (a `save` made inside a group that then ended) is never
  raised to. `restore` closes every group opened since the `save`; `grestoreall` is
  stopped by one at its level instead.
- `grestore` stops (restores the state, pops nothing) at the innermost `save`'s record
  or a group's own level, whichever is higher, else at 0, so a difference can be
  negative.
- `begingroup` takes a level of its own: the depth is `d + 1` in the body and
  `d + 1 + k` after the body's `k` unmatched `gsave`s, and `d` after `endgroup`, so a
  body that left `gsave`s open loses them there. `erasepage`, `showpage`, `copypage`,
  the end of a run, an uncaught error, a limit and the interrupt flag land on `d` too.
  A `restore` of a `save` made before the group lands on that `save`'s record
  instead, which is lower than `d` when levels were opened between the two
  (`gsave save gsave << >> begingroup gsave restore`: `d` is 2, the depth after is 1).
- A `PaintProc` or a Type 3 `BuildChar` runs one level up and drops what it left open
  when it ends. An error that escapes one, even one an outer `stopped` catches,
  unwinds it and removes its levels, so the depth after the catch is the one before
  the fill or `show`. Today one that `grestore`s more than it `gsave`d pops its
  caller's levels (below a page group too), which the landing points above do not
  allow for.
- Any other caught error (`stopped`) does not unwind the levels `gsave`d since the
  `stopped`. Neither does the end of a run or an uncaught error: the next run starts
  from that depth (a group open at the end is closed).

A read, free against the limits (`notes/1497-gsave-depth.md`).

```rust
let mut interp = pscat::Interp::with_page(100, 100).expect("valid page size");
interp.run_str("gsave")?;
let before = interp.gsave_depth(); // 1
interp.begin_source(b"<< >> begingroup gsave gsave");
while interp.open_group_count() == 0 {
    interp.step_n(1)?;
}
interp.step_n(2)?; // the body's two `gsave`s ...
assert!(interp.gsave_depth() > before); // ... and the group's own level
while interp.step_n(100)? {}
assert_eq!(interp.gsave_depth(), before); // the group's end took them all
```

**Errors as data.** `error_details` gives the error's name, offending command,
line and file as fields, and a backtrace: the procedures that were running,
innermost first, each with the element that was running marked among its
neighbours.

```text
label:  10 20 moveto >>> show <<<
page:   gsave 42 >>> label <<< grestore
```

**Where a procedure is written.** Each frame also has `line` and `file`: the
line of the running element in the text it was written in, so an editor or an
agent can jump to it. `ErrorDetails::line` is where *execution* was (the line
that called the procedure); a frame's `line` is where the procedure *is*.

```rust
let mut interp = pscat::Interp::new();
interp.set_main_file_name(Some("scene.ps"));
interp.run_str("/label {\n  10 20 moveto\n  show\n} def")?;
interp.set_main_file_name(None);
let err = interp.run_str("1 label").unwrap_err();
let frame = &interp.error_details(&err).backtrace[0];
assert_eq!((frame.file.as_deref(), frame.line), (Some("scene.ps"), Some(3)));
# Ok::<(), pscat::PsError>(())
```

A `run` file's frames name the file as `run` was given it. The main program's
frames are named only if the host did so while the procedure was read, with
`set_main_file_name`, because every `run_str` is a text whose line 1 is its
own. A host that loads a prelude with one `run_str` and runs frames with
others therefore names the load, then clears the name: set it before the
load and reset it with `set_main_file_name(None)` after, since it stays set
across runs. A procedure read by an earlier *unnamed* program has `line: None`
(its line 3 is not the next program's line 3), and so does one made at run
time (`array`, `copy`, `astore`), read from an executable string, `token` or
`eexec`, or beyond the table's cap of a few million entries; the frame still
has its name and excerpt. `bind`, `cvx`, `cvlit` and `getinterval` keep the
line (they change the procedure in place or look at it); an element written
into a procedure with `put` keeps the line of the token it replaced, and one
written into with `copy`, `astore` or `putinterval` has none.

The table that holds this costs about 43 bytes per procedure plus 8 for each
further line it spans, nothing while the program runs, and under 2% of the time
to load the artkit and paintkit libraries (`notes/1405-source-positions.md` has
the figures). An entry of a freed procedure is dropped at the next sweep (when the
table has quadrupled, or a program runs out of names), and the unnamed main
program's go when the next program begins.

**Text in the wrong font mode.** `(aπb) show` in Helvetica reads the two bytes
of `π` as two characters and draws a stray accent. That is correct PostScript,
so it runs without an error; a font with `/PSCatUnicode true` reads the string
as UTF-8 (see [Fonts](fonts.md)). `pscat --lint` reports it as
`[utf8-in-byte-font]`, and a host that builds its own `Interp` turns the same
check on with `set_utf8_text_check(true)` and reads what it found with
`utf8_text_findings()`, a `host::Utf8TextReport` of one `Utf8TextFinding` per
font: the font's name, the characters (as `char`s), the `line` and `file`, and
`no_glyph`, true for a Type 3 font that has no glyph at the text's bytes (a
pixel face such as `/Phosphor` shown `café`, #1556) and false for an outline
face that reads them as Latin-1.
It is the check psanim's `check` uses.

```rust
let mut interp = pscat::Interp::with_page(100, 100).expect("valid page size");
interp.set_utf8_text_check(true);
interp.set_main_file_name(Some("scene.ps"));
interp.run_str("/Helvetica findfont 12 scalefont setfont 5 40 moveto\n(aπb) show")?;
let report = interp.utf8_text_findings();
let finding = &report.fonts[0];
assert_eq!(finding.font, "Helvetica");
assert_eq!(finding.characters, ['π']);
assert_eq!((finding.file.as_deref(), finding.line), (Some("scene.ps"), Some(2)));
```

It is off by default and costs a show one extra branch while off; turning it on
never changes what a program draws, leaves on its stacks or how many steps it
takes. `line` and `file` are where execution was, as for `ErrorDetails::line`:
the line of the most recent token scanned, which for a show inside a procedure
is the line that called it. The file is a `run` file's name or, for a line of
the main program, the name given to `set_main_file_name`. The findings belong
to the program that ran last (starting the next one forgets them, so read them
after each run, one that returned an error too), and are bounded:
`MAX_UTF8_TEXT_FONTS` fonts (more are counted in `more_fonts`),
`MAX_UTF8_TEXT_CHARS` characters each and a font name of at most
`MAX_UTF8_TEXT_NAME_BYTES`. The check is deliberately narrow (a string that is
wholly well-formed UTF-8 in an outline face with no `/PSCatUnicode`, and no
custom `Encoding`; `kshow` and strings over 4096 bytes are not examined), so a
clean report is not a proof. Like the rest of the crate API it is
[Experimental](../STABILITY.md#experimental): it can change in any release.

**Stopping a program.** `set_interrupt` takes an `Arc<AtomicBool>`; raising it
from another thread makes `run_str` return `PsError::Interrupted` at its next
look: before the program starts, every few thousand steps, and inside any host
operator that calls `check_limits`. A program that has already run its last
object is not stopped: the run succeeds, and the flag, which stays up until you
lower it, stops the next run before it starts. A program cannot catch it, nor
an `Interrupted` a host operator returns.

**After a panic.** A panic is a bug in pscat or in a host operator. Inside
`run_str`, `run_source`, `begin_source` or `step_n` it does not unwind into
your application: the call returns `PsError::Panicked` with the message, and
that interpreter is poisoned (`poisoned()` says so). Every later run on it
returns the same error, and its accessors are memory-safe but read whatever
the panic left (possibly half-updated, and not themselves contained), so drop
it and make a new one. Other interpreters, on the same thread or not,
keep working: the name table they share cannot be left half-updated, and
pscat's process-wide locks recover from a panic. This needs a build that
unwinds (`panic = "abort"` still ends the process), the panic hook still
prints the message, and calls that run no PostScript (the constructors,
`pages`, `swap_canvas`, the SVG and PDF writers) are not covered. The `host`
module's "Panics" section has the details.

**Many pictures from one program.** These compose with PostScript's own
`save` and `restore` into a frame loop. Run the program's setup once, take a
`save`, then for each picture restore to it, erase, and call the drawing
procedure. Every picture then starts from the same memory, so picture 300 is
the same pixels whether or not pictures 0 to 299 were drawn first, and each
costs only its own drawing: the interpreter and its libraries are not loaded
again.

```rust
use pscat::host::Value;

let mut interp = pscat::Interp::with_page(64, 64).expect("valid page size");
interp.run_str("/n 0 def /draw { /n n 1 add def 10 10 44 44 rectfill } def save")?;
let mut checkpoint: Value = interp.pop_value()?;
for _ in 0..3 {
    interp.push_value(&checkpoint)?;
    interp.run_str("restore save")?;        // a save object is spent by its restore
    checkpoint = interp.pop_value()?;
    interp.run_str("erasepage initgraphics draw")?;
    let _pixels: &[u8] = interp.canvas_premultiplied_rgba8();
}
// `draw` counted to 1 each time, never to 3: each run began from the checkpoint.
assert_eq!(interp.lookup("n").and_then(|v| v.as_i64()), Some(1));
```

**Checkpoints the limits cannot cut short.** Run as PostScript, `restore save`
is part of the program: it is held to the step and time limits and the interrupt
flag, and `restore` is looked up by name, so a program that defined its own in
userdict replaces it. A host that keeps checkpoints under a per-frame budget
uses `host_save()`, `host_restore(&save)`, `clear_dict_stack()` and
`grestore_all()` instead (#1736).
They charge no steps, read neither the clock nor the flag, look up no name, and
leave the memory limits' count where it is (`set_limits` would start it again).
So the checkpoint is kept even when the frame before ran out of time or was
interrupted:

```rust
use pscat::host::Value;
use pscat::{Limits, PsError};

let mut interp = pscat::Interp::with_page(64, 64).expect("valid page size");
interp.run_str("/n 0 def /draw { /n n 1 add def 10 10 44 44 rectfill } def")?;
let mut checkpoint: Value = interp.host_save()?;
interp.set_limits(Limits::none().with_max_steps(100_000))?; // a frame's budget
for frame in 0..3 {
    interp.clear_dict_stack();                // what `cleardictstack` does
    interp.host_restore(&checkpoint)?;        // spends the save
    checkpoint = interp.host_save()?;         // so take the next one
    let body = if frame == 1 { "draw { } loop" } else { "erasepage initgraphics draw" };
    match interp.run_str(body) {
        Ok(()) | Err(PsError::StepsExceeded) => {} // a runaway frame stops here
        Err(e) => return Err(e.into()),
    }
}
assert_eq!(interp.lookup("n").and_then(|v| v.as_i64()), Some(1));
```

`host_restore` fails, changing nothing, with `typecheck` for a value that is not
a save, `invalidaccess` for another interpreter's save, and `invalidrestore` for
one already spent (restored, or discarded by the restore of an older save): an
error, never a panic. It can also fail with `limitexceeded (memory)` when the
page device in force at the save cannot be brought back within the memory limit;
the restore has happened then, and the save is spent.

**Thinning old checkpoints.** A host that keeps a ring of checkpoints, each a
save nested in the one before, drops the oldest with `host_release(&save)`
(#1762). The save level merges into the one below without restoring: every
change made since is kept, and the interpreter is as it would be had that save
never been taken, so the saves on either side still restore exactly what they
did. The memory the released level kept for a rollback is freed, and changes to
arrays and dictionaries made after the innermost save are never copied in the
first place, so a stateful program that runs for hours under live saves stays
at a steady size.

```rust
use std::collections::VecDeque;
use pscat::host::Value;

let mut interp = pscat::Interp::new();
interp.run_str("/n 0 def /tick { /n n 1 add def } def")?;
let mut ring: VecDeque<Value> = VecDeque::new();
for _ in 0..100 {
    interp.run_str("tick")?;
    ring.push_back(interp.host_save()?);
    if ring.len() > 4 {
        let oldest = ring.pop_front().expect("ring");
        interp.host_release(&oldest)?;
    }
}
interp.run_str("vmstatus pop pop")?;
assert_eq!(interp.pop_int()?, 4);
# Ok::<(), pscat::PsError>(())
```

A released save is spent like a restored one: releasing or restoring it again
is `invalidrestore`.

## Supported builds

| Build | Command | What you get |
|---|---|---|
| CLI, full | `cargo install pscat` | `pscat` with the live window, and `pscat-mcp` |
| CLI, headless | `cargo install pscat --no-default-features` | everything except the window modes, which print an error |
| Library | `pscat = { version = "0.6", default-features = false }` | no `winit`/`softbuffer` in your dependency graph |
| Browser | `scripts/build_wasm.sh` | the wasm32 module ([pscat in the browser](browser.md)) |
| C library | `scripts/capi_smoke.sh` (the `capi` feature) | `libpscat.a` and `include/pscat.h`, interpreters by handle ([pscat from C](c-api.md)) |

CI builds and tests the first three on Linux, macOS and Windows against the
packaged crate (`scripts/check_package.sh`). The minimum supported Rust
version is the `rust-version` in `Cargo.toml` (1.88).

## Stability

The supported API is what docs.rs shows: `Interp`, `Page`, `PsError`,
`Limits`, `syntax::check_syntax`, and the `host`, `sheet`, `chalkboard`,
`handwriting` and `catalog` modules. The crate has other public modules that the binaries, the browser
build and the
test suite use; they are hidden from the documentation and can change in any
release.

Before 1.0, a minor release (0.6 to 0.7) may change the supported API and a
patch release (0.6.0 to 0.6.1) does not. New `PsError` variants can arrive in
any minor release (the enum is `#[non_exhaustive]`). Rendering output can
change between releases as the interpreter gets closer to Ghostscript; pin an
exact version if you compare images byte for byte.

Pull requests run `cargo-semver-checks` against their base commit and report
API changes in the CI job summary, so the release notes know which releases
need the minor bump.
