## Indexed over Separation, and Pattern over DeviceN (issue #1639, 2026-12-02)

A follow-up of #1275 (`notes/1275-devicen.md`) and #1638 (`notes/1638-separation-all-none.md`). gs 10.07.1 accepts
three space forms pscat refused; all three now take their colours from the tint transform's function, the form
DeviceN already used (`src/tint.rs`). Measured on gs 10.07.1 and pinned in `tests/devicen.rs`
(`ghostscript_gives_the_same_answers` runs the new cases of `tests/data/devicen_cases.txt`, `ghostscript_paints_indexed_and_pattern_bases_the_same`
the pixels; PNG, SVG and PDF in `pdf_and_svg_paint_indexed_and_pattern_bases_as_the_page_does`).

1. `[/Indexed [/Separation name alt tint] hival lookup]`.
2. `[/Pattern [/DeviceN ...]]` and `[/Pattern [/Separation ...]]`: an uncoloured pattern's components in that space.
3. `setpattern` in a DeviceN space (gs makes it the pattern's base, as it does for a device space).

### What gs does, measured

- **Indexed over Separation.**
  - Each entry byte is a tint (`b / 255`) through the function made at `setcolorspace`: a calculator function
    evaluates (no call), any other procedure is sampled on the 512-point grid (512 calls, every time: there is no
    same-space shortcut, unlike a DeviceN space). `setcolor` calls nothing.
  - `/All` entries paint `1 - tint` gray (170, 85, 0, 255 for tints 1/3, 2/3, 1, 0); `/None` entries mark nothing
    under every operator (fill, stroke, text, `imagemask`, dictionary `image`). gs samples the procedure for both
    (512 calls).
  - The checks run in this order: the hival (`typecheck`, `rangecheck` outside 0..4095), the lookup's type, then the base,
    then the lookup's length (`rangecheck`). A Separation base is checked as a standalone one: four elements
    exactly (`rangecheck`), the colorant a name or a string, the tint transform a procedure (`typecheck`, before
    the alternate), the alternate a device space (unknown name `undefined`, empty array or a Separation `rangecheck`,
    anything else `typecheck`).
  - A calculator function that fails (`{pop 1 1}` over RGB) does not stop `setcolorspace`; the paint is a `rangecheck`.
    pscat paints the alternate's zero (the deviation DeviceN already has).
- **Pattern over DeviceN or Separation.**
  - Accepted, and the base is checked as a standalone space of its kind. gs samples a procedure that is not a calculator function at
    `setcolorspace`, every time (`[/Pattern dn2s] setcolorspace` twice is 2592 calls; DeviceN 1296, Separation 512), and
    `setcolor` calls nothing: the components go through the function. `0.2 0.8 pat setcolor` paints
    `(0.5, 0.25, 0.125)` for the test space, and `currentcolor` gives the components, then the pattern.
  - A Separation `/All` base paints `1 - tint` gray; with a `/None` base gs raises `unregistered` at the first mark.
  - `[/Pattern [/Pattern ...]]` is a `typecheck` (it was `undefined`).
  - `dn setcolorspace c1 ... cn pat setpattern` reads back `[/Pattern dn]`, and the components are the DeviceN space's.

### How pscat does it

- `tint::parse_separation` checks a Separation base and gives its one-input `Spec` and `SepKind`; `/All` has `Special::All`.
- **Indexed:** `set_indexed_devicen` converts the entries (calculator at once, sampled by a run, `Then::Indexed`) as for a DeviceN base.
  `/All` and `/None` use `tint::indexed_special`, which reads no function. `IndexedTable::no_ink` makes a `/None` table
  mark nothing: `Gfx::marks_nothing` (`ink` is `None`, text output off) and `ImageColor::NoMark` for images.
- **Pattern:** `set_pattern_over` installs a `ColorSpace::Pattern` whose base is a `ColorSpace::DeviceN` (a one-input one for a
  Separation; its `Special::All` gives the gray). A procedure that is not a calculator function is sampled with the operand kept
  under the calls, then `Then::Pattern` installs it. A `/None` base is the `ColorSpace::Separation` itself, painting black.
  `set_pattern_color` reads every component before it pops any, clamps them, makes the colour through `tint::color_of`
  (the function, not the procedure), charges its operations, and only then pops and sets it, so a stopped call leaves the
  operands and the colour alone. It no longer holds four components or picks the space by the count (three colorants over
  gray would have painted as RGB); the readback (`currentcolor`) keeps the components in `Gfx::devn`.
- A plain `[/Separation ...] setcolorspace` is checked by the same `parse_separation`, so all three agree with gs: the length
  (`rangecheck`), the colorant (a name or a string; any other object was accepted before and is now a `typecheck`), the tint
  transform (`typecheck`), then the alternate. `base_ncomp` (the base of an Indexed space) gives gs's errors too: an unknown
  name is `undefined`, an empty array `rangecheck`, other spaces `typecheck`.
- An Indexed lookup is copied only as far as the table reads it (`(hival + 1) * n` bytes, at most 4096 entries of 64), after
  `charge_copy`; it was the whole string, uncharged (one site off `scripts/alloc_sites_baseline.txt`).

### Deviations from gs

| | gs 10.07.1 | pscat |
|---|---|---|
| the procedure of an `/All` or `/None` Separation base, in an Indexed or Pattern space | sampled at `setcolorspace` (512 calls; an error in it stops it) | never called (as for a plain Separation, #1638) |
| `currentrgbcolor`, `currentgray`, `currentcmykcolor` in an Indexed space over a Separation or DeviceN base | `undefined` | the colour painted |
| a mark in a Pattern over a Separation `/None` base | `unregistered` | the pattern paints, in black |
| a sampling error's operand stack | gs's own operands under the call's | the call's only (as for DeviceN) |
| `dn setcolorspace c1 ... cn pat setpattern` in a sampled DeviceN space | samples the space again (1296 more calls) | reuses the space's function |
| `setpattern` in a Separation or Indexed space | takes the space as the pattern's base | a pattern with no base (unchanged) |
| `[/Pattern [/Indexed ...]]`, `[/Pattern [/CalRGB ...]]` | accepted | `undefined` (unchanged) |
| a real index in an Indexed space's `setcolor` (`1.5 setcolor`) | rounds it | `typecheck` (any Indexed space, unchanged) |
| a calculator function that fails in an Indexed entry | the paint is a `rangecheck` | the alternate's zero |

### Limits (docs/dev/DISPATCH.md checklist)

1. **Allocation first.** A `/All` or `/None` table (at most 4096 floats) and the converted entries are asked of `check_alloc` before
   they are made; a sampled run asks for its grid first (`begin_sampling`, as DeviceN). `set_pattern_color`'s components are a fixed
   64-element array.
2. **Work in proportion.** The `/All` and `/None` conversion charges `walk_steps(entries)`; the calculator conversion and the sampled
   run charge as before; `setcolor` in a Pattern over DeviceN charges the function's operations (a sampled function's corners).
3. **Loops poll.** The entry conversion polls every 64 entries (`convert_entries`); the sampling run is the machine's.
4. **A final look before every return.** `set_pattern_color` charges before it pops or sets anything.
5. **A refused call changes nothing.** Operands are read before any is popped; a stopped `setcolor` leaves the stack and the colour
   (`a_patterns_calculator_operations_are_charged`); a failed `setcolorspace` leaves the operand and the old space. `setpattern`
   outside a pattern space switches to the Pattern space before its `setcolor` runs, as it did for a device space, and as gs does (it
   leaves `Pattern` as the space after a `stackunderflow` or `typecheck`, measured).
6. **Each limit test asserts `steps_used() > 0`**: `indexed_over_a_separation_is_charged_against_the_step_limit` (sampled run,
   calculator conversion, `/All` and `/None`), `a_patterns_calculator_operations_are_charged` (calculator operations, refusal, the
   long-procedure walk, the sampling run).
7. **Mutation checks.** Deleting the `poll_limits` in `set_pattern_color` fails `a_patterns_calculator_operations_are_charged`; deleting the
   walk charge in `set_pattern_over` fails it too (the 3000-entry `/Colorants` case); deleting the `/All` and `/None` conversion's `poll_limits`
   fails `indexed_over_a_separation_is_charged_against_the_step_limit`.
8. **Heap-peak tests** use no new names (none added).
9. **Review repros** go into tests when a review finds one.

`tests/operator_cost_conformance.rs` passes; `setcolorspace` keeps its class.

### Proposed follow-ups

- A shading over a Separation `/ColorSpace` is #1654 (the same one-input function).
- `setpattern` in a Separation or Indexed space, and a Pattern over Indexed (gs accepts both).
- A real index in an Indexed `setcolor` rounds in gs (`1.5 setcolor` is index 2) and is a `typecheck` here, for every Indexed space.
