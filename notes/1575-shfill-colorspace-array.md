## `shfill` reads `/ColorSpace [/DeviceRGB]` (#1575)

A shading dictionary's `/ColorSpace` may be a device space as a name or as a one-element array
(`[/DeviceRGB]`); the PLRM allows both and matplotlib's pcolormesh EPS and ImageMagick's logo use the array.
`parse_colorspace` in `src/shading.rs` took only the name, so `shfill` raised `typecheck`.

**Where a colour space is read.** Only there was the gap. `setcolorspace`, the Indexed base, the Separation
alternate and the Pattern base (`src/ops/color.rs`) already took the array form; an image dictionary has no
`/ColorSpace` (the image uses the current colour space); a shading pattern's `/Shading` goes through the same
`parse_shading_dict`. `parse_background` shares `parse_colorspace`, so a `/Background` beside an array
`/ColorSpace` works too.

**Errors, against gs 10.07.1** (a probe of every form, same answers in both): `[/DeviceRGB]` and
`[/DeviceRGB /x]` (the rest is ignored) paint; `[]` is `rangecheck`; `[[/DeviceRGB]]` and `[(DeviceRGB)]` are
`typecheck`; `[/DeviceCMYK]` and `[/DeviceGray]` with a three-output function are `rangecheck` (the arity).

**Left, not in this ticket.** An unknown name (`/ColorSpace /Foo` or `[/Foo]`) is `undefined` in gs and
`typecheck` here, as before. `[/Indexed ...]` is `typecheck` in both; `[/Separation ...]` is `rangecheck` in gs
and `typecheck` here (#1273). `[/Pattern]` is `typecheck` in both.

**Sweep.** `matplotlib_pcolormesh` and `imagemagick_logo` flip from `error` to `pass`: 28 of 42 (67%), up from
26 of 42 (62%) (`notes/1280-corpus-sweep.md`).
