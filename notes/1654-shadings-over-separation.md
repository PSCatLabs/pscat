## Shadings over a Separation colour space (issue #1654, 2026-12-02)

A follow-up of #1638 (`notes/1638-separation-all-none.md`), on top of #1639 (`notes/1639-indexed-separation-pattern-devicen.md`).
`shfill` and shading patterns (`makepattern` of a `PatternType 2`) accepted a DeviceN `/ColorSpace` (#1275) and a device space, and a
Separation one was a `typecheck`. All five shading types now take a Separation space, measured on Ghostscript 10.07.1
and pinned in `tests/devicen.rs` (section "shadings over a Separation space").

### What gs does, measured

- **A spot colorant** shades through the tint transform, a ramp of the alternate's colours, as a DeviceN shading does: a calculator
  function evaluates exactly, any other procedure is sampled on the 512-point grid.
- **`/All`** shades `1 - tint` gray. **`/None`** fills black, whatever the alternate (a CMYK zero is white, and gs fills it black).
  Axial, mesh and pattern shadings do; two oddities of gs's own are left (below).
- The check order and the errors are the Separation base's (`tint::parse_separation`, from #1639).

### How pscat does it

A Separation space is the one-input DeviceN space `shading_devicen` already made ready: `/ColorSpace` is parsed by
`parse_separation` and the same function (a calculator, or one sampled by a run before `shfill`/`makepattern` runs again) is
read by every shading type. `/All` has `Special::All` and `/None` `Special::NoInk` (black without reading a function), and
neither reads the tint transform, so neither calls it (gs samples it, 512 calls). The change is in `ops::shading::shading_devicen`,
`shading::parse_colorspace` and `tint.rs`; the painting, the SVG and the PDF are DeviceN's, so the three outputs agree as before.

### Accuracy

The issue asked for gs parity within 1 level. gs shades with its own smooth approximation, so no shading agrees to a level, whatever
the space: the same four shadings over DeviceRGB measure 2 (axial), 5 (radial), 10 (function-based) and 6 (mesh) off gs on a 64 x 16
page, and a shading pattern 2. A Separation space measures the same, so that is what the tests pin (3, 6, 11, 7 and 3, one level
of slack). Against the equivalent shading over DeviceRGB, pscat's own pixels agree to one level
(`a_shading_over_a_separation_paints_through_its_function`). A CMYK alternate differs as every CMYK colour does (gs converts through its
ICC profile; #1276).

### Deviations from gs

| | gs 10.07.1 | pscat |
|---|---|---|
| a radial shading over a `/None` Separation | `rangecheck` | fills black |
| a function-based shading over a `/None` Separation | a speckle of dark blue (0, 0, ~108) on a black ground, a gs artefact | black |
| the procedure of an `/All` or `/None` space | sampled by `shfill`/`makepattern` (512 calls) | never called |
| the 1-level acceptance | not reachable by any shading (see Accuracy) | same distance from gs as DeviceRGB |
| a mesh shading in PDF output | hayro (the PDF reader the tests use) draws no mesh shading | the PDF is the DeviceRGB one DeviceN meshes already write; gs reads it back within 4 levels of the page |

### Limits (docs/dev/DISPATCH.md checklist)

No new loop, allocation or operator: a spot colorant's function is DeviceN's (the table asked of the memory limit first in
`shading_devicen`, the calculator walk charged, the sampling run charged by the machine, the stops' operations charged before
anything paints). `/All` and `/None` read no function and charge the colorant's walk only. `a_shading_over_a_separation_is_charged_against_the_step_limit`
asserts `steps_used() > 0` for the sampling run and for an axial shading's calculator operations (under `nulldevice`, too), as DeviceN's
tests do; deleting the stops' poll (`dn.spent` in `shfill`) fails it. `tests/operator_cost_conformance.rs` passes.

### Proposed follow-ups

- Indexed as a shading's `/ColorSpace` (still a `typecheck`, as in #1639's notes), and `FunctionType` 4 (#1273, which can reuse `tint::Calc`).
