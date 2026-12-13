## oop 3d: font functors as classes (issue #1787, 2026-12-13)

`examples/oop_fontkit.ps` rewrites the effects of `lib/fontkit.ps` (#1773) as
classes on `lib/oop.ps` (#1780, #1781, #1782); `tests/oop_fontkit.rs` compares
the pixels. `lib/fontkit.ps` and `lib/oop.ps` are untouched. Epic #1774; design
`docs/design/oop-postscript.md`.

```postscript
/Times-Roman findfont << /Offset [90 -90] >> ff-shadow                  % functor
/Times-Roman findfont << /Offset [90 -90] >> DropShadow fx fapply       % class
```

### Verdict: which reads better

Neither wins everywhere, and the useful result is where the line falls.

**The class form reads better for an effect.** The settings are bare names in
the body (`Width setlinewidth stroke`, not `P /Width get setlinewidth stroke`),
and the defaults, the validation, the margin the effect needs and the drawing
live in one `classbegin ... classend` block, where the functor spreads them over
`ff--x-defaults`, `ff--x-paint`, `ff-x` and a block of `@param` comments. Code
lines per effect, comments and blanks left out (functor with its defaults, paint
and wrapper function; class):

| effect | functor | class |
|---|---|---|
| outline | 24 | 18 |
| shadow | 31 | 25 |
| extrude | 19 | 15 |
| distress | 26 | 22 |
| warp | 21 | 19 |
| handwritten | 25 | 23 |

A typo in a setting is an error (`oop: /new given an undeclared field /Widht`);
a functor ignores a key it does not know. `/describe` prints an effect's fields,
defaults and messages; a derived font's `/FFParams` held the settings, and
here they live on the effect object instead (see the table below).

**The three kinds read better as classes.** The library's header explains that a
geometry functor appends a stage, a paint functor replaces the core and a
wrapper functor adds to the wrappers, and that is exactly `ff--add-geom`,
`ff--set-paint` and `ff--wrap-paint`: three stack-heavy helpers that each take
`font P x` and rebuild a dictionary. As `GeometryEffect`, `PaintEffect` and
`WrapperEffect`, each with a `/derive` of 11 to 14 lines in a local dictionary, the
rule is the class structure, and a concrete effect only says which kind it is
and fills in one hook. `Material` over a shaded font is the one place a kind is
specialised further (it overrides `/core`, `/shaded` and `/params`; `Inflate` overrides
`/shaded`), which is where the functor
version has an `ifelse` on `/FFShaded` inside `ff-material`.

**The functor form reads better for the machinery, and for a one-off.** The
shared base (protocols, the `Seeded` trait, `FontEffect`, the three kinds,
`GeomOnly`, `Sequence`) is 86 code lines; the functor version's equivalent
plumbing (`ff--core`, `ff--wraps`, `ff--wrapall`, `ff--append`, `ff--setup`, the
three helpers above, `ff-geom-only`, `ff-pipe`) is 59. The class form is
longer for the composition rule, and it is more to learn: three kinds, a
protocol per kind, `oop-bound`, why `/apply` clones. The wrapper kind is where the class form pays back: all three wrapper
effects end with `ff-glyphpath gsave inner grestore` in the functor version, and
the class version writes that tail once, in `WrapperEffect`'s glue, so a wrapper's
method is only its own marks (see "A wrapper's inner paint" below). A new effect in the guide's
functor is 6 code lines of one procedure (and its settings are literals in it);
as a class (`TwoTone`, with the three settings as fields) it is 7, and it
needs the reader to know which kind to subclass and which hook to fill. And a
pipeline is not shorter: `[ [ << >> /ff-distress ] ... ] ff-pipe` against
`[ << >> Distress fx ... ] chain`, about the same noise, with `fx`/`fapply`
helpers that the functors do not need.

**So:** classes for the library's stock effects (many settings, validation,
documented fields, subclassing a kind), functions for the composition rule's
helpers and for a quick custom effect. They mix freely, because the thing both
forms make is the same font dictionary: the tests chain library functors and
effect objects in both orders and get the same pixels. The font is the data,
the classes only organise how it is built.

### What the classes are

- `Effect`, `GlyphShaper` (`/shapeglyph`), `GlyphPainter` (`/paintglyph`),
  `GlyphWrapper` (`/underlay`): protocols. A concrete
  class claims the hook protocol of its kind with `oop-implements`, so a missing
  `/paintglyph` is refused at `classend`, naming the message, instead of a
  `/paintglyph` abstract stub that fails when the first glyph is drawn.
- `Seeded`: a trait with the field `Seed`, `/reseed` and `/uni`. `Distress` is a
  wrapper and `Handwritten` a geometry stage, so a shared superclass could not
  carry it; this is the one place a trait is the right tool, and it earns its
  keep only because there are two users.
- `FontEffect` (root): `/apply`, `/derive` (per kind), `/params`, `/pad`, and the
  helpers `/coreof /wrapsof /wrapall /appended /alpha?`. Field `Vary`.
- `GeometryEffect`, `PaintEffect`, `WrapperEffect` (and `GeomOnly`, `Sequence`).
- `Sequence` is an effect that applies a list of effects, so pipelines nest.
  `Balloon` is a `Sequence` of `Material` and `Inflate`, built from its own fields
  (in `/init`, to refuse a bad setting when the effect is made, and again in
  `/apply`, so `/with` and later changes are seen): `ff-balloon` is "ff-material then ff-inflate" and the class says
  so.
- Concrete: `Outline`, `DropShadow`, `Extrude`, `Distress`, `Warp`,
  `Handwritten` (bodies written as methods), `Material`, `Inflate` (delegated),
  `Balloon`, `TwoTone` (the guide's example).

How a font reaches a method: `/paintglyph self oop-bound` is a quotation the
font's BuildChar runs, which is a send, so a paint method sees `ff.code`,
`ff.path` and the rest of the glyph's context dictionary below its own two
dictionaries (checked first, in a probe, before the design was fixed). A wrapper
is stored in `/FFWraps` as the pair
`[ effect { /underlay 3 -1 roll send ff-glyphpath gsave exec grestore } ]`, which is the
library's `[params proc]` pair with the effect in the params slot: the effect's
`/underlay` method makes its marks, then the glue runs the wrapped paint.

### DEVIATIONS

| Asked / expected | Shipped | Why |
|---|---|---|
| All of fontkit's functors as classes | Ten: `Outline`, `DropShadow`, `Extrude`, `Distress`, `Warp`, `Handwritten`, `Material`, `Inflate`, `Balloon`, `GeomOnly`, plus `Sequence` and the guide's `TwoTone`. Not ported: `ff-inkbleed`, `ff-typewriter`, `ff-carved`, `ff-glass`, `ff-watercolor`, `ff-embroidered`, `ff-animate` | Each is one more subclass of a kind in the same shape (inkbleed a wrapper, typewriter, carved, glass, watercolor and embroidered paints); the design question was answered by the ten, and copying 300 more lines of drawing code would only add duplicate paint. `ff-animate` takes `{ t -- params }` settings and has no field-shaped equivalent. |
| `Material` and `Inflate` written as methods | They call the library's `ff--metal-paint` and `ff--inflate-paint` | About 250 lines of shading and crimping code in the library; they keep no per-effect state a class could hold. The class holds the settings and builds the dictionary the paint reads. Everything else the example uses from the library is public or a documented key; the other internals it reads are `ff--metals` and a font's `/FFShaded` (documented only in `notes/1773-font-functors.md`) and `/FFParams` (the `lib/fontkit.ps` header, as read-only introspection). |
| A font's `/FFParams` carries the settings | It carries only `/FFShaded` (and `/Vary` when given) | The settings are the effect object's fields. `/FFShaded` has to flow through `/FFParams` because `ff-material` reads it back there, and `/Vary` because `BuildChar` does. Nothing in the tests reads the others. |
| A settings dictionary with extra keys is accepted | `/new` refuses an undeclared key | A feature of `lib/oop.ps`: a typo is caught. |
| `ff-twotone` (guide) drops an earlier wrapper | `TwoTone` as a `PaintEffect` keeps it | The kind's rule is the library's own for paint functors; the guide's hand-written functor passes a new paint to `ff-derive` and says it replaces the wrappers. Compared on a plain base only. |
| Effects change after use | A font is made from a snapshot (`/apply` sends `/derive` to a `/clone`) | A bound object stays live; without the clone, `{ /Width 60 def } e send` would change fonts already made. Tested. |
| The example's two specimen columns identical | The specimen is drawn twice, with `/oopfk-form /functors` and `/classes` (both columns made by one form), and the two whole 900 x 640 pages are byte-equal | Drawing one functor font at x = 250 and at x = 580 on the same page differs in about 140 anti-aliased edge pixels (the rasteriser's result depends on the place on the page), so the example's own two columns cannot be compared exactly; the switch makes both forms draw at the same places. |
| Ghostscript | not run | fontkit's `setalpha` effects are pscat only (`notes/1773-font-functors.md`); the library under test is already pscat-specific there. |

### Where `lib/oop.ps` cost something (for the epic)

None of these is a library defect; each is a place the object style meant
extra care. Recorded for the guide (#1783).

1. **A name bound to a procedure runs when it is named.** `dup /FFCore core put`
   executed the paint (`stackunderflow` in `dup`) because `core` was a local
   holding a procedure. Not an object-system matter, but the object style makes
   locals the normal way to work (`def` of an undeclared name is an error, so a
   method that needs a variable opens a local dictionary), which meets it more
   often. `/core load` is the cure, as in `lib/fontkit.ps`.
2. **A wrapper's inner paint ran inside the wrapper's method, so it saw the
   wrapper's fields and method names as bare names.** Found by a probe the plan
   review asked for: a user paint `{ Color aload pop setrgbcolor Offset Depth neg
   translate fill }` over a global `Color` and `Offset`, wrapped by `DropShadow`
   (whose fields are `Color` and `Offset`) raised `typecheck`; under `ff-shadow` it
   draws. The first version of the wrappers took `inner` as an argument and ran it
   in the method, as the functors' paint procedures do from a procedure that has no
   dictionaries open. The fix is the glue above: the wrapper's method returns before
   the wrapped paint runs. It is the one place where "fields are bare names" is not
   free: any code a method runs that is not its own, by `exec` of a procedure it was
   handed, sees the fields and method names of the receiver (a block sent to an
   object is the documented case; this is the same thing). A paint made by another
   effect object is unaffected (it is a send, which swaps the dictionaries).
   `a_wrapped_paint_does_not_see_the_wrappers_names` pins it for the three wrappers.
3. **A local dictionary turns a self send into a full send** (about 200 steps
   against 2 for a bare call; `notes/1780-oop-core.md`). Most methods here open
   one (`4 dict begin ... end`) and call `/m self send` once or twice, which is
   cheap. The hot loops (`Distress` calls `uni` about 440 times per glyph at its default amount,
   `Handwritten` seven) use the bare method name, which works because the class's
   table is open during a method; `/uni self send` there would cost about
   90,000 steps per glyph. A reader who has not met this rule would not guess it.
4. **`oop-doc` needs the method to exist.** An abstract hook such as `/derive`
   cannot be documented in the root, so the protocol (`GlyphPainter` and its
   kin) is where an abstract message's effect is declared, and each kind
   documents its own `/derive`.
5. **Field and method names may not be operator names**, so a method cannot be
   called `fill` or `stroke` or `scale`; the effects' hooks are `/paintglyph`,
   `/underlay`, `/shapeglyph`. The settings keep the functors' capitalised names
   (`Width`, `Offset`), which are not operators, so the dictionary a functor
   takes is the dictionary `/new` takes.
6. **`/new` refuses undeclared keys**, so `Vary` (any functor accepts
   `<< /Vary true >>`) had to be a field on the root.
7. **A bound object stays live** (see the table above): `/apply` clones.
8. **`oop-bound` works inside `BuildChar`**, including a wrapper sending to the
   effect it wraps while another effect's method is open (the wrapper's paint
   runs the inner paint, which is another send): nested sends from within glyph
   painting keep the dictionary stack right; the checked-mode run of every case
   confirms the declared stack effects hold in them.

### Speed

CPU seconds, best of 3, the `ci` profile build (optimised), one line of 20 glyphs at 120 pt
(`Hello World Balloons`), including loading the libraries (the class definitions
and `lib/oop.ps` add 0.02 s to a load that already reads fontkit):

| effect | functor | class |
|---|---|---|
| balloon | 0.88 | 0.88 |
| shadow, blur 30 | 0.03 | 0.04 |
| distress | 0.04 | 0.05 |
| handwritten | 0.02 | 0.03 |
| warp | 0.02 | 0.03 |

A paint costs a send per glyph (about 300 steps) plus one per wrapper, which is
nothing against the drawing. Not a goal here; recorded because the class form
adds one send to each BuildChar.

### Tests

`tests/oop_fontkit.rs` loads the committed example (specimen off) and
compares, per case, the pixels of the font a functor chain makes with the font
the same chain makes with effect objects, 30 cases: every effect alone (four
warp modes, inline outline, blurred shadow), material and inflate in both
orders, the balloon, `ff-geom-only` after a warp and a distress, the guide's
three-stage pipeline, geometry after a wrapper, four kinds in one chain, mixed
chains (class and functor stages in both orders, including a library material
over a class's inflation and the reverse, and a wrapper surviving a later
functor paint), nested sequences, `/Vary` (given again as false after true; passed through a balloon to both members: found in review). Each side must have ink, and the
cases must give at least 28 distinct renders (two blank pages would compare
equal). Also: each case's font box, `/FFPad`, stage and wrapper counts, whether it has a material, and its shaded flag equal to the functor font's (glyphs are not clipped to the box, so a wrong margin does not show in pixels; a `/pad { 0 }` mutation fails it); the same cases in checked mode (`true oop-checked`, so every
declared stack effect is held); a control (one setting apart gives other
pixels); the snapshot rule; widths equal to the base's; the guards (undeclared
setting, the functors' guard names, a Type 3 base); the class tree and
`oop-conforms?` for every concrete class; the guide's `ff-twotone` against
`TwoTone`; a balloon copy made with `/with` drawing the change; a wrapper's inner paint not seeing the wrapper's names (above); and
the example's specimen drawn by either form, the two whole pages byte-equal. A mutation (a wrapper list dropped
in `WrapperEffect`) fails the comparison.

### Left for later

The seven unported functors; a `Describe`-style listing of a pipeline (a
`Sequence`'s `/describe` prints the class, not its members); the guide (#1783)
and `examples/oop/` retirement (#1788).
