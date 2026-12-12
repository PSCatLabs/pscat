# Functional PostScript

`lib/functional.ps` adds `map`, `filter`, `fold` and friends to PostScript,
so a picture can be written as data in, marks out: build a list of records,
keep the ones you want, draw each one. `lib/aspect.ps` wraps a procedure
with code that runs before, after or around it, which is handy for counting
how many marks a piece drew or tracing where it spent its time.

Both are plain PostScript with no dependencies. They are compiled into
`pscat` (0.7.0 and later), so `(lib/functional.ps) run` works from the
command line, from `pscat-mcp` and in the browser build, with no checkout.
They also run in Ghostscript.

```postscript
(lib/functional.ps) run
[1 2 3] {dup mul} fp-map ==            % [1 4 9]
[1 2 3 4] {2 mod 0 eq} fp-filter ==    % [2 4]
[1 2 3] 0 {add} fp-fold ==             % 6
```

![Chromatic Bloom: thirteen flowers on long stems over a dark ground, drawn by a program that maps, filters and folds a list of flower records](../functional-postscript/assets/ultraviolet.png)

*Chromatic Bloom* (`examples/functional/poster.ps`) is 19 lines of driver:
25 candidate sites are mapped to flower records, filtered to the 13 that
fit, folded into a checksum, and drawn by one composed stem-then-blossom
procedure. `examples/functional/imperative.ps` draws the same pixels with
ordinary loops, for comparison.

## Loading

```postscript
(lib/functional.ps) run    % fp- procedures
(lib/aspect.ps) run        % aop- procedures; load functional.ps first
```

## Working with arrays

Collections are literal arrays, `[...]`. Callbacks are procedures, `{...}`.
Stack effects below put the top of the stack on the right.

| Call | Result | Callback |
|---|---|---|
| `array q fp-map` | a new array, one result per element | `( x -- y )` |
| `array q fp-filter` | a new array of the elements q accepted, in order | `( x -- bool )` |
| `array init q fp-fold` | the left fold, starting from `init` | `( acc x -- acc )` |
| `array q fp-each` | nothing; q runs once per element, for drawing or printing | `( x -- )` |

An empty array gives an empty result (or `init`, for a fold) without calling
q. `fp-fold` always takes an explicit starting value.

Helpers for building and ordering the data (contracts in
[API](../functional-postscript/API.md)):

| Call | Result | Callback |
|---|---|---|
| `array q fp-map-indexed` | like `fp-map`, with the zero-based index above each element | `( x i -- y )` |
| `n fp-range` | the array `[0 1 ... n-1]` | |
| `a b fp-zip` | an array of `[x y]` pairs; the lengths must match | |
| `a b q fp-map2` | `fp-zip`, then map | `( x y -- z )` |
| `array key fp-sort-by`, `array fp-sort` | a stable sorted copy; keys all numbers or all strings | key `( x -- number/string )` |
| `key fp-field` | a getter procedure `( container -- value )` | |

```postscript
(lib/functional.ps) run
5 fp-range {dup mul} fp-map ==                     % [0 1 4 9 16]
[3 1 2] fp-sort ==                                 % [1 2 3]
[<< /r 2 >> << /r 5 >>] /r fp-field fp-map ==      % [2 5]
```

The callback runs in your own dictionary, with nothing of the library's on
either stack, so a `def` inside it lands where it would in a plain loop and
it can read values you left below its input. The library checks the stack
depth after every call and stops with a named error if the callback left
too many or too few values.

## Building procedures

| Call | Result |
|---|---|
| `p q fp-compose` | a procedure that runs p, then q |
| `value q fp-curry` | a procedure that pushes `value`, then runs q |
| `value q fp-dip` | runs q with `value` set aside, then puts `value` back |
| `value q fp-keep` | runs q on `value`, then pushes `value` again, so one record can feed several drawing steps |

`fp-curry` is how a callback gets its settings: capture a palette, a size or
a counter once, and pass the result to `fp-each`. The captured value is
pushed as data, even when it is a name or a procedure.

```postscript
(lib/functional.ps) run
[1 2 3] 10 {add} fp-curry fp-map ==         % [11 12 13]
3 {1 add} {2 mul} fp-compose exec ==        % 8: (3 + 1) * 2
```

`fp-compose` and `fp-curry` return a new procedure; call it with `exec`, or
store it with `def` and call it by name. `fp-dip` runs at once. To pass a procedure you have already
defined, use `/name load`: a bare `name` runs it.

## A worked example

Twelve dots as `[x y r]` records, the large ones picked out by a filter, the
total area by a fold, and a curried `dot` for each colour. The counter from
`aop-count` (next section) confirms how many dots were drawn.

```postscript
(lib/functional.ps) run
(lib/aspect.ps) run
/dots [0 1 11 {} for] {        % i -- [x y r]
  dup 30 mul 25 add exch
  dup 37 mul 7 mod 15 mul 40 add exch
  3 mod 4 mul 6 add
  3 array astore
} fp-map def
/big dots {2 get 10 gt} fp-filter def
/area dots 0 {2 get dup mul 3.1416 mul add} fp-fold def
/dot {                         % [x y r] rgb --
  gsave aload pop setrgbcolor
  aload pop newpath 0 360 arc fill
  grestore
} def
/marks << /Calls 0 >> def
/teal [0.1 0.5 0.55] /dot load fp-curry marks aop-count def
dots /teal load fp-each
big [0.9 0.4 0.2] /dot load fp-curry fp-each
(dots drawn: ) print marks /Calls get =     % 12
(total area: ) print area cvi =             % 4172
showpage
```

Run it with `pscat --page 380x160 --png dots.png dots.ps`.

## Wrapping procedures

Each of these takes a procedure and returns a new one; nothing is redefined
behind your back. To change what a name does, `def` the result yourself.

| Call | The new procedure |
|---|---|
| `target advice aop-before` | runs advice, then target |
| `target advice aop-after` | runs target, then advice (only if target returned normally) |
| `target advice aop-around` | runs advice with target pushed as data; advice calls it with `exec`, or skips it |
| `target counter aop-count` | adds 1 to `counter`'s `/Calls` entry, then runs target |
| `target (label) aop-trace` | prints `enter label`, runs target, prints `leave label` |

`/name {decorator} aop-wrap-def` runs the decorator on the current meaning of
`name` and defines the result back as `name` in the current dictionary, like
`def`; operators are wrapped as `{op}` first.

```postscript
(lib/functional.ps) run
(lib/aspect.ps) run
/calls << /Calls 0 >> def
/double {2 mul} calls aop-count (double) aop-trace def
3 double ==                          % enter double, leave double, 6
calls /Calls get ==                  % 1
4 {2 mul} {exec 1 add} aop-around exec ==   % 9
```

Advice shares the target's stack and graphics state, so before and after
advice should leave both as it found them. There is no "finally": if the
target fails, after-advice does not run, though the counter has already
counted the attempt. For timing, use `pscat --profile`.

## Rules worth knowing

- **Captures are not closures.** `fp-curry` captures one value. Names
  inside your procedures are still looked up when they run, as everywhere in
  PostScript.
- **Arrays are copied one level deep.** A traversal works on a copy of the
  input's slots, so editing the input array mid-loop changes nothing; nested
  arrays and dictionaries are shared, as usual.
- **No `exit` out of a traversal.** It stops with
  `fp-callback-exit-not-supported`; select with `fp-filter` first. `stop`
  passes through to your `stopped`, and a loop inside a callback can `exit`
  normally.
- **Keep graphics balanced.** A drawing callback should do its own
  `gsave` ... `grestore`, and `newpath` if it must not paint a path left over
  from before.
- **Plain loops are fine.** For a fixed handful of petals or a hot inner
  loop, `for` and `repeat` are shorter and faster: each library call checks
  its inputs and copies the array.

## Errors

Bad input stops with `undefined` and a name that says what went wrong, the
same convention as the other pscat libraries:

| Name | Usual cause |
|---|---|
| `fp-literal-array-required` | a procedure `{1 2 3}` passed where an array `[1 2 3]` belongs |
| `fp-quotation-required` | an array, name or operator passed where a procedure belongs; wrap an operator as `{add}` |
| `fp-callback-stack-effect` | the callback left too many or too few values |
| `fp-predicate-must-return-boolean` | a filter callback returned a number; compare it, e.g. `0 gt` |
| `aop-counter-...` | the counter is not a dictionary with a non-negative integer `/Calls` |

`pscat --pstack-on-error` shows the stack at the failure.

## Bending shapes

`lib/warp.ps`, loaded after the two libraries above, reads a path back as
data and moves every point, which bends shapes that PostScript's own affine
transforms cannot (lens, swirl, ripple, polar, perspective). `wp-run` runs
an unmodified program with its fills, strokes and text (every show operator
pscat has) drawn through a warp:
`(gallery/golden_bloom.ps) 350 350 300 0.4 wp-lens 3 wp-run`. The gallery's
*Programs about programs* pieces use it, and
[WARP.md](../functional-postscript/WARP.md) has the warps, the path
transforms and the limits.

## Font functors

`lib/fontkit.ps`, loaded after `lib/functional.ps`, has **font functors**:
procedures that take a font and a settings dictionary and return a new font.
The result is an ordinary Type 3 font, so `show`, `stringwidth`, `kshow`,
`ashow` and `widthshow` all work with it, and it can go into the next
functor.

```postscript
(lib/functional.ps) run
(lib/fontkit.ps) run
/Times-Roman findfont << /Metal /Silver /Inflation 0.8 /Seams true >> ff-balloon
/Times-Balloon exch definefont pop
/Times-Balloon findfont 120 scalefont setfont
40 300 moveto 24 0 (HELLO) ashow
```

![Silver foil balloons spelling HELLO, made from Times-Roman](../../gallery/renders/balloon_hello.png)

A pipeline is an array of `[params /functor]` stages folded over a base font
with `fp-fold`:

```postscript
(lib/functional.ps) run
(lib/fontkit.ps) run
/Times-Roman findfont [
  [ << /Amount 0.15 >>      /ff-distress ]
  [ << /Metal /Gold >>      /ff-balloon  ]
  [ << /Offset [90 -90] >>  /ff-shadow   ]
] ff-pipe /GoldenTimes exch definefont pop
/GoldenTimes findfont 90 scalefont setfont 40 200 moveto (Gold) show
```

![One line per font functor](../functional-postscript/fontkit_specimen.png)

| Functor | Settings (defaults) | Does |
|---|---|---|
| `ff-geom-only` | none | fills the (transformed) outline in the current colour |
| `ff-balloon` | `/Metal /Silver /Reflectivity 0.8 /Inflation 0.7 /Seams true /Shadow true` | metallic foil balloon: `ff-material` then `ff-inflate` |
| `ff-inflate` | `/Inflation 0.7 /Light [-0.55 0.83] /Seams true /Shadow true` | puffs the letters up and shades them by depth with the font's material |
| `ff-material` | `/Metal /Silver` (`/Gold /Chrome /Rose /Copper`) `/Reflectivity 0.8` | polished metal with mirror-like reflection bands |
| `ff-outline` | `/Width 30 /Inline false /Gap 30 /InlineColor [1 1 1]` | stroked outline, or a filled letter with an inline |
| `ff-shadow` | `/Offset [40 -40] /Color [0.35 0.35 0.35] /Blur 0` | drop shadow under the font's own paint |
| `ff-extrude` | `/Depth 80 /Angle -45 /Side [0.25 0.20 0.16]` | 3-D block letters |
| `ff-distress` | `/Amount 0.15 /Seed 1` | worn print: speckle and scratch holes |
| `ff-inkbleed` | `/Amount 0.5 /Seed 1` | ink spreading into paper |
| `ff-warp` | `/Mode /wave` (`/arc /bulge /shear`) `/Amount 0.3` | bends each glyph's outline |
| `ff-handwritten` | `/Jitter 0.4 /Seed 1` | seeded wobble, sloppy but legible |
| `ff-typewriter` | `/Ink 0.8 /Wear 0.4 /Seed 1` | uneven strikes, ink fill-in, dry-ribbon speckle |
| `ff-carved` | `/Material /stone` (`/wood /metal`) `/Depth 80 /Seed 1` | engraved V-cut over a grain |
| `ff-glass` | `/Tint [0.55 0.78 0.92] /Opacity 0.35` | translucent tint, highlights, caustic, rim |
| `ff-watercolor` | `/Alpha 0.35 /Wet 25 /Layers 3 /Bloom 0.6 /Grain 0.3 /Seed 1` | paintkit's `pkwash`; load artkit and paintkit first |
| `ff-embroidered` | `/StitchLength 40 /Thread null /Seed 1` | satin-stitch fill and a running stitch |
| `ff-animate` | `/Time 0 /Stages []` | a pipeline whose settings may be `{ t -- params }` procedures |

Lengths are in thousandths of an em at any point size. `--capabilities`
lists every setting with its unit.

**The composition rule.** `charpath` cannot recover what an earlier Type 3
glyph painted, so a derived font never paints from a painted glyph. It
keeps the original outline font (`/FFBase`), a list of geometry stages that
run on the outline (`/FFGeom`: warp, handwritten), and one paint procedure
(`/FFPaint`), itself a core paint (`/FFCore`) inside a list of wrappers
(`/FFWraps`). Geometry functors add a stage; paint functors replace the
core paint; wrapper functors (shadow, extrude, distress, ink bleed) add a
wrapper around it, which stays when a later functor replaces the core. So
stages compose in any order: `[distress][balloon][shadow]` is a worn,
shadowed balloon, and `ff-material` and `ff-inflate` give the same font in
either order. Two paint functors in one pipe keep only the later one, and
`ff-geom-only` drops the paint and the wrappers.

**Metrics and spacing.** Every glyph advances by the base glyph's width, so
`stringwidth` is the base font's. Effects that paint outside the outline
(inflation, shadow, extrusion) overlap the next letter at the base spacing:
add room with `ashow` (`24 0 (HELLO) ashow`) or place letters one by one, as
`gallery/balloon_hello.ps` does. A glyph paints in string order, so what it
paints to its left can cover the letter before it.

**Seeds.** Random functors seed from their `/Seed` and the character code,
so a repeated letter repeats and the same seed gives the same pixels.
`/Vary true` on a functor adds a per-font glyph counter, so repeated letters
differ; `stringwidth` advances it too, so run `ff-reset` (`font ff-reset`)
before a show that must look the same however often the text was measured.
The caller's `rand` stream is restored after every glyph.

**Writing a functor.** `ff-derive` (`base params geom paint -- font`) is the
primitive; `ff-geom` and `ff-paint` read a font's stages and paint. Paint
procedures run inside `gsave` with the glyph's outline as the current path,
in glyph space (1000 units per em); `ff-glyphpath` remakes the outline
(after a `translate`, for a shifted copy), `ff-seed` seeds `rand` for the
glyph and `ff-pathmap` bends the current path point by point. A geometry
functor passes its input's `ff-paint` on unchanged, and then its font keeps
the input's wrappers (shadow, distress) for later stages; a functor with a
paint of its own, like the one below, replaces them.

```postscript
(lib/functional.ps) run
(lib/fontkit.ps) run
% a two-tone paint: a pale copy down and right, the letter on top
/ff-twotone { % font params -- font
  1 index ff-geom
  { gsave 25 -25 translate 0.8 0.6 0.2 setrgbcolor ff-glyphpath fill grestore
    0.3 0.1 0.4 setrgbcolor ff-glyphpath fill }
  ff-derive
} def
/Helvetica-Bold findfont << >> ff-twotone /TwoTone exch definefont pop
/TwoTone findfont 72 scalefont setfont 30 60 moveto (Two tone) show
```

**For animation**, call `ff-animate` once per frame with that frame's
`/Time` and `definefont` the result under the same name:

```postscript
(lib/functional.ps) run
(lib/fontkit.ps) run
0 1 3 { 3 div /t exch def
  /Times-Roman findfont << /Time t /Stages [
      [ { 0.6 mul << /Mode /wave /Amount 5 -1 roll >> } /ff-warp ]
      [ << /Offset [30 -30] >> /ff-shadow ] ] >> ff-animate
  /Frame exch definefont pop
  1 setgray clippath fill 0.4 0.1 0.5 setrgbcolor
  /Frame findfont 80 scalefont setfont 30 60 moveto (Wave) show
  showpage
} for
```

The base is used at its own design size: a `scalefont` or `makefont`
applied to the base before the functor (an oblique slant, condensing) is
dropped, so slant or condense the derived font instead
(`/Slanted findfont [1 0 0.25 1 0 0] makefont`).

Limits: the base must be an outline font (Type 1, TrueType or OpenType; a
Type 3 face such as HandScript raises `ff-base-must-be-an-outline-font` and
names the face on stderr); text is single-byte; `charpath` on a derived
font gives no outline, as for every Type 3 font; and `stringwidth` runs the
glyph procedures, so measuring a balloon line costs about as much as
drawing it. Performance per functor is in `notes/1773-font-functors.md`;
`ff-balloon`, `ff-inflate` and `ff-watercolor` are the slow ones.

## Further reading

The library was built as an experiment, and its design notes are kept in
[`docs/functional-postscript/`](../functional-postscript/README.md): the full
API contracts, the implementation, the concert-poster and typography
studies, test evidence and the engine friction found along the way.
