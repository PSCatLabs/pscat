# pscat

A PostScript interpreter compiled to WebAssembly. Render PostScript to
pixels, SVG or PDF in a browser or in Node, all at once or step by step so
you can watch the program draw. It is the engine behind the
[pscat playground](https://pscatlabs.github.io/pscat/playground.html), and
the same interpreter as the [`pscat` crate and command-line tool](https://github.com/PSCatLabs/pscat).

```sh
npm install pscat
```

Node 22 or later, or any current browser. It is ESM (plus a classic-script
build for `<script>` tags, below), ships TypeScript types, and has no
dependencies and no install scripts.

`import 'pscat'` picks the right entry for you: `node.js` in Node (it reads
`pscat.wasm` from disk), `index.js` in browsers and bundlers (it fetches
it). To choose the Node entry explicitly, for instance when you load the
package by file path, import `pscat/node.js`. Importing `index.js` by path
in Node fails with an error that says so, because Node's `fetch` cannot read
`file:` URLs; pass `createRenderer({ wasm })` the module's bytes if you
need that entry there.

## Render a page

```js
import { createRenderer } from 'pscat';

const r = await createRenderer();
const page = r.render(`
  0.2 0.4 0.9 setrgbcolor 72 72 288 288 rectfill
  /Helvetica-Bold findfont 36 scalefont setfont
  1 setgray 100 200 moveto (Hello) show
`, { width: 432, height: 432, dpi: 144 });

page.width;   // 864 (432 points at 144 dpi)
page.data;    // Uint8ClampedArray, RGBA, row by row from the top (the ImageData layout)
page.output;  // what the program printed with = == print stack pstack
```

In a browser, `r.paintTo(canvas)` draws the page into a `<canvas>`
(resizing it), and `r.imageData()` returns an `ImageData`.

## Without modules: a plain `<script>` tag

`pscat.global.js` is the same API as one classic script, for a page with no
bundler, an inline script in a single HTML file, or a classic worker. It
defines one global, `pscat`, holding `createRenderer`, `PostScriptError` and
`Renderer`:

```html
<script src="node_modules/pscat/pscat.global.js"></script>
<script>
  pscat.createRenderer().then((r) => {
    r.render('0 0 1 setrgbcolor 20 20 100 60 rectfill', { width: 160, height: 100 });
    r.paintTo(document.querySelector('canvas'));
  });
</script>
```

`pscat.wasm` is fetched from next to the script. Where the script cannot
tell where it came from (inline, `blob:`, a worker, a `file://` page that
cannot fetch), `createRenderer()` says so, and you pass the module:
`createRenderer({ wasm: url })` or `{ wasm: bytes }`. From a CDN once the
release is on npm, load the file by name
(`https://unpkg.com/pscat@X.Y.Z/pscat.global.js`): a bare package URL has no
`pscat.wasm` beside it.

Without npm, every GitHub release from 0.7.1 on (candidates too) carries the
same script at a URL pinned to its tag, listed in the release's `SHA256SUMS`:

```html
<script src="https://github.com/PSCatLabs/pscat/releases/download/vX.Y.Z/pscat.global.js"></script>
```

GitHub sends no CORS headers for release assets, so a page cannot fetch the
module from there: host `pscat.wasm` yourself (it is in the release's
`pscat-X.Y.Z.tgz`, under `package/`) and pass `createRenderer({ wasm: url })`.

In TypeScript, `/// <reference types="pscat/global" />` declares the `pscat`
global; `import 'pscat'` alone does not.

## Watch it draw

```js
for (const _ of r.frames(source, { width: 612, height: 792, budget: 300 })) {
  r.paintTo(canvas);                        // the page so far
  await new Promise(requestAnimationFrame); // one frame per step
}
```

`frames()` runs `budget` PostScript objects per iteration. To drive it
yourself, call `r.begin(source, options)` and then `r.step(budget)` until
it returns `false`. `r.pageCount()` says how many pages there are so far,
for a "page N" label on a long document.

## SVG and PDF

```js
r.render(source, { width: 612, height: 792, svg: true, pdf: true });
const pages = r.svgPages();   // ['<svg ...', ...], one per page
const doc = r.pdf();          // Uint8Array: the whole document
```

Recording is off unless you ask for it. The bytes are the ones the
`pscat` command-line tool writes with `--svg` and `--pdf` for the same
program, page size and dpi, and the same program gives the same bytes
every time. Like the command line, SVG and PDF are sized in device pixels,
so keep the default 72 dpi for a print-size page. A `%%Title:` or `%%For:`
comment becomes the PDF's title or author.

## Errors

```js
import { PostScriptError } from 'pscat';

try {
  r.render('1 2 bogus');
} catch (e) {
  if (e instanceof PostScriptError) {
    e.errorName; // 'undefined'
    e.command;   // 'bogus'
    e.line;      // 1
    e.file;      // undefined; the file's name when the error was inside a `run` file
    e.runChain;  // undefined; `inner.ps:5 <- line 2` inside a `run` file
    e.report;    // '%%[ Error: undefined; OffendingCommand: bogus; Line: 1 ]%%'
    e.output;    // what the program printed before the error
  }
}
```

The renderer stays usable after an error, and the page drawn up to the
error can still be read.

## The slim build

The package is pscat's *slim* build, the same module as the site's
playground. It is the full interpreter less what a browser program
rarely needs, to keep the download small:

- the `CCITTFaxDecode`, `CCITTFaxEncode` and `DCTEncode` filters. A
  program that asks for one gets an `undefined` error naming the filter
  (`OffendingCommand: DCTEncode`), as for a filter name pscat does not
  have, so `{ ... } stopped` can test for it.
  `DCTDecode` (JPEG images) and every other filter are there.
- the comments in the built-in libraries. Errors in a library still name
  the same line.

The `pscat` command-line tool and the Rust crate are the full build.

## Libraries and fonts

The pscat PostScript libraries are built in, so
`(lib/artkit.ps) run`, `(lib/graph.ps) run` and the rest work with no
network requests. The [library guides](https://github.com/PSCatLabs/pscat/tree/main/docs/guides)
describe them.

All of the PostScript standard 35 are built in: Helvetica, Times and
Courier (Liberation), Palatino, Bookman, New Century Schoolbook, Avant
Garde, Zapf Chancery and Helvetica-Narrow (TeX Gyre), and Symbol and
ZapfDingbats (URW). Those are the only faces in the browser build: a
browser has no font packs and no `pscat fonts install`. Any other font is
loaded with `addFont`, named by its font pack file stem:

```js
const bytes = await (await fetch('/fonts/EBGaramond-Regular.ttf')).arrayBuffer();
r.addFont('EBGaramond-Regular', bytes);
r.render('/Garamond findfont 24 scalefont setfont 72 72 moveto (Garamond) show');
```

The aliases work as they do with installed packs (`/Garamond`, say), and
so does the face's own PostScript name.
The Korean, Japanese and Thai faces (`NotoSansKR-Regular`,
`NotoSansJP-Regular`, `NotoSansThai-Regular`, `NanumBrushScript-Regular`)
read their strings as UTF-8 when registered under those names. The font
files come from the `fonts-*` pack archives on the
[releases page](https://github.com/PSCatLabs/pscat/releases), each with its
own licence. Fonts are registered per renderer.

A face from a pack that you have not added does not fail: `findfont`
substitutes Helvetica (Courier for the typewriter faces), as the
command-line tool does, and the result's `warnings` says so, once per face:

```js
const page = r.render('/Bangers findfont 36 scalefont setfont 72 72 moveto (Pow!) show');
page.warnings;
// ['pscat: warning: font /Bangers is in the extras font pack, which is not built into
//   the browser build; using Helvetica. Load the real face with addFont('Bangers-Regular', bytes)']
r.warnings; // the same list, also readable during a step() run; a PostScriptError carries it as `e.warnings`
```

Names that no pack has (a typo, say) fall back to Helvetica without a note,
as Ghostscript does.

## Limiting a run

A program can loop forever, or hand one operator a decompression bomb. The
module has no clock, so the only limit it can enforce is a count of steps (the
objects executed, the loop passes, and one step per KiB a decode filter
produces, as `pscat --max-steps` counts them). It is off by default.

```js
try {
  r.render(source, { maxSteps: 50_000_000 });     // the whole program
} catch (e) {
  if (e instanceof PostScriptError && e.errorName === 'limitexceeded') {
    console.log('stopped after', r.stepsUsed, 'steps'); // at least the cap
  }
}
```

- **`maxSteps` caps the whole program** (`render`, `begin`, `frames`): 0, `null`
  or no value is no limit. It is a whole number from 0 to 2^53 - 1; anything
  else throws `RangeError` (`TypeError` for a non-number) before the run starts.
  Every `begin` sets it afresh, so a cap on one program never carries into the
  next. Over it the run throws `PostScriptError` (`errorName` `'limitexceeded'`,
  `limitexceeded (steps)` in the report); the page drawn so far survives.
- **`frameMaxSteps` caps each frame of `frames()`**, the way the site's
  playground does (500,000 steps a frame). The count restarts every frame, so a
  long program runs while no one `step(budget)` call is over the cap: that call is
  what freezes a tab, and a whole-program cap that lets a heavy piece finish
  (hundreds of millions of steps) lets a bomb drain for hours. It replaces
  `maxSteps` (both non-zero is a `TypeError`), and `render()` and `begin()` refuse
  it (`TypeError`) rather than run uncapped. If you leave a `frames()` loop early
  and keep calling `step()`, the last frame's cap stays armed until the next `begin`.
  **The cap is coarse.** The runtime counts in slices of up to 4096 steps and
  enforces the cap between slices, so a frame may end over it, by less than one
  slice, with no error (the overrun is noticed by the next call, and each frame
  restarts the count first). A runaway frame is stopped with `limitexceeded`, but
  a cap below one slice can let many small frames each overrun it: pick one well
  above 4096.
- **`stepsUsed`** is the count since the cap was armed: the whole program under
  `maxSteps`, the latest frame under `frameMaxSteps`. It counts only while a cap
  is set (0 without one), and stays readable after the run finishes, after an
  error and after a limit stop. It is not clipped to the cap: a run can end over
  it by up to one slice (less than 4096 steps; 1997 was seen for a cap of 1000).

## Setting the clock

The module cannot read a clock, so `usertime` and `realtime` read 0. A page that
wants a program to see time (a gauge that shows the hour, art seeded from
`realtime srand`, an animation that reads `usertime`) gives it one:

```js
r.begin(source, { width: 300, height: 300 });
function frame(now) {                 // requestAnimationFrame's timestamp
  r.setClock(now);                    // what `usertime` and `realtime` push
  const more = r.step(5000);
  r.paintTo(canvas);
  if (more) requestAnimationFrame(frame);
}
requestAnimationFrame(frame);
```

- **One number for both operators**, in milliseconds. Pass `Date.now()` for wall
  time, or your own animation time. A fraction is cut off toward zero (PostScript
  reads an integer); NaN, an infinity or a magnitude past 2^53 - 1 throws
  `RangeError`, and a non-number throws `TypeError`.
- **It holds until you set it again.** `setClock` applies to the program in
  progress and to every program begun after it; `begin()` does not reset it
  (unlike `maxSteps`), and `setClock(0)` puts back the default.
- **It moves only when you call it.** A program that waits inside one `step()` for
  the clock to advance (`{ usertime t sub 1000 lt } loop`) never sees it do so, so
  bound such a call with `maxSteps`, as in "Limiting a run". There is still no
  time limit.

## API

| | |
|---|---|
| `createRenderer({ wasm }?)` | Load the interpreter and return a `Renderer`. Each one is a separate interpreter. `wasm` overrides where the module comes from: a URL, a `Response`, bytes or a `WebAssembly.Module` (in Node, also a file path). By default it is the package's `pscat.wasm`, found through `new URL('./pscat.wasm', import.meta.url)`. Bundlers that rewrite that pattern handle it; if yours does not (Vite's dependency pre-bundling, for one: add `pscat` to `optimizeDeps.exclude`), pass `wasm` the module's URL. |
| `render(source, { width, height, dpi, svg, pdf, svgText, pdfText }?)` | Run a program to completion on a fresh page and return `{ width, height, data, output, warnings }`. `source` is a string or a `Uint8Array`. The page is in points (default 612x792, US Letter) at `dpi` (default 72, one pixel per point). `svg: true` / `pdf: true` also record it as SVG / PDF; `svgText: true` (with `svg`) writes Helvetica, Times and Courier text as selectable SVG `<text>` instead of glyph outlines, like `pscat --svg-text`; `pdf: true` writes text as selectable, searchable PDF text in embedded subset fonts (a face given to `addFont` is embedded too), like `pscat --pdf`; `pdfText: false` (with `pdf`) draws glyph outlines instead, like `pscat --text-as-paths`. |
| `begin(source, options?)` | Queue a program on a fresh page. |
| `step(budget = 5000)` | Run up to `budget` objects. Returns `true` while there is more to do. |
| `frames(source, { budget, frameMaxSteps, ...page }?)` | A generator of `begin` plus one `step` per iteration. `frameMaxSteps: N` caps the steps of each frame instead of the whole program. |
| `setClock(ms)` | Set what `usertime` and `realtime` read, in milliseconds: one number for both, `0` (the default) until you call it. Call it between `step()` calls to put `Date.now()` or your own animation time into each frame; it holds until set again, across programs. See [Setting the clock](#setting-the-clock). |
| `setTextRecording(on)`, `shownText()`, `clearShownText()` | The text a program draws. `setTextRecording(true)` (off by default; held across programs; no pixel changes) records it; `shownText()` returns `{ width, height, strings, pages }`, the JSON `pscat --text-json` writes: `strings` is the page in progress and `pages` has one `{ width, height, strings }` for each page `pageCount()` counts. A string is `{ text, font, size, angle, box, ink }`: `box` is its line box, `ink` the exact box of its glyph outlines (`null` for spaces and Type 3 text), both `[x0, y0, x1, y1]` in device pixels with y down, and `angle` is degrees counterclockwise. Text the clip hides, or that is off the page, is not listed. `clearShownText()` forgets the page in progress's text; emitted pages keep theirs. `null` before any program. |
| `stepsUsed` | Steps run since the cap was last armed (`begin`, or the latest frame under `frameMaxSteps`). 0 when no cap is set. Readable after the run, an error or a limit stop; can exceed the cap by less than 4096. |
| `width`, `height` | The page size in pixels. |
| `output` | What the program has printed since `begin`. |
| `pixels()` | A copy of the page as RGBA bytes. |
| `warnings` | Notes about pack faces that were replaced since `begin` (an array of strings, empty when none). |
| `image()` | `{ width, height, data, output, warnings }` for the page as it is now. |
| `pageCount()` | How many pages the run holds now: those `showpage` or `copypage` emitted, plus the page being drawn if it has art on it (or is the only page). Works between `step()` calls and after the run, whatever is recorded, and equals `svgPages().length` with `svg: true`. 0 before `begin`. |
| `svg(page = 0)`, `svgPages()` | SVG page `page` (from 0) as a string, or every page in order. Needs `svg: true`. |
| `pdf()` | The whole document as PDF bytes (`Uint8Array`). Needs `pdf: true`. |
| `imageData()` | The page as an `ImageData` (browsers and workers). |
| `paintTo(canvas)` | Draw the page into a canvas or `OffscreenCanvas`. |
| `addFont(name, bytes)` | Make a TrueType or OpenType font available to `findfont`. |
| `addFile(name, bytes)`, `removeFile(name)` | Serve `bytes` (or a string) to programs as the file `name`: `(name) run`, `(name) (r) file`, `readreals`, `status` and `filenameforall` read it, with no disk. A name wins over the built-in library of the same name; `..` in a name, 64 MiB a file, 4096 files and 512 MiB together are refused. Files outlive each program. `removeFile` says whether it was registered. |
| `PostScriptError` | Thrown by `render` and `step`. It has `errorName`, `command`, `line`, `file`, `runChain`, `report`, `output` and `warnings` (the font notes up to the error). |

There is no file system (`addFile` serves a program files from memory) and no clock of its own: `usertime` and `realtime` read 0
until you set them with `setClock(ms)`.
The [browser guide](https://github.com/PSCatLabs/pscat/blob/main/docs/guides/browser.md)
has more.

## Licence

`(MIT OR Apache-2.0) AND OFL-1.1 AND LPPL-1.3c AND CC-BY-4.0`. The code is MIT or
Apache-2.0, at your option (`LICENSE-MIT`, `LICENSE-APACHE`). The font data
compiled into `pscat.wasm` keeps its own licences: the SIL Open Font
License 1.1 (`LICENSE-OFL`) covers the Liberation fonts (`fonts/LICENSE`),
the URW Symbol and ZapfDingbats faces (`fonts/base35/URW-symbols/`) and the
typewriter outlines generated from Courier Prime; the GUST Font License
(LPPL-1.3c, `fonts/base35/TeXGyre-*/GUST-FONT-LICENSE.txt`) covers the TeX
Gyre faces behind Palatino, Bookman, New Century Schoolbook, Avant Garde,
Zapf Chancery and Helvetica-Narrow. All of the PostScript standard 35 are
built in. The colour emoji are Twemoji graphics (Twitter, Inc and other
contributors) under CC BY 4.0, in Mozilla's twemoji-colr font
(`fonts/emoji/`). `THIRD_PARTY_NOTICES.md` lists every component, and
`THIRD_PARTY_LICENSES.html` holds the licences of the Rust crates compiled
into the module.

The package's version matches the `pscat` crate's.
