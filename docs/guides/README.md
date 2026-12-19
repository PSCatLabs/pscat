# pscat guides

How to use pscat and its art libraries. Start with *Getting started*; every
other guide stands on its own, and the library guides assume you have
skimmed [artkit](artkit.md) (it is the base most of them load).

## Using pscat

- [When to use pscat](when-to-use-pscat.md): pscat, an image model, or an LLM
  drawing on its own; what each does best, with a decision table.
- [pscat with an image model](pscat-with-image-models.md): the image model
  paints the background once, pscat sets the exact layer on top; two worked
  examples and a three-way comparison.
- [Getting started](getting-started.md): build or install pscat, the
  command-line flags, the live window, and PNG, SVG and PDF output.
- [pscat in the browser](browser.md): the WebAssembly build and a JavaScript
  quick start.
- [pscat in every AI client](clients.md): one table of the local and cloud
  routes for Claude Code, claude.ai, ChatGPT, Codex, Muse, Grok and others, and
  when to install pscat or connect to the hosted server.
- [pscat for AI agents](agents.md): the skills, the `pscat-mcp` server and how
  to register it.
- [pscat in ChatGPT through the hosted MCP server](chatgpt-hosted.md): what
  ChatGPT accepts for a remote server (and for its authentication), the
  connector setup, and the `--remote` plugin ZIP.
- [pscat in Muse](muse.md): install pscat in Muse with a prebuilt local binary
  (the staging preview of the hosted server is paused), with the prompts to
  paste and what Muse should report back.
- [Fast PostScript in pscat](performance.md): measuring a render, what
  operations and the art libraries cost, `bind`, and when `kernelimage` and
  `--bands` pay off.
- [Interactive programs](interactive-programs.md): the `/redraw` convention, a
  program that a host draws again whenever an input changes, from `pscat --call`
  and from Rust, hit regions (`hitregion`, `pscat --hit`): which named
  shape a click landed on, and shown text (`pscat --text-json`): which strings
  a page drew, with their boxes.
- [pscat as a Rust library](library.md): the crate's API, its `window`
  feature, the supported builds and the stability policy.
- [pscat from C](c-api.md): the `capi` feature's static library and
  `include/pscat.h`: interpreters by handle, inputs, `/redraw` calls, pixels
  and errors, from C, Swift, Python or anything with a C FFI.

## Text and fonts

- [Fonts](fonts.md): the Type 3 display faces, the typewriter and the 67-face
  catalog.
- [Handwriting](handwriting.md): a string in, a handwriting-style PNG out, and the
  `/HandScript` font.
- [Lettering, headlines and apparel](lettering.md): display type with
  textured fills, headline layout, shirts and jerseys.

## Making art

- [artkit](artkit.md): the generative-art toolkit (randomness, palettes,
  turtle graphics, L-systems, path brushes, tilings, fractals, flow fields,
  scatter).
- [Style packs and page templates](style-packs-and-templates.md): four
  ready-made aesthetics and five document templates.
- [Painting](painting.md): variable-width brushes, wash and watercolor.
  - [Landscape cookbook](landscape-cookbook.md): how to paint each element of
    a landscape.
- [Printmaking and etching](printmaking.md): engraving, hatching, stipple,
  halftone, woodcut and linocut.
- [Dry media](dry-media.md): chalk, crayon, charcoal, single-stroke glyphs and
  TeX math as chalk.
- [Compiled per-pixel kernels](kernels.md): `kernelimage` compiles a
  per-pixel procedure (ray tracers, fractals, filters, a neural network) and
  runs it on every core, byte for byte as the interpreter would; a GPU
  preview too.
- [Functional PostScript](functional.md): map, filter and fold over lists of
  records, composed procedures, and wrappers that count or trace calls.
- [Objects in PostScript](objects.md): classes, messages, traits and
  protocols (`lib/oop.ps`), for shapes and widgets that draw themselves and
  describe themselves to an agent.
- [Canvases](canvas.md): nested surfaces with their own coordinates, shapes
  and clips (`lib/canvas.ps`) that paint back to front and answer what is at
  a point, and a root surface whose tick runs input, time and paint in order;
  for clocks, cards, dials and dashboards.
- [Events](events.md): local input for a tree of canvases (`lib/events.ps`).
  Events are dictionaries, a canvas says what it wants with a template, and
  delivery goes by what is under the point, by the focus or by name, in a
  fixed order, with scripted input and a log that replays exactly; for
  control panels, sliders, knobs and anything that is pressed.
- [Timelines](timeline.md): timers, eased tweens, sequences and groups on a
  clock the host ticks (`lib/timeline.ps`), with cancelling, a fixed order and
  the same state for the same ticks; for anything that moves or happens later.
  The three together are in [`examples/live_frame.ps`](../../examples/live_frame.ps),
  a morning frame that keeps time, takes weather and bus updates and opens
  when tapped; [its page](https://pscatlabs.github.io/pscat/live-surfaces.html)
  has a film.

## Charts

- [Charts and plots](charts.md): function plots, surfaces and bar, line, pie
  and scatter charts.

## QR codes

- [QR codes](qr-codes.md): encode a URL or other text as a QR symbol and
  draw it as vector geometry that scans from PNG, SVG and PDF.
