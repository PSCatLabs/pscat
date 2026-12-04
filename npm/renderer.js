// The shared implementation behind index.js (browsers, bundlers) and
// node.js (Node): Renderer, PostScriptError and the module loaders. Not
// an entry point of its own (package.json's exports map leaves it out).
// core.js is a copy of the repository's web/pscat.js, the low-level
// wrapper over the module's C ABI (scripts/build_npm.sh).

import { Pscat } from './core.js';

const DEFAULT_PAGE = { width: 612, height: 792, dpi: 72 };

// The `file` and `run chain` fields of a report's `%%[ ... ]%%` line, read as
// pscat-mcp's ps_error_fields does: split on "; ", `Line: 5 (inner.ps)` names
// the file, `Run chain: ...` is kept as written. Linear: no regex over the
// report's text.
function runFileFields(report) {
  const out = { file: undefined, runChain: undefined };
  const row = report.split('\n').find((l) => l.includes('%%[ Error: '));
  if (row === undefined) return out;
  const start = row.indexOf('%%[ ') + 4;
  let end = row.indexOf(' ]%%', start);
  if (end < 0) end = row.length;
  for (const part of row.slice(start, end).split('; ')) {
    const at = part.indexOf(': ');
    if (at < 0) continue;
    const key = part.slice(0, at);
    const value = part.slice(at + 2);
    if (key === 'Line') {
      const sp = value.indexOf(' (');
      if (sp >= 0 && value.endsWith(')')) out.file = value.slice(sp + 2, -1);
    } else if (key === 'Run chain') {
      out.runChain = value;
    }
  }
  return out;
}

/**
 * A PostScript error (`undefined`, `typecheck`, `stackunderflow`, ...),
 * raised by render() and step(). The renderer stays usable, and the
 * page drawn before the error, its output and its font warnings are still
 * readable.
 */
export class PostScriptError extends Error {
  constructor(report, output = '', warnings = []) {
    const m = /Error:\s*([A-Za-z]+)/.exec(report);
    // One unambiguous run of characters, trimmed after: no backtracking
    // over the report's spaces.
    const cmd = /OffendingCommand: ([^;\]]*)/.exec(report);
    const line = /Line:\s*(\d+)/.exec(report);
    const where = runFileFields(report);
    super(report.split('\n')[0] || 'PostScript error');
    this.name = 'PostScriptError';
    /** The PostScript error name, e.g. 'undefined'. */
    this.errorName = m ? m[1] : 'unknown';
    /** The offending command, as the interpreter reports it. */
    this.command = cmd ? cmd[1].trim() : undefined;
    /** The source line the error happened on, when known. */
    this.line = line ? Number(line[1]) : undefined;
    /**
     * The `run` file the error happened in, as the program named it, when the
     * error was raised while a file was being read; `line` is then that file's
     * line. Undefined for an error in the main program.
     */
    this.file = where.file;
    /**
     * The open `run` frames, innermost first (`inner.ps:5 <- outer.ps:2 <- line 1`),
     * when the error was raised inside a run file. Undefined otherwise.
     */
    this.runChain = where.runChain;
    /** The full report, `%%[ Error: ...; OffendingCommand: ... ]%%` plus any hint. */
    this.report = report;
    /** What the program printed before the error. */
    this.output = output;
    /** Font substitution notes up to the error, as in RenderResult.warnings. */
    this.warnings = warnings;
  }
}

// A step cap: undefined or null is no cap (0, the default), as is 0 itself, the
// way `pscat --max-steps 0` is. Anything else must be a whole number up to
// 2^53 - 1, the largest stepsUsed can count exactly. Checked here, not left to
// the module: its f64 argument would turn true into 1 and '100' into 100, and
// wrap nothing it should refuse.
function stepCap(name, value) {
  if (value === undefined || value === null) return 0;
  if (typeof value !== 'number') throw new TypeError(`pscat: ${name} must be a number, got ${typeof value}`);
  if (!Number.isInteger(value) || value < 0 || value > Number.MAX_SAFE_INTEGER) {
    throw new RangeError(`pscat: ${name} must be a whole number from 0 to ${Number.MAX_SAFE_INTEGER} (0 is no limit), got ${value}`);
  }
  return value;
}

function pageOf(options = {}) {
  const width = options.width ?? DEFAULT_PAGE.width;
  const height = options.height ?? DEFAULT_PAGE.height;
  const dpi = options.dpi ?? DEFAULT_PAGE.dpi;
  for (const [k, v] of [['width', width], ['height', height]]) {
    // The ABI takes a u32: anything larger would wrap at the boundary
    // instead of being refused (the 8000-pixel ceiling is checked inside).
    if (!Number.isInteger(v) || v <= 0 || v > 0xffffffff) {
      throw new RangeError(`pscat: ${k} must be a positive integer (points), got ${v}`);
    }
  }
  if (!Number.isFinite(dpi) || dpi <= 0) throw new RangeError(`pscat: dpi must be a positive number, got ${dpi}`);
  for (const k of ['svg', 'pdf', 'svgText', 'pdfText']) {
    if (options[k] !== undefined && typeof options[k] !== 'boolean') {
      throw new TypeError(`pscat: ${k} must be true or false, got ${options[k]}`);
    }
  }
  if (options.svgText === true && options.svg !== true) {
    throw new TypeError('pscat: svgText needs svg: true');
  }
  if (options.pdfText === true && options.pdf !== true) {
    throw new TypeError('pscat: pdfText needs pdf: true');
  }
  if (options.frameMaxSteps !== undefined && options.frameMaxSteps !== null) {
    // Not ignored: a caller who passed it believes the run is bounded.
    throw new TypeError('pscat: frameMaxSteps applies to frames() only; use maxSteps to cap render() or begin()');
  }
  return {
    width,
    height,
    maxSteps: stepCap('maxSteps', options.maxSteps),
    scale: dpi / 72,
    record: {
      svg: options.svg === true,
      pdf: options.pdf === true,
      svgText: options.svgText === true,
      // PDF text is the default (#1026); only an explicit false asks for outlines.
      pdfText: options.pdfText !== false,
    },
  };
}

/** One interpreter in its own WebAssembly instance. Make one with createRenderer(). */
export class Renderer {
  #ps;
  // What the current program records besides pixels: { svg, pdf }.
  #record = { svg: false, pdf: false };

  /** @internal Use createRenderer(). */
  constructor(core) {
    if (!(core instanceof Pscat)) throw new TypeError('pscat: use createRenderer() to make a Renderer');
    this.#ps = core;
  }

  /**
   * Run a program to completion on a fresh page and return the page.
   * Throws PostScriptError on a PostScript error.
   */
  render(source, options) {
    this.begin(source, options);
    while (this.step(1 << 16));
    return this.image();
  }

  /** Queue a program on a fresh page; drive it with step() or frames(). */
  begin(source, options) {
    if (typeof source !== 'string' && !(source instanceof Uint8Array)) {
      throw new TypeError('pscat: the program must be a string or a Uint8Array');
    }
    const { width, height, maxSteps, scale, record } = pageOf(options);
    this.#record = { svg: false, pdf: false };
    this.#ps.begin(source, width, height, scale, record);
    this.#record = record;
    // Always armed, 0 when the option is absent: the module keeps the last cap
    // for every later program, so an earlier program's cap must not carry over.
    this.#ps.maxSteps = maxSteps;
  }

  /**
   * Execute up to `budget` objects. Returns true while there is more
   * work, false when the program has finished. Throws PostScriptError.
   */
  step(budget = 5000) {
    // An i32 in the ABI: a larger budget would wrap (to 0 or negative,
    // which runs nothing and never finishes).
    if (!Number.isInteger(budget) || budget <= 0 || budget > 0x7fffffff) {
      throw new RangeError(`pscat: budget must be a positive integer, got ${budget}`);
    }
    const status = this.#ps.step(budget);
    if (status === 1) return true;
    if (status === 0) return false;
    if (status === -1) throw new PostScriptError(this.#ps.error, this.#ps.output, this.#ps.warnings);
    throw new Error('pscat: step() called before begin()');
  }

  /**
   * begin(), then step(budget) once per iteration: yields the frame
   * number after each step, so a loop can paint the page as it draws.
   * The last frame is the finished page.
   */
  *frames(source, options = {}) {
    const budget = options.budget ?? 5000;
    const frameMaxSteps = stepCap('frameMaxSteps', options.frameMaxSteps);
    if (frameMaxSteps > 0 && stepCap('maxSteps', options.maxSteps) > 0) {
      // Re-arming the cap each frame restarts its count, so the two cannot both hold.
      throw new TypeError('pscat: frameMaxSteps replaces maxSteps (it re-arms the cap every frame); give one');
    }
    this.begin(source, { ...options, frameMaxSteps: undefined });
    for (let n = 0; ; n++) {
      if (frameMaxSteps > 0) this.#ps.maxSteps = frameMaxSteps;
      const more = this.step(budget);
      yield n;
      if (!more) return;
    }
  }

  /**
   * Set what the program's `usertime` and `realtime` read, in milliseconds,
   * from now on: the same number for both. Both read 0 until this is called
   * (the module has no clock), and setClock(0) puts that back. It applies to
   * the program in progress, so call it between step() calls (or from a
   * frames() loop) to put `Date.now()` or a page's own animation time into
   * each frame, and to every program begun after it: it holds until set
   * again, and begin() does not reset it. The clock moves only when you call
   * this, so a program that waits inside one step() for the time to advance
   * never sees it do so: bound it with `maxSteps`. A fraction is cut off
   * toward zero. Throws TypeError for a non-number and RangeError for NaN,
   * an infinity or a magnitude past 2^53 - 1.
   */
  setClock(ms) {
    this.#ps.setClock(ms);
  }

  /**
   * Record the text the program draws, from now on: off by default, held
   * across programs (begin() does not reset it, as with setClock), the
   * page's pixels, SVG and PDF the same on and off. Turning it off drops
   * what was recorded. Read it with shownText().
   */
  setTextRecording(on) {
    this.#ps.setTextRecording(on);
  }

  /**
   * The text the page drew: `{width, height, strings, pages}`. `strings` is
   * the page in progress; `pages` has one `{width, height, strings}` for
   * each page pageCount() counts. A string is `{text, font, size, angle,
   * box, ink}`: `box` is its line box and `ink` the exact box of its glyph
   * outlines (null where it has none: spaces, Type 3 text), `[x0, y0, x1,
   * y1]` in device pixels with y down; `angle` is degrees counterclockwise
   * (0 for text that reads left to right). Text clipped away, or off the
   * page, is not listed. The lists are empty until setTextRecording(true).
   * Null before any begin() or render().
   */
  shownText() {
    return this.#ps.shownText();
  }

  /**
   * Forget the page in progress's text without erasing the page, for a
   * program that draws again over it. Pages already emitted keep theirs.
   */
  clearShownText() {
    this.#ps.clearShownText();
  }

  /**
   * Steps run since the cap was last armed: begin() (the whole program, under
   * `maxSteps`) or the start of the latest frame (under `frameMaxSteps`).
   * Counted only while a cap is set, so it reads 0 without one, and 0 before
   * begin(). It trails the true figure by up to a slice of a few thousand, and
   * stays readable after a PostScriptError, a `limitexceeded` one included.
   */
  get stepsUsed() {
    return this.#ps.stepsUsed;
  }

  /** Page width in device pixels. */
  get width() {
    return this.#ps.width;
  }

  /** Page height in device pixels. */
  get height() {
    return this.#ps.height;
  }

  /** What the program has printed with =, ==, print, stack or pstack since begin(). */
  get output() {
    return this.#ps.output;
  }

  /**
   * Notes about fonts the program asked for that were replaced since
   * begin(): a face from a font pack (display, Korean, Japanese, Thai,
   * typewriter) that was not given to addFont stands in as Helvetica or
   * Courier. The same one-line note the command-line tool prints on
   * stderr, once per face, saying what to pass to addFont; [] when
   * nothing was replaced. Readable after a PostScriptError too.
   */
  get warnings() {
    return this.#ps.warnings;
  }

  /** A copy of the page as RGBA bytes, row by row from the top. */
  pixels() {
    return new Uint8ClampedArray(this.#ps.pixels().buffer);
  }

  /** The page as { width, height, data, output, warnings }: data is RGBA, ImageData-shaped. */
  image() {
    return {
      width: this.width,
      height: this.height,
      data: this.pixels(),
      output: this.output,
      warnings: this.warnings,
    };
  }

  /**
   * The number of pages the run holds now: those showpage or copypage
   * emitted, plus the page being drawn when it holds art (or is the only
   * page). Works between step() calls and after the run, whatever is
   * recorded (pixels, SVG, PDF). It is svgPages().length with { svg: true },
   * and the PDF's page count with { pdf: true }. 0 before begin().
   */
  pageCount() {
    return this.#ps.pageCount();
  }

  /**
   * SVG page `page` (from 0) as a string: the bytes `pscat --svg` writes
   * for the same program, page size and dpi. Needs begin()/render() with
   * { svg: true }. Mid-run (between step() calls) it is the page so far.
   */
  svg(page = 0) {
    if (!this.#record.svg) throw new Error('pscat: svg() needs a program begun with { svg: true }');
    if (!Number.isInteger(page) || page < 0 || page >= this.#ps.svgCount()) {
      throw new RangeError(`pscat: no SVG page ${page} (the document has ${this.#ps.svgCount()})`);
    }
    return this.#ps.svg(page);
  }

  /** Every SVG page, in order, as svg(page) returns each. Needs { svg: true }. */
  svgPages() {
    if (!this.#record.svg) throw new Error('pscat: svgPages() needs a program begun with { svg: true }');
    const pages = [];
    for (let i = 0, n = this.#ps.svgCount(); i < n; i++) pages.push(this.#ps.svg(i));
    return pages;
  }

  /**
   * The whole document as one PDF, a page per page: the bytes `pscat --pdf`
   * writes for the same program, page size and dpi (a %%Title: or %%For:
   * comment becomes the document's title or author). Needs { pdf: true }.
   */
  pdf() {
    if (!this.#record.pdf) throw new Error('pscat: pdf() needs a program begun with { pdf: true }');
    return this.#ps.pdf();
  }

  /** The page as an ImageData (browsers, workers; needs a global ImageData). */
  imageData() {
    if (typeof ImageData === 'undefined') throw new Error('pscat: ImageData is not available here; use image()');
    return new ImageData(this.pixels(), this.width, this.height);
  }

  /** Draw the page into a canvas (resized to the page), via its 2D context. */
  paintTo(canvas) {
    this.#ps.paintTo(canvas);
  }

  /**
   * Make a TrueType/OpenType font available to findfont. `name` is the
   * font pack's file stem, e.g. 'EBGaramond-Regular' (which /Garamond
   * then finds too); the face's own PostScript name also finds it.
   * The PostScript standard 35 are built in; any other face needs this,
   * and without it findfont substitutes (see `warnings`).
   */
  addFont(name, bytes) {
    if (typeof name !== 'string' || name === '') throw new TypeError('pscat: addFont needs a font name');
    const data = bytes instanceof ArrayBuffer ? new Uint8Array(bytes)
      : ArrayBuffer.isView(bytes) ? new Uint8Array(bytes.buffer, bytes.byteOffset, bytes.byteLength)
        : null;
    if (!data) throw new TypeError('pscat: addFont needs the font bytes (Uint8Array or ArrayBuffer)');
    this.#ps.addFont(name, data);
  }

  /**
   * Serve `bytes` to programs as the file `name`, with no disk: `(name) run`,
   * `(name) (r) file`, `readreals`, `status` and `filenameforall` read it. A
   * second call with the same name replaces it, and the name wins over the
   * built-in library of the same name. Files stay for this renderer, across
   * programs. Throws a TypeError for a bad name or bytes, and an Error when
   * the name or size is refused (`..` in the name, a file over 64 MiB, more
   * than 4096 files or 512 MiB together).
   */
  addFile(name, bytes) {
    if (typeof name !== 'string' || name === '') throw new TypeError('pscat: addFile needs a file name');
    const data = typeof bytes === 'string' ? new TextEncoder().encode(bytes)
      : bytes instanceof ArrayBuffer ? new Uint8Array(bytes)
        : ArrayBuffer.isView(bytes) ? new Uint8Array(bytes.buffer, bytes.byteOffset, bytes.byteLength)
          : null;
    if (!data) throw new TypeError('pscat: addFile needs the file bytes (a string, Uint8Array or ArrayBuffer)');
    this.#ps.addFile(name, data);
  }

  /** Stop serving the file `name`. Returns whether it was registered. */
  removeFile(name) {
    if (typeof name !== 'string' || name === '') throw new TypeError('pscat: removeFile needs a file name');
    return this.#ps.removeFile(name);
  }
}

async function compileResponse(res) {
  if (!res.ok) throw new Error(`pscat: fetching ${res.url || 'the wasm module'} failed: HTTP ${res.status}`);
  // Streaming compilation needs the application/wasm type, which many
  // servers do not send; fall back to compiling the bytes.
  const type = res.headers.get('content-type') || '';
  if (WebAssembly.compileStreaming && type.startsWith('application/wasm')) {
    return WebAssembly.compileStreaming(res);
  }
  return WebAssembly.compile(await res.arrayBuffer());
}

// Node's fetch cannot read file: URLs ("not implemented... yet..."), which is
// where a Node script that imports index.js by path (the browser entry,
// skipping the exports map's `node` condition) lands (#1085). Say so, and
// say what to do. Runtimes whose fetch does read file: URLs never get here.
// Only Node's own refusal is reworded: its TypeError carries a cause saying
// "not implemented". Any other failure (a browser's bare "Failed to fetch",
// which the classic-script build explains for file: pages) passes through.
async function fetchWasm(src) {
  try {
    return await fetch(src);
  } catch (cause) {
    if (
      /^file:/i.test(String(src)) &&
      globalThis.process?.versions?.node &&
      /not implemented/i.test(String(cause?.cause?.message ?? ''))
    ) {
      throw new Error(
        "pscat: this is the browser entry point, and Node's fetch cannot read a file: URL. " +
          "In Node, import 'pscat' (it resolves to node.js) or 'pscat/node.js', " +
          'or pass createRenderer({ wasm }) the module read from disk (its bytes).',
        { cause },
      );
    }
    throw cause;
  }
}

export async function toModule(src) {
  if (src instanceof WebAssembly.Module) return src;
  if (src instanceof ArrayBuffer || ArrayBuffer.isView(src)) return WebAssembly.compile(src);
  if (typeof Response !== 'undefined' && src instanceof Response) return compileResponse(src);
  if (src && typeof src.then === 'function') return toModule(await src);
  if (typeof src === 'string' || src instanceof URL) return compileResponse(await fetchWasm(src));
  throw new TypeError('pscat: options.wasm must be a URL, a Response, bytes or a WebAssembly.Module');
}

export async function instantiate(module) {
  const instance = await WebAssembly.instantiate(module, {});
  return new Renderer(new Pscat(instance));
}

/**
 * A memoized loader: the first call starts loading, later calls share
 * it, and a failure is not cached (the next call retries).
 */
export function once(load) {
  let pending;
  return () => {
    pending ??= load().catch((e) => {
      pending = undefined;
      throw e;
    });
    return pending;
  };
}
