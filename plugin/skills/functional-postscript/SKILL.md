---
name: functional-postscript
description: Write pscat PostScript in a data-in, marks-out style with lib/functional.ps (fp-map, fp-filter, fp-fold, fp-each, fp-compose, fp-curry, fp-dip) and wrap procedures with lib/aspect.ps (aop-before, aop-after, aop-around, aop-count, aop-trace). Use when a piece is built from a list of records, or when you want to count or trace calls to a drawing procedure. Plain rendering uses the pscat skill; art libraries use psart.
---
<!-- Contributors: tests/skill_blocks.rs runs every postscript code fence under plugin/skills on a bare install and fails on any error. A fragment that cannot run alone is fenced as "postscript partial". -->

# Functional PostScript

Both libraries are compiled into `pscat` 0.7.0 and later; load them with
`(lib/functional.ps) run` and then, if you need wrappers,
`(lib/aspect.ps) run`. The guide is `docs/guides/functional.md`.

## The calls

Collections are literal arrays `[...]`; callbacks are procedures `{...}`.

| Call | Gives | Callback |
|---|---|---|
| `array q fp-map` | new array | `( x -- y )` |
| `array q fp-filter` | new array of accepted elements | `( x -- bool )` |
| `array init q fp-fold` | left fold | `( acc x -- acc )` |
| `array q fp-each` | nothing; for drawing | `( x -- )` |
| `p q fp-compose` | procedure: p then q | |
| `value q fp-curry` | procedure: push value, run q | |
| `value q fp-dip` | runs q under value, restores value | |
| `target advice aop-before` / `aop-after` | procedure with advice before / after | |
| `target advice aop-around` | advice gets target as data, `exec` runs it | |
| `target counter aop-count` | bumps `counter /Calls`, runs target | |
| `target (label) aop-trace` | prints `enter label` / `leave label` | |
| `value q fp-keep` | runs q on value, then pushes value again | `( x -- ... )` |
| `array q fp-map-indexed` | new array | `( x i -- y )` |
| `n fp-range` | `[0 ... n-1]` | |
| `a b fp-zip` | array of `[x y]` pairs; equal lengths | |
| `a b q fp-map2` | new array | `( x y -- z )` |
| `array key fp-sort-by` / `array fp-sort` | stable sorted copy | key `( x -- number/string )` |
| `key fp-field` | getter procedure `( dict -- value )` | |
| `/name {decorator} aop-wrap-def` | re-points `name` in the current dictionary | |

## The pattern

Make records, select, then draw each with a curried mark. Count the marks to
check the piece drew what you meant.

```postscript
(lib/functional.ps) run
(lib/aspect.ps) run
/dot {                                % [x y r] rgb --
  gsave aload pop setrgbcolor aload pop newpath 0 360 arc fill grestore
} def
/recs [0 1 5 {} for] {dup 15 mul 12 add exch 3 mod 2 mul 4 add 50 exch 3 array astore} fp-map def
/n << /Calls 0 >> def
/mark [0.8 0.3 0.2] /dot load fp-curry n aop-count def
recs {2 get 5 gt} fp-filter /mark load fp-each
n /Calls get ==                       % 4
showpage
```

## Mistakes to avoid

- Pass a named procedure as `/name load`; a bare `name` runs it.
- `{1 2 3}` is not a collection (`fp-literal-array-required`); an array or
  an operator is not a callback (`fp-quotation-required`): write `{add}`,
  not `/add load`.
- The callback must leave exactly its result: `fp-callback-stack-effect`
  means one too many or too few. Filters must return a boolean (`0 gt`, not
  a number).
- Do not `exit` out of `fp-each`; filter first. `stop` passes through.
- Curry captures a value, not a scope; names still resolve when run.
- Drawing callbacks own their `gsave` ... `grestore`.
- `aop-after` runs only on normal return; there is no finally.
- For a few fixed petals or a hot inner loop, a plain `for` is clearer and
  faster.
- Make records dictionaries with named fields (`/key fp-field` reads one), not
  positional arrays. A mark that consumes a record in several steps keeps it:
  `{/stem load fp-keep blossom}`.

Errors are `undefined` with the guard name; `--pstack-on-error` shows the
stack.

## Bending shapes (lib/warp.ps)

To bend shapes (lens, swirl, ripple, polar, perspective), or to run an
unmodified program so everything it paints is warped, load
`(lib/warp.ps) run` after both libraries: `(file.ps) warp step wp-run`.
Warps are `( x y -- x' y' )` quotations and compose with `fp-compose`. Inside a
decorated scope, operator names refer to the decorated versions, so a decorator
that needs the real operator must capture it with `bind` or
`systemdict /name get`. Details: `docs/functional-postscript/WARP.md`.

## Font functors (lib/fontkit.ps)

A font functor takes a font and a settings dict and returns a new Type 3
font that works with `show`, `stringwidth`, `kshow` and `ashow`, and feeds
the next functor. Load `(lib/fontkit.ps) run` after `lib/functional.ps`.

```postscript
(lib/functional.ps) run
(lib/fontkit.ps) run
/Times-Roman findfont << /Metal /Silver /Inflation 0.8 >> ff-balloon
/Times-Balloon exch definefont pop
/Times-Balloon findfont 100 scalefont setfont
30 120 moveto 20 0 (HELLO) ashow
/Times-Roman findfont [ [ << /Amount 0.15 >> /ff-distress ]
                        [ << /Offset [30 -30] >> /ff-shadow ] ] ff-pipe
/Worn exch definefont pop
/Worn findfont 48 scalefont setfont 30 40 moveto (Worn and shaded) show
showpage
```

Functors: `ff-balloon` (`ff-material` + `ff-inflate`; `/Metal /Silver /Gold
/Chrome /Rose /Copper`), `ff-outline`, `ff-shadow`, `ff-extrude`,
`ff-distress`, `ff-inkbleed`, `ff-warp` (`/arc /wave /bulge /shear`),
`ff-handwritten`, `ff-typewriter`, `ff-carved` (`/stone /wood /metal`),
`ff-glass`, `ff-watercolor` (load artkit and paintkit first),
`ff-embroidered`, `ff-geom-only`, and `ff-animate` (settings may be
`{ t -- params }` procedures of `/Time`). `ff-pipe` folds
`[[params /functor] ...]` over a font.

- Lengths are 1/1000 em at any size. Widths stay the base font's, so add
  spacing (`ashow`) for effects that grow the letter (balloon, shadow,
  extrude).
- Stages compose in any order: geometry stages (warp, handwritten) bend the
  outline, a paint functor replaces the core paint, and wrappers (shadow,
  extrude, distress, ink bleed) stay around whatever paint comes later.
- A `makefont` on the base is dropped; apply it to the derived font.
- The base must be an outline font: a Type 3 face (HandScript) raises
  `ff-base-must-be-an-outline-font`.
- Same `/Seed`, same pixels; `/Vary true` varies repeated letters
  (`font ff-reset` restarts it).
- Your own functor: `font params geom paint ff-derive`; the paint runs with
  the glyph outline as the current path, and `ff-glyphpath` remakes it.

Guide: [Font functors](https://github.com/PSCatLabs/pscat/blob/main/docs/guides/functional.md#font-functors).
