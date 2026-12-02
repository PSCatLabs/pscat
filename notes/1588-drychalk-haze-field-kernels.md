## drychalk builds the board's haze field with kernelarray and kernelimage (issue #1588, 2026-12-01)

#1580 prototyped this (`notes/1580-perf-measure-kernel-texture.md`,
`docs/dev/design/drymedia/prototypes/perf1580/dcfield_kernel.ps`); this adopts it in
`lib/drychalk.ps`.

**What changed.**

- `dcbuildfield` probes `systemdict /kernelarray known systemdict /kernelimage known and` into
  `dcKern`. `systemdict` matters: `lib/kernel.ps`'s shim defines both names, but in the current
  dictionary, so under Ghostscript or the shim the probe is false.
- With `dcKern`, the coarse grid is one `kernelarray` of `dcfield` (split into the row arrays
  `dcfieldat` reads), the fine bilinear samples a second `kernelarray` (`dcFF`, summed in raster
  order for `dcFmean`), and `dcpaintfield` a `kernelimage` that turns each sample into the byte the
  interpreted pass makes, `round(g + d f)`, passed as v/255 (`kernelimage` turns it back into v).
  Without it, both procedures run the interpreted passes as before (`dcRows` and `colorimage`).
- `dcfield`'s three `0 6 getinterval aload pop` became `aload pop pop pop pop pop`, in the library
  itself, so there is one `dcfield`. It is valid because every swipe, smudge and wipe record is 10
  numbers (6, then the box `dcinbox` reads) once `dcboardlayout` has run, so the four extra `pop`s
  leave the same 6. `getinterval` is not in the kernel subset.
- `dcbuildfield` and `dcpaintfield` stay plain names (hooks).

**Byte-identical.**

- `scripts/identity_check.sh --loader lib/drychalk.ps` against the merge-base tree: 7 of 7 files
  identical, control differs as it must.
- The 7 prototype boards (green with ghost writing at 72 and 144 dpi, slate, slate at 216 dpi with
  `/Haze 0.8`, a 612x792 green at 144 dpi, 400x300 slate, rotated and translated) render
  identically from the base tree, the head tree, the head tree under `/strict .kernelmode`, and a
  head tree with `dcKern` forced false. `.kernelstats` under strict: `[8 0 0]` or `[5 0 0]`
  (compiled, partly, wholly interpreted); base and the forced fallback `[0 0 0]`.
- Ghostscript renders all 7 boards byte-identically from base and head (the interpreted fallback).
- `tests/drychalk.rs` pins both in CI: a small board under `/strict .kernelmode` with `.kernelstats`
  3 or more compiled and none partial or interpreted, and the same board with the probe forced off,
  compared pixel for pixel.

**Time.** One binary (head's release build), run from the base tree and from the head tree,
interleaved, best of 5, `/usr/bin/time -l` (CPU = user + sys; instructions retired). Workloads:
`perf1580/board_only.ps` (chalk-proof's board, 1280x720) and `perf1580/chalkproof_poster.ps`. Load
average was 85 to 117 throughout, so CPU rows carry several percent of noise; instructions do not.
PNGs identical in every row.

| workload | CPU base | CPU head | instructions base | instructions head |
|---|---:|---:|---:|---:|
| `dcboard` 72 dpi | 0.660 s | 0.480 s (-27%) | 12.03 G | 8.27 G (-31%) |
| `dcboard` 144 dpi | 1.230 s | 0.790 s (-36%) | 15.73 G | 10.99 G (-30%) |
| chalk-proof poster, 72 dpi | 4.57 s | 4.62 s (+1%, noise) | 75.63 G | 71.84 G (-5.0%) |

The board gains what #1580 measured (27 to 29% of CPU, 30 to 31% of instructions). The poster
draws that board once among its chalk strokes (about 70 G instructions), so it gains the 3.8 G
instructions of the board, 5% of the poster, which a CPU reading at that load cannot resolve.

**Extremes** (head under `/strict .kernelmode` against base, 1280x720, PNGs identical):

| board | `.kernelstats` | instructions base | instructions head | peak RSS base / head |
|---|---|---:|---:|---:|
| 72 dpi, `/Swipes 40 /Wipes 20 /Smudges 20` (the maxima) | `[23 0 0]` | 23.52 G | 9.19 G (-61%) | 52 / 57 MB |
| 72 dpi, no features (`/Swipes 0 /Wipes 0 /Smudges 0 /Ledge 0 /Haze 0`) | `[3 0 0]` | 3.83 G | 1.84 G (-52%) | 44 / 46 MB |
| 144 dpi, defaults | `[5 0 0]` | 11.66 G | 6.83 G (-41%) | 120 / 127 MB |

The kernel path keeps the samples as a number array, where the interpreted one kept 3-byte rows:
peak memory is 4 to 10% higher.
