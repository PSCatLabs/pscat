## A smaller npm/wasm build: the `slim` feature (issue #1715, 2026-12-04)

The npm package and the playground ship one wasm module, built by
`scripts/build_wasm.sh`. It had grown to 15.7 MB (16.35 MB unpacked package),
and the npm size cap had been raised to 20 MiB to keep CI green. The owner's
view was that Ghostscript-parity code (encode filters, CCITT, CID/CMap, CIE)
was what made it grow, and that a browser rarely needs it. The measurement
says the code is a quarter of the module. Three quarters is embedded data:
the fonts, the emoji face and the `lib/` sources. Taking all the parity code
out would save about 2% of the module.

### Where the bytes go

`twiggy top` on the wasm32 release build at `68a90aed`
(`--no-default-features`, before this change): 15,696,194 bytes, 6,916,888
gzipped (`gzip -9`, roughly what a browser downloads).

| Part | Bytes | Share | Gzipped |
|---|---:|---:|---:|
| Data segment (`.rodata`) | 11,819,043 | 75.3% | |
| ... Liberation, 12 TTFs (Helvetica, Times, Courier) | 4,359,164 | 27.8% | 2,371,009 |
| ... TeX Gyre and URW, 23 OTFs (the rest of the standard 35) | 3,410,892 | 21.7% | 1,779,276 |
| ... Twemoji colour emoji face | 1,474,284 | 9.4% | 730,239 |
| ... `lib/**/*.ps`, 48 files | 2,328,704 | 14.8% | 682,979 |
| ...... of which full-line comments | 1,304,140 | 8.3% | |
| ... everything else (tables, strings, the capability catalog) | about 246,000 | 1.6% | |
| Function-name section | 302,077 | 1.9% | 85,905 |
| Code | about 3,575,000 | 22.8% | about 1,300,000 |

The largest code items, by crate or `pscat` module (shallow bytes):
`tiny_skia` 325,767; `core` 249,364; `pscat::gfx` 236,642;
`pscat::kernel::compile` 163,576; `pscat::interp` 155,701; `alloc` 146,893;
`ttf_parser` 144,078; `hashbrown` 136,850; `pscat::kernel::exec` 130,715;
`zune_jpeg` 113,898; `pscat::pdf` 103,559.

The Ghostscript-parity subsystems:

| Subsystem | Code bytes |
|---|---:|
| PDF output (`pdf`, `pdf_font`, `ops::pdfmark`) | about 135,000 |
| Encode filters (`encode`, `encode::dct` and its parameters, `encode::ccitt`, `encode::predict`) | about 70,000 |
| CID fonts and CMaps (`ops::cidinit`, `font::cidfont`, `font::composite`, `cmap`) | about 68,000 |
| CIE colour (`cie`) | 13,643 |
| Encodings (`encodings`) | 12,753 |
| CCITTFaxDecode (`ccitt`) | 7,918 |
| Page device (`ops::pagedevice`) | 6,343 |

PDF output is part of the npm API (`pdf: true`, `r.pdf()`) and is tested for
byte parity with the CLI, so it is not a pruning candidate without an API
decision. CIE colour is being worked on (#1698, #1717).

### What `slim` does

`slim` is a Cargo feature that `build_wasm.sh` alone turns on. It takes
things away, so it is opt-in rather than an additive `full` in `default`:
that would have pruned the musl release binaries and every
`default-features = false` user too. `docs/dev/SLIM_BUILD.md` is the
contributor's page.

| Change | Raw bytes | Gzipped |
|---|---:|---:|
| Comments stripped from the compiled-in `lib/` (`src/lib_comments.rs`, run by `build.rs`; each file's opening block stays) | -1,204,160 | about -400,000 |
| `CCITTFaxDecode`, `CCITTFaxEncode`, `DCTEncode` compiled out | -55,336 | about -10,000 |
| Function-name section dropped (`-C strip=symbols`, a link flag in `build_wasm.sh`) | -301,625 | -85,905 |
| **Module total**, rebased on `601ea0be` | 15,714,713 -> 14,135,677 (-10.0%) | 6,923,423 -> 6,422,527 (-7.2%) |
| **npm package**, the same | unpacked 16,367,022 -> 14,787,986 | tarball 7,085,197 -> 6,586,498 |

The three rows above were measured at `68a90aed`, the totals after rebasing
on `601ea0be`. The comment and filter rows share one gzipped figure
(-411,127); the split between them is an estimate. The unpacked cap in `build_npm.sh` went from 20 MiB to
16 MiB, about 2 MB of headroom. The tarball cap stays 7 MiB, now with about
750 KB of headroom where it had 250 KB.

The comment stripper keeps every line break, so every token is on the same
line as before and an error in a library names the same line in both builds.
A unit test lexes every `lib/**/*.ps` before and after stripping and
requires the same tokens on the same lines. Only the byte offsets change, and
no library reads its own source (`currentfile` appears in none of them).

A program that asks for a pruned filter gets an `undefined` error that names
the filter (`OffendingCommand: DCTEncode`), the error any filter name pscat
lacks gets. `npm/test/slim.test.mjs` checks that, and that the kept filters
and the libraries still work. The default and `--no-default-features` builds
compile the same code as before: every gate is `cfg(not(feature = "slim"))`.
CI runs clippy on the slim library (`ci.yml`, the no-default-features job),
and the npm workflow tests the module itself.

### What was measured and not done

Each figure is against the build with the name section already stripped
(15,394,569 bytes, 6,830,983 gzipped).

| Option | Raw bytes | Gzipped | Why not here |
|---|---:|---:|---|
| Fat LTO, one codegen unit | -73,011 | -15,247 | Small for the extra build time: the wasm build took 2m18s instead of 58s here. |
| `opt-level = "s"` | -623,910 | -192,343 | The largest code-side lever, but it slows rendering, and performance is a goal (AGENTS.md). It needs a benchmark first. |
| Fonts stored deflate-compressed, inflated on first use (`miniz_oxide` is already in the module) | -4,364,248 | about 0 | #770. It halves the unpacked size, not the download: gzip already compresses the fonts. Costs memory and a delay on a face's first use. |
| The same with zstd | -4,872,322 | about 0 | `ruzstd` is native-only today, so it would join the module. |
| No emoji face in the slim build | -1,474,284 | -730,239 | A visible change: emoji would draw as missing glyphs. Owner decision. |
| No TeX Gyre or URW faces (Palatino, Bookman, ... fall back to Liberation) | -3,410,892 | -1,779,276 | A visible change. Owner decision. |
| Fonts and emoji as separate files, fetched when a program needs them | -9,244,340 | about -4,880,000 | The only lever that roughly halves the playground's first load. But `render` is synchronous and `findfont` cannot wait for a fetch, so the JS API would need a preload or an async render. Owner decision. |

### Follow-ups

- The fonts. Owner decision between deflate-in-module (#770), on-demand font
  components, or dropping faces from the slim build. The table above has the
  numbers.
- `opt-level = "s"` for the wasm build only, after measuring how much slower
  the playground renders.
- More parity code could go behind `slim` (the CID/CMap machinery, about
  68 KB). It is small, and it is what pdftops output uses.
