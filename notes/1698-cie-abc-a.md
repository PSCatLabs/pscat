## CIEBasedABC and CIEBasedA, as pdftops writes them (issue #1698, 2026-12-03)

The first slice of #1274. poppler's `pdftops` (26.06) writes a PDF's ICCBased colour space as a
`CIEBasedABC` space (`CIEBasedA` for gray), and pscat stopped there with `undefined`. That covers every
pdftops conversion of a PDF with ICC colour, which includes Quartz (macOS) output. `CIEBasedDEF` and
`CIEBasedDEFG` are still `undefined`, and so is a CIE-based space used as a Separation or DeviceN
alternate or as a Pattern base. As a shading's space it is a `typecheck` in `shfill`, as before. gs
accepts all four.

The code is in `src/cie.rs`, `setcolorspace` and `setcolor` in `src/ops/color.rs`, the run in
`src/interp.rs` (`PostOp::Cie`), and the image path in `src/image.rs` (`ImageColor::Cie`). The tests are in
`tests/cie_spaces.rs`. Everything below was measured on Ghostscript 10.07.1.

### The conversion: not through the CRD

The issue proposed rendering through the colour rendering dictionary #1269 built. gs does not use one:
a CIE colour paints the same under any `setcolorrendering`, even one whose `EncodeABC` maps everything to
green. gs turns the space into an ICC profile and renders it to its sRGB output profile. pscat therefore
converts along a fixed path:

1. Clamp each component to `RangeABC` (or `RangeA`), apply `DecodeABC`, then `MatrixABC`, to get LMN. For
   `CIEBasedA` the decoded A is multiplied by `MatrixA`.
2. Clamp LMN to `RangeLMN`, apply `DecodeLMN`, then `MatrixLMN`, to get XYZ.
3. Adapt XYZ from the space's `WhitePoint` to D50 (Bradford), apply the D50-adapted sRGB matrix (rows
   scaled so sRGB white is exactly D50, so a neutral stays neutral, as in gs), then the sRGB curve.

`BlackPoint` is checked and otherwise ignored. gs ignores it too: `[0.1 0.1 0.1]` paints like `[0 0 0]`.

How close this is, at 72 dpi against gs `png16m`:

| what | pscat against gs |
|---|---|
| a PDF of 60 swatches in macOS Generic RGB, Display P3, Adobe RGB, Generic Gray 2.2 and Generic Gray (each through `pdftops`): two gamma (`exp`) forms and three table forms | at most 1 level, mean 0.022 |
| a PDF with an ICC RGB image and an Indexed image over the same profile, through `pdftops` | identical |
| the swatches of `tests/cie_spaces.rs` (fills, a ramp image, an Indexed space; gamma and table forms) | at most 1 level; 2 in a ramp image where red passes 4/255 next to a strong green |
| page 1 of the macOS licence PDF (`/Library/Documentation/License.lpdf`, English), through `pdftops` | renders (it stopped at `CIEBasedABC` before); the text is black in both, and the rest of the difference is glyph rendering |

### Sampling, and when a space is sampled again

gs samples each procedure when the space is set. It makes 512 calls with the inputs `lo + k (hi - lo) / 511`
(as 32-bit reals) over the component's range, in the order N, M, L, then C, B, A. Every procedure is called,
even when one object fills all three slots (`[{...} dup dup]`: 1536 calls). Painting then reads the
samples. pscat does the same through a `PostOp` run on the execution stack, as transfer functions (#1267)
and tint transforms (#1275) do, and interpolates linearly between samples.

gs does not sample a space twice. Setting a space equal by content to one already sampled calls nothing,
even after another space was set in between. Setting the very array in force calls nothing even if its
procedures were changed since. Setting a changed array after another space samples it again, so the changed
procedure runs. pscat matches all three cases with a short list of sampled spaces (`Interp::cie_cache`). Each
entry is keyed by a copy of the space's numbers and procedures, made before they run, and the list is checked
for content equality. The space in force is reused by identity first. pdftops sets its spaces with `cs`
before nearly every fill, so this is what keeps a page cheap: the 60-swatch page above samples each of its
five spaces once.

A procedure's result is the top operand. A call that leaves less than it was given is a `stackunderflow`
whatever lies beneath (gs), a result that is not a number is a `typecheck`, and nothing is installed until the
last call is in. As in gs, the `setcolorspace` operand is not on the stack under the calls (the same as
`settransfer`).

### Checking the dictionary

The order gs uses was probed pairwise for both families (a `typecheck` value for one key against a
`rangecheck` value for another; 56 ordered pairs a family). Each key is checked whole before the next:
`WhitePoint` (required, so `undefined` if missing; X and Z above 0 and Y exactly 1), then `RangeABC`,
`DecodeABC`, `MatrixABC` (or `RangeA`, `DecodeA`, `MatrixA`), `RangeLMN`, `DecodeLMN`, `MatrixLMN`, and
`BlackPoint` last (each component at least 0; pdftops writes `-0.000000`, which passes). Number arrays are
checked for length before elements: `[(a)]` where three numbers belong is a `rangecheck`. This is the
reverse of a CRD's order (`notes/1269-colour-reproduction.md`). The operand must have exactly two
elements (`rangecheck`), and `/CIEBasedABC` alone, with no dictionary, is a `typecheck`.
`tests/cie_spaces.rs` pins 69 programs and re-runs them through gs.

### Readbacks

- `currentcolor` gives the components clamped into their ranges. The initial colour is 0 clamped into
  each range.
- `currentgray`, `currentrgbcolor` and `currenthsbcolor` give 0, and `currentcmykcolor` gives `0 0 0 1`,
  in a CIE-based space or an Indexed space over one, whatever the colour (gs). The colour still paints
  converted.
- `setcolor` checks its operands before taking any (`stackunderflow`, `typecheck`, with the operands left).

### Images and Indexed

An image in a CIE-based space converts each cell once before painting, the way a DeviceN image does
(`convert_devicen`: the table is asked of the memory cap first, and the limits are checked every 1024
cells). Its default `Decode` is the components' ranges (PLRM), and a decoded sample is not clamped to 0..1,
since the conversion clamps it into its range. An Indexed space over a CIE-based base converts each entry
once the base is sampled; a lookup byte maps onto its component's range (PLRM).

### Deviations from gs

| | gs 10.07.1 | pscat |
|---|---|---|
| a colour outside sRGB (a P3 or Adobe RGB green, a white point far from D50) | lcms's clipping: a few levels off a straight clip (`19 255 0` where the clip gives `0 255 0`) | each channel clipped to 0..1 in linear light |
| a decode procedure with a jump (`{0.5 gt {1} {0} ifelse}`) | smoothed across about 0.04 around the jump (measured: 0.49 paints 98 where the function is 0) | linear between adjacent samples (512 a range), so the jump stays sharp |
| `DecodeLMN` with a `RangeLMN` other than `[0 1 0 1 0 1]`, and `CIEBasedA` with a `RangeA` other than `[0 1]` and no `DecodeA` | colours that do not follow the PLRM (`RangeA [0 2]` paints A = 1 as A = 0.5 times itself; `DecodeLMN [{2 exp} ...]` on unequal L, M, N gives a neutral) | the PLRM's pipeline. pdftops writes neither |
| LMN above `RangeLMN` (a D65 white with the default `RangeLMN`) | not clamped (white paints white) | clamped, per the PLRM (Z = 1.089 clamps to 1, and white paints `255 255 244`). Producers that use a D65 white set `RangeLMN` to it |
| a procedure used for two or three components | called once per component | the same (no deviation; noted because sharing the samples would be cheaper) |
| the spaces kept for reuse | its ICC profile cache | the last 8, keyed by a copy of up to 16 384 procedure elements. A larger space is sampled every time it is set; a space of side-effecting procedures set again after 8 others runs them again |
| `setcolorrendering` | ignored for CIE colour | ignored (no deviation) |

### Limits

The procedure calls run through the machine, so the step and time limits charge and poll them like any
procedure, and a stopped run installs nothing (`a_step_limit_stops_a_procedure_that_runs_long_and_charges_it`).
Before the run, `setcolorspace` counts the key's copy without making it (`tint::copy_deep_size`: the elements
and the bytes of the strings, each copied in full), charges both walks a step per 64 elements, and asks the
memory cap for the copy and the space's six tables. Only then is the copy made (Codex round 1 on #1724: it was
made first, so a large key went past the cap and was then counted twice; `tests/cie_spaces_memory.rs`). Looking a space up in the list is a content walk, charged the same way
(`finding_a_space_already_sampled_is_charged`; mutation-checked: without the charge the test fails). The key
copy's charge comes before any call (`the_key_copy_is_charged_before_any_call`). An Indexed base's lookup
copy and its entries (at most 4096) are charged, and their table asked for, before the base is sampled
(`an_indexed_base_charges_its_entries`). All three charges were mutation-checked: removing any one makes
its test fail.
An image's cells go through the DeviceN path's checks. `setcolor` reads at most three numbers.

### Proposed follow-ups

- A CIE-based space as a Separation or DeviceN alternate, a Pattern base and a shading's space (gs takes all
  four; a pdftops file of a PDF with a spot colour over an ICC alternate, or an ICC shading, would need them).
- `CIEBasedDEF` and `CIEBasedDEFG` (the rest of #1274).
