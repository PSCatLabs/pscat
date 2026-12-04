# The slim build

The npm package and the site's playground ship the **slim build** of the
interpreter (issue #1715): `scripts/build_wasm.sh` compiles the wasm module
with the `slim` Cargo feature. The CLI binaries, the crate's default build and
its `--no-default-features` build are the full interpreter and are not
affected. Nothing turns `slim` on but `build_wasm.sh`.

`slim` takes things away, unlike every other feature, so a crate that depends
on pscat must never turn it on (`--all-features` does, so nothing in this repo
builds or tests with `--all-features`; `cargo about` uses it only to list
licences, and `slim` adds no dependency).

## What it leaves out

| Left out | What a program sees | Saved (wasm bytes, raw / gzip) |
|---|---|---|
| The comments in the compiled-in `lib/**/*.ps` (each file's opening comment block stays, its licence with it) | Nothing: every token keeps its line, so an error in a library names the same line as the full build. A program that reads a library file as data sees the shorter text. | about 1.20 MB / 0.40 MB |
| The `CCITTFaxDecode`, `CCITTFaxEncode` and `DCTEncode` filters | An `undefined` error naming the filter (`OffendingCommand: DCTEncode`), as for any filter name pscat does not have. `DCTDecode` and every other filter stay. | about 55 KB / 10 KB |

`ReusableStreamDecode` (#1739) stays in: it is a small filter over the ones the build keeps, and the PDF-to-PostScript
converters' output uses it, so a program that has it must not get an `undefined` here.

`build_wasm.sh` also drops the module's function-name section
(`-C strip=symbols`, about 300 KB / 86 KB), which only a debugger's stack
traces read. That is a link option, not part of the feature.

`notes/1715-smaller-npm-wasm.md` has the measurements, and the larger options
(the fonts and the emoji face) that are owner decisions.

## Adding to the list

1. Gate the code with `#[cfg(not(feature = "slim"))]` at module level where
   you can (a whole `mod`, an enum variant and its match arms), so the slim
   build has no dead helpers: CI runs
   `cargo clippy --lib --no-default-features --features slim -- -D warnings`.
2. A program must get a PostScript error for what is gone, never different
   output: an operator left out is `undefined`, a filter or resource is the
   error the PLRM gives for one pscat does not have.
3. Add the case to `npm/test/slim.test.mjs` (the npm workflow runs it against
   the module the package ships), and a row to the table above.
4. Measure with `twiggy top` on `web/pscat.wasm` before and after, and say in
   the PR what it saves.
