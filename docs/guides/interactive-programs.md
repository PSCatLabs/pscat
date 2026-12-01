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
procedure reports `Line: 1` first, the line of the one-word program that runs
it, and the real line in the backtrace below it. On the command line, setup,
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

## What comes next

Two planned pieces use this convention: a handle-based C interface that
drives an interpreter from C, Swift, JavaScript or Python (#1562), and hit
regions, which tell a host which named shape a point landed on (#1565). Neither
is in pscat yet; the design note
([`notes/1564-redraw-convention.md`](../../notes/1564-redraw-convention.md)) says how
they would build on it. A WebAssembly build does not export `redraw` yet.

psanim runs its movies by time and signals, not by this convention; a widget
written against pscat alone, with no timeline, uses `redraw` directly.
