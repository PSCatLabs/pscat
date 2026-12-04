## CIE-based spaces as alternates, Pattern bases and shading spaces (issue #1731, 2026-12-04)

The follow-up of #1698 (`notes/1698-cie-abc-a.md`), which added `CIEBasedABC` and `CIEBasedA` for fills,
images and an Indexed base. A CIE-based space is now also taken as the alternate of a `Separation` or
`DeviceN` space (and so as an Indexed space's Separation base and a Pattern space's DeviceN base), as a
`Pattern` base, and as a shading's `ColorSpace` in `shfill` and a shading pattern. Before, these stopped with
`undefined` (`typecheck` in `shfill`). `pdftops` writes the first for a PDF with a spot colour over an
ICCBased alternate. Everything below was measured on Ghostscript 10.07.1. The conversion is #1698's
fixed sRGB pipeline, unchanged.

### How the space is made ready

A CIE-based space is sampled (its decode procedures called 512 times each, through the machine) before it
is used, and the space it is used in may need another run after it (a DeviceN tint transform that is not a
calculator function is sampled on its grid). Both are continuations on the execution stack, so the operator
that needs the space runs again once it is sampled, as `shfill` already did for a DeviceN space:
`ops::color::cie_ready` finds the space (the space in force by identity, then `Interp::cie_cache` by
content, both charged as in #1698), or starts the run with `cie::Then::Pending` and parks the operator
under it (`Interp::begin_cie_then`; `setcolorspace` gets its operand back first). The finished run leaves
the space in `Interp::pending_cie` with its array, and the operator, run again, finds it there by the
array's identity. The slot is emptied when the operator goes on, or by an error or `stop`, so `shfill` over a Separation space
whose CIE alternate is too big for the cache key (`cie::KEY_BUDGET`) still finds it after the tint
transform's run, the third time it runs (`an_alternate_too_big_to_keep_is_sampled_once_a_use`).

gs's order and counts, all pinned against gs by `ghostscript_counts_and_reads_back_the_same`:

| what | gs 10.07.1 | pscat |
|---|---|---|
| a Separation or DeviceN space over a CIE alternate | the alternate first (1536 calls for three procedures), then the tint transform | the same |
| a DeviceN tint transform that is not a calculator function, two inputs | 1296 calls (36 x 36), after the alternate | the same |
| the same space set again (equal content, a new array) | no call of the alternate | the same |
| `/All` and `/None` over a CIE alternate | the alternate sampled | the same (and the tint transform is not called, as before) |
| `[/Pattern cie]` | 512 calls a procedure | the same |
| `shfill` in a CIE space, three times | 512 calls, then none | the same |
| `shfill` over a Separation space with a CIE alternate, twice | the alternate once; 512 tint calls a `shfill` | the same |
| a Separation space's tint transform at `setcolorspace` | sampled, 512 calls (none for an equal space set again) | called once, with 1, for the initial colour, as for a device alternate (unchanged by #1731; gs samples a device alternate's too) |

### Ranges

A tint transform's output is clamped into the CIE alternate's ranges, not to 0..1: with `RangeABC
[0 2 0 2 0 2]` and a decode of `{0.5 mul}`, a tint transform giving 1.5 paints as 0.75 linear (225 gray) in
a fill, an image and a shading, as in gs (188 if clamped to 1). A sampled tint transform (`tint::Sampled`)
keeps each output as a 16-bit fraction of its range. An Indexed space over a Separation or DeviceN space
with a CIE alternate keeps its entries as RGB, so its table is asked of the memory cap at 3 floats an entry
(`Spec::entry_ncomp`; it was the alternate's count, 1 for `CIEBasedA`).

### Checking

The alternate is checked where a device alternate is (after the colorant and the tint transform, before the
attributes), as `setcolorspace` checks the space itself; a CIE family's name alone (`/CIEBasedABC` where an
array belongs) is a `typecheck`, as a Pattern base and as a `/Colorants` entry. A CIE space in a DeviceN
space's `/Colorants` or `/Process` is checked too (gs: `rangecheck` for a bad `WhitePoint`). Twenty-one
cases were added to `tests/cie_spaces.rs`'s `CHECKS`, re-run through gs.

### Readbacks

In a Separation or DeviceN space over a CIE alternate, and a Pattern space over a CIE base, `currentgray`,
`currentrgbcolor` and `currentcmykcolor` give black (gs), and `currentcolor` gives the tint or components as
set. An uncoloured pattern's components are clamped into the base's ranges (`0.2 0.3 2` reads back
`0.2 0.3 1.0`). `setpattern` in a CIE space makes it the Pattern space's base, as gs does.

### How close it is

At 72 dpi against gs `ppmraw` (`ghostscript_paints_the_same_inside_other_spaces`, the largest channel
difference):

| what | off gs |
|---|---|
| fills of a spot colour over Generic RGB (pdftops's text) and over a gray 1.8 space; an Indexed space over the spot; uncoloured patterns over Generic RGB, by `setcolor` and by `setpattern` | 0 to 1 |
| images in a Separation over Generic RGB, a sampled DeviceN space over a table space, and a 0..2 alternate (through a calculator function and through a sampled one) | 1 to 2 |
| an axial shading over the 0..2 alternate, its tint transform sampled | 5 |
| axial shadings in Generic RGB, gray 1.8, a table space and over the spot; radial in Generic RGB; a shading pattern | 3 to 6 |
| a function-based and a mesh shading in Generic RGB; a mesh over the spot | 9 to 11 (the same two in DeviceRGB are 8 and 7 off) |
| `pdftops -level3` of a PDF with a synthesized ICC profile, a spot colour over it, a fill and two shadings (`pdftops` writes them as fills), each region's middle | 0 to 1 |

The shading colours stay inside sRGB: a saturated Generic RGB colour is outside it, and there gs's clipping
differs from pscat's (#1698's clipping deviation): measured here, a saturated green in a function-based shading
is 28 levels off. The function-based shading over the 0..2 alternate is 34 off at one edge pixel; over a
unit-range `CIEBasedA` space it is the same 34 and over a DeviceGray alternate 14, so this is the shading's
own edge deviation, magnified by the sRGB curve at the dark end, not the range. The shading tolerances keep
two levels to spare: CI runs Ubuntu's gs 10.06.0 and poppler 26.01, not 10.07.1 and 26.06.

The end-to-end test removes `0 usefont` from the `pdftops` prolog's CMaps before running it: pscat has no
`usefont` yet (#1680), so every `pdftops` file stops there today, whatever its colour.

### Deviations kept

- A Separation space's tint transform is called once at `setcolorspace` (gs samples it): see the table.
- A decode procedure that fails partway leaves the operand stack as pscat's run left it (its results
  taken one call at a time); gs collects every call's result on the stack first. As in #1698.
- In an Indexed space over a Separation space over a CIE alternate, gs's `currentgray` is `undefined`;
  pscat reads the colour back as for any Indexed space.
- `pdftops` 26.06 wrote no `shfill` for any shading tried (axial, a free-form mesh, a patch mesh, in
  DeviceRGB or ICCBased): it writes them as fills. The `shfill` paths are pinned with hand-written programs.

### Limits

No new charge: an alternate, a Pattern base and a shading space go through #1698's charges in
`find_cie` (the cache walk and the key copy, before any call; `an_alternate_is_charged_as_the_space_itself_is`,
mutation-checked: without either charge it fails), and the procedure calls run through the machine. The
Indexed table's memory check now asks for what is stored (above); a test cannot isolate the 32 KiB this
changes at most from the process's heap, so it is not mutation-checked.

### Proposed follow-ups

- `usefont` in the CIDInit procedure set (#1680 already covers it): every `pdftops` file stops on it.
- `CIEBasedDEF` and `CIEBasedDEFG` (the rest of #1274).
- A Separation space's tint transform sampled at `setcolorspace`, as gs does, with the same-space cache.
