## `statusdict` device-query entries (issue #1596, 2026-12-01)

The #1280 corpus sweep found that `pillow_binary_preview_map.eps` (a Photoshop EPS) draws gray where gs draws
colour. Its prolog sets `/hascolor` from the device: `deviceinfo /Colors` if there is a `deviceinfo`, else
`/statusdict where { pop statusdict /processcolors known { statusdict /processcolors get exec 1 gt } { false } ifelse }`.
pscat's `statusdict` (#1469) was empty, so `known` said no and the prolog picked the gray band. It now has the
read-outs a prolog asks. `pillow_binary_preview_map` goes from `differs` to `pass` (mean 0.00): see
`notes/1280-corpus-sweep.md` ("After #1596") for the sweep.

**What gs does (10.07.1, `-sDEVICE=png16m`, probed with `statusdict { ... } forall` and by running each value).**
`statusdict` has 87 entries, in four groups:

| group | entries | gs |
|---|---|---|
| `processcolors` | 1 | an **operator** that pushes the device's component count |
| read-outs | `ramsize`, `pagecount`, `jobname`, `jobtimeout`, `waittimeout`, `pagemargin`, `pagestackorder`, `diskonline`, `defaulttimeouts`, `pageparams`, `diskstatus` (an operator), `printername`, `margins` | executable packed arrays (`xcheck` true, `rcheck` false) |
| plain values | `product`, `revision`, `byteorder`, `buildtime`, `realformat`, `appletalktype`, `pagetype`, `papertray`, `paperfamily`, `manualfeed`, `manualfeedtimeout`, `dostartpage`, `dosysstart`, `allowjobreset`, `prefeed`, `trayswitch`, `defaulttrayswitch`, `hardwareiomode`, `softwareiomode`, `defaultpapertray`, `defaultpaperfamily`, and the dot-names `.password`, `.leftmargin`, `.topmargin`, `.printername` | integers, booleans and strings |
| trays and setters | `lettertray`, `a4tray`, `legaltray`, ..., `setpapertray`, `setpagetype`, `setduplexmode`, `setpageparams`, ... (about 50), `checkpassword`, `idlefonts`, `printererror`, `eescratch`, `sccbatch`, `sccinteractive` | packed procedures that set up the page device, or take an operand |

`processcolors` (probed on every device it makes sense for): `png16m` 3, `png256` 3, `png16` 3, `pngalpha` 3,
`pnggray` 1, `pngmono` 1, `bit` 1, `bitcmyk` 4, `pamcmyk32` 4, `tiff32nc` 4, `psdcmyk` 14, `-dNODISPLAY` (the null
device) 1.

**What pscat defines.** Nine entries, with gs's object types where pscat has them:

| entry | pscat | gs (png16m) | note |
|---|---|---|---|
| `processcolors` | operator, pushes **3** | operator, 3 | every pscat device is RGB (PNG, SVG, PDF) |
| `product` | `(pscat)` | `(GPL Ghostscript)` | equal to `systemdict /product` (gs's two are equal too, which `eq` on strings tests by content); read-only string |
| `revision` | pscat's release as one integer (701 for 0.7.1) | `10071` | the same object as `systemdict /revision` |
| `ramsize` | a procedure that leaves 4194304 | the same (`xcheck` true, `rcheck` false: probed for all three) | read-only packed procedure |
| `pagecount` | a procedure that leaves 4711 | the same | gs's own constant, matched |
| `jobname` | a procedure that leaves `()` | the same | |
| `byteorder` | `true` | `true` | |
| `buildtime` | 0 | 0 | |
| `realformat` | `(IEEE)` | `(IEEE)` | read-only string |

`product` and `revision` are pscat's own on purpose: `systemdict`'s already are (#1573, `notes/1573-languagelevel-version-values.md`),
gs's `statusdict` has the same values as its `systemdict`, and a prolog that sees a different `product` in each would be
confused. The one prolog in the sweep that reads `statusdict /product` (the four Illustrator 10 and CS6 files:
`statusdict/product known ... /pstr statusdict/product get def pstr(HP LaserJet 2200)eq ...`) only compares it with
printer names, which neither gs's nor pscat's matches; defining it is the gs behaviour (before, `known` was false and
that branch was skipped). Those files stop at `SubFileDecode` (#1603) either way.

**`processcolors` under `--halftone`.** `--halftone` screens the finished raster like a mono printer, and gs's `pngmono`
says 1, but the interpreter still draws in RGB and the screen is applied afterwards, so pscat says 3. Nothing in the
interpreter knows about the screening when a prolog asks.

**Left out, and why.**
- The trays (`lettertray`, `a4tray`, ...) and the setters (`setpapertray`, `setpageparams`, `setduplexmode`, ...): they
  change a printer's state or its page device (`lettertray` is a `setpagedevice` in gs), which is the printer model
  #1469 chose not to build. A prolog that calls one unguarded still gets `undefined`.
- The operand-taking queries (`printername`, `margins`, `checkpassword`, `idlefonts`, `printererror`, `eescratch`,
  `sccbatch`, `sccinteractive`): they need an operand or a setter's state, and the one that looks simple, `printername`
  (`string printername substring`), copies into the operand. No file in the sweep or the corpus reads any of them.
- `pageparams`: gs pushes `w h 0 0` for the current page (`[300.0 200.0 0 0]` for a 300 x 200 pt device), reals, so it
  tracks `setpagedevice`; that needs an operator. It is a printer-driver read-out no sweep file asks for.
- `pagetype`, `papertray`, `manualfeed`, `paperfamily` and the other printer-state values that a setter
  (`setpagetype`, `setpapertray`, ...) changes (gs: 0, 1, false, 0): with no setter here, a prolog that guards on the
  reader and then calls the setter would fail where it used to skip, and no file reads them.
- `jobtimeout`, `waittimeout`, `pagemargin`, `pagestackorder`, `diskonline`, `defaulttimeouts`, `diskstatus`,
  `manualfeedtimeout`: constants in gs (0, 40, false, 10240 2097152),
  not asked for by any file. Cheap to add if one is: the table above is the model.

**Where pscat differs from gs.**
- `type` of `ramsize`, `pagecount` and `jobname` says `arraytype`, not `packedarraytype`: pscat's packed arrays are
  ordinary arrays (`src/ops/level2.rs`), so the same holds for a user's `packedarray`.
- `rcheck` of those three is true in pscat and false in gs (executeonly there; pscat has no `executeonly` arrays), so `get`, `length`, `aload` and `copy` succeed on them here where gs raises `invalidaccess`, and `==` prints `{4194304}` where gs prints `-packedarray-`.
- Under `nulldevice`, gs's `processcolors` is 1 (probed: `nulldevice statusdict /processcolors get exec`); pscat
  always says 3, as it draws RGB whatever the device. A prolog that asks after `nulldevice` is not asking about a
  page, so this is left.
- `statusdict length` is 9, gs's 87; `known` on any tray or setter is false.

**Tests.** `tests/statusdict_internaldict.rs`: `DEVICE_PROBES` pins each value (and the Photoshop prolog's colour test
verbatim), `the_device_probes_agree_with_ghostscript` runs the same probes in gs on `png16m` (not `-dNODISPLAY`, where
`processcolors` is 1) and compares line by line, and `product_and_revision_are_systemdicts`. Mutation check: making
`processcolors` push 1 fails both the pscat and the gs-parity test.

**Resource limits.** Startup heap, `Interp::with_page(10, 10)`, minimum of 50 constructions under `TrackingAllocator`:
51513 bytes before, 52669 after (+1156: nine more `statusdict` entries, three one-element procedures and two
strings). No operator allocates or loops, so no limit charge applies: `processcolors` pushes one integer.
`statusdict` still counts as an empty-then-written dictionary for `restore`, and `Drop for Interp` already empties it.
